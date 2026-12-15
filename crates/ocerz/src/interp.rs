//! The core single-step interpreter: reference semantics for x86_64, and the
//! oracle the JIT is checked against by the differential gates. A double
//! right shift takes its overflow from the change in sign for a count of one.
//!
//! x86 makes a LOCK-prefixed access atomic at any alignment - the bus or
//! cache-line lock covers a split access - while ARM64's LSE atomics fault on a
//! misaligned address, as does clang's __atomic_*.  Wine's CRITICAL_SECTION
//! inside a packed Valve struct sits at +0x446, so every EnterCriticalSection in
//! Steam's CEF host is a `lock cmpxchg` on a dword that is 2 mod 4.  The JIT
//! sends those here, and a misaligned access takes a lock striped by address and
//! does the read-modify-write with plain unaligned copies: atomic against every
//! other misaligned access to the same location, which is the guarantee that
//! actually matters.  cmpxchg's flags follow Rosetta, the golden oracle for the
//! guest tests: flags as (dest - accumulator), and the accumulator written in
//! both cases, so the 32-bit form zero-extends rax on a match too.
//!
//! A divide fault is delivered as a real fault - rip stays at the div and the
//! guest handler sees SIGFPE with FPE_INTDIV/FPE_INTOVF, as on Darwin - and
//! stays fatal when no handler is installed.  Windows' int $0x29 (__fastfail)
//! dies here instead of being handed to the guest as a #GP: dispatching the
//! exception so Wine can raise STATUS_STACK_BUFFER_OVERRUN was tried and
//! measured worse, because the thread that fast-fails is already deep, the
//! dispatch overflows its stack, and it wedges holding ntdll's loader_section so
//! the process can never exit.
//!
//! ---- the i386 slice ----
//! The CPU is never asked "am I in 32-bit mode?" at each instruction: the
//! interpreter chooses a decode mode in exactly one place, and every far
//! transfer - JMPF, CALLF, RETF, IRET - funnels through a single helper, so the
//! mode, the selector and EIP/RIP can never disagree.  EIP is re-wrapped after
//! execution keyed on the mode the CPU is in NOW, because a far transfer that
//! just left 32-bit mode has already produced a full 64-bit rip.
//!
//! The details that bite are the ones the SDM states and that are easy to miss.
//! With (E)SP as a base or index of a POP's memory destination the effective
//! address is computed AFTER the pop adjusts (E)SP: V8's TailCallRuntime
//! trampoline moves its return address with `pop qword [rsp+0x98]`, and computed
//! with the old rsp it lands one slot low and CEntry returns into a stale heap
//! pointer.  POP ESP takes its new value from the slot, not the adjustment.  A
//! selector slot holds 16 bits and hardware ignores the rest - Wine's
//! I386_CONTEXT stores SegCs/SegSs as DWORDs that RtlCaptureContext fills with a
//! 16-bit store, so their upper halves are stack garbage by the time wow64cpu
//! pushes them for an iretq - and a zero CS or SS on the stack is a frame this
//! emulator built itself, not a mode decision, so the current selector is kept.
//! DAS's second test has no ELSE, so a CF raised by the first adjustment
//! survives when the second does not fire.  The BCD and adjust handlers leave
//! every flag the SDM calls UNDEFINED untouched.  FS and GS are the two segments
//! whose base is applied to addresses, so loading one moves the base; ES/SS/DS
//! are flat and carry no base.
//!
//! ---- diagnostics ----
//! Being the slow path makes this the right place to watch from.  OCERZ_EXCLOG
//! traps the guest's _objc_exception_throw and __cxa_throw and recovers the
//! exception name, reason and throw-site chain straight out of guest memory,
//! falling back to raw words so an unfamiliar string class is still decodable by
//! hand rather than lost.  OCERZ_REGTRAP dumps every register at chosen guest
//! addresses, prefixed by the frame-pointer return chain that got there (with
//! OCERZ_REGTRAP_DEREF for the memory behind them, because a heap address is
//! never the same twice and a watch cannot be aimed at it in a later run, and
//! OCERZ_REGTRAP_MAX to stop after that many hits, since a trap on a recursing
//! function otherwise prints until the stack runs out), OCERZ_RIPTRAP is the
//! older fixed-field form, and OCERZ_V8DUMP
//! reads V8's Ignition dispatch table and bytecode header.  These are interpreter
//! only, so they are paired with OCERZ_INTERP_LO/HI to bring chosen code here.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::cpu::Cpu;
use crate::decode::X86Insn;
use crate::decode::X86Operand;
use crate::vm::Vm;

/// C `OCERZ_STEP_OK`.
pub const STEP_OK: u32 = 0;

/// C `OCERZ_STEP_EXIT`.
pub const STEP_EXIT: u32 = 1;

/// C `OCERZ_STEP_FATAL`.
pub const STEP_FATAL: u32 = 2;

/// C `OCERZ_STEP_REDIRECT`.
pub const STEP_REDIRECT: u32 = 3;

/// C `OCERZ_STEP_PROFILE`.
pub const STEP_PROFILE: u32 = 4;

/// C `enum OcerzStep`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    /// C `OCERZ_STEP_OK`.
    Ok = 0,
    /// C `OCERZ_STEP_EXIT`.
    Exit = 1,
    /// C `OCERZ_STEP_FATAL`.
    Fatal = 2,
    /// C `OCERZ_STEP_REDIRECT`.
    Redirect = 3,
    /// C `OCERZ_STEP_PROFILE`.
    Profile = 4,
}

impl Step {
    /// The variant whose C value is `raw`, if any.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            0 => Some(Self::Ok),
            1 => Some(Self::Exit),
            2 => Some(Self::Fatal),
            3 => Some(Self::Redirect),
            4 => Some(Self::Profile),
            _ => None,
        }
    }
}

/// Port of C `dump_raw_bytes` (src/interp.c:81).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dump_raw_bytes(out: *mut libc::FILE, rip: u64, len: u32) {
    todo!("port dump_raw_bytes")
}

/// Port of C `ocerz_unimpl` (src/interp.c:90).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn unimpl(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn, why: *const c_char) -> i32 {
    todo!("port ocerz_unimpl")
}

/// C `int ocerz_cftrap_on`.
pub static CFTRAP_ON: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_cftrap` (src/interp.c:103).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn cftrap(cpu: *const Cpu, src: u64, target: u64, kind: *const c_char) {
    todo!("port ocerz_cftrap")
}

/// Port of C `trap_fatal` (src/interp.c:115).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn trap_fatal(insn: *const X86Insn, msg: *const c_char) -> i32 {
    todo!("port trap_fatal")
}

/// Port of C `div_trap` (src/interp.c:124).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn div_trap(cpu: *mut Cpu, insn: *const X86Insn, code: i32, msg: *const c_char) -> i32 {
    todo!("port div_trap")
}

/// Port of C `lea_addr` (src/interp.c:134).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn lea_addr(cpu: *const Cpu, insn: *const X86Insn, op: *const X86Operand) -> u64 {
    todo!("port lea_addr")
}

/// Port of C `read_acc` (src/interp.c:150).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn read_acc(cpu: *const Cpu, size: i32) -> u64 {
    todo!("port read_acc")
}

/// Port of C `write_acc` (src/interp.c:155).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn write_acc(cpu: *mut Cpu, size: i32, v: u64) {
    todo!("port write_acc")
}

/// C `static uint32_t[256] g_unal_lock` (src/interp.c:160).
static G_UNAL_LOCK: crate::util::RacyCell<[u32; 256]> =
    // SAFETY: all-zero bytes are a valid `[u32; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `unal_lock_for` (src/interp.c:162).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn unal_lock_for(gaddr: u64) -> *mut u32 {
    todo!("port unal_lock_for")
}

/// Port of C `unal_lock` (src/interp.c:166).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn unal_lock(l: *mut u32) {
    todo!("port unal_lock")
}

/// Port of C `unal_unlock` (src/interp.c:171).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn unal_unlock(l: *mut u32) {
    todo!("port unal_unlock")
}

/// Port of C `unal_misaligned` (src/interp.c:172).
fn unal_misaligned(gaddr: u64, size: i32) -> i32 {
    todo!("port unal_misaligned")
}

/// Port of C `unal_load` (src/interp.c:173).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn unal_load(p: *const c_void, size: i32) -> u64 {
    todo!("port unal_load")
}

/// Port of C `unal_store` (src/interp.c:179).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn unal_store(p: *mut c_void, size: i32, v: u64) {
    todo!("port unal_store")
}

/// Port of C `ocerz_atomic_xchg` (src/interp.c:184).
fn atomic_xchg(gaddr: u64, size: i32, v: u64) -> u64 {
    todo!("port ocerz_atomic_xchg")
}

/// Port of C `ocerz_atomic_fetch_add` (src/interp.c:206).
fn atomic_fetch_add(gaddr: u64, size: i32, v: u64) -> u64 {
    todo!("port ocerz_atomic_fetch_add")
}

/// Port of C `ocerz_atomic_cmpxchg` (src/interp.c:228).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn atomic_cmpxchg(gaddr: u64, size: i32, expected: *mut u64, desired: u64) -> i32 {
    todo!("port ocerz_atomic_cmpxchg")
}

/// Port of C `ocerz_atomic_load` (src/interp.c:252).
fn atomic_load(gaddr: u64, size: i32) -> u64 {
    todo!("port ocerz_atomic_load")
}

/// Port of C `op_arith` (src/interp.c:270).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_arith(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_arith")
}

/// Port of C `op_incdecnegnot` (src/interp.c:352).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_incdecnegnot(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_incdecnegnot")
}

/// Port of C `op_mul` (src/interp.c:402).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_mul(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_mul")
}

/// Port of C `op_div` (src/interp.c:480).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_div(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_div")
}

/// Port of C `zero_count_write` (src/interp.c:564).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn zero_count_write(cpu: *mut Cpu, insn: *const X86Insn, val: u64) {
    todo!("port zero_count_write")
}

/// Port of C `op_shift` (src/interp.c:570).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_shift(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_shift")
}

/// Port of C `op_rotate` (src/interp.c:604).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_rotate(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_rotate")
}

/// Port of C `op_shiftd` (src/interp.c:675).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_shiftd(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_shiftd")
}

/// Port of C `op_mov_family` (src/interp.c:702).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_mov_family(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_mov_family")
}

/// Port of C `op_stack` (src/interp.c:772).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_stack(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_stack")
}

/// Port of C `op_cbw_cwd` (src/interp.c:839).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_cbw_cwd(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_cbw_cwd")
}

/// Port of C `op_branch` (src/interp.c:868).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_branch(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_branch")
}

/// Port of C `cs_is_32bit` (src/interp.c:1029).
fn cs_is_32bit(sel: u32) -> i32 {
    todo!("port cs_is_32bit")
}

/// Port of C `far_transfer` (src/interp.c:1036).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn far_transfer(cpu: *mut Cpu, sel: u32, off: u64) -> i32 {
    todo!("port far_transfer")
}

/// Port of C `get_al` (src/interp.c:1051).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn get_al(cpu: *const Cpu) -> u8 {
    todo!("port get_al")
}

/// Port of C `get_ah` (src/interp.c:1052).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn get_ah(cpu: *const Cpu) -> u8 {
    todo!("port get_ah")
}

/// Port of C `get_ax` (src/interp.c:1053).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn get_ax(cpu: *const Cpu) -> u16 {
    todo!("port get_ax")
}

/// Port of C `set_al` (src/interp.c:1054).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_al(cpu: *mut Cpu, v: u8) {
    todo!("port set_al")
}

/// Port of C `set_ah` (src/interp.c:1055).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_ah(cpu: *mut Cpu, v: u8) {
    todo!("port set_ah")
}

/// Port of C `set_ax` (src/interp.c:1056).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_ax(cpu: *mut Cpu, v: u16) {
    todo!("port set_ax")
}

/// Port of C `i386_trap` (src/interp.c:1058).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn i386_trap(cpu: *mut Cpu, insn: *const X86Insn, msg: *const c_char) -> i32 {
    todo!("port i386_trap")
}

/// Port of C `op_pusha` (src/interp.c:1068).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_pusha(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_pusha")
}

/// Port of C `op_popa` (src/interp.c:1083).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_popa(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_popa")
}

/// Port of C `op_i386` (src/interp.c:1099).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_i386(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_i386")
}

/// Port of C `op_atomic` (src/interp.c:1264).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_atomic(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_atomic")
}

// TODO(port): C macro ULL = ( x ) ( unsigned long long ) ( x ) (src/interp.c:1333)

/// Port of C `op_flagctl` (src/interp.c:1375).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn op_flagctl(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    todo!("port op_flagctl")
}

/// Port of C `ocerz_exc_read_cfstr` (src/interp.c:1399).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn exc_read_cfstr(slot: u64, out: *mut c_char, cap: usize) -> *const c_char {
    todo!("port ocerz_exc_read_cfstr")
}

/// Port of C `ocerz_interp_step` (src/interp.c:1431).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn interp_step(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_interp_step")
}

/// Port of C `ocerz_interp_exec` (src/interp.c:1742).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn interp_exec(vm: *mut Vm, cpu: *mut Cpu, insnp: *const X86Insn) -> i32 {
    todo!("port ocerz_interp_exec")
}
