//! CPU reset state, plus the register dump used by the fatal paths and -trace.
//!
//! The guest MXCSR rounding-control bits are propagated to the host arm64 FPCR,
//! which both the JIT's arm64 FP instructions and the interpreter's C-computed
//! SSE ops honour.  x86 and arm64 disagree on the directed encodings - MXCSR 01
//! rounds toward -inf while FPCR 01 rounds toward +inf - so the mapping goes
//! through a table rather than copying the bits across.  Without it,
//! divsd/sqrtsd and friends always rounded to nearest whatever mode a program
//! selected with ldmxcsr or fesetround.
//!
//! The same call sets FPCR.AH where the processor reports FEAT_AFP, as the M5
//! this was written on does.  With that bit set the arm64 floating-point
//! instructions handle NaNs the way SSE does: an invalid operation produces the
//! negative default NaN x86 calls the real indefinite, and when both operands
//! are NaNs the first one is returned, quieted, whichever of them was
//! signalling, where arm64 otherwise lets a signalling NaN win and answers with
//! a positive default.  src/jit.c
//! then emits add, subtract, multiply, divide and square root bare, with none of
//! the checks and replays that keep those results exact on a processor without
//! the bit.  ocerz_afp_enable decides once, from main, so a unit harness that
//! runs translated code on a thread nothing prepared never gets translations
//! that rely on it, and ocerz_afp answers what it decided.  Native mode leaves
//! the bit alone: the host's own code runs on guest threads there, a crossing
//! would have to clear the bit and set it again, and two FPCR writes cost about
//! sixteen nanoseconds on an M5, as much as the rest of the crossing.
//! Native mode sets it too (OCERZ_NO_NATIVE_AFP=1 does not), lazily, because clearing and
//! setting it at every crossing more than doubled a call into the host (18 to
//! 41-52 ns for pthread_self) while reading FPCR costs nothing: a translated
//! block with SSE arithmetic reads FPCR at its body entry and sets the bit only
//! when it is clear (src/jit.c, emit_ah_check), an entry into the bridge
//! (ocerz_vdylib_dispatch, ocerz_vdylib_fastcall) clears it only when it is set
//! and leaves it clear, and a callback into guest code (vm_call_core) gives the
//! host its FPCR back when it returns.  A thread that crosses often and computes
//! little floating point then writes FPCR almost never (ocerz_afp_crossing says
//! the mode is on).  libm's functions run with the bit as translated code left
//! it (src/bridge.c, ocerz_bridge_fn_keeps_ah): it changes only the NaNs they
//! return, to x86's, and a loop of additions and sin calls would otherwise
//! write FPCR twice a round.  Each write is followed by an isb, since a write
//! to FPCR need not reach instructions already behind it.  OCERZ_NO_AFP=1
//! keeps the software path everywhere.
//!
//! Hardware TSO is the same kind of switch for memory order.  Translated code
//! that more than one thread runs keeps x86's total store order itself, with
//! acquire loads and release stores (src/jit.c, "memory ordering"), at about
//! 17% of 7-Zip's compression under Wine.  Apple's processors keep that order
//! in hardware, and a translator turns it on one thread at a time with
//! thread_set_x86_64_compat(1) (mach/mach_traps.h).  The kernel grants it only
//! to a process holding com.apple.developer.cross-architecture-support or its
//! -unmanaged twin and otherwise answers KERN_FAILURE and changes nothing.  Both are restricted entitlements:
//! a binary signed ad hoc that claims either is killed at launch, so it takes
//! an ocerz signed by a developer team as the main executable of an application
//! bundle whose embedded provisioning profile grants the entitlement.  Nothing
//! in this tree signs that way, and without it everything below answers "off".
//! ocerz_hwtso_enable decides once, from main and on the main thread, as
//! ocerz_afp_enable does: OCERZ_NO_HW_TSO=1 never asks, a kernel that says it
//! has no cross-architecture support (os_cross_arch_is_supported) is not asked,
//! and otherwise the main thread asks for itself and ocerz_hwtso_on records the
//! answer.  Both calls are looked up by name, because an import a macOS lacks
//! loads as NULL and sends the launch to ocerz-umbrella (src/syslink.c), which
//! could not start on that macOS either.  Every other thread asks for itself,
//! once, through ocerz_hwtso_thread before it runs guest code (the run loop,
//! ocerz_thread_attach, and the dispatcher for whatever else gets there); one
//! the kernel refuses while the process relies on the order makes it give the
//! order up for good (ocerz_jit_hwtso_lost) before that thread runs anything.
//! A forked child asks again for its one thread.  -v logs every answer.
//! OCERZ_PRETEND_HW_TSO=1 grants every thread without asking the kernel.  It
//! is UNSAFE and only for measuring what the order is worth on a Mac without
//! the entitlement: translated code then counts on an order the processor does
//! not keep, and a threaded program can compute wrong results.
//! `OCERZ_PRETEND_HW_TSO_REFUSE=<n>` with it refuses the n-th thread to ask, the
//! main thread being the first, which is how the tests reach the path of a
//! thread refused while others run.
//!
//! Reset installs Darwin's flat 64-bit user selectors, which is what `mov %ss, r`
//! reads out of reset.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::types::Vec128;
use crate::vm::Vm;

/// C `OCERZ_RAX`.
pub const RAX: u32 = 0;

/// C `OCERZ_RCX`.
pub const RCX: u32 = 1;

/// C `OCERZ_RDX`.
pub const RDX: u32 = 2;

/// C `OCERZ_RBX`.
pub const RBX: u32 = 3;

/// C `OCERZ_RSP`.
pub const RSP: u32 = 4;

/// C `OCERZ_RBP`.
pub const RBP: u32 = 5;

/// C `OCERZ_RSI`.
pub const RSI: u32 = 6;

/// C `OCERZ_RDI`.
pub const RDI: u32 = 7;

/// C `OCERZ_R8`.
pub const R8: u32 = 8;

/// C `OCERZ_R9`.
pub const R9: u32 = 9;

/// C `OCERZ_R10`.
pub const R10: u32 = 10;

/// C `OCERZ_R11`.
pub const R11: u32 = 11;

/// C `OCERZ_R12`.
pub const R12: u32 = 12;

/// C `OCERZ_R13`.
pub const R13: u32 = 13;

/// C `OCERZ_R14`.
pub const R14: u32 = 14;

/// C `OCERZ_R15`.
pub const R15: u32 = 15;

/// C `OCERZ_SEG_NONE`.
pub const SEG_NONE: u32 = 0;

/// C `OCERZ_REG_NONE` (cpu.h:56): an operand's base or index that is no register.
pub const REG_NONE: u32 = 0xff;

/// C `OCERZ_SEG_FS`.
pub const SEG_FS: u32 = 1;

/// C `OCERZ_SEG_GS`.
pub const SEG_GS: u32 = 2;

// TODO(port): C macro OCERZ_REG_NONE = 0xff

/// C `OCERZ_CF`.
pub const CF: u64 = 1u64 << 0u64;

/// C `OCERZ_FLAG_FIXED1`.
pub const FLAG_FIXED1: u64 = 1u64 << 1u64;

/// C `OCERZ_PF`.
pub const PF: u64 = 1u64 << 2u64;

/// C `OCERZ_AF`.
pub const AF: u64 = 1u64 << 4u64;

/// C `OCERZ_ZF`.
pub const ZF: u64 = 1u64 << 6u64;

/// C `OCERZ_SF`.
pub const SF: u64 = 1u64 << 7u64;

/// C `OCERZ_TF`.
pub const TF: u64 = 1u64 << 8u64;

/// C `OCERZ_IF`.
pub const IF_: u64 = 1u64 << 9u64;

/// C `OCERZ_DF`.
pub const DF: u64 = 1u64 << 10u64;

/// C `OCERZ_OF`.
pub const OF: u64 = 1u64 << 11u64;

/// C `OCERZ_SIG_STOP_MAX`.
pub const SIG_STOP_MAX: u64 = 8u64;

/// C `OCERZ_RAS_SIZE`.
pub const RAS_SIZE: u64 = 256u64;

/// C `struct (unnamed at /Users/maitr/AArchX/include/ocerz/cpu.h:94:5)` (cpu.h:94).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CpuRas {
    pub guest_rip: u64,
    pub host_entry: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(CpuRas, guest_rip) == 0);
    assert!(core::mem::offset_of!(CpuRas, host_entry) == 8);
    assert!(core::mem::size_of::<CpuRas>() == 16);
    assert!(core::mem::align_of::<CpuRas>() == 8);
};

impl Default for CpuRas {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `struct (unnamed at /Users/maitr/AArchX/include/ocerz/cpu.h:168:5)` (cpu.h:168).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CpuSysring {
    pub t: u64,
    pub a0: u64,
    pub a1: u64,
    pub a2: u64,
    pub ret: u64,
    pub peek: u64,
    pub peek2: u64,
    pub peek3: u64,
    pub peek4: u64,
    pub num: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(CpuSysring, t) == 0);
    assert!(core::mem::offset_of!(CpuSysring, a0) == 8);
    assert!(core::mem::offset_of!(CpuSysring, a1) == 16);
    assert!(core::mem::offset_of!(CpuSysring, a2) == 24);
    assert!(core::mem::offset_of!(CpuSysring, ret) == 32);
    assert!(core::mem::offset_of!(CpuSysring, peek) == 40);
    assert!(core::mem::offset_of!(CpuSysring, peek2) == 48);
    assert!(core::mem::offset_of!(CpuSysring, peek3) == 56);
    assert!(core::mem::offset_of!(CpuSysring, peek4) == 64);
    assert!(core::mem::offset_of!(CpuSysring, num) == 72);
    assert!(core::mem::size_of::<CpuSysring>() == 80);
    assert!(core::mem::align_of::<CpuSysring>() == 8);
};

impl Default for CpuSysring {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzCPU` (cpu.h:77).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Cpu {
    pub gpr: [u64; 16],
    pub rip: u64,
    pub cur_rip: u64,
    pub rflags: u64,
    pub cc_src: u64,
    pub cc_dst: u64,
    pub cc_op: u32,
    pub fs_base: u64,
    pub gs_base: u64,
    pub mode32: u8,
    pub cs_sel: u16,
    pub xmm: crate::util::Align16<[Vec128; 16]>,
    pub ras_top: u32,
    pub ras: [CpuRas; 256],
    pub fp_ckpt: crate::util::Align16<[Vec128; 16]>,
    pub jit_scratch: [u64; 2],
    pub jit_fp: u64,
    pub ymmh_all_zero: u32,
    pub ymmh_pad: u32,
    pub btrace: *mut u64,
    pub btrace_n: u32,
    pub btrace_mask: u32,
    pub block_since_ns: u64,
    pub block_started_ns: u64,
    pub block_what: i32,
    pub block_nokick: i32,
    pub block_sigonly: i32,
    pub sendring_id: [u32; 8],
    pub sendring_port: [u32; 8],
    pub sendring_sz: [u32; 8],
    pub sendring_n: i32,
    pub last_rcv_name: u32,
    pub mxcsr: u32,
    pub fcw: u16,
    pub fsw: u16,
    pub ftw: u8,
    pub ftop: u8,
    pub fpr_x_ok: u8,
    pub fpr: [f64; 8],
    pub fpr_xm: [u64; 8],
    pub fpr_xe: [u16; 8],
    pub jit_x87_top0: u16,
    pub jit_fcmp_mem: u64,
    pub vm: *mut Vm,
    pub terminated: i32,
    pub interp_once: i32,
    pub cpu_number: i32,
    pub wq_workloop_id: u64,
    pub sig_altstack_sp: u64,
    pub sig_altstack_size: u64,
    pub sig_mask: u64,
    pub sig_pending: u64,
    pub sig_host_rcvd: [u32; 32],
    pub sig_delivered: [u32; 32],
    pub nested_sig_handback: u32,
    pub in_sighandler: u32,
    pub host_pthread: *mut c_void,
    pub host_tsd: u64,
    pub host_kport: u32,
    pub host_mask_last: u32,
    pub host_mask_changes: u32,
    pub sig_on_stack: i32,
    pub sig_last_fault: u64,
    pub sig_repeat: i32,
    pub wine_teb_base: u64,
    pub unix_gs_base: u64,
    pub interrupt: i32,
    pub side_blk: *mut c_void,
    pub side_idx: i32,
    pub seg_sel: [u16; 6],
    pub dbg_ind_src: u64,
    pub host_tid: u64,
    pub cur_sys_class: i32,
    pub cur_sys_num: i32,
    pub ymmh: crate::util::Align16<[Vec128; 16]>,
    pub suspend_count: i32,
    pub susp_parked: i32,
    pub susp_host: i32,
    pub susp_have_gpr: i32,
    pub susp_gpr: [u64; 16],
    pub mmx: [u64; 8],
    pub wq_returned: i32,
    pub bridge_depth: *const i32,
    pub jit_lock_depth: *const i32,
    pub slow_op: u64,
    pub sysring: [CpuSysring; 24],
    pub sysring_n: u32,
    pub low_stack_delta: u64,
    pub sig_stop_n: u32,
    pub sig_stop_m32: [u8; 8],
    pub sig_stop_edges: [u8; 8],
    pub sig_stop_blk: [*mut c_void; 8],
    pub sig_stop_rip: [u64; 8],
    pub sr_gen: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(Cpu, gpr) == 0);
    assert!(core::mem::offset_of!(Cpu, rip) == 128);
    assert!(core::mem::offset_of!(Cpu, cur_rip) == 136);
    assert!(core::mem::offset_of!(Cpu, rflags) == 144);
    assert!(core::mem::offset_of!(Cpu, cc_src) == 152);
    assert!(core::mem::offset_of!(Cpu, cc_dst) == 160);
    assert!(core::mem::offset_of!(Cpu, cc_op) == 168);
    assert!(core::mem::offset_of!(Cpu, fs_base) == 176);
    assert!(core::mem::offset_of!(Cpu, gs_base) == 184);
    assert!(core::mem::offset_of!(Cpu, mode32) == 192);
    assert!(core::mem::offset_of!(Cpu, cs_sel) == 194);
    assert!(core::mem::offset_of!(Cpu, xmm) == 208);
    assert!(core::mem::offset_of!(Cpu, ras_top) == 464);
    assert!(core::mem::offset_of!(Cpu, ras) == 472);
    assert!(core::mem::offset_of!(Cpu, fp_ckpt) == 4576);
    assert!(core::mem::offset_of!(Cpu, jit_scratch) == 4832);
    assert!(core::mem::offset_of!(Cpu, jit_fp) == 4848);
    assert!(core::mem::offset_of!(Cpu, ymmh_all_zero) == 4856);
    assert!(core::mem::offset_of!(Cpu, ymmh_pad) == 4860);
    assert!(core::mem::offset_of!(Cpu, btrace) == 4864);
    assert!(core::mem::offset_of!(Cpu, btrace_n) == 4872);
    assert!(core::mem::offset_of!(Cpu, btrace_mask) == 4876);
    assert!(core::mem::offset_of!(Cpu, block_since_ns) == 4880);
    assert!(core::mem::offset_of!(Cpu, block_started_ns) == 4888);
    assert!(core::mem::offset_of!(Cpu, block_what) == 4896);
    assert!(core::mem::offset_of!(Cpu, block_nokick) == 4900);
    assert!(core::mem::offset_of!(Cpu, block_sigonly) == 4904);
    assert!(core::mem::offset_of!(Cpu, sendring_id) == 4908);
    assert!(core::mem::offset_of!(Cpu, sendring_port) == 4940);
    assert!(core::mem::offset_of!(Cpu, sendring_sz) == 4972);
    assert!(core::mem::offset_of!(Cpu, sendring_n) == 5004);
    assert!(core::mem::offset_of!(Cpu, last_rcv_name) == 5008);
    assert!(core::mem::offset_of!(Cpu, mxcsr) == 5012);
    assert!(core::mem::offset_of!(Cpu, fcw) == 5016);
    assert!(core::mem::offset_of!(Cpu, fsw) == 5018);
    assert!(core::mem::offset_of!(Cpu, ftw) == 5020);
    assert!(core::mem::offset_of!(Cpu, ftop) == 5021);
    assert!(core::mem::offset_of!(Cpu, fpr_x_ok) == 5022);
    assert!(core::mem::offset_of!(Cpu, fpr) == 5024);
    assert!(core::mem::offset_of!(Cpu, fpr_xm) == 5088);
    assert!(core::mem::offset_of!(Cpu, fpr_xe) == 5152);
    assert!(core::mem::offset_of!(Cpu, jit_x87_top0) == 5168);
    assert!(core::mem::offset_of!(Cpu, jit_fcmp_mem) == 5176);
    assert!(core::mem::offset_of!(Cpu, vm) == 5184);
    assert!(core::mem::offset_of!(Cpu, terminated) == 5192);
    assert!(core::mem::offset_of!(Cpu, interp_once) == 5196);
    assert!(core::mem::offset_of!(Cpu, cpu_number) == 5200);
    assert!(core::mem::offset_of!(Cpu, wq_workloop_id) == 5208);
    assert!(core::mem::offset_of!(Cpu, sig_altstack_sp) == 5216);
    assert!(core::mem::offset_of!(Cpu, sig_altstack_size) == 5224);
    assert!(core::mem::offset_of!(Cpu, sig_mask) == 5232);
    assert!(core::mem::offset_of!(Cpu, sig_pending) == 5240);
    assert!(core::mem::offset_of!(Cpu, sig_host_rcvd) == 5248);
    assert!(core::mem::offset_of!(Cpu, sig_delivered) == 5376);
    assert!(core::mem::offset_of!(Cpu, nested_sig_handback) == 5504);
    assert!(core::mem::offset_of!(Cpu, in_sighandler) == 5508);
    assert!(core::mem::offset_of!(Cpu, host_pthread) == 5512);
    assert!(core::mem::offset_of!(Cpu, host_tsd) == 5520);
    assert!(core::mem::offset_of!(Cpu, host_kport) == 5528);
    assert!(core::mem::offset_of!(Cpu, host_mask_last) == 5532);
    assert!(core::mem::offset_of!(Cpu, host_mask_changes) == 5536);
    assert!(core::mem::offset_of!(Cpu, sig_on_stack) == 5540);
    assert!(core::mem::offset_of!(Cpu, sig_last_fault) == 5544);
    assert!(core::mem::offset_of!(Cpu, sig_repeat) == 5552);
    assert!(core::mem::offset_of!(Cpu, wine_teb_base) == 5560);
    assert!(core::mem::offset_of!(Cpu, unix_gs_base) == 5568);
    assert!(core::mem::offset_of!(Cpu, interrupt) == 5576);
    assert!(core::mem::offset_of!(Cpu, side_blk) == 5584);
    assert!(core::mem::offset_of!(Cpu, side_idx) == 5592);
    assert!(core::mem::offset_of!(Cpu, seg_sel) == 5596);
    assert!(core::mem::offset_of!(Cpu, dbg_ind_src) == 5608);
    assert!(core::mem::offset_of!(Cpu, host_tid) == 5616);
    assert!(core::mem::offset_of!(Cpu, cur_sys_class) == 5624);
    assert!(core::mem::offset_of!(Cpu, cur_sys_num) == 5628);
    assert!(core::mem::offset_of!(Cpu, ymmh) == 5632);
    assert!(core::mem::offset_of!(Cpu, suspend_count) == 5888);
    assert!(core::mem::offset_of!(Cpu, susp_parked) == 5892);
    assert!(core::mem::offset_of!(Cpu, susp_host) == 5896);
    assert!(core::mem::offset_of!(Cpu, susp_have_gpr) == 5900);
    assert!(core::mem::offset_of!(Cpu, susp_gpr) == 5904);
    assert!(core::mem::offset_of!(Cpu, mmx) == 6032);
    assert!(core::mem::offset_of!(Cpu, wq_returned) == 6096);
    assert!(core::mem::offset_of!(Cpu, bridge_depth) == 6104);
    assert!(core::mem::offset_of!(Cpu, jit_lock_depth) == 6112);
    assert!(core::mem::offset_of!(Cpu, slow_op) == 6120);
    assert!(core::mem::offset_of!(Cpu, sysring) == 6128);
    assert!(core::mem::offset_of!(Cpu, sysring_n) == 8048);
    assert!(core::mem::offset_of!(Cpu, low_stack_delta) == 8056);
    assert!(core::mem::offset_of!(Cpu, sig_stop_n) == 8064);
    assert!(core::mem::offset_of!(Cpu, sig_stop_m32) == 8068);
    assert!(core::mem::offset_of!(Cpu, sig_stop_edges) == 8076);
    assert!(core::mem::offset_of!(Cpu, sig_stop_blk) == 8088);
    assert!(core::mem::offset_of!(Cpu, sig_stop_rip) == 8152);
    assert!(core::mem::offset_of!(Cpu, sr_gen) == 8216);
    assert!(core::mem::size_of::<Cpu>() == 8224);
    assert!(core::mem::align_of::<Cpu>() == 16);
};

impl Default for Cpu {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ocerz_gs_is_teb_band` (include/ocerz/cpu.h).
pub fn gs_is_teb_band(gs: u64) -> i32 {
    i32::from((0x10000..0x3_8000_0000).contains(&gs))
}

use core::sync::atomic::Ordering::{Acquire, Relaxed, Release};

use crate::decode::{SREG_CS, SREG_SS};
use crate::globals::MODE;
use crate::mem::{addr_readable, ld, ocerz_addr_committed};
use crate::mode::MODE_NATIVE;
use crate::util::getenv;

/// C `CPU_FPCR_AH` (src/cpu.c:93).
const CPU_FPCR_AH: u64 = 0x2u64;

/// C `static int g_afp` (src/cpu.c:95).
static G_AFP: AtomicI32 = AtomicI32::new(0);

/// C `int ocerz_afp_crossing`.
pub static AFP_CROSSING: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_afp_enable` (src/cpu.c:98).
pub fn afp_enable() {
    let mut have: i32 = 0;
    let mut len = core::mem::size_of::<i32>();
    let native = MODE.load(Relaxed) == MODE_NATIVE as i32;
    // SAFETY: sysctlbyname(3) reading an int into a live, correctly sized buffer.
    let afp = getenv(c"OCERZ_NO_AFP").is_none()
        && (!native || getenv(c"OCERZ_NO_NATIVE_AFP").is_none())
        && unsafe {
            libc::sysctlbyname(
                c"hw.optional.arm.FEAT_AFP".as_ptr(),
                (&raw mut have).cast(),
                &raw mut len,
                core::ptr::null_mut(),
                0,
            )
        } == 0
        && have == 1;
    G_AFP.store(i32::from(afp), Relaxed);
    AFP_CROSSING.store(i32::from(afp && native), Relaxed);
    ocerz_log!(
        "cpu: NaN results come from {}\n",
        if afp {
            if native {
                "the processor (FPCR.AH), set lazily and cleared for host code"
            } else {
                "the processor (FPCR.AH)"
            }
        } else {
            "translated checks"
        }
    );
}

/// Port of C `ocerz_afp` (src/cpu.c:110).
pub fn afp() -> i32 {
    G_AFP.load(Relaxed)
}

/// Port of C `ocerz_afp_off_i386` (src/cpu.c:117).
pub fn afp_off_i386() {
    G_AFP.store(0, Relaxed);
    AFP_CROSSING.store(0, Relaxed);
    ocerz_log!("cpu: NaN results come from translated checks (an i386 program)\n");
}

/// C `int ocerz_hwtso_on`.
pub static HWTSO_ON: AtomicI32 = AtomicI32::new(0);

/// C `static int g_hwtso_decided` (src/cpu.c:125).
static G_HWTSO_DECIDED: AtomicI32 = AtomicI32::new(0);

/// C `static int g_hwtso_pretend` (src/cpu.c:125).
static G_HWTSO_PRETEND: AtomicI32 = AtomicI32::new(0);

/// C `static int g_hwtso_refuse_at` (src/cpu.c:125).
static G_HWTSO_REFUSE_AT: AtomicI32 = AtomicI32::new(0);

/// C `static int g_hwtso_asks` (src/cpu.c:125).
static G_HWTSO_ASKS: AtomicI32 = AtomicI32::new(0);

/// C `static kern_return_t (*)(uint32_t) g_hwtso_set` (src/cpu.c:126).
static G_HWTSO_SET: crate::util::RacyCell<Option<unsafe extern "C" fn(u32) -> i32>> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(u32) -> i32>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

thread_local! {
    /// C `static __thread int t_hwtso` (src/cpu.c:127).
    static T_HWTSO: core::cell::Cell<i32> = const { core::cell::Cell::new(0) };
}

/// Port of C `hwtso_ask` (src/cpu.c:129).
fn hwtso_ask() -> i32 {
    let n = G_HWTSO_ASKS.fetch_add(1, Relaxed) + 1;
    if G_HWTSO_PRETEND.load(Relaxed) != 0 {
        return if n == G_HWTSO_REFUSE_AT.load(Relaxed) {
            libc::KERN_FAILURE
        } else {
            libc::KERN_SUCCESS
        };
    }
    // SAFETY: written once by `hwtso_enable` on the main thread before any other thread asks.
    match unsafe { G_HWTSO_SET.read() } {
        // SAFETY: `thread_set_x86_64_compat(1)` asks for the calling thread only.
        Some(set) => unsafe { set(1) },
        None => libc::KERN_NOT_SUPPORTED,
    }
}

/// Port of C `ocerz_hwtso_enable` (src/cpu.c:137).
pub fn hwtso_enable() {
    if G_HWTSO_DECIDED.swap(1, Relaxed) != 0 {
        return;
    }
    let mut why: Option<&str> = None;
    let p = getenv(c"OCERZ_PRETEND_HW_TSO");
    if getenv(c"OCERZ_NO_HW_TSO").is_some() {
        why = Some("OCERZ_NO_HW_TSO");
    } else if p.is_some_and(|p| !p.is_empty() && p != c"0") {
        G_HWTSO_PRETEND.store(1, Relaxed);
        G_HWTSO_REFUSE_AT.store(getenv(c"OCERZ_PRETEND_HW_TSO_REFUSE").map_or(0, atoi), Relaxed);
    } else {
        // SAFETY: dlsym(3) lookups; the symbols, when present, have these C types.
        let (supported, set) = unsafe {
            let sup = libc::dlsym(libc::RTLD_DEFAULT, c"os_cross_arch_is_supported".as_ptr());
            let set = libc::dlsym(libc::RTLD_DEFAULT, c"thread_set_x86_64_compat".as_ptr());
            (
                (!sup.is_null()).then(|| core::mem::transmute::<*mut c_void, unsafe extern "C" fn(u32) -> bool>(sup)),
                (!set.is_null()).then(|| core::mem::transmute::<*mut c_void, unsafe extern "C" fn(u32) -> i32>(set)),
            )
        };
        // SAFETY: the main thread, before any other thread reads it.
        unsafe { G_HWTSO_SET.write(set) };
        if set.is_none() {
            why = Some("this macOS has no thread_set_x86_64_compat");
        // SAFETY: `os_cross_arch_is_supported(OS_CROSS_ARCH_X86_64)` only answers a question.
        } else if supported.is_some_and(|f| !unsafe { f(1) }) {
            why = Some("the kernel has no cross-architecture support");
        }
    }
    if let Some(why) = why {
        ocerz_log!("hardware TSO: off ({})\n", why);
        return;
    }
    let kr = hwtso_ask();
    T_HWTSO.set(if kr == libc::KERN_SUCCESS { 1 } else { -1 });
    HWTSO_ON.store(i32::from(kr == libc::KERN_SUCCESS), Release);
    if kr != libc::KERN_SUCCESS {
        ocerz_log!("hardware TSO: off (kr={})\n", kr);
    } else {
        ocerz_log!(
            "hardware TSO: on{}\n",
            if G_HWTSO_PRETEND.load(Relaxed) != 0 {
                " (pretended, OCERZ_PRETEND_HW_TSO: unsafe)"
            } else {
                ""
            }
        );
    }
}

/// Port of C `ocerz_hwtso_thread` (src/cpu.c:171).
pub fn hwtso_thread() -> i32 {
    if HWTSO_ON.load(Acquire) == 0 {
        return 1;
    }
    if T_HWTSO.get() == 0 {
        let kr = hwtso_ask();
        T_HWTSO.set(if kr == libc::KERN_SUCCESS { 1 } else { -1 });
        if kr != libc::KERN_SUCCESS {
            let mut tid: u64 = 0;
            // SAFETY: the calling thread's id into a live u64.
            unsafe { libc::pthread_threadid_np(0, &raw mut tid) };
            ocerz_log!("hardware TSO: refused to thread {} (kr={})\n", Hx(tid), kr);
        }
    }
    i32::from(T_HWTSO.get() > 0)
}

/// Port of C `ocerz_hwtso_off` (src/cpu.c:187).
pub fn hwtso_off() {
    HWTSO_ON.store(0, Release);
}

/// Port of C `ocerz_hwtso_postfork_child` (src/cpu.c:193).
pub fn hwtso_postfork_child() {
    T_HWTSO.set(0);
    hwtso_thread();
}

/// Port of C `ocerz_afp_host` (src/cpu.c:202).
pub fn afp_host() -> u64 {
    let fpcr = if afp() != 0 { fpcr_read() } else { 0 };
    if fpcr & CPU_FPCR_AH != 0 {
        fpcr_write(fpcr & !CPU_FPCR_AH);
    }
    fpcr
}

/// Port of C `ocerz_afp_native_clear` (src/cpu.c:212).
pub fn afp_native_clear() {
    let fpcr = fpcr_read();
    if fpcr & CPU_FPCR_AH != 0 {
        fpcr_write(fpcr & !CPU_FPCR_AH);
        isb();
    }
}

/// Port of C `ocerz_afp_native_restore` (src/cpu.c:221).
pub fn afp_native_restore(fpcr: u64) {
    if fpcr_read() != fpcr {
        fpcr_write(fpcr);
        isb();
    }
}

/// Port of C `ocerz_afp_guest` (src/cpu.c:229).
pub fn afp_guest() -> u64 {
    let on = afp() != 0;
    let fpcr = if on { fpcr_read() } else { 0 };
    if on && fpcr & CPU_FPCR_AH == 0 {
        fpcr_write(fpcr | CPU_FPCR_AH);
    }
    fpcr
}

/// Port of C `ocerz_afp_restore` (src/cpu.c:237).
pub fn afp_restore(fpcr: u64) {
    if afp() != 0 && fpcr_read() != fpcr {
        fpcr_write(fpcr);
    }
}

/// Port of C `ocerz_apply_mxcsr_round` (src/cpu.c:245).
pub fn apply_mxcsr_round(mxcsr: u32) {
    const RMODE: [u64; 4] = [0, 0x80_0000, 0x40_0000, 0xc0_0000];
    let fpcr = fpcr_read();
    let mut want = (fpcr & !0xc0_0000) | RMODE[((mxcsr >> 13) & 3) as usize];
    if afp() != 0 && AFP_CROSSING.load(Relaxed) == 0 {
        want |= CPU_FPCR_AH;
    }
    if want != fpcr {
        fpcr_write(want);
    }
}

/// `mrs fpcr`.
#[inline(always)]
pub fn fpcr_read() -> u64 {
    let v: u64;
    // SAFETY: reading FPCR has no side effect.
    unsafe { core::arch::asm!("mrs {}, fpcr", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// `msr fpcr`: changes the rounding mode and NaN handling of the floating point that follows.
#[inline(always)]
pub fn fpcr_write(v: u64) {
    // SAFETY: FPCR holds only floating-point controls; no memory is touched.
    unsafe { core::arch::asm!("msr fpcr, {}", in(reg) v, options(nostack, preserves_flags)) };
}

/// `isb`, so an FPCR write reaches the instructions behind it.
#[inline(always)]
pub fn isb() {
    // SAFETY: a barrier only.
    unsafe { core::arch::asm!("isb", options(nostack, preserves_flags)) };
}

fn atoi(s: &core::ffi::CStr) -> i32 {
    // SAFETY: atoi(3) of a NUL-terminated string.
    unsafe { libc::atoi(s.as_ptr()) }
}

/// Port of C `ocerz_cpu_reset` (src/cpu.c:256).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cpu_reset(cpu: *mut Cpu) {
    // SAFETY: the caller passes a valid, exclusive `cpu`; all-zero is a valid `Cpu`.
    unsafe {
        let vm = (*cpu).vm;
        core::ptr::write_bytes(cpu, 0, 1);
        let cpu = &mut *cpu;
        cpu.vm = vm;
        cpu.rflags = FLAG_FIXED1 | IF_;
        cpu.fcw = 0x037f;
        cpu.mxcsr = 0x1f80;
        cpu.cs_sel = 0x2b;
        cpu.seg_sel[SREG_CS as usize] = 0x2b;
        cpu.seg_sel[SREG_SS as usize] = 0x23;
    }
}

/// Port of C `ocerz_cpu_dump` (src/cpu.c:269).
///
///
pub fn cpu_dump(cpu: &Cpu) {
    use core::fmt::Write;
    const NAMES: [&str; 16] = [
        "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15",
    ];
    let mut out = String::new();
    for i in (0..16).step_by(2) {
        let _ = writeln!(
            out,
            "{:<4}={:016x}  {:<4}={:016x}",
            NAMES[i],
            cpu.gpr[i],
            NAMES[i + 1],
            cpu.gpr[i + 1]
        );
    }

    for (i, &v) in cpu.gpr.iter().enumerate() {
        if v == 0 || addr_readable(v) == 0 {
            continue;
        }
        let mut s = Vec::new();
        let mut printable = true;
        while s.len() < 191 {
            let a = v.wrapping_add(s.len() as u64);
            if a & 0xfff == 0 && addr_readable(a) == 0 {
                break;
            }
            let c = ld(a, 1) as u8;
            if c == 0 {
                break;
            }
            if !(0x20..=0x7e).contains(&c) {
                printable = false;
                break;
            }
            s.push(c);
        }
        if printable && s.len() >= 8 {
            let _ = writeln!(out, "{:<4}->\"{}\"", NAMES[i], String::from_utf8_lossy(&s));
        }
    }

    if let Some(mp) = getenv(c"OCERZ_MSGPTR") {
        // SAFETY: strtoull(3) of a NUL-terminated string.
        let slot = unsafe { libc::strtoull(mp.as_ptr(), core::ptr::null_mut(), 0) };
        let p = if slot != 0 && ocerz_addr_committed(slot) == 1 {
            ld(slot, 8)
        } else {
            0
        };
        let _ = write!(out, "msgptr@{} -> {}", Hx(slot), Hx(p));
        if p != 0 && ocerz_addr_committed(p) == 1 {
            out.push_str(" \"");
            for k in 0..200u64 {
                let a = p + k;
                if a & 0xfff == 0 && ocerz_addr_committed(a) != 1 {
                    break;
                }
                let c = ld(a, 1) as u8;
                if c == 0 {
                    break;
                }
                out.push(if (0x20..0x7f).contains(&c) { c as char } else { '.' });
            }
            out.push('"');
        }
        out.push('\n');
    }
    let f = cpu.rflags;
    let bit = |m: u64, c: char| if f & m != 0 { c } else { '-' };
    let _ = writeln!(
        out,
        "rip ={:016x}  rflags={:08x} [{}{}{}{}{}{}{}]",
        cpu.rip,
        f,
        bit(OF, 'O'),
        bit(SF, 'S'),
        bit(ZF, 'Z'),
        bit(AF, 'A'),
        bit(PF, 'P'),
        bit(CF, 'C'),
        bit(DF, 'D')
    );
    let _ = writeln!(out, "fs_base={:016x} gs_base={:016x}", cpu.fs_base, cpu.gs_base);
    for i in (0..16).step_by(2) {
        let _ = writeln!(
            out,
            "xmm{:<2}={:016x}:{:016x}  xmm{:<2}={:016x}:{:016x}",
            i,
            cpu.xmm[i].hi,
            cpu.xmm[i].lo,
            i + 1,
            cpu.xmm[i + 1].hi,
            cpu.xmm[i + 1].lo
        );
    }
    diag!("{}", out);
}
