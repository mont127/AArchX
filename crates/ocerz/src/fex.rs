//! -fex: guest x86-64 code runs on FEXCore, FEX-Emu's JIT library, instead of
//! ocerz's own translator and interpreter.  Everything around the CPU stays
//! ocerz's: the loader, guest memory, the system call layer, threads.
//!
//! ocerz_engine_run, when set, is what the run loop calls in place of a JIT or
//! interpreter step (`vm`).  It runs the thread's guest code until the guest
//! exits, its thread ends, a signal is waiting or something fatal happens, and
//! returns the step code that says which, with the guest state back in cpu.
//! `cli` sets it to `fex_run` for -fex; it is None otherwise.
//!
//! ocerz_engine_fault, when set, sees every SIGSEGV and SIGBUS first and says
//! whether it dealt with it.  FEXCore's translated code loads and stores with
//! ordered instructions that fault when misaligned across 16 bytes, and FEXCore
//! rewrites such an instruction in place once the frontend hands it the fault.
//!
//! ocerz_engine_async, when set, is called from the handlers of the signals that
//! interrupt a running guest thread (a host signal for the guest, the kick an exit
//! request sends) with the interrupted context, so that a thread looping in
//! translated code, with no system call to notice anything at, leaves it.
//!
//! ocerz_engine_gprs_at, when set, reads a suspended guest thread's general
//! registers from its host thread state, as ocerz_jit_guest_gprs_at does for
//! ocerz's own code, and fails where they cannot be read, so the suspend tries
//! again.
//!
//! ocerz_engine_pc_in_code, when set, says whether a host pc is in the engine's
//! translated code on the calling thread, for the walks that look for a
//! translated frame beneath a native call.
//!
//! ocerz_engine_cpuid, when set, is the engine's CPUID, eax ebx ecx edx, which
//! the x86 hw.optional sysctls follow.
//!
//! ocerz_engine_invalidate, when set, hears every guest range ocerz drops
//! translations for (ocerz_jit_invalidate_range): a write to a page of guest
//! code, an unmap, a protection change.
//!
//! ocerz_engine_ldt, when set, hears every LDT entry ocerz sets, as the 8-byte
//! descriptor, so the engine's segment loads find what i386_set_ldt put there.
//!
//! FEXCore is linked only with the `fex` feature (FEX_DIR=<dir from tools/fex-build.sh>); a plain build
//! has no -fex.  fex_supported says whether this Mac can run it: FEXCore's
//! locks wait with os_sync_wait_on_address (macOS 14.4) and the memory it hands
//! back must read as zeros (MADV_ZERO).  A build for older systems still starts
//! on them, without -fex.
//!
//! ---- the engine ----
//!
//! One FEXCore context serves the process.  FEXCore keeps the guest state while
//! guest code runs, and it is copied into the OcerzCPU and back around every
//! system call and every call out to ocerz, so ocerz's own layers see the
//! registers exactly as they do under ocerz's JIT.
//!
//! FEXCore needs guest addresses to be host addresses, which is what identity
//! memory mode gives (`mem`), so -fex runs only there.
//!
//! FEXCore's options are set as FEX's own frontends set them from the
//! environment: `FEX_<OPTION>=value` for any option in its table, FEX_TSOENABLED=0
//! or FEX_MULTIBLOCK=0 for instance.
//!
//! ---- threads and nesting ----
//! Guest code runs nested on one host thread: a system call or a dyld API call
//! made from guest code can run guest code again through ocerz_vm_call (an
//! initializer, an image callback), which can call out again, and so on.  Each
//! level is its own FEXCore thread, kept per host thread in `levels` and made the
//! first time that depth is reached, then handed whichever cpu runs at that
//! depth.  `CUR` is the level whose code is running, which every callback from
//! FEXCore works on.  FEXCore checks a thread's code segment for long mode, so
//! each level has a descriptor table holding macOS's 64-bit user code selector,
//! 0x2b, and FEXCore's calls and returns keep a stack of their own, which the
//! frontend provides: 4 MB between two guard pages, starting a quarter of the way
//! in, as FEX's Linux frontend sets it.
//!
//! ---- leaving FEXCore ----
//! A system call runs inside FEXCore's callback and guest code goes on from where
//! it says.  When the call ends the guest's run (an exit, a thread's end, a
//! pending signal), the callback points the guest at the exit HLT stub instead.  The
//! context runs with fault-free synchronous faults, so a HLT, an int3 or a ud2
//! reaches fex_sync_fault with the guest state spilled, and that jumps back to
//! the level's fex_run, which hands the run loop its step code.  An int3
//! becomes the guest's SIGTRAP; any other trap but our own HLT is fatal, as it
//! is under ocerz's interpreter.  FEXCore raises no divide error: arm64's divide
//! answers 0 for a zero divisor.
//!
//! A thread looping in translated code, with no system call to notice anything
//! at, is stopped through its interrupt page: every compiled block FEXCore emits
//! on macOS stores to that page first and records its guest rip
//! (tools/fex-macos.patch), so protecting the page stops the thread at a block's
//! start, the one place its registers and rip are known to agree.  FEXCore can
//! name only a block's start for a pc inside it, so stopping it anywhere else
//! would run the block's first instructions twice.
//!
//! ocerz answers some addresses itself that hold no code a host could map: the
//! dyld API's trap slots and the sentinel a call from ocerz returns to, both
//! below 4 GB, where macOS gives an arm64 process no memory; native mode's bridge
//! to arm64 frameworks is one more such slot.  Each is a FEXCore
//! thunk trampoline, which leaves the address in R11 and goes on at code ocerz
//! holds in its own memory, since FEXCore reads guest code through host
//! pointers: the sentinel goes to the exit HLT stub, and a trap slot to fex_trap_insn's copy,
//! FEXCore's thunk instruction, which calls fex_trap with the guest registers
//! spilled.  fex_trap runs ocerz_dyldapi_dispatch; that returns to the caller
//! itself, and the thunk instruction pops a return address of its own, so the
//! address is pushed back for it.  A HLT anywhere else is the guest's own, which
//! on x86 is a fault.
//!
//! ---- guest code that changes ----
//! Every page FEXCore translates from is armed like a page ocerz's JIT translated
//! from (ocerz_mem_arm_exec, ocerz_cache_arm_exec), so the guest's first write
//! to it faults; the fault disarms the page, drops FEXCore's translations of it
//! and lets the write go again.  ocerz's other reasons to drop translations reach
//! FEXCore through ocerz_engine_invalidate.  Dropping a range drops it from the
//! shared code buffers and from every FEXCore thread's own lookup cache, so every
//! level of every host thread is listed in `ALL`.
//!
//! ---- fork ----
//! A forked child cannot execute its parent's MAP_JIT memory, which holds all of
//! FEXCore's code, its dispatcher included.  So when the system call that comes
//! back in a new process is a fork, the callback does not return into that code:
//! the child makes a context of its own, forgets the parent's threads, and jumps
//! back to the level's fex_run with the guest state in the cpu.  A native
//! fork comes back through the bridge, the same way, and an outer level of the
//! parent's that a callback returns to leaves for its run loop as well.
//!
//! ---- faults ----
//! FEXCore's ordered loads and stores fault when misaligned across 16 bytes, and
//! FEXCore rewrites such an instruction in place once handed the fault.  The x86
//! commpage, at 0x7fffffe00000, lies above the highest address macOS maps for an
//! arm64 process, so a guest read of it faults too: the load is decoded, done
//! from ocerz's copy of the commpage, and stepped over.  Any other fault in
//! translated code is the guest's: the registers FEXCore keeps in host registers
//! are spilled from the host context by the mapping FEXCore gave its signal
//! delegator, the guest rip is found from the host pc, and crash_handler goes on
//! to deliver the signal as it does for ocerz's own code, jumping back to the run
//! loop past this level's fex_run.  So each level notes its frame, and a
//! level whose frame is gone by the next entry is dropped.

#[cfg(feature = "fex")]
pub use engine::{fex_supported, install_engine};

#[cfg(feature = "fex")]
mod engine {
    use core::ffi::{CStr, c_char, c_int, c_void};
    use core::sync::atomic::{AtomicI32, AtomicPtr, AtomicU64};
    use std::cell::Cell;
    use std::sync::Once;

    use crate::cpu::{Cpu, RSP};
    use crate::dyldapi::{BRIDGE_OFF, DYLDAPI_LO, ocerz_dyldapi_dispatch};
    use crate::flags::{CC_NONE, ocerz_flags_materialize};
    use crate::interp::{STEP_FATAL, STEP_OK};
    use crate::mem::*;
    use crate::prelude::*;
    use crate::syscall::*;
    use crate::vm::{self, Vm, ocerz_peek_pending_async_sig, vm_call_sentinel};

    const OK: i32 = STEP_OK as i32;
    const FATAL: i32 = STEP_FATAL as i32;
    const R11: usize = 11;
    const USER_CS: u16 = 0x2b;
    const USER_SS: u16 = 0x23;
    const USER_CS32: u16 = 0x1b;
    const CALLRET_GUARD: usize = 16384;
    /// The host page behind FEXCore's compile buffer (tools/fex-macos.patch).
    const JIT_GUARD_SIZE: u64 = 16384;
    const CALLRET_SIZE: usize = 4 << 20;
    /// The thread's segment table follows the call-return stack's top guard, 64 KB, as far as a selector reaches:
    /// translated code reads it through FEXCore::GuestMap and FEXCore's frontend reads it directly, so the mapping
    /// lies where the two agree.  The LDT is the process's, `LDT`, filled by `fex_ldt`.
    const GDT_PAGE: usize = 0x10000;
    const CALLRET_MAP: usize = CALLRET_SIZE + 2 * CALLRET_GUARD + GDT_PAGE;
    const MAX_LEVELS: usize = 128;

    /// FEXCore's thunk instruction and the 32 bytes that name the thunk.
    const THUNK: [u8; 2] = [0x0f, 0x3f];
    const TRAP_NAME: [u8; 32] = name(b"ocerz dyld api");
    const BRIDGE_NAME: [u8; 32] = name(b"ocerz bridge");

    const fn name(text: &[u8]) -> [u8; 32] {
        let mut out = [0; 32];
        let mut i = 0;
        while i < text.len() {
            out[i] = text[i];
            i += 1;
        }
        out
    }

    // The code FEXCore is pointed at for ocerz's own purposes - the HLT that leaves translated code and the two thunk
    // instructions - is copied into a guest page of its own rather than run from ocerz's image: FEXCore fetches guest
    // code through FEXCore::GuestMap, and in a Wine process ocerz's image lies inside the guest's low window.
    const STUB_HLT: u64 = 0;
    const STUB_TRAP: u64 = 16;
    const STUB_BRIDGE: u64 = 64;
    const HLT: u64 = 0xf4;

    /// FEXCore's thread, which only the shim looks into.
    #[repr(C)]
    struct FexThread {
        _opaque: [u8; 0],
    }

    #[repr(C)]
    struct Hooks {
        message: unsafe extern "C" fn(*const c_char, bool),
        syscall: unsafe extern "C" fn(),
        trap: unsafe extern "C" fn(),
        bridge: unsafe extern "C" fn(),
        fault: unsafe extern "C" fn(u32, u32, u32, u32),
        is_code: extern "C" fn(u64) -> bool,
        translated: extern "C" fn(u64, u64),
        trap_name: *const u8,
        bridge_name: *const u8,
    }

    /// Pointers into one thread's structures (fex/shim.cpp).
    #[repr(C)]
    struct View {
        gregs: *mut [u64; 16],
        rip: *mut u64,
        fs_base: *mut u64,
        gs_base: *mut u64,
        mxcsr: *mut u32,
        fcw: *mut u16,
        callret_sp: *mut u64,
        callret_base: *mut *mut c_void,
        in_syscall: *const u64,
        jit_guard: *const u64,
        interrupt_page: *mut u8,
        interrupt_size: u64,
    }

    #[repr(C)]
    struct Features {
        aes: bool,
        crc: bool,
        sha: bool,
        atomics: bool,
        afp: bool,
        rcpc: bool,
        tso_imm9: bool,
        pmull: bool,
        cssc: bool,
        fcma: bool,
        flagm: bool,
        flagm2: bool,
        frintts: bool,
        rpres: bool,
        ecv: bool,
        i8mm: bool,
        dotprod: bool,
        bf16: bool,
        cpus: u32,
    }

    #[repr(C)]
    struct Registers {
        gprs: *const u8,
        fprs: *const u8,
        gpr_count: u32,
        fpr_count: u32,
        loop_top: u64,
    }

    /// Room for a jmp_buf, whose size the shim checks.
    #[repr(C, align(16))]
    struct JumpBuffer([u8; 256]);

    unsafe extern "C" {
        fn fexshim_init(hooks: *const Hooks);
        fn fexshim_guest_map(low_limit: u64, low_shift: u32, top_lo: u64, top_hi: u64, top_base: u64);
        fn fexshim_timer(mrs: u32, isb: bool, offset_address: u64, numer: u32, denom: u32);
        fn fexshim_new_context(features: *const Features) -> bool;
        fn fexshim_trampoline(at: u64, target: u64, plain: bool);
        fn fexshim_create_thread(
            view: *mut View,
            gdt: *mut c_void,
            ldt: *mut c_void,
            cs: u16,
            cs32: u16,
            ss: u16,
        ) -> *mut FexThread;
        fn fexshim_destroy_thread(t: *mut FexThread);
        fn fexshim_callret_size() -> u64;
        fn fexshim_run(t: *mut FexThread, out: *mut JumpBuffer, size: u64) -> bool;
        fn fexshim_leave(out: *mut JumpBuffer) -> !;
        fn fexshim_eflags(t: *mut FexThread) -> u32;
        fn fexshim_host_eflags(t: *mut FexThread, gprs: *const u64, pstate: u64) -> u32;
        fn fexshim_set_eflags(t: *mut FexThread, flags: u32);
        fn fexshim_xmm(t: *mut FexThread, lo: *mut u128, hi: *mut u128);
        fn fexshim_set_xmm(t: *mut FexThread, lo: *const u128, hi: *const u128);
        fn fexshim_set_sse(t: *mut FexThread, reg: u32, value: *const u128);
        fn fexshim_rip_at(t: *mut FexThread, pc: u64) -> u64;
        fn fexshim_in_code(t: *mut FexThread, pc: u64) -> bool;
        fn fexshim_registers(out: *mut Registers);
        fn fexshim_sections(t: *mut FexThread) -> u64;
        fn fexshim_unaligned(t: *mut FexThread, pc: u64, gprs: *mut u64, moved: *mut i32) -> bool;
        fn fexshim_restart_compile(t: *mut FexThread, gprs: *mut u64, fprs: *mut u128, pc: *mut u64);
        fn fexshim_invalidate(start: u64, length: u64, threads: unsafe extern "C" fn(u64, u64));
        fn fexshim_invalidate_thread(t: *mut FexThread, start: u64, length: u64);
        fn fexshim_cpuid(leaf: u32, subleaf: u32, out: *mut u32);
        fn fexshim_macos_new_enough() -> i32;
    }

    /// One nesting depth of guest code on one host thread.
    struct Level {
        generation: u64,
        vm: *mut Vm,
        cpu: *mut Cpu,
        thread: *mut FexThread,
        view: View,
        callret: *mut u8,
        out: JumpBuffer,
        frame: usize,
        /// Guest code is to go back to `fex_run`, with `step` as its answer and the guest at `resume_rip`.
        leave: bool,
        /// The guest state is already in the cpu, FEXCore's being of no more use.
        cpu_current: bool,
        resume_rip: u64,
        step: i32,
    }

    /// A host thread's levels live on the heap and are taken apart by a pthread key's destructor, which runs when the
    /// thread ends but not at exit(): exit() runs thread_local destructors first, and atexit handlers still call guest
    /// code after them (native mode's exit is the host's).
    struct Levels {
        at: [*mut Level; MAX_LEVELS],
        active: usize,
    }

    thread_local! {
        static LEVELS: Cell<*mut Levels> = const { Cell::new(core::ptr::null_mut()) };
        /// The level whose guest code is running, which every callback from FEXCore works on.
        static CUR: Cell<*mut Level> = const { Cell::new(core::ptr::null_mut()) };
    }

    static INIT: Once = Once::new();
    static STUBS: AtomicU64 = AtomicU64::new(0);
    static SENTINEL: AtomicU64 = AtomicU64::new(0);
    static LDT: AtomicPtr<AtomicU64> = AtomicPtr::new(core::ptr::null_mut());
    /// The process the context was made in, and how many contexts this one's line of forks has made.
    static PID: AtomicI32 = AtomicI32::new(0);
    static GENERATION: AtomicU64 = AtomicU64::new(0);
    static LEVELS_KEY: AtomicU64 = AtomicU64::new(0);

    static ALL_LOCK: RacyCell<libc::pthread_mutex_t> = RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);
    /// Every level of every host thread, under `ALL_LOCK`.
    static ALL: RacyCell<Vec<*mut Level>> = RacyCell::new(Vec::new());

    fn exit_hlt() -> u64 {
        STUBS.load(Relaxed) + STUB_HLT
    }

    fn with_all<T>(f: impl FnOnce(&mut Vec<*mut Level>) -> T) -> T {
        let _lock = locked(&ALL_LOCK);
        // SAFETY: the lock is held for the length of the call.
        f(unsafe { &mut *ALL.get() })
    }

    fn fatal(code: i32, why: core::fmt::Arguments<'_>) -> ! {
        diag!("ocerz: fatal: {why}\n");
        std::process::exit(code)
    }

    // ---- a level and its state

    impl Level {
        /// Copies the guest state FEXCore keeps into the cpu.
        ///
        /// # Safety
        /// The level's thread is stopped in a callback or not running, and its cpu is this thread's to write.
        unsafe fn to_cpu(&self) {
            // SAFETY: per the contract; the view points into the level's own thread.
            unsafe {
                let (cpu, v) = (&mut *self.cpu, &self.view);
                cpu.gpr = *v.gregs;
                cpu.rip = *v.rip;
                cpu.rflags = u64::from(fexshim_eflags(self.thread));
                cpu.cc_op = CC_NONE;
                cpu.fs_base = *v.fs_base;
                cpu.gs_base = *v.gs_base;
                cpu.mxcsr = *v.mxcsr;
                cpu.fcw = *v.fcw;
                let (mut lo, mut hi) = ([0u128; 16], [0u128; 16]);
                fexshim_xmm(self.thread, lo.as_mut_ptr(), hi.as_mut_ptr());
                for i in 0..16 {
                    cpu.xmm.0[i].lo = lo[i] as u64;
                    cpu.xmm.0[i].hi = (lo[i] >> 64) as u64;
                    cpu.ymmh.0[i].lo = hi[i] as u64;
                    cpu.ymmh.0[i].hi = (hi[i] >> 64) as u64;
                }
                cpu.ymmh_all_zero = u32::from(hi.iter().all(|&h| h == 0));
            }
        }

        /// Copies the cpu's guest state into FEXCore's.
        ///
        /// # Safety
        /// As for `to_cpu`.
        unsafe fn load_cpu(&self) {
            // SAFETY: per the contract; the view points into the level's own thread.
            unsafe {
                if (*self.cpu).cc_op != CC_NONE {
                    ocerz_flags_materialize(self.cpu);
                }
                let (cpu, v) = (&*self.cpu, &self.view);
                *v.gregs = cpu.gpr;
                *v.rip = cpu.rip;
                fexshim_set_eflags(self.thread, cpu.rflags as u32);
                *v.fs_base = cpu.fs_base;
                *v.gs_base = cpu.gs_base;
                *v.mxcsr = cpu.mxcsr;
                *v.fcw = cpu.fcw;
                let wide = |lo: u64, hi: u64| u128::from(hi) << 64 | u128::from(lo);
                let lo: [u128; 16] = core::array::from_fn(|i| wide(cpu.xmm.0[i].lo, cpu.xmm.0[i].hi));
                let hi: [u128; 16] = core::array::from_fn(|i| wide(cpu.ymmh.0[i].lo, cpu.ymmh.0[i].hi));
                fexshim_set_xmm(self.thread, lo.as_ptr(), hi.as_ptr());
            }
        }

        /// Whether guest code has to stop after a step that answered `r`.
        ///
        /// # Safety
        /// The level's vm and cpu are alive.
        unsafe fn must_leave(&self, r: i32) -> bool {
            // SAFETY: per the contract; another thread sets sig_pending, which is read atomically.
            unsafe {
                let cpu = &*self.cpu;
                let pending = AtomicU64::from_ptr(&raw mut (*self.cpu).sig_pending).load(Relaxed);
                r != OK
                    || (*self.vm).exited != 0
                    || cpu.terminated != 0
                    || cpu.interrupt != 0
                    || pending & !cpu.sig_mask != 0
                    || ocerz_peek_pending_async_sig() != 0
            }
        }

        /// Notes that guest code is to end with `step`, going on at `rip` when it runs again.
        fn end_at(&mut self, step: i32, rip: u64) {
            self.leave = true;
            self.step = step;
            self.resume_rip = rip;
        }

        /// The interrupt page's place, if `address` is in it.
        fn in_interrupt_page(&self, address: u64) -> bool {
            address.wrapping_sub(self.view.interrupt_page as u64) < self.view.interrupt_size
        }

        fn protect_interrupt_page(&self, prot: c_int) -> bool {
            let v = &self.view;
            // SAFETY: a page of the thread's own that holds nothing else.
            unsafe { libc::mprotect(v.interrupt_page.cast(), v.interrupt_size as usize, prot) == 0 }
        }

        fn in_code(&self, pc: u64) -> bool {
            // SAFETY: a live thread.
            unsafe { fexshim_in_code(self.thread, pc) }
        }

        /// Where a level's calls start: a quarter of the way into the call-return stack.
        ///
        /// # Safety
        /// The level's thread is alive.
        unsafe fn callret_start(&self) -> u64 {
            // SAFETY: per the contract.
            unsafe { *self.view.callret_base as u64 + (CALLRET_SIZE / 4) as u64 }
        }
    }

    /// Jumps back to the level's `fex_run`.
    ///
    /// # Safety
    /// The level's `fexshim_run` is below on this thread's stack, and no frame above it has a destructor to run.
    unsafe fn leave(level: *mut Level) -> ! {
        // SAFETY: per the contract.
        unsafe { fexshim_leave(&raw mut (*level).out) }
    }

    /// Takes a level apart.
    ///
    /// # Safety
    /// A level of the current context that no thread runs or will run.
    unsafe fn destroy_level(level: *mut Level) {
        with_all(|all| all.retain(|&l| l != level));
        // SAFETY: per the contract; the level was made by `new_level`.
        unsafe {
            let level = Box::from_raw(level);
            fexshim_destroy_thread(level.thread);
            libc::munmap(level.callret.cast(), CALLRET_MAP);
        }
    }

    extern "C" fn levels_gone(p: *mut c_void) {
        // SAFETY: the pointer `levels` gave the key, passed once, as its thread ends.
        let levels = unsafe { Box::from_raw(p.cast::<Levels>()) };
        for level in levels.at.into_iter().filter(|l| !l.is_null()) {
            // SAFETY: a level this thread made; one of an older context stays as it is, like that context.
            unsafe {
                if (*level).generation == GENERATION.load(Relaxed) {
                    destroy_level(level);
                }
            }
        }
    }

    /// This host thread's levels, made the first time.
    fn levels() -> *mut Levels {
        let mut lv = LEVELS.get();
        if lv.is_null() {
            lv = Box::into_raw(Box::new(Levels {
                at: [core::ptr::null_mut(); MAX_LEVELS],
                active: 0,
            }));
            LEVELS.set(lv);
            // SAFETY: a key `init` made.
            unsafe { libc::pthread_setspecific(LEVELS_KEY.load(Relaxed), lv.cast()) };
        }
        lv
    }

    fn new_level() -> *mut Level {
        let callret = map_untranslated(CALLRET_MAP);
        if callret.is_null() {
            fatal(70, format_args!("no memory for FEXCore's call stack"));
        }
        // SAFETY: the mapping holds a guard, the call-return stack, a guard and the segment table, in that order; the
        // view is filled in by the call.
        let level = unsafe {
            let stack = callret.add(CALLRET_GUARD);
            let gdt = stack.add(CALLRET_SIZE + CALLRET_GUARD);
            let rw = libc::PROT_READ | libc::PROT_WRITE;
            libc::mprotect(gdt.cast(), GDT_PAGE, rw);
            libc::mprotect(stack.cast(), CALLRET_SIZE, rw);
            let mut view = core::mem::MaybeUninit::<View>::uninit();
            let ldt = LDT.load(Relaxed).cast();
            let thread = fexshim_create_thread(view.as_mut_ptr(), gdt.cast(), ldt, USER_CS, USER_CS32, USER_SS);
            let view = view.assume_init();
            *view.callret_base = stack.cast();
            Box::into_raw(Box::new(Level {
                generation: GENERATION.load(Relaxed),
                vm: core::ptr::null_mut(),
                cpu: core::ptr::null_mut(),
                thread,
                view,
                callret,
                out: JumpBuffer([0; 256]),
                frame: 0,
                leave: false,
                cpu_current: false,
                resume_rip: 0,
                step: OK,
            }))
        };
        with_all(|all| all.push(level));
        level
    }

    // ---- what FEXCore calls

    unsafe extern "C" fn message(text: *const c_char, error: bool) {
        if error || getenv(c"OCERZ_FEX_LOG").is_some() {
            // SAFETY: FEXCore's messages are NUL-terminated.
            let text = unsafe { CStr::from_ptr(text) };
            diag!("ocerz: FEXCore: {}\n", text.to_string_lossy());
        }
    }

    /// After a call out of guest code (a system call, a bridged native call, which may have run callbacks of its own):
    /// in a forked child the context is made anew, and a level of the old one does not go back into code this process
    /// cannot run but jumps to its `fex_run`, the guest state in the cpu, where the run loop goes on with a new one.
    ///
    /// # Safety
    /// Called from a hook, on the current level.
    unsafe fn leave_if_forked(level: *mut Level, r: i32) {
        // SAFETY: per the contract, `leave` has the level's run below it.
        unsafe {
            if libc::getpid() != PID.load(Relaxed) {
                fork_child_restart();
            }
            if (*level).generation == GENERATION.load(Relaxed) {
                return;
            }
            (*level).cpu_current = true;
            (*level).end_at(r, (*(*level).cpu).rip);
            leave(level);
        }
    }

    unsafe extern "C" fn on_syscall() {
        let level = CUR.get();
        // SAFETY: FEXCore calls this from the current level's guest code, with its state spilled.
        unsafe {
            let cpu = (*level).cpu;
            let at = *(*level).view.rip;
            (*level).to_cpu();
            (*cpu).cur_rip = at;
            (*cpu).rip = at + 2;
            let r = ocerz_handle_syscall((*level).vm, cpu);
            leave_if_forked(level, r);
            (*level).load_cpu();
            if (*level).must_leave(r) {
                (*level).end_at(r, (*cpu).rip);
                *(*level).view.rip = exit_hlt();
            }
        }
    }

    /// # Safety
    /// Called from a thunk's hook, on the current level.
    unsafe fn trap_dispatch(slot: u64) {
        let level = CUR.get();
        // SAFETY: per the contract, with the level's state spilled.
        unsafe {
            let cpu = (*level).cpu;
            (*level).to_cpu();
            (*cpu).cur_rip = slot;
            (*cpu).rip = slot;
            let r = ocerz_dyldapi_dispatch((*level).vm, cpu);
            leave_if_forked(level, r);
            let mut back = (*cpu).rip;
            if (*level).must_leave(r) {
                (*level).end_at(r, back);
                back = exit_hlt();
            }
            (*cpu).gpr[RSP as usize] -= 8;
            ocerz_st((*cpu).gpr[RSP as usize], 8, back);
            (*level).load_cpu();
        }
    }

    unsafe extern "C" fn on_trap() {
        // SAFETY: a thunk's hook; the trampoline left the slot in R11.
        unsafe { trap_dispatch((*(*CUR.get()).view.gregs)[R11]) };
    }

    /// A synthesized native-mode stub leaves its export's id in R11, so its trampoline is a plain one.
    unsafe extern "C" fn on_bridge() {
        // SAFETY: a thunk's hook.
        unsafe { trap_dispatch(DYLDAPI_LO + BRIDGE_OFF) };
    }

    const TRAP_DE: u32 = 0;
    const TRAP_DB: u32 = 1;
    const TRAP_BP: u32 = 3;
    const TRAP_UD: u32 = 6;
    const TRAP_PF: u32 = 14;
    /// Linux's si_code for a fault the kernel raises itself, which a hlt or int n gets and macOS has no name for.
    const SI_KERNEL: u32 = 0x80;
    const SEGV_MAPERR: i32 = 1;
    const SEGV_ACCERR: i32 = 2;
    const ILL_ILLOPC: i32 = 1;

    /// The faults FEXCore raises itself, as ocerz's interpreter and crash_handler deliver them: a fetch from memory that
    /// is not code (FEXCore's decoder stops there), ud2, a divide error.  FEXCore's signal numbers are the host's, its
    /// si_codes Linux's.
    unsafe extern "C" fn on_fault(signal: u32, trap: u32, si_code: u32, err_code: u32) {
        let level = CUR.get();
        // SAFETY: FEXCore calls this from the current level's guest code, with its state spilled.
        unsafe {
            let (cpu, view) = ((*level).cpu, &(*level).view);
            if *view.rip == exit_hlt() {
                if !(*level).leave {
                    (*level).to_cpu();
                    let from = (*view.gregs)[R11];
                    let step = if from == SENTINEL.load(Relaxed) { OK } else { FATAL };
                    (*level).end_at(step, from);
                    (*level).load_cpu();
                }
                leave(level);
            }
            (*level).to_cpu();
            let rip = (*cpu).rip;
            (*cpu).cur_rip = rip;
            let (sig, code, addr, err) = match trap {
                TRAP_BP | TRAP_DB => (SIGTRAP as i32, 0, rip, 0),
                TRAP_PF => {
                    let committed = ocerz_addr_committed(rip) == 1;
                    let code = if committed { SEGV_ACCERR } else { SEGV_MAPERR };
                    (libc::SIGSEGV, code, rip, 0x14)
                }
                TRAP_DE => (SIGFPE as i32, FPE_INTDIV as i32, rip, err_code),
                TRAP_UD if ocerz_is_wqthread_exit(rip) != 0 => {
                    (*cpu).terminated = 1;
                    (*level).end_at(OK, rip);
                    (*level).load_cpu();
                    leave(level);
                }
                TRAP_UD => (libc::SIGILL, ILL_ILLOPC, rip, err_code),
                _ => {
                    let code = if si_code == SI_KERNEL { 0 } else { si_code as i32 };
                    (signal as i32, code, 0, err_code)
                }
            };
            let delivered = sig != 0 && ocerz_signal_deliver(cpu, sig, addr, code, err) != 0;
            if !delivered {
                diag!(
                    "ocerz: guest fault: x86 trap {trap}, signal {signal}, at rip {}\n",
                    Hx((*cpu).rip)
                );
            }
            (*level).end_at(if delivered { OK } else { FATAL }, (*cpu).rip);
            (*level).load_cpu();
            leave(level);
        }
    }

    /// Code FEXCore may read, a guest page at a time: a guest call through a null pointer (an import bound to nothing,
    /// as winedmo.so's ffmpeg ones are without ffmpeg) must give the guest a fault at that address, not a host one in
    /// the middle of FEXCore's compiler, which in a Wine process unwound out of a half-written block and faulted again
    /// in every later compile.  A free page, a guard or a page with neither read nor execute access is not code, nor is
    /// the low 4 GB outside a Wine process (ocerz's own page zero, where nothing of the guest's lies then); anything
    /// else ocerz does not map itself (the shared cache, lazily mapped) is taken to be.
    extern "C" fn is_code(address: u64) -> bool {
        const HOST_PAGEZERO_END: u64 = 0x1_0000_0000;
        if LOW_BASE.load(Relaxed) == 0 && address < HOST_PAGEZERO_END {
            return false;
        }
        let prot = ocerz_addr_prot(address);
        match ocerz_addr_mapped(address) {
            0 => false,
            1 => prot >= 0 && prot & (libc::PROT_READ | libc::PROT_EXEC) != 0,
            _ => true,
        }
    }

    extern "C" fn translated(start: u64, length: u64) {
        crate::cache::ocerz_cache_arm_exec(start, start + length);
        ocerz_mem_arm_exec(start, start + length);
    }

    // ---- starting

    fn sysctl_int(name: &CStr) -> Option<i32> {
        let mut v = 0i32;
        let mut n = size_of::<i32>();
        // SAFETY: a live integer and its size.
        let r = unsafe { libc::sysctlbyname(name.as_ptr(), (&raw mut v).cast(), &mut n, core::ptr::null_mut(), 0) };
        (r == 0).then_some(v)
    }

    fn features() -> Features {
        let has = |name: &CStr| sysctl_int(name).is_some_and(|v| v != 0);
        Features {
            aes: has(c"hw.optional.arm.FEAT_AES"),
            crc: has(c"hw.optional.arm.FEAT_CRC32"),
            sha: has(c"hw.optional.arm.FEAT_SHA1") && has(c"hw.optional.arm.FEAT_SHA256"),
            atomics: has(c"hw.optional.arm.FEAT_LSE"),
            afp: has(c"hw.optional.arm.FEAT_AFP"),
            rcpc: has(c"hw.optional.arm.FEAT_LRCPC"),
            tso_imm9: has(c"hw.optional.arm.FEAT_LRCPC2"),
            pmull: has(c"hw.optional.arm.FEAT_PMULL"),
            cssc: has(c"hw.optional.arm.FEAT_CSSC"),
            fcma: has(c"hw.optional.arm.FEAT_FCMA"),
            flagm: has(c"hw.optional.arm.FEAT_FlagM"),
            flagm2: has(c"hw.optional.arm.FEAT_FlagM2"),
            frintts: has(c"hw.optional.arm.FEAT_FRINTTS"),
            rpres: has(c"hw.optional.arm.FEAT_RPRES"),
            ecv: has(c"hw.optional.arm.FEAT_ECV"),
            i8mm: has(c"hw.optional.arm.FEAT_I8MM"),
            dotprod: has(c"hw.optional.arm.FEAT_DotProd"),
            bf16: has(c"hw.optional.arm.FEAT_BF16"),
            cpus: sysctl_int(c"hw.ncpu").map_or(1, |n| n.max(1) as u32),
        }
    }

    fn init() {
        // SAFETY: the first use of FEXCore in this process, and the hooks and names it is given are static.
        unsafe {
            let mut key = 0;
            libc::pthread_key_create(&mut key, Some(levels_gone));
            LEVELS_KEY.store(key, Relaxed);
            static NAMES: [[u8; 32]; 2] = [TRAP_NAME, BRIDGE_NAME];
            fexshim_init(&Hooks {
                message,
                syscall: on_syscall,
                trap: on_trap,
                bridge: on_bridge,
                fault: on_fault,
                is_code,
                translated,
                trap_name: NAMES[0].as_ptr(),
                bridge_name: NAMES[1].as_ptr(),
            });
            if fexshim_callret_size() != CALLRET_SIZE as u64 {
                fatal(
                    70,
                    format_args!("this FEXCore's call stack is not the size ocerz was built for"),
                );
            }
        }
        // A Wine process keeps the guest's low window and top strip elsewhere (mem_init_low_shadow); FEXCore translates
        // its accesses the way g2h does, which needs the window at a power of two above its own end.
        let low = LOW_BASE.load(Relaxed);
        if low != 0 {
            let native = crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32;
            if native || !low.is_power_of_two() || low < LOW_LIMIT {
                fatal(
                    64,
                    format_args!(
                        "-fex cannot run this program's low memory layout (window at {}{})",
                        Hx(low),
                        if native { ", native mode" } else { "" }
                    ),
                );
            }
            // SAFETY: before any guest code runs.
            unsafe { fexshim_guest_map(LOW_LIMIT, low.trailing_zeros(), TOP_LO, TOP_HI, TOP_BASE.load(Relaxed)) };
        }
        set_timer();
        let ldt = map_untranslated(GDT_PAGE);
        // SAFETY: the mapping just made.
        if ldt.is_null() || unsafe { libc::mprotect(ldt.cast(), GDT_PAGE, libc::PROT_READ | libc::PROT_WRITE) } != 0 {
            fatal(70, format_args!("no memory for FEXCore's LDT"));
        }
        LDT.store(ldt.cast(), Release);
        let stubs = ocerz_map_anywhere(HOST_PAGE_SIZE, libc::PROT_READ | libc::PROT_WRITE);
        if stubs == 0 {
            fatal(70, format_args!("no memory for FEXCore's stubs"));
        }
        ocerz_st(stubs + STUB_HLT, 1, HLT);
        for (at, name) in [(STUB_TRAP, TRAP_NAME), (STUB_BRIDGE, BRIDGE_NAME)] {
            for (i, byte) in (0..).zip(THUNK.into_iter().chain(name)) {
                ocerz_st(stubs + at + i, 1, u64::from(byte));
            }
        }
        STUBS.store(stubs, Relaxed);
        new_context();
    }

    fn new_context() {
        // SAFETY: no guest code runs: the first context is made before any does, a forked child's in its only thread.
        unsafe {
            PID.store(libc::getpid(), Relaxed);
            GENERATION.fetch_add(1, Relaxed);
            if !fexshim_new_context(&features()) {
                fatal(70, format_args!("FEXCore did not start"));
            }
            let (stubs, sentinel) = (STUBS.load(Relaxed), vm_call_sentinel());
            SENTINEL.store(sentinel, Relaxed);
            fexshim_trampoline(sentinel, exit_hlt(), false);
            for off in (0..=0x2000).step_by(8) {
                fexshim_trampoline(DYLDAPI_LO + off, stubs + STUB_TRAP, false);
            }
            fexshim_trampoline(DYLDAPI_LO + BRIDGE_OFF, stubs + STUB_BRIDGE, true);
        }
    }

    /// In a forked child: the parent's context and threads stay where they are, unused, since their code cannot run
    /// here and taking them apart would run their destructors against it.
    fn fork_child_restart() {
        // SAFETY: the child's only thread; another may have held the lock when the parent forked.
        unsafe {
            *ALL_LOCK.get() = libc::PTHREAD_MUTEX_INITIALIZER;
            (*ALL.get()).clear();
            let lv = levels();
            (*lv).at = [core::ptr::null_mut(); MAX_LEVELS];
            (*lv).active = 0;
        }
        new_context();
    }

    /// Whether FEXCore's translation of guest addresses leaves one as it is.
    fn untranslated(address: u64) -> bool {
        LOW_BASE.load(Relaxed) == 0 || (address >= LOW_LIMIT && !(TOP_LO..TOP_HI).contains(&address))
    }

    /// A PROT_NONE host mapping whose addresses FEXCore::GuestMap leaves as they are, or null.
    fn map_untranslated(len: usize) -> *mut u8 {
        for hint in [0, TOP_HI] {
            // SAFETY: a new mapping wherever the kernel has room.
            unsafe {
                let flags = libc::MAP_PRIVATE | libc::MAP_ANON;
                let p = libc::mmap(hint as *mut c_void, len, libc::PROT_NONE, flags, -1, 0);
                if p == libc::MAP_FAILED {
                    break;
                }
                if untranslated(p as u64) && untranslated(p as u64 + len as u64 - 1) {
                    return p.cast();
                }
                libc::munmap(p, len);
            }
        }
        core::ptr::null_mut()
    }

    /// rdtsc gives nanoseconds of the host's mach_absolute_time, as ocerz's own translation does (the JIT's rdtsc): the
    /// timer the host commpage names, plus the commpage's offset, scaled by the timebase.  The x86 commpage's nanotime
    /// block, and every guest time ocerz converts, take the TSC for nanoseconds.  FEXCore's own TSC is CNTVCT_EL0
    /// shifted to at least 1 GHz, and macOS 27 on the M5 runs CNTVCT_EL0 at 1 GHz in a program it executed and at 24 MHz
    /// in a forked child: there it came to 1.536 GHz, the child's clock ran half again too fast, and a daemonized
    /// wineserver timed out every wait its clients asked for at once (wineboot's five minutes included).
    fn set_timer() {
        const OFFSET: u64 = 0x0000_000f_ffff_c088;
        const KIND: u64 = 0x0000_000f_ffff_c090;
        const CNTVCT_EL0: u32 = 0xd53b_e040;
        const CNTVCTSS_EL0: u32 = 0xd53b_e0c0;
        const ACNTVCT_EL0: u32 = 0xd53c_fac0; // Apple's
        static ZERO: u64 = 0;
        let mut tb = mach2::mach_time::mach_timebase_info { numer: 0, denom: 0 };
        // SAFETY: a live structure.
        let r = unsafe { mach2::mach_time::mach_timebase_info(&mut tb) };
        let (numer, denom) = if r == 0 && tb.numer != 0 && tb.denom != 0 {
            (tb.numer, tb.denom)
        } else {
            (1, 1)
        };
        // SAFETY: the host commpage's timer kind, and a register userspace may read.
        unsafe {
            match (KIND as *const u8).read_volatile() {
                1 => fexshim_timer(CNTVCT_EL0, true, OFFSET, numer, denom),
                2 => fexshim_timer(CNTVCTSS_EL0, false, OFFSET, numer, denom),
                3 => fexshim_timer(ACNTVCT_EL0, false, OFFSET, numer, denom),
                _ => {
                    // No timer userspace may read: CNTVCT_EL0 at its own frequency, which is right until a fork.
                    const SECOND: u32 = 1_000_000_000;
                    let f: u64;
                    core::arch::asm!("mrs {}, cntfrq_el0", out(reg) f, options(nomem, nostack, preserves_flags));
                    let f = u32::try_from(f).ok().filter(|&f| f != 0).unwrap_or(SECOND);
                    fexshim_timer(CNTVCT_EL0, true, (&raw const ZERO) as u64, SECOND, f);
                }
            }
        }
    }

    // ---- the hooks `vm` calls

    /// Runs the cpu's guest code until something ends it, and answers the step code that says what.
    unsafe extern "C" fn fex_run(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
        INIT.call_once(init);
        let here: usize;
        // SAFETY: reads this frame's own frame pointer.
        unsafe { core::arch::asm!("mov {}, x29", out(reg) here, options(nomem, nostack, preserves_flags)) };
        let lv = levels();
        // SAFETY: this thread's levels, which only it changes; a level whose frame is below this one is gone.
        unsafe {
            let running = |lv: *mut Levels| match (*lv).active {
                0 => core::ptr::null_mut(),
                n => (*lv).at[n - 1],
            };
            while (*lv).active > 0 && (running(lv).is_null() || (*running(lv)).frame <= here) {
                (*lv).active -= 1;
            }
            let outer = running(lv);
            CUR.set(outer);
            let depth = (*lv).active;
            if depth >= MAX_LEVELS {
                diag!("ocerz: fatal: guest calls nested more than {MAX_LEVELS} deep\n");
                return FATAL;
            }
            if (*lv).at[depth].is_null() {
                (*lv).at[depth] = new_level();
            }
            let level = (*lv).at[depth];
            if (*level).cpu != cpu {
                *(*level).view.callret_sp = (*level).callret_start();
            }
            (*level).vm = vm;
            (*level).cpu = cpu;
            (*level).frame = here;
            (*level).leave = false;
            (*level).cpu_current = false;
            (*level).load_cpu();

            CUR.set(level);
            (*lv).active = depth + 1;
            fexshim_run((*level).thread, &raw mut (*level).out, size_of::<JumpBuffer>() as u64);
            (*lv).active = depth;
            CUR.set(outer);

            if !(*level).leave {
                (*level).to_cpu();
                diag!("ocerz: FEXCore left guest code at {} unasked\n", Hx((*cpu).rip));
                return FATAL;
            }
            if !(*level).cpu_current {
                *(*level).view.rip = (*level).resume_rip;
                (*level).to_cpu();
            }
            (*level).step
        }
    }

    /// The registers x0 to x28, fp, lr, sp and pc, which lie in that order in a thread state.
    type HostRegs = [u64; 33];
    const FP: usize = 29;
    const SP: usize = 31;
    const PC: usize = 32;

    /// Puts the guest registers FEXCore held in host registers when translated code was stopped in its state.
    ///
    /// # Safety
    /// The level's translated code was stopped with this machine context.
    unsafe fn spill_host_regs(level: &Level, mc: &libc::__darwin_mcontext64) {
        // SAFETY: per the contract; the register maps name registers of the two files.
        unsafe {
            let regs = &*(&raw const mc.__ss).cast::<HostRegs>();
            *level.view.rip = fexshim_rip_at(level.thread, regs[PC]);
            let map = register_map();
            for i in 0..map.gpr_count as usize {
                (*level.view.gregs)[i] = regs[usize::from(*map.gprs.add(i))];
            }
            let vectors = (&raw const mc.__ns.__v).cast::<u128>();
            for i in 0..map.fpr_count {
                let reg = usize::from(*map.fprs.add(i as usize));
                fexshim_set_sse(level.thread, i, vectors.add(reg));
            }
            let flags = fexshim_host_eflags(level.thread, regs.as_ptr(), u64::from(mc.__ss.__cpsr));
            fexshim_set_eflags(level.thread, flags);
        }
    }

    fn register_map() -> Registers {
        let mut map = core::mem::MaybeUninit::uninit();
        // SAFETY: the call fills it in.
        unsafe {
            fexshim_registers(map.as_mut_ptr());
            map.assume_init()
        }
    }

    /// The commpage load the instruction faulted on, done from ocerz's copy; false if it is none.
    fn commpage_load(regs: &mut HostRegs, insn: u32) -> bool {
        let field = |at: u32, bits: u32| insn >> at & ((1 << bits) - 1);
        let (size, rt, rn) = (insn >> 30, field(0, 5) as usize, field(5, 5) as usize);
        let base = regs[rn];
        let mut opc = 1;
        let addr = if insn & 0x3f00_0000 == 0x3900_0000 {
            opc = field(22, 2);
            base.wrapping_add(u64::from(field(10, 12)) << size)
        } else if insn & 0x3f20_0c00 == 0x3800_0000 || insn & 0x3f20_0c00 == 0x1900_0000 {
            opc = field(22, 2);
            base.wrapping_add_signed((i64::from(field(12, 9)) << 55) >> 55)
        } else if insn & 0x3fff_fc00 == 0x38bf_c000 || insn & 0x3fff_fc00 == 0x08df_fc00 {
            base
        } else if insn & 0x3f20_0c00 == 0x3820_0800 {
            opc = field(22, 2);
            let rm = regs[field(16, 5) as usize];
            let off = match field(13, 3) {
                2 => u64::from(rm as u32),
                6 => i64::from(rm as i32) as u64,
                _ => rm,
            };
            base.wrapping_add(if field(12, 1) != 0 { off << size } else { off })
        } else {
            return false;
        };
        let bytes = 1usize << size;
        let copy = COMMPAGE.load(Relaxed);
        if opc == 0 || addr < COMMPAGE_LO || addr + bytes as u64 > COMMPAGE_HI || copy.is_null() {
            return false;
        }
        let mut v = [0u8; 8];
        // SAFETY: the range lies in the commpage, all of which the copy holds.
        unsafe {
            core::ptr::copy_nonoverlapping(copy.add((addr - COMMPAGE_LO) as usize), v.as_mut_ptr(), bytes);
        }
        let mut v = u64::from_le_bytes(v);
        if opc >= 2 && size < 3 {
            let unused = 64 - (8 << size);
            v = ((v << unused) as i64 >> unused) as u64;
            if opc == 3 {
                v = u64::from(v as u32);
            }
        }
        if rt != 31 {
            regs[rt] = v;
        }
        regs[PC] += 4;
        true
    }

    /// A store to the protected interrupt page.  At a check in translated code the thread is at a block's start, so it
    /// leaves there if it still must; anywhere else (the dispatcher stores to the page too) the store is stepped over
    /// and the page stays protected for the next check.
    ///
    /// # Safety
    /// Called from the fault handler of the level's thread, with the context it interrupted.
    unsafe fn interrupt_stop(level: &mut Level, mc: &mut libc::__darwin_mcontext64) {
        if !level.in_code(mc.__ss.__pc) {
            mc.__ss.__pc += 4;
            return;
        }
        level.protect_interrupt_page(libc::PROT_READ | libc::PROT_WRITE);
        // SAFETY: per the contract, the thread is stopped in translated code.
        unsafe {
            if level.leave || *level.view.in_syscall != 0 || !level.must_leave(OK) {
                return;
            }
            spill_host_regs(level, mc);
            level.end_at(OK, *level.view.rip);
            *level.view.rip = exit_hlt();
        }
        mc.__ss.__pc = register_map().loop_top;
    }

    /// A fault while FEXCore's own code ran: 1 if that was its compiler outgrowing a buffer.
    ///
    /// # Safety
    /// As for `interrupt_stop`.
    unsafe fn fault_in_fexcore(level: &Level, mc: &mut libc::__darwin_mcontext64, address: u64) -> i32 {
        // SAFETY: per the contract; the guard page's address is the thread's own.
        unsafe {
            // FEXCore's compiler writes a block into a buffer sized from an estimate and lets the write run into the
            // guard page behind it when the estimate was low.  Its frontend then sends it back to the start of the
            // compile, which doubles the estimate (Arm64JITCore::CompileCode).  Guest address translation adds some
            // twenty instructions to a memory access, so a block of many accesses overruns the estimate where FEX's own
            // never would.
            let guard = *level.view.jit_guard;
            if guard != 0 && address.wrapping_sub(guard) < JIT_GUARD_SIZE {
                let regs = (&raw mut mc.__ss).cast::<u64>();
                fexshim_restart_compile(level.thread, regs, (&raw mut mc.__ns.__v).cast(), &raw mut mc.__ss.__pc);
                return 1;
            }
            // Any other fault in FEXCore's own code while it holds its locks is not the guest's, and crash_handler leaves
            // through a jump that releases none of them: the next invalidation would wait for ever.  Say so.
            let sections = fexshim_sections(level.thread);
            if sections != 0 {
                let pc = mc.__ss.__pc;
                let mut at: libc::Dl_info = core::mem::zeroed();
                libc::dladdr(pc as *const c_void, &mut at);
                let name = if at.dli_sname.is_null() {
                    c"?"
                } else {
                    CStr::from_ptr(at.dli_sname)
                };
                diag!(
                    "ocerz: fex: fault at {} inside FEXCore itself ({}+{}) with {sections} of its lock sections open, \
                     guest rip {}\n",
                    Hx(address),
                    name.to_string_lossy(),
                    Hx(pc.wrapping_sub(at.dli_saddr as u64)),
                    Hx(*level.view.rip)
                );
            }
        }
        0
    }

    /// In order: a commpage read; the call-return stack running past its guard pages, which happens when calls are left
    /// by something other than their ret (a signal handler's sigreturn, a longjmp) and is answered as FEX's frontends
    /// answer it, by putting the stack pointer, x25 in translated code, back to its starting place; a misaligned ordered
    /// access; a fault in the shared cache (ocerz's own lazy mapping and write tracking, in crash_handler); a write to an
    /// armed page of guest code; and otherwise the guest's own fault, which crash_handler delivers from the registers
    /// spilled here.
    unsafe extern "C" fn fex_fault(sig: i32, si: *mut libc::siginfo_t, uc: *mut c_void) -> i32 {
        const CALLRET_REG: usize = 25;
        const ALIGNMENT_FAULT: u32 = 0x21;
        const DATA_ABORTS: core::ops::RangeInclusive<u32> = 0x24..=0x25;
        const WRITE: u32 = 1 << 6;
        let level = CUR.get();
        if level.is_null() || uc.is_null() || (sig != libc::SIGSEGV && sig != libc::SIGBUS) {
            return 0;
        }
        // SAFETY: the handler's own arguments, and the level this thread was running when it was interrupted.
        unsafe {
            let mc = &mut *(*uc.cast::<libc::ucontext_t>()).uc_mcontext;
            let regs = &mut *(&raw mut mc.__ss).cast::<HostRegs>();
            let level = &mut *level;
            let pc = regs[PC];
            let address = (*si).si_addr as u64;
            // Only translated code reads the x86 commpage, and commpage_load decodes the instruction before it does
            // anything, so such a fault skips the code-buffer test: a thread may be running blocks of a shared code
            // buffer FEXCore started after it last looked, which it does not count as its own (Ollama.app's threads).
            if (COMMPAGE_LO..COMMPAGE_HI).contains(&address) && commpage_load(regs, *(pc as *const u32)) {
                return 1;
            }
            if level.in_interrupt_page(address) {
                interrupt_stop(level, mc);
                return 1;
            }
            if !level.in_code(pc) {
                return fault_in_fexcore(level, mc, address);
            }
            if address.wrapping_sub(level.callret as u64) < (CALLRET_SIZE + 2 * CALLRET_GUARD) as u64 {
                regs[CALLRET_REG] = level.callret_start();
                return 1;
            }
            let esr = mc.__es.__esr;
            if sig == libc::SIGBUS && esr & 0x3f == ALIGNMENT_FAULT {
                let mut moved = 0;
                if !fexshim_unaligned(level.thread, pc, regs.as_mut_ptr(), &mut moved) {
                    return 0;
                }
                regs[PC] = pc.wrapping_add_signed(i64::from(moved));
                return 1;
            }
            if crate::cache::ocerz_cache_region(address as usize) != 0 {
                return 0;
            }
            let write = DATA_ABORTS.contains(&(esr >> 26 & 0x3f)) && esr & WRITE != 0;
            if write && ocerz_mem_exec_write_fault(address) == 1 {
                fex_invalidate(address & !(HOST_PAGE_SIZE - 1), HOST_PAGE_SIZE);
                return 1;
            }
            spill_host_regs(level, mc);
            level.to_cpu();
            (*level.cpu).cur_rip = (*level.cpu).rip;
        }
        0
    }

    /// Called from a signal handler: a thread that must leave (exit, end, a signal to take) protects its interrupt page,
    /// so the next interrupt check in translated code - at every compiled block's start (tools/fex-macos.patch) - faults
    /// where its registers and rip agree, and `fex_fault` stops it there.
    unsafe extern "C" fn fex_async(_uc: *mut c_void) -> i32 {
        let level = CUR.get();
        // SAFETY: the level this thread was running when it was interrupted.
        let stop = !level.is_null()
            && unsafe {
                !(*level).leave && (*level).must_leave(OK) && (*level).protect_interrupt_page(libc::PROT_READ)
            };
        i32::from(stop)
    }

    /// Called with ocerz's LDT lock held, for every entry i386_set_ldt (or m32) sets.
    unsafe extern "C" fn fex_ldt(index: u32, desc: u64) {
        let ldt = LDT.load(Acquire);
        if !ldt.is_null() && (index as usize) < GDT_PAGE / 8 {
            // SAFETY: an entry of the table, which FEXCore reads as it is written.
            unsafe { (*ldt.add(index as usize)).store(desc, Release) };
        }
    }

    unsafe extern "C" fn fex_invalidate(start: u64, length: u64) {
        unsafe extern "C" fn each_thread(start: u64, length: u64) {
            with_all(|all| {
                for &level in &*all {
                    // SAFETY: a listed level's thread is alive while the lock is held.
                    unsafe { fexshim_invalidate_thread((*level).thread, start, length) };
                }
            });
        }
        // SAFETY: the shim answers at once when there is no context yet.
        unsafe { fexshim_invalidate(start, length, each_thread) };
    }

    /// For a suspend from another thread: the target is stopped by the kernel, so its level's state holds still.
    unsafe extern "C" fn fex_gprs_at(cpu: *mut Cpu, host_state: *const c_void, out: *mut u64) -> i32 {
        // SAFETY: a listed level is alive while the lock is held.
        let level = with_all(|all| all.iter().rev().copied().find(|&l| unsafe { (*l).cpu } == cpu));
        let Some(level) = level else { return 0 };
        // SAFETY: the target is stopped, so it takes no level apart; the state and the array are the caller's.
        unsafe {
            let (level, regs) = (&*level, &*host_state.cast::<HostRegs>());
            if *level.view.in_syscall != 0 || !level.in_code(regs[PC]) {
                return 0;
            }
            let mut gprs = *level.view.gregs;
            let map = register_map();
            for (i, gpr) in gprs.iter_mut().enumerate().take(map.gpr_count as usize) {
                *gpr = regs[usize::from(*map.gprs.add(i))];
            }
            out.cast::<[u64; 16]>().write(gprs);
        }
        1
    }

    unsafe extern "C" fn fex_cpuid(leaf: u32, subleaf: u32, out: *mut u32) {
        INIT.call_once(init);
        // SAFETY: room for four registers, per the hook's contract.
        unsafe { fexshim_cpuid(leaf, subleaf, out) };
    }

    unsafe extern "C" fn fex_pc_in_code(pc: *const c_void) -> i32 {
        let lv = LEVELS.get();
        if lv.is_null() {
            return 0;
        }
        // SAFETY: this thread's levels; the active ones are all there.
        let lv = unsafe { &*lv };
        // SAFETY: as above.
        i32::from(lv.at[..lv.active].iter().any(|&l| unsafe { (*l).in_code(pc as u64) }))
    }

    /// Whether this Mac can run -fex, or what it lacks.
    pub fn fex_supported() -> Result<(), &'static str> {
        const MADV_ZERO: c_int = 11;
        // SAFETY: asks clang's runtime for the version, and nothing else.
        if unsafe { fexshim_macos_new_enough() } == 0 {
            return Err("macOS 14.4 or newer");
        }
        // SAFETY: a page of its own, written, asked back as zeros and unmapped.
        let zeroes = unsafe {
            let size = HOST_PAGE_SIZE as usize;
            let flags = libc::MAP_PRIVATE | libc::MAP_ANON;
            let p = libc::mmap(
                core::ptr::null_mut(),
                size,
                libc::PROT_READ | libc::PROT_WRITE,
                flags,
                -1,
                0,
            );
            p != libc::MAP_FAILED && {
                p.cast::<u8>().write_volatile(1);
                let zeroed = libc::madvise(p, size, MADV_ZERO) == 0 && p.cast::<u8>().read_volatile() == 0;
                libc::munmap(p, size);
                zeroed
            }
        };
        if zeroes { Ok(()) } else { Err("a kernel with MADV_ZERO") }
    }

    /// Puts FEXCore in the place of ocerz's own translator.
    pub fn install_engine() {
        // SAFETY: at startup, on the main thread, before any guest code runs.
        unsafe {
            *vm::ENGINE_RUN.get() = Some(fex_run);
            *vm::ENGINE_FAULT.get() = Some(fex_fault);
            *vm::ENGINE_ASYNC.get() = Some(fex_async);
            *vm::ENGINE_INVALIDATE.get() = Some(fex_invalidate);
            *vm::ENGINE_LDT.get() = Some(fex_ldt);
            *vm::ENGINE_GPRS_AT.get() = Some(fex_gprs_at);
            *vm::ENGINE_CPUID.get() = Some(fex_cpuid);
            *vm::ENGINE_PC_IN_CODE.get() = Some(fex_pc_in_code);
        }
    }
}
