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

use crate::prelude::*;
use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicI32, AtomicI64, AtomicPtr, AtomicU8, AtomicU16, AtomicU32, AtomicU64, Ordering};
use std::borrow::Cow;

use crate::cpu::{
    AF, CF, Cpu, DF, FLAG_FIXED1, IF_, OF, PF, R9, R10, R11, R13, R14, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP, SF, TF,
    ZF,
};
use crate::decode::{
    self, OP_AAA, OP_AAD, OP_AAM, OP_AAS, OP_ADC, OP_ADD, OP_AND, OP_BOUND, OP_BSWAP, OP_CALL, OP_CALLF, OP_CBW,
    OP_CLC, OP_CLD, OP_CLFLUSH, OP_CMC, OP_CMOVCC, OP_CMP, OP_CMPXCHG, OP_CMPXCHGXB, OP_CWD, OP_DAA, OP_DAS, OP_DEC,
    OP_DIV, OP_HLT, OP_IDIV, OP_IMUL, OP_INC, OP_INT, OP_INT3, OP_INTO, OP_IRET, OP_JCC, OP_JMP, OP_JMPF, OP_JRCXZ,
    OP_LAHF, OP_LDS, OP_LEA, OP_LEAVE, OP_LES, OP_LFENCE, OP_LOOP, OP_LOOPE, OP_LOOPNE, OP_MFENCE, OP_MOV,
    OP_MOVFROMSEG, OP_MOVSEG, OP_MOVSX, OP_MOVSXD, OP_MOVZX, OP_MUL, OP_NEG, OP_NOP, OP_NOT, OP_OR, OP_PAUSE, OP_POP,
    OP_POPA, OP_POPF, OP_POPSEG, OP_PREFETCH, OP_PUSH, OP_PUSHA, OP_PUSHF, OP_PUSHSEG, OP_RCL, OP_RCR, OP_RET, OP_RETF,
    OP_ROL, OP_ROR, OP_SAHF, OP_SALC, OP_SAR, OP_SBB, OP_SETCC, OP_SFENCE, OP_SHL, OP_SHLD, OP_SHR, OP_SHRD,
    OP_SSE_FIRST, OP_STC, OP_STD, OP_SUB, OP_SYSCALL, OP_SYSENTER, OP_TEST, OP_UD2, OP_XADD, OP_XCHG, OP_XOR, OPK_MEM,
    OPK_REG, SREG_CS, SREG_DS, SREG_ES, SREG_FS, SREG_GS, SREG_SS, X86Insn, X86Operand,
};
use crate::flags as fl;
use crate::interp_common::{REG_NONE, ea, pop_mode, push_mode, read_gpr, read_op, stack_wrap, write_gpr, write_op};
use crate::mem::{GUEST_BASE, addr_readable, ld, ocerz_g2h, ocerz_st};
use crate::vm::{Vm, WATCH_ADDR, WATCH_LEN, watch_hit};

/// C `OCERZ_DYLDAPI_LO`.
const DYLDAPI_LO: u64 = 0x0000_0000_dda0_0000;
/// C `OCERZ_DYLDAPI_HI`.
const DYLDAPI_HI: u64 = 0x0000_0000_dda1_0000;

/// `%#llx`: C prints a zero without the `0x` prefix, which Rust's `{:#x}` does not.
struct Hx(u64);

impl core::fmt::Display for Hx {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        if self.0 == 0 {
            f.write_str("0")
        } else {
            write!(f, "{:#x}", self.0)
        }
    }
}

/// `%s` of a guest-supplied byte string; a byte that is not UTF-8 prints as the replacement character.
struct Raw<'a>(&'a [u8]);

impl core::fmt::Display for Raw<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(&String::from_utf8_lossy(self.0))
    }
}

/// `%s` of a C string, `(null)` for a null pointer as Darwin's printf does.
unsafe fn cstr_lossy<'a>(p: *const c_char) -> Cow<'a, str> {
    if p.is_null() {
        return Cow::Borrowed("(null)");
    }
    // SAFETY: the caller passes a NUL-terminated string that outlives the use.
    unsafe { core::ffi::CStr::from_ptr(p) }.to_string_lossy()
}

unsafe extern "C" {
    /// Darwin's `stderr`.
    static __stderrp: *mut libc::FILE;
}

fn readable(a: u64) -> bool {
    addr_readable(a) != 0
}

/// `ocerz_addr_readable(a) ? ocerz_ld(a, 8) : 0`.
fn ld8_or0(a: u64) -> u64 {
    if readable(a) { ld(a, 8) } else { 0 }
}

/// Port of C `dump_raw_bytes` (src/interp.c:81), always to stderr.
unsafe fn dump_raw_bytes(rip: u64, mut len: u32) {
    // SAFETY: translating a guest address has no preconditions beyond the guest arena being set up.
    let p = unsafe { ocerz_g2h(rip) } as *const u8;
    if len == 0 || len > 15 {
        len = 15;
    }
    for i in 0..len as usize {
        // SAFETY: the guest code at `rip` is mapped for at least `len` bytes, as in the C tree.
        diag!("{:02x} ", unsafe { *p.add(i) });
    }
}

/// Port of C `ocerz_unimpl` (src/interp.c:90).
///
/// # Safety
///
/// `insn` must be valid, and `why` null or a NUL-terminated string.
pub unsafe fn unimpl(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn, why: *const c_char) -> i32 {
    // SAFETY: the caller guarantees `insn` and `why`.
    unsafe {
        let ins = &*insn;
        let why = if why.is_null() {
            Cow::Borrowed("")
        } else {
            cstr_lossy(why)
        };
        diag!(
            "ocerz: fatal: unimplemented instruction {} at rip={} ({})\n  bytes: ",
            cstr_lossy(decode::op_name(ins.op as u32)),
            Hx(ins.rip),
            why
        );
        dump_raw_bytes(ins.rip, ins.len as u32);
    }
    diag!("\n");
    STEP_FATAL as i32
}

/// C `int ocerz_cftrap_on`.
pub static CFTRAP_ON: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_cftrap` (src/interp.c:103).
///
/// # Safety
///
/// `cpu` must be valid and `kind` a NUL-terminated string.
pub unsafe fn cftrap(cpu: *const Cpu, src: u64, target: u64, kind: *const c_char) {
    // SAFETY: the caller guarantees `cpu` and `kind`.
    unsafe {
        let g = &(*cpu).gpr;
        diag!(
            "ocerz: CFTRAP {} cpu={} src={} target={} rax={} rcx={} rdx={} rsi={} rdi={} r10={} r11={} [rsp]={}\n",
            cstr_lossy(kind),
            (*cpu).cpu_number,
            Hx(src),
            Hx(target),
            Hx(g[RAX as usize]),
            Hx(g[RCX as usize]),
            Hx(g[RDX as usize]),
            Hx(g[RSI as usize]),
            Hx(g[RDI as usize]),
            Hx(g[R10 as usize]),
            Hx(g[R11 as usize]),
            Hx(ld(g[RSP as usize], 8))
        );
    }
}

/// Port of C `trap_fatal` (src/interp.c:115).
///
/// # Safety
///
/// `insn` must be valid.
unsafe fn trap_fatal(insn: *const X86Insn, msg: &str) -> i32 {
    // SAFETY: the caller guarantees `insn`.
    unsafe {
        diag!("ocerz: fatal: {} at rip={}\n  bytes: ", msg, Hx((*insn).rip));
        dump_raw_bytes((*insn).rip, (*insn).len as u32);
    }
    diag!("\n");
    STEP_FATAL as i32
}

/// Port of C `div_trap` (src/interp.c:124).
///
/// # Safety
///
/// `cpu` and `insn` must be valid.
unsafe fn div_trap(cpu: *mut Cpu, insn: *const X86Insn, code: i32, msg: &str) -> i32 {
    // SAFETY: the caller guarantees `cpu` and `insn`.
    unsafe {
        let next = (*cpu).rip;
        (*cpu).rip = (*insn).rip;
        if crate::syscall::ocerz_signal_deliver(cpu, crate::syscall::SIGFPE as i32, (*insn).rip, code, 0) != 0 {
            return STEP_REDIRECT as i32;
        }
        (*cpu).rip = next;
        trap_fatal(insn, msg)
    }
}

/// Port of C `lea_addr` (src/interp.c:134).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn lea_addr(cpu: *const Cpu, insn: *const X86Insn, op: *const X86Operand) -> u64 {
    // SAFETY: the caller guarantees the pointers.
    let (cpu, insn, op) = unsafe { (&*cpu, &*insn, &*op) };
    let mut a = op.disp as u64;
    if op.riprel != 0 {
        return a;
    }
    if op.base != REG_NONE {
        a = a.wrapping_add(cpu.gpr[op.base as usize]);
    }
    if op.index != REG_NONE {
        a = a.wrapping_add(cpu.gpr[op.index as usize].wrapping_shl(op.scale as u32));
    }
    if insn.addrsize == 4 {
        a = a as u32 as u64;
    } else if insn.addrsize == 2 {
        a = a as u16 as u64;
    }
    a
}

/// Port of C `read_acc` (src/interp.c:150).
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn read_acc(cpu: *const Cpu, size: i32) -> u64 {
    // SAFETY: forwarded contract.
    unsafe { read_gpr(cpu, RAX, size, 0) }
}

/// Port of C `write_acc` (src/interp.c:155).
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn write_acc(cpu: *mut Cpu, size: i32, v: u64) {
    // SAFETY: forwarded contract.
    unsafe { write_gpr(cpu, RAX, size, 0, v) }
}

/// C `static uint32_t[256] g_unal_lock` (src/interp.c:160).
static G_UNAL_LOCK: crate::util::RacyCell<[u32; 256]> =
    // SAFETY: all-zero bytes are a valid `[u32; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `unal_lock_for` (src/interp.c:162).
fn unal_lock_for(gaddr: u64) -> *mut u32 {
    // SAFETY: the index is masked to the table; the table is only touched through atomics.
    unsafe { (G_UNAL_LOCK.get() as *mut u32).add(((gaddr >> 3) & 255) as usize) }
}

/// Port of C `unal_lock` (src/interp.c:166).
///
/// # Safety
///
/// `l` must point into the lock table.
unsafe fn unal_lock(l: *mut u32) {
    // SAFETY: `l` is a valid, aligned lock word used only atomically.
    let a = unsafe { AtomicU32::from_ptr(l) };
    while a.swap(1, Ordering::Acquire) != 0 {
        while a.load(Ordering::Relaxed) != 0 {
            core::hint::spin_loop();
        }
    }
}

/// Port of C `unal_unlock` (src/interp.c:171).
///
/// # Safety
///
/// `l` must point into the lock table.
unsafe fn unal_unlock(l: *mut u32) {
    // SAFETY: `l` is a valid, aligned lock word used only atomically.
    unsafe { AtomicU32::from_ptr(l) }.store(0, Ordering::Release);
}

/// Port of C `unal_misaligned` (src/interp.c:172).
fn unal_misaligned(gaddr: u64, size: i32) -> i32 {
    ((gaddr & (size as u64).wrapping_sub(1)) != 0) as i32
}

/// Port of C `unal_load` (src/interp.c:173).
///
/// # Safety
///
/// `p` must be readable for `size` bytes.
unsafe fn unal_load(p: *const c_void, size: i32) -> u64 {
    let mut v = 0u64;
    // SAFETY: `p` is readable for `size` (at most 8) bytes and `v` holds 8.
    unsafe { core::ptr::copy_nonoverlapping(p as *const u8, &mut v as *mut u64 as *mut u8, size as usize) };
    v
}

/// Port of C `unal_store` (src/interp.c:179).
///
/// # Safety
///
/// `p` must be writable for `size` bytes.
unsafe fn unal_store(p: *mut c_void, size: i32, v: u64) {
    // SAFETY: `p` is writable for `size` (at most 8) bytes and `v` holds 8.
    unsafe { core::ptr::copy_nonoverlapping(&v as *const u64 as *const u8, p as *mut u8, size as usize) };
}

/// The watchpoint test every atomic helper ends with.
fn watch_overlaps(gaddr: u64, size: i32) -> bool {
    let wa = WATCH_ADDR.load(Ordering::Relaxed);
    wa != 0 && gaddr < wa.wrapping_add(WATCH_LEN.load(Ordering::Relaxed)) && gaddr.wrapping_add(size as u64) > wa
}

/// Port of C `ocerz_atomic_xchg` (src/interp.c:184).
fn atomic_xchg(gaddr: u64, size: i32, v: u64) -> u64 {
    // SAFETY: translating a guest address has no preconditions beyond the guest arena being set up.
    let p = unsafe { ocerz_g2h(gaddr) };
    let old;
    // SAFETY: `p` is the host address of mapped guest memory of `size` bytes; the aligned cases use host atomics
    // and the misaligned one the striped lock, as in the C tree.
    unsafe {
        if unal_misaligned(gaddr, size) != 0 {
            let l = unal_lock_for(gaddr);
            unal_lock(l);
            old = unal_load(p, size);
            unal_store(p, size, v);
            unal_unlock(l);
        } else {
            old = match size {
                1 => AtomicU8::from_ptr(p as *mut u8).swap(v as u8, Ordering::SeqCst) as u64,
                2 => AtomicU16::from_ptr(p as *mut u16).swap(v as u16, Ordering::SeqCst) as u64,
                4 => AtomicU32::from_ptr(p as *mut u32).swap(v as u32, Ordering::SeqCst) as u64,
                _ => AtomicU64::from_ptr(p as *mut u64).swap(v, Ordering::SeqCst),
            };
        }
    }
    if watch_overlaps(gaddr, size) {
        watch_hit(gaddr, size, v, 0);
    }
    old
}

/// Port of C `ocerz_atomic_fetch_add` (src/interp.c:206).
fn atomic_fetch_add(gaddr: u64, size: i32, v: u64) -> u64 {
    // SAFETY: translating a guest address has no preconditions beyond the guest arena being set up.
    let p = unsafe { ocerz_g2h(gaddr) };
    let old;
    // SAFETY: as in `atomic_xchg`.
    unsafe {
        if unal_misaligned(gaddr, size) != 0 {
            let l = unal_lock_for(gaddr);
            unal_lock(l);
            old = unal_load(p, size);
            unal_store(p, size, fl::trunc(old.wrapping_add(v), size));
            unal_unlock(l);
        } else {
            old = match size {
                1 => AtomicU8::from_ptr(p as *mut u8).fetch_add(v as u8, Ordering::SeqCst) as u64,
                2 => AtomicU16::from_ptr(p as *mut u16).fetch_add(v as u16, Ordering::SeqCst) as u64,
                4 => AtomicU32::from_ptr(p as *mut u32).fetch_add(v as u32, Ordering::SeqCst) as u64,
                _ => AtomicU64::from_ptr(p as *mut u64).fetch_add(v, Ordering::SeqCst),
            };
        }
    }
    if watch_overlaps(gaddr, size) {
        watch_hit(gaddr, size, fl::trunc(old.wrapping_add(v), size), 0);
    }
    old
}

/// Port of C `ocerz_atomic_cmpxchg` (src/interp.c:228).
///
/// # Safety
///
/// `expected` must be valid for reads and writes.
unsafe fn atomic_cmpxchg(gaddr: u64, size: i32, expected: *mut u64, desired: u64) -> i32 {
    // SAFETY: translating a guest address has no preconditions beyond the guest arena being set up.
    let p = unsafe { ocerz_g2h(gaddr) };
    let ok;
    // SAFETY: as in `atomic_xchg`; `expected` is valid per the contract.
    unsafe {
        if unal_misaligned(gaddr, size) != 0 {
            let l = unal_lock_for(gaddr);
            unal_lock(l);
            let cur = unal_load(p, size);
            ok = cur == fl::trunc(*expected, size);
            if ok {
                unal_store(p, size, desired);
            }
            unal_unlock(l);
            *expected = cur;
        } else {
            macro_rules! cas {
                ($at:ty, $t:ty) => {{
                    let r = <$at>::from_ptr(p as *mut $t).compare_exchange(
                        *expected as $t,
                        desired as $t,
                        Ordering::SeqCst,
                        Ordering::SeqCst,
                    );
                    *expected = match r {
                        Ok(v) | Err(v) => v as u64,
                    };
                    r.is_ok()
                }};
            }
            ok = match size {
                1 => cas!(AtomicU8, u8),
                2 => cas!(AtomicU16, u16),
                4 => cas!(AtomicU32, u32),
                _ => cas!(AtomicU64, u64),
            };
        }
    }
    if watch_overlaps(gaddr, size) {
        watch_hit(gaddr, size, desired, if ok { 0xCA5 } else { 0xFA11 });
    }
    ok as i32
}

/// Port of C `ocerz_atomic_load` (src/interp.c:252).
fn atomic_load(gaddr: u64, size: i32) -> u64 {
    // SAFETY: translating a guest address has no preconditions beyond the guest arena being set up.
    let p = unsafe { ocerz_g2h(gaddr) };
    // SAFETY: as in `atomic_xchg`.
    unsafe {
        if unal_misaligned(gaddr, size) != 0 {
            let l = unal_lock_for(gaddr);
            unal_lock(l);
            let v = unal_load(p, size);
            unal_unlock(l);
            return v;
        }
        match size {
            1 => AtomicU8::from_ptr(p as *mut u8).load(Ordering::SeqCst) as u64,
            2 => AtomicU16::from_ptr(p as *mut u16).load(Ordering::SeqCst) as u64,
            4 => AtomicU32::from_ptr(p as *mut u32).load(Ordering::SeqCst) as u64,
            _ => AtomicU64::from_ptr(p as *mut u64).load(Ordering::SeqCst),
        }
    }
}

/// Port of C `op_arith` (src/interp.c:270).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_arith(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let size = ins.ops[0].size as i32;
        if ins.lock != 0 && ins.ops[0].kind as u32 == OPK_MEM {
            let addr = ea(cpu, insn, &ins.ops[0]);
            let b = read_op(cpu, insn, &ins.ops[1]);

            let cin = ((*cpu).rflags & CF != 0) as i32;
            loop {
                let a = atomic_load(addr, size);
                let res: u64;
                match ins.op as u32 {
                    OP_ADD => {
                        res = a.wrapping_add(b);
                        fl::flags_add(cpu, size, a, b, 0, res);
                    }
                    OP_ADC => {
                        res = a.wrapping_add(b).wrapping_add(cin as u64);
                        fl::flags_add(cpu, size, a, b, cin, res);
                    }
                    OP_SUB => {
                        res = a.wrapping_sub(b);
                        fl::flags_sub(cpu, size, a, b, 0, res);
                    }
                    OP_SBB => {
                        res = a.wrapping_sub(b).wrapping_sub(cin as u64);
                        fl::flags_sub(cpu, size, a, b, cin, res);
                    }
                    OP_AND => {
                        res = a & b;
                        fl::flags_logic(cpu, size, res);
                    }
                    OP_OR => {
                        res = a | b;
                        fl::flags_logic(cpu, size, res);
                    }
                    OP_XOR => {
                        res = a ^ b;
                        fl::flags_logic(cpu, size, res);
                    }
                    _ => return unimpl(vm, cpu, insn, c"locked-arith".as_ptr()),
                }
                let mut seen = a;
                if atomic_cmpxchg(addr, size, &mut seen, res) != 0 {
                    break;
                }
            }
            return STEP_OK as i32;
        }
        let a = read_op(cpu, insn, &ins.ops[0]);
        let b = read_op(cpu, insn, &ins.ops[1]);
        let cin = ((*cpu).rflags & CF != 0) as i32;
        let res: u64;
        match ins.op as u32 {
            OP_ADD => {
                res = a.wrapping_add(b);
                fl::flags_add(cpu, size, a, b, 0, res);
                write_op(cpu, insn, &ins.ops[0], res);
            }
            OP_ADC => {
                res = a.wrapping_add(b).wrapping_add(cin as u64);
                fl::flags_add(cpu, size, a, b, cin, res);
                write_op(cpu, insn, &ins.ops[0], res);
            }
            OP_SUB => {
                res = a.wrapping_sub(b);
                fl::flags_sub(cpu, size, a, b, 0, res);
                write_op(cpu, insn, &ins.ops[0], res);
            }
            OP_SBB => {
                res = a.wrapping_sub(b).wrapping_sub(cin as u64);
                fl::flags_sub(cpu, size, a, b, cin, res);
                write_op(cpu, insn, &ins.ops[0], res);
            }
            OP_AND => {
                res = a & b;
                fl::flags_logic(cpu, size, res);
                write_op(cpu, insn, &ins.ops[0], res);
            }
            OP_OR => {
                res = a | b;
                fl::flags_logic(cpu, size, res);
                write_op(cpu, insn, &ins.ops[0], res);
            }
            OP_XOR => {
                res = a ^ b;
                fl::flags_logic(cpu, size, res);
                write_op(cpu, insn, &ins.ops[0], res);
            }
            OP_CMP => {
                res = a.wrapping_sub(b);
                fl::flags_sub(cpu, size, a, b, 0, res);
            }
            OP_TEST => {
                res = a & b;
                fl::flags_logic(cpu, size, res);
            }
            _ => return unimpl(vm, cpu, insn, c"arith".as_ptr()),
        }
        let _ = res;
        STEP_OK as i32
    }
}

/// Port of C `op_incdecnegnot` (src/interp.c:352).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_incdecnegnot(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let size = ins.ops[0].size as i32;
        if ins.lock != 0 && ins.ops[0].kind as u32 == OPK_MEM {
            let addr = ea(cpu, insn, &ins.ops[0]);
            loop {
                let a = atomic_load(addr, size);
                let res: u64;
                match ins.op as u32 {
                    OP_INC => {
                        res = a.wrapping_add(1);
                        fl::flags_inc(cpu, size, res);
                    }
                    OP_DEC => {
                        res = a.wrapping_sub(1);
                        fl::flags_dec(cpu, size, res);
                    }
                    OP_NEG => {
                        res = 0u64.wrapping_sub(a);
                        fl::flags_sub(cpu, size, 0, a, 0, res);
                    }
                    OP_NOT => res = !a,
                    _ => return unimpl(vm, cpu, insn, c"locked-incdec".as_ptr()),
                }
                let mut seen = a;
                if atomic_cmpxchg(addr, size, &mut seen, res) != 0 {
                    break;
                }
            }
            return STEP_OK as i32;
        }
        let a = read_op(cpu, insn, &ins.ops[0]);
        let res: u64;
        match ins.op as u32 {
            OP_INC => {
                res = a.wrapping_add(1);
                fl::flags_inc(cpu, size, res);
                write_op(cpu, insn, &ins.ops[0], res);
            }
            OP_DEC => {
                res = a.wrapping_sub(1);
                fl::flags_dec(cpu, size, res);
                write_op(cpu, insn, &ins.ops[0], res);
            }
            OP_NEG => {
                res = 0u64.wrapping_sub(a);
                fl::flags_sub(cpu, size, 0, a, 0, res);
                write_op(cpu, insn, &ins.ops[0], res);
            }
            OP_NOT => {
                res = !a;
                write_op(cpu, insn, &ins.ops[0], res);
            }
            _ => return unimpl(vm, cpu, insn, c"incdec".as_ptr()),
        }
        let _ = res;
        STEP_OK as i32
    }
}

/// Port of C `op_mul` (src/interp.c:402).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_mul(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let size = ins.ops[0].size as i32;
        if ins.op as u32 == OP_MUL {
            let src = read_op(cpu, insn, &ins.ops[0]);
            let acc = read_acc(cpu, size);
            if size == 8 {
                let p = (acc as u128).wrapping_mul(src as u128);
                let lo = p as u64;
                let hi = (p >> 64) as u64;
                (*cpu).gpr[RAX as usize] = lo;
                (*cpu).gpr[RDX as usize] = hi;
                fl::flags_mul(cpu, size, lo, hi);
            } else {
                let p = fl::trunc(acc, size).wrapping_mul(fl::trunc(src, size));
                let lo = fl::trunc(p, size);
                let hi = fl::trunc(p >> (size * 8), size);
                if size == 1 {
                    write_gpr(cpu, RAX, 2, 0, p & 0xffff);
                } else {
                    write_acc(cpu, size, lo);
                    write_gpr(cpu, RDX, size, 0, hi);
                }
                fl::flags_mul(cpu, size, lo, hi);
            }
            return STEP_OK as i32;
        }

        if ins.nops == 1 {
            let src = fl::sext(read_op(cpu, insn, &ins.ops[0]), size);
            let acc = fl::sext(read_acc(cpu, size), size);
            if size == 8 {
                let p = (acc as i128).wrapping_mul(src as i128);
                let lo = p as u64;
                let hi = (p >> 64) as u64;
                (*cpu).gpr[RAX as usize] = lo;
                (*cpu).gpr[RDX as usize] = hi;
                fl::flags_imul(cpu, size, lo, hi);
            } else {
                let p = acc.wrapping_mul(src);
                let lo = fl::trunc(p as u64, size);
                let hi = fl::trunc((p as u64) >> (size * 8), size);
                if size == 1 {
                    write_gpr(cpu, RAX, 2, 0, (p as u64) & 0xffff);
                } else {
                    write_acc(cpu, size, lo);
                    write_gpr(cpu, RDX, size, 0, hi);
                }
                fl::flags_imul(cpu, size, lo, hi);
            }
            return STEP_OK as i32;
        }

        let (a, b);
        if ins.nops == 3 {
            a = fl::sext(read_op(cpu, insn, &ins.ops[1]), ins.ops[1].size as i32);
            b = fl::sext(read_op(cpu, insn, &ins.ops[2]), ins.ops[2].size as i32);
        } else {
            a = fl::sext(read_op(cpu, insn, &ins.ops[0]), size);
            b = fl::sext(read_op(cpu, insn, &ins.ops[1]), size);
        }
        if size == 8 {
            let p = (a as i128).wrapping_mul(b as i128);
            let lo = p as u64;
            let hi = (p >> 64) as u64;
            fl::flags_imul(cpu, size, lo, hi);
            write_op(cpu, insn, &ins.ops[0], lo);
        } else {
            let p = a.wrapping_mul(b);
            let lo = fl::trunc(p as u64, size);
            let hi = fl::trunc((p as u64) >> (size * 8), size);
            fl::flags_imul(cpu, size, lo, hi);
            write_op(cpu, insn, &ins.ops[0], lo);
        }
        let _ = vm;
        STEP_OK as i32
    }
}

/// Port of C `op_div` (src/interp.c:480).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_div(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    use crate::syscall::FPE_INTDIV;
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let size = ins.ops[0].size as i32;
        let divisor = read_op(cpu, insn, &ins.ops[0]);
        let _ = vm;
        if fl::trunc(divisor, size) == 0 {
            return div_trap(cpu, insn, FPE_INTDIV as i32, "integer divide by zero");
        }

        if ins.op as u32 == OP_DIV {
            if size == 1 {
                let num = read_gpr(cpu, RAX, 2, 0);
                let d = divisor & 0xff;
                let q = num / d;
                let r = num % d;
                if q > 0xff {
                    return div_trap(cpu, insn, FPE_INTDIV as i32, "divide quotient overflow");
                }
                write_gpr(cpu, RAX, 1, 0, q);
                write_gpr(cpu, RAX, 1, 1, r);
            } else if size == 8 {
                let num = (((*cpu).gpr[RDX as usize] as u128) << 64) | (*cpu).gpr[RAX as usize] as u128;
                let d = divisor as u128;
                let q = num / d;
                let r = num % d;
                if q > u64::MAX as u128 {
                    return div_trap(cpu, insn, FPE_INTDIV as i32, "divide quotient overflow");
                }
                (*cpu).gpr[RAX as usize] = q as u64;
                (*cpu).gpr[RDX as usize] = r as u64;
            } else {
                let lo = read_acc(cpu, size);
                let hi = read_gpr(cpu, RDX, size, 0);
                let num = (hi << (size * 8)) | lo;
                let d = fl::trunc(divisor, size);
                let q = num / d;
                let r = num % d;
                if q > fl::mask(size) {
                    return div_trap(cpu, insn, FPE_INTDIV as i32, "divide quotient overflow");
                }
                write_acc(cpu, size, q);
                write_gpr(cpu, RDX, size, 0, r);
            }
            return STEP_OK as i32;
        }

        if size == 1 {
            let num = fl::sext(read_gpr(cpu, RAX, 2, 0), 2);
            let d = fl::sext(divisor, 1);
            let q = num.wrapping_div(d);
            let r = num.wrapping_rem(d);
            if !(-128..=127).contains(&q) {
                return div_trap(cpu, insn, FPE_INTDIV as i32, "divide quotient overflow");
            }
            write_gpr(cpu, RAX, 1, 0, q as u64);
            write_gpr(cpu, RAX, 1, 1, r as u64);
        } else if size == 8 {
            let num = (((*cpu).gpr[RDX as usize] as i64 as i128) << 64) | (*cpu).gpr[RAX as usize] as i128;
            let d = divisor as i64 as i128;
            let q = num.wrapping_div(d);
            let r = num.wrapping_rem(d);
            if q < i64::MIN as i128 || q > i64::MAX as i128 {
                return div_trap(cpu, insn, FPE_INTDIV as i32, "divide quotient overflow");
            }
            (*cpu).gpr[RAX as usize] = q as u64;
            (*cpu).gpr[RDX as usize] = r as u64;
        } else {
            let lo = read_acc(cpu, size);
            let hi = read_gpr(cpu, RDX, size, 0);
            let num = fl::sext((hi << (size * 8)) | lo, size * 2);
            let d = fl::sext(divisor, size);
            let q = num.wrapping_div(d);
            let r = num.wrapping_rem(d);
            let qmin = -1i64 - (fl::mask(size) >> 1) as i64;
            let qmax = (fl::mask(size) >> 1) as i64;
            if q < qmin || q > qmax {
                return div_trap(cpu, insn, FPE_INTDIV as i32, "divide quotient overflow");
            }
            write_acc(cpu, size, q as u64);
            write_gpr(cpu, RDX, size, 0, r as u64);
        }
        STEP_OK as i32
    }
}

// A 32-bit shift or rotate whose count masks to 0 changes no flag, but it
// still writes its register, and a 32-bit write clears the upper half; x86
// hardware and Rosetta both do.  Code goes on to use the whole register: a
// bit buffer shifted by a count that happens to be 0 kept its stale upper
// half here.
/// Port of C `zero_count_write` (src/interp.c:564).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn zero_count_write(cpu: *mut Cpu, insn: *const X86Insn, val: u64) {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        if ins.ops[0].size == 4 && ins.ops[0].kind as u32 == OPK_REG && ins.mode32 == 0 {
            write_op(cpu, insn, &ins.ops[0], fl::trunc(val, 4));
        }
    }
}

/// Port of C `op_shift` (src/interp.c:570).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_shift(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let size = ins.ops[0].size as i32;
        let mask: u64 = if size == 8 { 63 } else { 31 };
        let val = read_op(cpu, insn, &ins.ops[0]);
        let cnt = (read_op(cpu, insn, &ins.ops[1]) & mask) as u32;
        let res: u64;
        if cnt == 0 {
            zero_count_write(cpu, insn, val);
            return STEP_OK as i32;
        }
        match ins.op as u32 {
            OP_SHL => {
                res = fl::trunc(val << cnt, size);
                fl::flags_shl(cpu, size, val, cnt, res);
            }
            OP_SHR => {
                res = fl::trunc(val, size) >> cnt;
                fl::flags_shr(cpu, size, val, cnt, res);
            }
            OP_SAR => {
                res = fl::trunc((fl::sext(val, size) >> cnt) as u64, size);
                fl::flags_sar(cpu, size, val, cnt, res);
            }
            _ => return unimpl(vm, cpu, insn, c"shift".as_ptr()),
        }
        write_op(cpu, insn, &ins.ops[0], res);
        STEP_OK as i32
    }
}

/// Port of C `op_rotate` (src/interp.c:604).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_rotate(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let op = ins.op as u32;
        let size = ins.ops[0].size as i32;
        let bits = size * 8;
        let mask: u64 = if size == 8 { 63 } else { 31 };
        let val = fl::trunc(read_op(cpu, insn, &ins.ops[0]), size);
        let masked = (read_op(cpu, insn, &ins.ops[1]) & mask) as u32;
        let cin = ((*cpu).rflags & CF != 0) as i32;
        let _ = vm;

        if op == OP_ROL || op == OP_ROR {
            let rc = masked % bits as u32;
            if masked == 0 {
                zero_count_write(cpu, insn, val);
                return STEP_OK as i32;
            }
            let res = if rc == 0 {
                val
            } else if op == OP_ROL {
                fl::trunc((val << rc) | (val >> (bits as u32 - rc)), size)
            } else {
                fl::trunc((val >> rc) | (val << (bits as u32 - rc)), size)
            };
            // OF is architecturally undefined past a count of 1; x86 hardware and Rosetta
            // give the count-1 formula for every count, so that is what is set.
            let cf = if op == OP_ROL {
                (res & 1) as i32
            } else {
                fl::msb(res, size)
            };
            let of = if op == OP_ROL {
                cf ^ fl::msb(res, size)
            } else {
                fl::msb(res, size) ^ ((res >> (bits - 2)) & 1) as i32
            };
            fl::flag_assign(cpu, CF, cf);
            fl::flag_assign(cpu, OF, of);
            write_op(cpu, insn, &ins.ops[0], res);
            return STEP_OK as i32;
        }

        if masked == 0 {
            zero_count_write(cpu, insn, val);
            return STEP_OK as i32;
        }
        let mut res = val;
        let mut carry = cin;
        for _ in 0..masked {
            if op == OP_RCL {
                let top = fl::msb(res, size);
                res = fl::trunc((res << 1) | carry as u64, size);
                carry = top;
            } else {
                let bot = (res & 1) as i32;
                res = fl::trunc((res >> 1) | ((carry as u64) << (bits - 1)), size);
                carry = bot;
            }
        }
        let mut of = 0;
        if masked == 1 {
            of = if op == OP_RCL {
                carry ^ fl::msb(res, size)
            } else {
                fl::msb(res, size) ^ ((res >> (bits - 2)) & 1) as i32
            };
        }
        fl::flag_assign(cpu, CF, carry);
        if masked == 1 {
            fl::flag_assign(cpu, OF, of);
        }
        write_op(cpu, insn, &ins.ops[0], res);
        STEP_OK as i32
    }
}

/// Port of C `op_shiftd` (src/interp.c:675).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_shiftd(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let size = ins.ops[0].size as i32;
        let bits = size * 8;
        let mask: u64 = if size == 8 { 63 } else { 31 };
        let dst = fl::trunc(read_op(cpu, insn, &ins.ops[0]), size);
        let src = fl::trunc(read_op(cpu, insn, &ins.ops[1]), size);
        let cnt = (read_op(cpu, insn, &ins.ops[2]) & mask) as u32;
        let _ = vm;
        if cnt == 0 {
            return STEP_OK as i32;
        }
        let res;
        if ins.op as u32 == OP_SHLD {
            let mut big = ((dst as u128) << bits) | src as u128;
            big <<= cnt;
            res = fl::trunc((big >> bits) as u64, size);
            fl::flags_shl(cpu, size, dst, cnt, res);
        } else {
            let mut big = ((src as u128) << bits) | dst as u128;
            big >>= cnt;
            res = fl::trunc(big as u64, size);
            fl::flags_shrd(cpu, size, dst, cnt, res);
        }
        write_op(cpu, insn, &ins.ops[0], res);
        STEP_OK as i32
    }
}

/// Port of C `op_mov_family` (src/interp.c:702).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_mov_family(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        match ins.op as u32 {
            OP_MOV => {
                let v = read_op(cpu, insn, &ins.ops[1]);
                write_op(cpu, insn, &ins.ops[0], v);
                STEP_OK as i32
            }
            OP_MOVZX => {
                let v = fl::trunc(read_op(cpu, insn, &ins.ops[1]), ins.ops[1].size as i32);
                write_op(cpu, insn, &ins.ops[0], v);
                STEP_OK as i32
            }
            OP_MOVSX | OP_MOVSXD => {
                let v = fl::sext(read_op(cpu, insn, &ins.ops[1]), ins.ops[1].size as i32) as u64;
                write_op(cpu, insn, &ins.ops[0], v);
                STEP_OK as i32
            }
            OP_LEA => {
                let a = lea_addr(cpu, insn, &ins.ops[1]);
                write_op(cpu, insn, &ins.ops[0], a);
                STEP_OK as i32
            }
            OP_XCHG => {
                if ins.ops[0].kind as u32 == OPK_MEM {
                    let b = read_op(cpu, insn, &ins.ops[1]);
                    let addr = ea(cpu, insn, &ins.ops[0]);
                    let a = atomic_xchg(addr, ins.ops[0].size as i32, b);
                    write_op(cpu, insn, &ins.ops[1], a);
                    return STEP_OK as i32;
                }
                if ins.ops[1].kind as u32 == OPK_MEM {
                    let a = read_op(cpu, insn, &ins.ops[0]);
                    let addr = ea(cpu, insn, &ins.ops[1]);
                    let b = atomic_xchg(addr, ins.ops[1].size as i32, a);
                    write_op(cpu, insn, &ins.ops[0], b);
                    return STEP_OK as i32;
                }
                let a = read_op(cpu, insn, &ins.ops[0]);
                let b = read_op(cpu, insn, &ins.ops[1]);
                write_op(cpu, insn, &ins.ops[0], b);
                write_op(cpu, insn, &ins.ops[1], a);
                STEP_OK as i32
            }
            OP_BSWAP => {
                let size = ins.ops[0].size as i32;
                let v = read_op(cpu, insn, &ins.ops[0]);
                let r = if size == 8 {
                    v.swap_bytes()
                } else {
                    (v as u32).swap_bytes() as u64
                };
                write_op(cpu, insn, &ins.ops[0], r);
                STEP_OK as i32
            }
            OP_CMOVCC => {
                let src = read_op(cpu, insn, &ins.ops[1]);
                let take = fl::cc_eval(cpu, ins.cc as u32);
                let dst = read_op(cpu, insn, &ins.ops[0]);
                write_op(cpu, insn, &ins.ops[0], if take != 0 { src } else { dst });
                STEP_OK as i32
            }
            OP_SETCC => {
                let take = fl::cc_eval(cpu, ins.cc as u32);
                write_op(cpu, insn, &ins.ops[0], (take != 0) as u64);
                STEP_OK as i32
            }
            _ => unimpl(vm, cpu, insn, c"mov-family".as_ptr()),
        }
    }
}

/// Port of C `op_stack` (src/interp.c:772).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_stack(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let m32 = ins.mode32 as i32;
        match ins.op as u32 {
            OP_PUSH => {
                let size = ins.opsize as i32;
                let v = read_op(cpu, insn, &ins.ops[0]);
                push_mode(cpu, size, v, m32);
                STEP_OK as i32
            }
            OP_POP => {
                let size = ins.opsize as i32;
                let v = ld((*cpu).gpr[RSP as usize], size);
                let d = &ins.ops[0];
                if d.kind as u32 == OPK_MEM && (d.base as u32 == RSP || d.index as u32 == RSP) {
                    let old = (*cpu).gpr[RSP as usize];
                    let bumped = stack_wrap(old.wrapping_add(size as u64), m32);
                    (*cpu).gpr[RSP as usize] = bumped;
                    let ea = ea(cpu, insn, d);
                    (*cpu).gpr[RSP as usize] = old;
                    ocerz_st(ea, size, v);
                    (*cpu).gpr[RSP as usize] = bumped;
                    return STEP_OK as i32;
                }
                write_op(cpu, insn, d, v);
                if !(ins.ops[0].kind as u32 == OPK_REG && ins.ops[0].reg as u32 == RSP) {
                    (*cpu).gpr[RSP as usize] = stack_wrap((*cpu).gpr[RSP as usize].wrapping_add(size as u64), m32);
                }
                STEP_OK as i32
            }
            OP_PUSHF => {
                let sz = if ins.opsize != 0 { ins.opsize as i32 } else { 8 };
                push_mode(cpu, sz, (*cpu).rflags, m32);
                STEP_OK as i32
            }
            OP_POPF => {
                let sz = if ins.opsize != 0 { ins.opsize as i32 } else { 8 };
                let v = pop_mode(cpu, sz, m32);
                let writable = CF | PF | AF | ZF | SF | TF | DF | OF | (1u64 << 18) | (1u64 << 21);
                (*cpu).rflags = (v & writable) | FLAG_FIXED1 | IF_;
                STEP_OK as i32
            }
            OP_LAHF => {
                let ah = ((*cpu).rflags & (CF | PF | AF | ZF | SF)) | FLAG_FIXED1;
                write_gpr(cpu, RAX, 1, 1, ah);
                STEP_OK as i32
            }
            OP_SAHF => {
                let ah = read_gpr(cpu, RAX, 1, 1);
                let m = CF | PF | AF | ZF | SF;
                (*cpu).rflags = ((*cpu).rflags & !m) | (ah & m);
                STEP_OK as i32
            }
            OP_LEAVE => {
                let size = if ins.opsize != 0 { ins.opsize as i32 } else { 8 };
                let bp = if m32 != 0 {
                    (*cpu).gpr[RBP as usize] as u32 as u64
                } else {
                    (*cpu).gpr[RBP as usize]
                };
                let v = ld(bp, size);
                (*cpu).gpr[RSP as usize] = stack_wrap(bp.wrapping_add(size as u64), m32);
                write_gpr(cpu, RBP, size, 0, v);
                STEP_OK as i32
            }
            _ => unimpl(vm, cpu, insn, c"stack".as_ptr()),
        }
    }
}

/// Port of C `op_cbw_cwd` (src/interp.c:839).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_cbw_cwd(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let _ = vm;
        if ins.op as u32 == OP_CBW {
            if ins.opsize == 2 {
                let v = fl::sext(read_gpr(cpu, RAX, 1, 0), 1);
                write_gpr(cpu, RAX, 2, 0, v as u64);
            } else if ins.opsize == 4 {
                let v = fl::sext(read_gpr(cpu, RAX, 2, 0), 2);
                write_gpr(cpu, RAX, 4, 0, v as u64);
            } else {
                let v = fl::sext(read_gpr(cpu, RAX, 4, 0), 4);
                (*cpu).gpr[RAX as usize] = v as u64;
            }
            return STEP_OK as i32;
        }
        if ins.opsize == 2 {
            let v = fl::msb(read_gpr(cpu, RAX, 2, 0), 2);
            write_gpr(cpu, RDX, 2, 0, if v != 0 { 0xffff } else { 0 });
        } else if ins.opsize == 4 {
            let v = fl::msb(read_gpr(cpu, RAX, 4, 0), 4);
            write_gpr(cpu, RDX, 4, 0, if v != 0 { 0xffff_ffff } else { 0 });
        } else {
            let v = fl::msb((*cpu).gpr[RAX as usize], 8);
            (*cpu).gpr[RDX as usize] = if v != 0 { !0u64 } else { 0 };
        }
        STEP_OK as i32
    }
}

/// Port of C `op_branch` (src/interp.c:868).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_branch(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let cftrap_on = CFTRAP_ON.load(Ordering::Relaxed) != 0;
        match ins.op as u32 {
            OP_JMP => {
                if ins.ops[0].kind as u32 == decode::OPK_IMM {
                    (*cpu).rip = ins.ops[0].imm;
                } else {
                    (*cpu).rip = read_op(cpu, insn, &ins.ops[0]);
                    if cftrap_on && (*cpu).rip.wrapping_sub(0x7ff8_4000_0000) < 0x1000_0000 {
                        cftrap(cpu, ins.rip, (*cpu).rip, c"jmp".as_ptr());
                    }
                }
                STEP_OK as i32
            }
            OP_JCC => {
                if fl::cc_eval(cpu, ins.cc as u32) != 0 {
                    (*cpu).rip = ins.ops[0].imm;
                }
                STEP_OK as i32
            }
            OP_JRCXZ => {
                let mut c = (*cpu).gpr[RCX as usize];
                if ins.addrsize == 4 {
                    c = c as u32 as u64;
                } else if ins.addrsize == 2 {
                    c = c as u16 as u64;
                }
                if c == 0 {
                    (*cpu).rip = ins.ops[0].imm;
                }
                STEP_OK as i32
            }
            OP_LOOP | OP_LOOPE | OP_LOOPNE => {
                let mut c: u64;
                if ins.addrsize == 4 {
                    c = ((*cpu).gpr[RCX as usize] as u32).wrapping_sub(1) as u64;
                    write_gpr(cpu, RCX, 4, 0, c);
                    c = c as u32 as u64;
                } else if ins.addrsize == 2 {
                    c = ((*cpu).gpr[RCX as usize] as u16).wrapping_sub(1) as u64;
                    write_gpr(cpu, RCX, 2, 0, c);
                } else {
                    c = (*cpu).gpr[RCX as usize].wrapping_sub(1);
                    (*cpu).gpr[RCX as usize] = c;
                }
                let zf = ((*cpu).rflags & ZF != 0) as i32;
                let mut branch = c != 0;
                if ins.op as u32 == OP_LOOPE {
                    branch = branch && zf != 0;
                } else if ins.op as u32 == OP_LOOPNE {
                    branch = branch && zf == 0;
                }
                if branch {
                    (*cpu).rip = ins.ops[0].imm;
                }
                STEP_OK as i32
            }
            OP_CALL => {
                let target;
                if ins.ops[0].kind as u32 == decode::OPK_IMM {
                    target = ins.ops[0].imm;
                } else {
                    target = read_op(cpu, insn, &ins.ops[0]);
                    if cftrap_on && target.wrapping_sub(0x7ff8_4000_0000) < 0x1000_0000 {
                        cftrap(cpu, ins.rip, target, c"call".as_ptr());
                    }
                }
                push_mode(
                    cpu,
                    if ins.opsize != 0 { ins.opsize as i32 } else { 8 },
                    (*cpu).rip,
                    ins.mode32 as i32,
                );
                (*cpu).rip = target;
                STEP_OK as i32
            }
            OP_RET => {
                let size = if ins.opsize != 0 { ins.opsize as i32 } else { 8 };
                let ret = pop_mode(cpu, size, ins.mode32 as i32);
                if ins.nops == 1 {
                    (*cpu).gpr[RSP as usize] = stack_wrap(
                        (*cpu).gpr[RSP as usize].wrapping_add(fl::trunc(ins.ops[0].imm, 2)),
                        ins.mode32 as i32,
                    );
                }
                (*cpu).rip = ret;
                STEP_OK as i32
            }
            OP_MOVSEG => {
                let sel = read_op(cpu, insn, &ins.ops[0]) as u16 as u32;
                let seg = ins.ops[1].imm as u32;
                let base = crate::syscall::ldt_base(sel);
                if base != 0 {
                    if seg == 4 {
                        (*cpu).fs_base = base;
                    } else if seg == 5 {
                        (*cpu).gs_base = base;
                    }
                }
                if seg < 6 {
                    (*cpu).seg_sel[seg as usize] = sel as u16;
                }
                if seg == 1 {
                    (*cpu).cs_sel = sel as u16;
                }
                STEP_OK as i32
            }
            OP_MOVFROMSEG => {
                let seg = ins.ops[1].imm as u32;
                let sel = if seg == SREG_CS {
                    (*cpu).cs_sel as u64
                } else if seg < 6 {
                    (*cpu).seg_sel[seg as usize] as u64
                } else {
                    0
                };
                write_op(cpu, insn, &ins.ops[0], sel);
                STEP_OK as i32
            }
            OP_JMPF | OP_CALLF => {
                let m32 = ins.mode32 as i32;
                let sz = if ins.opsize != 0 { ins.opsize as i32 } else { 4 };
                let ssz = if m32 != 0 { sz } else { 8 };
                let off: u64;
                let sel: u32;
                if ins.nops == 2 {
                    sel = ins.ops[0].imm as u16 as u32;
                    off = fl::trunc(ins.ops[1].imm, sz);
                } else {
                    let ea = ea(cpu, insn, &ins.ops[0]);
                    off = ld(ea, sz);
                    sel = ld(ea.wrapping_add(sz as u64), 2) as u32;
                }
                if ins.op as u32 == OP_CALLF {
                    push_mode(cpu, ssz, (*cpu).cs_sel as u64, m32);
                    push_mode(cpu, ssz, ins.rip.wrapping_add(ins.len as u64), m32);
                }
                far_transfer(cpu, sel, off)
            }
            OP_RETF => {
                let m32 = ins.mode32 as i32;
                let ssz = if m32 != 0 {
                    if ins.opsize != 0 { ins.opsize as i32 } else { 4 }
                } else {
                    8
                };
                let off = pop_mode(cpu, ssz, m32);
                let sel = pop_mode(cpu, ssz, m32) as u16 as u32;
                if ins.nops == 1 {
                    (*cpu).gpr[RSP as usize] =
                        stack_wrap((*cpu).gpr[RSP as usize].wrapping_add(fl::trunc(ins.ops[0].imm, 2)), m32);
                }
                far_transfer(cpu, sel, off)
            }
            OP_IRET => {
                let m32 = ins.mode32 as i32;
                let sz = if ins.opsize != 0 { ins.opsize as i32 } else { 8 };
                let sp = (*cpu).gpr[RSP as usize];
                let rip = ld(sp, sz);

                let cs = ld(sp.wrapping_add(sz as u64), sz) as u16 as u32;
                let flags = ld(sp.wrapping_add(sz as u64 * 2), sz);
                (*cpu).rflags = flags | 0x2;
                if m32 != 0 {
                    // 32-bit code returning to its own privilege level, which user code always does, pops EIP, CS and
                    // EFLAGS and no more; only 64-bit mode (wow64cpu's iretq) pops SS:RSP as well.  Wine's i386
                    // set_full_cpu_context stacks just those three under the new ESP, and five pops left ESP 0.
                    (*cpu).gpr[RSP as usize] = stack_wrap(sp.wrapping_add(sz as u64 * 3), m32);
                } else {
                    let newsp = ld(sp.wrapping_add(sz as u64 * 3), sz);
                    let ss = ld(sp.wrapping_add(sz as u64 * 4), sz) as u16 as u32;
                    (*cpu).gpr[RSP as usize] = stack_wrap(newsp, m32);
                    if ss != 0 {
                        (*cpu).seg_sel[SREG_SS as usize] = ss as u16;
                    }
                }
                if cs == 0 {
                    (*cpu).rip = if m32 != 0 { rip as u32 as u64 } else { rip };
                    return STEP_OK as i32;
                }
                far_transfer(cpu, cs, rip)
            }
            _ => unimpl(vm, cpu, insn, c"branch".as_ptr()),
        }
    }
}

/// Port of C `cs_is_32bit` (src/interp.c:1029).
fn cs_is_32bit(sel: u32) -> i32 {
    if crate::syscall::ldt_is_long(sel) != 0 {
        return 0;
    }
    (crate::syscall::ldt_is_big(sel) != 0) as i32
}

/// Port of C `far_transfer` (src/interp.c:1036).
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn far_transfer(cpu: *mut Cpu, sel: u32, off: u64) -> i32 {
    static MODELOG: AtomicI32 = AtomicI32::new(-1);
    let to32 = cs_is_32bit(sel);
    // SAFETY: the caller guarantees `cpu`.
    unsafe {
        (*cpu).cs_sel = sel as u16;
        (*cpu).seg_sel[SREG_CS as usize] = sel as u16;
        (*cpu).mode32 = to32 as u8;
        (*cpu).rip = if to32 != 0 { off as u32 as u64 } else { off };
        if MODELOG.load(Ordering::Relaxed) < 0 {
            MODELOG.store(
                crate::util::getenv(c"OCERZ_MODELOG").is_some() as i32,
                Ordering::Relaxed,
            );
        }
        if MODELOG.load(Ordering::Relaxed) != 0 {
            diag!(
                "ocerz: far transfer cs={} -> {} eip={}\n",
                Hx(sel as u64),
                if to32 != 0 { "i386" } else { "long" },
                Hx((*cpu).rip)
            );
        }
    }
    STEP_OK as i32
}

/// Port of C `get_al` (src/interp.c:1051).
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn get_al(cpu: *const Cpu) -> u8 {
    // SAFETY: the caller guarantees `cpu`.
    unsafe { (*cpu).gpr[RAX as usize] as u8 }
}

/// Port of C `get_ah` (src/interp.c:1052).
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn get_ah(cpu: *const Cpu) -> u8 {
    // SAFETY: the caller guarantees `cpu`.
    unsafe { ((*cpu).gpr[RAX as usize] >> 8) as u8 }
}

/// Port of C `get_ax` (src/interp.c:1053).
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn get_ax(cpu: *const Cpu) -> u16 {
    // SAFETY: the caller guarantees `cpu`.
    unsafe { (*cpu).gpr[RAX as usize] as u16 }
}

/// Port of C `set_al` (src/interp.c:1054).
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn set_al(cpu: *mut Cpu, v: u8) {
    // SAFETY: forwarded contract.
    unsafe { write_gpr(cpu, RAX, 1, 0, v as u64) }
}

/// Port of C `set_ah` (src/interp.c:1055).
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn set_ah(cpu: *mut Cpu, v: u8) {
    // SAFETY: forwarded contract.
    unsafe { write_gpr(cpu, RAX, 1, 1, v as u64) }
}

/// Port of C `set_ax` (src/interp.c:1056).
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn set_ax(cpu: *mut Cpu, v: u16) {
    // SAFETY: forwarded contract.
    unsafe { write_gpr(cpu, RAX, 2, 0, v as u64) }
}

/// Port of C `i386_trap` (src/interp.c:1058).
///
/// # Safety
///
/// `cpu` and `insn` must be valid.
unsafe fn i386_trap(cpu: *mut Cpu, insn: *const X86Insn, msg: &str) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let next = (*cpu).rip;
        (*cpu).rip = (*insn).rip;
        if crate::syscall::ocerz_signal_deliver(cpu, crate::syscall::SIGTRAP as i32, (*insn).rip, 0, 0) != 0 {
            return STEP_REDIRECT as i32;
        }
        (*cpu).rip = next;
        trap_fatal(insn, msg)
    }
}

/// Port of C `op_pusha` (src/interp.c:1068).
///
/// # Safety
///
/// `cpu` and `insn` must be valid.
unsafe fn op_pusha(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    const ORDER: [u32; 8] = [RAX, RCX, RDX, RBX, RSP, RBP, RSI, RDI];
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let size = if ins.opsize != 0 { ins.opsize as i32 } else { 4 };
        let saved_sp = (*cpu).gpr[RSP as usize];
        for &r in &ORDER {
            let v = if r == RSP { saved_sp } else { (*cpu).gpr[r as usize] };
            push_mode(cpu, size, v, ins.mode32 as i32);
        }
    }
    STEP_OK as i32
}

/// Port of C `op_popa` (src/interp.c:1083).
///
/// # Safety
///
/// `cpu` and `insn` must be valid.
unsafe fn op_popa(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    const ORDER: [u32; 8] = [RDI, RSI, RBP, RSP, RBX, RDX, RCX, RAX];
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let size = if ins.opsize != 0 { ins.opsize as i32 } else { 4 };
        for &r in &ORDER {
            let v = pop_mode(cpu, size, ins.mode32 as i32);
            if r == RSP {
                continue;
            }
            write_gpr(cpu, r, size, 0, v);
        }
    }
    STEP_OK as i32
}

/// Port of C `op_i386` (src/interp.c:1099).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_i386(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        match ins.op as u32 {
            OP_PUSHA => op_pusha(cpu, insn),
            OP_POPA => op_popa(cpu, insn),

            OP_PUSHSEG => {
                let seg = ins.ops[0].imm as u32;
                let size = if ins.opsize != 0 { ins.opsize as i32 } else { 4 };
                let v = if seg < 6 {
                    (*cpu).seg_sel[seg as usize] as u64
                } else {
                    0
                };
                push_mode(cpu, size, v, ins.mode32 as i32);
                STEP_OK as i32
            }
            OP_POPSEG => {
                let seg = ins.ops[0].imm as u32;
                let size = if ins.opsize != 0 { ins.opsize as i32 } else { 4 };
                let sel = pop_mode(cpu, size, ins.mode32 as i32) as u16 as u32;
                if seg < 6 {
                    (*cpu).seg_sel[seg as usize] = sel as u16;
                }
                let base = crate::syscall::ldt_base(sel);
                if base != 0 {
                    if seg == SREG_FS {
                        (*cpu).fs_base = base;
                    } else if seg == SREG_GS {
                        (*cpu).gs_base = base;
                    }
                }
                STEP_OK as i32
            }

            OP_DAA => {
                let old_al = get_al(cpu);
                let old_cf = (*cpu).rflags & CF != 0;
                let mut al = old_al;
                let carry;
                fl::flag_assign(cpu, CF, 0);
                if (al & 0x0f) > 9 || (*cpu).rflags & AF != 0 {
                    let t = al as u32 + 6;
                    al = t as u8;
                    carry = old_cf || t > 0xff;
                    fl::flag_assign(cpu, AF, 1);
                } else {
                    carry = false;
                    fl::flag_assign(cpu, AF, 0);
                }
                fl::flag_assign(cpu, CF, carry as i32);
                if old_al > 0x99 || old_cf {
                    al = al.wrapping_add(0x60);
                    fl::flag_assign(cpu, CF, 1);
                } else {
                    fl::flag_assign(cpu, CF, 0);
                }
                set_al(cpu, al);
                fl::flags_szp(cpu, 1, al as u64);
                STEP_OK as i32
            }

            OP_DAS => {
                let old_al = get_al(cpu);
                let old_cf = (*cpu).rflags & CF != 0;
                let mut al = old_al;
                fl::flag_assign(cpu, CF, 0);
                if (al & 0x0f) > 9 || (*cpu).rflags & AF != 0 {
                    let borrow = al < 6;
                    al = al.wrapping_sub(6);
                    fl::flag_assign(cpu, CF, (old_cf || borrow) as i32);
                    fl::flag_assign(cpu, AF, 1);
                } else {
                    fl::flag_assign(cpu, AF, 0);
                }
                if old_al > 0x99 || old_cf {
                    al = al.wrapping_sub(0x60);
                    fl::flag_assign(cpu, CF, 1);
                }
                set_al(cpu, al);
                fl::flags_szp(cpu, 1, al as u64);
                STEP_OK as i32
            }

            OP_AAA => {
                if (get_al(cpu) & 0x0f) > 9 || (*cpu).rflags & AF != 0 {
                    set_ax(cpu, get_ax(cpu).wrapping_add(0x106));
                    fl::flag_assign(cpu, AF, 1);
                    fl::flag_assign(cpu, CF, 1);
                } else {
                    fl::flag_assign(cpu, AF, 0);
                    fl::flag_assign(cpu, CF, 0);
                }
                set_al(cpu, get_al(cpu) & 0x0f);
                STEP_OK as i32
            }

            OP_AAS => {
                if (get_al(cpu) & 0x0f) > 9 || (*cpu).rflags & AF != 0 {
                    set_ax(cpu, get_ax(cpu).wrapping_sub(6));
                    set_ah(cpu, get_ah(cpu).wrapping_sub(1));
                    fl::flag_assign(cpu, AF, 1);
                    fl::flag_assign(cpu, CF, 1);
                } else {
                    fl::flag_assign(cpu, AF, 0);
                    fl::flag_assign(cpu, CF, 0);
                }
                set_al(cpu, get_al(cpu) & 0x0f);
                STEP_OK as i32
            }

            OP_AAM => {
                let base = (ins.ops[0].imm & 0xff) as u32;
                if base == 0 {
                    return div_trap(cpu, insn, crate::syscall::FPE_INTDIV as i32, "AAM with base 0");
                }
                let al = get_al(cpu) as u32;
                set_ah(cpu, (al / base) as u8);
                set_al(cpu, (al % base) as u8);
                fl::flags_szp(cpu, 1, get_al(cpu) as u64);
                STEP_OK as i32
            }

            OP_AAD => {
                let base = (ins.ops[0].imm & 0xff) as u32;
                let al = (get_al(cpu) as u32).wrapping_add((get_ah(cpu) as u32).wrapping_mul(base)) as u8;
                set_ax(cpu, al as u16);
                fl::flags_szp(cpu, 1, al as u64);
                STEP_OK as i32
            }

            OP_SALC => {
                set_al(cpu, if (*cpu).rflags & CF != 0 { 0xff } else { 0x00 });
                STEP_OK as i32
            }

            OP_BOUND => {
                let size = if ins.opsize != 0 { ins.opsize as i32 } else { 4 };
                let ea = ea(cpu, insn, &ins.ops[1]);
                let idx = fl::sext(read_op(cpu, insn, &ins.ops[0]), size);
                let lo = fl::sext(ld(ea, size), size);
                let hi = fl::sext(ld(ea.wrapping_add(size as u64), size), size);
                if idx < lo || idx > hi {
                    return i386_trap(cpu, insn, "BOUND range exceeded (#BR)");
                }
                STEP_OK as i32
            }

            OP_INTO => {
                if (*cpu).rflags & OF != 0 {
                    return i386_trap(cpu, insn, "INTO with OF set (#OF)");
                }
                STEP_OK as i32
            }

            OP_LES | OP_LDS => {
                let size = if ins.opsize != 0 { ins.opsize as i32 } else { 4 };
                let ea = ea(cpu, insn, &ins.ops[1]);
                let off = ld(ea, size);
                let sel = ld(ea.wrapping_add(size as u64), 2) as u32;
                let seg = if ins.op as u32 == OP_LES { SREG_ES } else { SREG_DS };
                write_gpr(cpu, ins.ops[0].reg as u32, size, 0, off);
                (*cpu).seg_sel[seg as usize] = sel as u16;
                STEP_OK as i32
            }

            _ => unimpl(vm, cpu, insn, c"i386-only".as_ptr()),
        }
    }
}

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

/// A 16-byte compare-exchange at a 16-byte aligned host address, sequentially consistent.
///
/// On failure `*expected` receives the value found.  Returns whether the exchange happened.
///
/// # Safety
///
/// `p` must be a valid, 16-byte aligned host address.
#[cfg(target_arch = "aarch64")]
unsafe fn cas128(p: *mut u128, expected: &mut u128, desired: u128) -> bool {
    let (elo, ehi) = (*expected as u64, (*expected >> 64) as u64);
    let (dlo, dhi) = (desired as u64, (desired >> 64) as u64);
    let (olo, ohi, ok): (u64, u64, u64);
    // SAFETY: `ldaxp`/`stlxp` on a 16-byte aligned valid address is the exclusive pair clang emits for a
    // seq_cst 128-bit compare-exchange.
    unsafe {
        core::arch::asm!(
            "2:",
            "ldaxp {olo}, {ohi}, [{p}]",
            "cmp {olo}, {elo}",
            "ccmp {ohi}, {ehi}, #0, eq",
            "b.ne 3f",
            "stlxp {st:w}, {dlo}, {dhi}, [{p}]",
            "cbnz {st:w}, 2b",
            "mov {ok}, #1",
            "b 4f",
            "3:",
            "clrex",
            "mov {ok}, #0",
            "4:",
            p = in(reg) p,
            elo = in(reg) elo,
            ehi = in(reg) ehi,
            dlo = in(reg) dlo,
            dhi = in(reg) dhi,
            olo = out(reg) olo,
            ohi = out(reg) ohi,
            st = out(reg) _,
            ok = out(reg) ok,
            options(nostack),
        );
    }
    *expected = ((ohi as u128) << 64) | olo as u128;
    ok != 0
}

/// Fallback for hosts without the exclusive pair (the interpreter is only ever run on arm64).
///
/// # Safety
///
/// `p` must be a valid host address.
#[cfg(not(target_arch = "aarch64"))]
unsafe fn cas128(p: *mut u128, expected: &mut u128, desired: u128) -> bool {
    // SAFETY: valid per the contract; not atomic on this host.
    unsafe {
        let cur = core::ptr::read(p);
        if cur == *expected {
            core::ptr::write(p, desired);
            true
        } else {
            *expected = cur;
            false
        }
    }
}

/// Port of C `op_atomic` (src/interp.c:1264).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_atomic(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insn;
        let mem = ins.ops[0].kind as u32 == OPK_MEM;
        match ins.op as u32 {
            OP_XADD => {
                let size = ins.ops[0].size as i32;
                let src = read_op(cpu, insn, &ins.ops[1]);
                if mem {
                    let addr = ea(cpu, insn, &ins.ops[0]);
                    let dst = atomic_fetch_add(addr, size, src);
                    let sum = dst.wrapping_add(src);
                    fl::flags_add(cpu, size, dst, src, 0, sum);
                    write_op(cpu, insn, &ins.ops[1], dst);
                    return STEP_OK as i32;
                }
                let dst = read_op(cpu, insn, &ins.ops[0]);
                let sum = dst.wrapping_add(src);
                fl::flags_add(cpu, size, dst, src, 0, sum);
                write_op(cpu, insn, &ins.ops[1], dst);
                write_op(cpu, insn, &ins.ops[0], sum);
                STEP_OK as i32
            }
            OP_CMPXCHG => {
                let size = ins.ops[0].size as i32;
                let acc = read_acc(cpu, size);
                if mem {
                    let addr = ea(cpu, insn, &ins.ops[0]);
                    let src = read_op(cpu, insn, &ins.ops[1]);
                    let mut seen = acc;
                    let ok = atomic_cmpxchg(addr, size, &mut seen, src);
                    fl::flags_sub(cpu, size, seen, acc, 0, seen.wrapping_sub(acc));
                    write_acc(cpu, size, if ok != 0 { acc } else { seen });
                    return STEP_OK as i32;
                }
                let d = read_op(cpu, insn, &ins.ops[0]);
                fl::flags_sub(cpu, size, d, acc, 0, d.wrapping_sub(acc));
                if fl::trunc(acc, size) == fl::trunc(d, size) {
                    let src = read_op(cpu, insn, &ins.ops[1]);
                    write_op(cpu, insn, &ins.ops[0], src);
                    write_acc(cpu, size, acc);
                } else {
                    write_acc(cpu, size, d);
                }
                STEP_OK as i32
            }
            OP_CMPXCHGXB => {
                let addr = ea(cpu, insn, &ins.ops[0]);
                let g = &mut (*cpu).gpr;
                if ins.opsize == 8 {
                    let expected = ((g[RDX as usize] as u32 as u64) << 32) | g[RAX as usize] as u32 as u64;
                    let store = ((g[RCX as usize] as u32 as u64) << 32) | g[RBX as usize] as u32 as u64;
                    let mut seen = expected;
                    let ok = atomic_cmpxchg(addr, 8, &mut seen, store);
                    if ok != 0 {
                        fl::flag_assign(cpu, ZF, 1);
                    } else {
                        write_gpr(cpu, RAX, 4, 0, seen as u32 as u64);
                        write_gpr(cpu, RDX, 4, 0, (seen >> 32) as u32 as u64);
                        fl::flag_assign(cpu, ZF, 0);
                    }
                } else {
                    static ONCE16: AtomicI32 = AtomicI32::new(0);
                    if (addr & 15) != 0 && crate::util::getenv(c"OCERZ_CASLOG").is_some() {
                        diag!("ocerz: CMPXCHG16B MISALIGNED addr={} rip={}\n", Hx(addr), Hx(ins.rip));
                        if ONCE16.load(Ordering::Relaxed) == 0 {
                            ONCE16.store(1, Ordering::Relaxed);
                            let g = &(*cpu).gpr;
                            diag!(
                                "ocerz: CAS16DUMP rax={} rdx={} rbx={} rcx={} r9={} r10={} r11={} rsi={} rsp={} rbp={}\n",
                                Hx(g[RAX as usize]),
                                Hx(g[RDX as usize]),
                                Hx(g[RBX as usize]),
                                Hx(g[RCX as usize]),
                                Hx(g[R9 as usize]),
                                Hx(g[R10 as usize]),
                                Hx(g[R11 as usize]),
                                Hx(g[RSI as usize]),
                                Hx(g[RSP as usize]),
                                Hx(g[RBP as usize])
                            );
                            let base = addr & !15u64;
                            for i in 0..=4u64 {
                                let a = base.wrapping_add(i * 8);
                                if crate::mem::ocerz_addr_committed(a) == 1 {
                                    diag!("  mem[{}]={}\n", Hx(a), Hx(ld(a, 8)));
                                } else {
                                    diag!("  mem[{}]=<unc>\n", Hx(a));
                                }
                            }
                            let mut fp = g[RBP as usize];
                            diag!("  bt:");
                            let mut d = 0;
                            while d < 16 && fp > 0x3_0000_0000 {
                                if crate::mem::ocerz_addr_committed(fp.wrapping_add(8)) != 1 {
                                    break;
                                }
                                diag!(" {}", Hx(ld(fp.wrapping_add(8), 8)));
                                if crate::mem::ocerz_addr_committed(fp) != 1 {
                                    break;
                                }
                                let nf = ld(fp, 8);
                                if nf <= fp {
                                    break;
                                }
                                fp = nf;
                                d += 1;
                            }
                            diag!("\n");
                        }
                    }
                    let g = &mut (*cpu).gpr;
                    let expected = ((g[RDX as usize] as u128) << 64) | g[RAX as usize] as u128;
                    let store = ((g[RCX as usize] as u128) << 64) | g[RBX as usize] as u128;
                    let mut e = expected;
                    let ok = cas128(ocerz_g2h(addr) as *mut u128, &mut e, store);
                    if ok {
                        if WATCH_ADDR.load(Ordering::Relaxed) != 0
                            && WATCH_ADDR.load(Ordering::Relaxed).wrapping_sub(addr) < 16
                        {
                            watch_hit(addr, 16, store as u64, (store >> 64) as u64);
                        }
                        fl::flag_assign(cpu, ZF, 1);
                    } else {
                        (*cpu).gpr[RAX as usize] = e as u64;
                        (*cpu).gpr[RDX as usize] = (e >> 64) as u64;
                        fl::flag_assign(cpu, ZF, 0);
                    }
                }
                STEP_OK as i32
            }
            _ => unimpl(vm, cpu, insn, c"atomic".as_ptr()),
        }
    }
}

/// Port of C `op_flagctl` (src/interp.c:1375).
///
/// # Safety
///
/// Pointer arguments must be valid.
unsafe fn op_flagctl(vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        match (*insn).op as u32 {
            OP_CLC => fl::flag_assign(cpu, CF, 0),
            OP_STC => fl::flag_assign(cpu, CF, 1),
            OP_CMC => (*cpu).rflags ^= CF,
            OP_CLD => fl::flag_assign(cpu, DF, 0),
            OP_STD => fl::flag_assign(cpu, DF, 1),
            _ => return unimpl(vm, cpu, insn, c"flagctl".as_ptr()),
        }
    }
    STEP_OK as i32
}

/// Port of C `ocerz_exc_read_cfstr` (src/interp.c:1399): the printable text of the CFString-like object in `slot`.
fn exc_read_cfstr(slot: u64, cap: usize) -> Option<Vec<u8>> {
    if !readable(slot) {
        return None;
    }
    let obj = ld(slot, 8);
    if obj == 0 || (obj & 7) != 0 || !readable(obj.wrapping_add(0x18)) {
        return None;
    }
    let cstr = ld(obj.wrapping_add(0x10), 8);
    let len = ld(obj.wrapping_add(0x18), 8);
    if cstr != 0 && len != 0 && len < cap as u64 && readable(cstr) && readable(cstr.wrapping_add(len)) {
        let mut out = Vec::new();
        let mut i = 0;
        while i < len {
            let c = ld(cstr.wrapping_add(i), 1);
            if !(0x20..=0x7e).contains(&c) {
                break;
            }
            out.push(c as u8);
            i += 1;
        }
        if i == len {
            return Some(out);
        }
    }
    if readable(obj.wrapping_add(0x11)) {
        let ilen = ld(obj.wrapping_add(0x10), 1);
        if ilen != 0 && ilen < cap as u64 && readable(obj.wrapping_add(0x11).wrapping_add(ilen)) {
            let mut out = Vec::new();
            let mut i = 0;
            while i < ilen {
                let c = ld(obj.wrapping_add(0x11).wrapping_add(i), 1);
                if !(0x20..=0x7e).contains(&c) {
                    break;
                }
                out.push(c as u8);
                i += 1;
            }
            if i == ilen {
                return Some(out);
            }
        }
    }
    None
}

/// Parses a comma-separated list of up to 8 numbers with `strtoull(.., 0)`, as the trap knobs do.
fn parse_trap_list(name: &core::ffi::CStr, out: &mut [u64; 8]) -> usize {
    let mut n = 0;
    let Some(v) = crate::util::getenv(name) else {
        return 0;
    };
    let mut e = v.as_ptr();
    // SAFETY: `e` walks the NUL-terminated environment string; strtoull and strchr stay inside it.
    unsafe {
        while *e != 0 && n < 8 {
            out[n] = libc::strtoull(e, core::ptr::null_mut(), 0);
            n += 1;
            e = libc::strchr(e, 44);
            if e.is_null() {
                break;
            }
            e = e.add(1);
        }
    }
    n
}

/// C `static uint64_t rtr[8]` and friends of the OCERZ_REGTRAP block in `ocerz_interp_step`.
static RTR: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static NRTR: AtomicI32 = AtomicI32::new(-1);
static RTR_LEFT: AtomicI64 = AtomicI64::new(-1);
/// C `static uint64_t traps[8]` of the OCERZ_RIPTRAP block.
static TRAPS: [AtomicU64; 8] = [const { AtomicU64::new(0) }; 8];
static NTRAPS: AtomicI32 = AtomicI32::new(-1);
static EXCLOG: AtomicI32 = AtomicI32::new(-1);
static STEPLOG: AtomicI32 = AtomicI32::new(-1);
static TRAPLOG: AtomicI32 = AtomicI32::new(-1);
static UNUSED_PTR: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());

/// The OCERZ_EXCLOG hooks: trap `__cxa_throw` and `_objc_exception_throw` and print what is thrown.
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn exclog_hooks(cpu: *mut Cpu) {
    // SAFETY: the caller guarantees `cpu`.
    unsafe {
        if EXCLOG.load(Ordering::Relaxed) < 0 {
            let on = crate::util::getenv(c"OCERZ_EXCLOG").is_some();
            EXCLOG.store(on as i32, Ordering::Relaxed);
            if on {
                let t = crate::dyld::dyld_resolve_guest_sym(c"_objc_exception_throw".as_ptr());
                crate::vm::EXC_TRAP_RIP.store(t, Ordering::Relaxed);
                let c = crate::dyld::dyld_resolve_guest_sym(c"___cxa_throw".as_ptr());
                crate::vm::CXA_THROW_RIP.store(c, Ordering::Relaxed);
                diag!("ocerz: EXCLOG _objc_exception_throw={} ___cxa_throw={}\n", Hx(t), Hx(c));
            }
        }
        let exclog = EXCLOG.load(Ordering::Relaxed) != 0;
        let cxa = crate::vm::CXA_THROW_RIP.load(Ordering::Relaxed);
        let rip = (*cpu).rip;
        if exclog && cxa != 0 && rip == cxa {
            let obj = (*cpu).gpr[7];
            let tinfo = (*cpu).gpr[6];
            let mut tn: Vec<u8> = Vec::new();
            if readable(tinfo.wrapping_add(8)) {
                let np = ld(tinfo.wrapping_add(8), 8);
                let mut k = 0u64;
                while k < 199 && readable(np.wrapping_add(k)) {
                    let c = ld(np.wrapping_add(k), 1);
                    if c == 0 {
                        break;
                    }
                    tn.push(c as u8);
                    k += 1;
                }
            }
            let sp = (*cpu).gpr[4];
            let mut fp = (*cpu).gpr[5];
            diag!(
                "ocerz: CXATHROW[{}] obj={} type=\"{}\" ret={} chain:",
                libc::getpid(),
                Hx(obj),
                Raw(&tn),
                Hx(if readable(sp) { ld(sp, 8) } else { 0 })
            );
            let mut d = 0;
            while d < 10 && fp > 0x1000 && readable(fp.wrapping_add(8)) {
                diag!(" {}", Hx(ld(fp.wrapping_add(8), 8)));
                let nf = if readable(fp) { ld(fp, 8) } else { 0 };
                if nf <= fp {
                    break;
                }
                fp = nf;
                d += 1;
            }
            diag!(" obj-words:");
            for w in 0..4u64 {
                diag!(" {}", Hx(ld8_or0(obj.wrapping_add(8 * w))));
            }
            diag!("\n");
            let nsexc = if readable(obj) { ld(obj, 8) } else { 0 };
            if nsexc != 0 && readable(nsexc.wrapping_add(16)) {
                let nm = exc_read_cfstr(nsexc.wrapping_add(8), 192);
                let reason = ld(nsexc.wrapping_add(16), 8);
                diag!(
                    "ocerz: CXATHROW-NS[{}] nsexc={} name={} reason_obj={}\n",
                    libc::getpid(),
                    Hx(nsexc),
                    match &nm {
                        Some(n) => Cow::Owned(String::from_utf8_lossy(n).into_owned()),
                        None => Cow::Borrowed("?"),
                    },
                    Hx(reason)
                );
                let mut tg = [reason, 0, 0, 0, 0];
                let mut nt = 1;
                let mut w = 1u64;
                while w < 5 && nt < 5 {
                    let q = ld8_or0(reason.wrapping_add(8 * w));
                    if q > 0x1000 && readable(q) {
                        tg[nt] = q;
                        nt += 1;
                    }
                    w += 1;
                }
                for &t in &tg[..nt] {
                    diag!("ocerz: CXATHROW-HEX[{}] {}:", libc::getpid(), Hx(t));
                    let mut k = 0u64;
                    while k < 160 && readable(t.wrapping_add(k)) {
                        diag!("{:02x}", ld(t.wrapping_add(k), 1) as u32);
                        k += 1;
                    }
                    diag!("\n");
                }
            }
        }
        let exc_rip = crate::vm::EXC_TRAP_RIP.load(Ordering::Relaxed);
        if exclog && exc_rip != 0 && rip == exc_rip {
            let exc = (*cpu).gpr[7];
            let nm = exc_read_cfstr(exc.wrapping_add(8), 192);
            let rs = exc_read_cfstr(exc.wrapping_add(16), 384);
            diag!(
                "ocerz: EXCTHROW exc={} name={} reason={}\n",
                Hx(exc),
                match &nm {
                    Some(n) => Cow::Owned(String::from_utf8_lossy(n).into_owned()),
                    None => Cow::Borrowed("<unreadable>"),
                },
                match &rs {
                    Some(n) => Cow::Owned(String::from_utf8_lossy(n).into_owned()),
                    None => Cow::Borrowed("<unreadable>"),
                }
            );
            if nm.is_none() || rs.is_none() {
                for w in 0..3u64 {
                    let slot = exc.wrapping_add(8).wrapping_add(w * 8);
                    if !readable(slot) {
                        continue;
                    }
                    let o = ld(slot, 8);
                    diag!("ocerz: EXCTHROW   ivar+{}={}", 8 + w * 8, Hx(o));
                    if o != 0 && (o & 7) == 0 && readable(o.wrapping_add(0x20)) {
                        for q in 0..4u64 {
                            diag!(" [{}]={}", q * 8, Hx(ld(o.wrapping_add(q * 8), 8)));
                        }
                    }
                    diag!("\n");
                }
            }
        }
    }
}

/// The OCERZ_REGTRAP block of `ocerz_interp_step`.
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn regtrap(cpu: *mut Cpu) {
    // SAFETY: the caller guarantees `cpu`.
    unsafe {
        if NRTR.load(Ordering::Relaxed) < 0 {
            let mx = crate::util::getenv(c"OCERZ_REGTRAP_MAX");
            RTR_LEFT.store(
                match mx {
                    Some(m) => libc::strtol(m.as_ptr(), core::ptr::null_mut(), 0) as i64,
                    None => -1,
                },
                Ordering::Relaxed,
            );
            let mut tmp = [0u64; 8];
            let n = parse_trap_list(c"OCERZ_REGTRAP", &mut tmp);
            for (i, v) in tmp.iter().enumerate() {
                RTR[i].store(*v, Ordering::Relaxed);
            }
            NRTR.store(n as i32, Ordering::Relaxed);
        }
        let nrtr = NRTR.load(Ordering::Relaxed);
        let mut ti = 0;
        while ti < nrtr && RTR_LEFT.load(Ordering::Relaxed) != 0 {
            let t = RTR[ti as usize].load(Ordering::Relaxed);
            if t != 0 && (*cpu).rip == t {
                let left = RTR_LEFT.load(Ordering::Relaxed);
                if left > 0 {
                    RTR_LEFT.store(left - 1, Ordering::Relaxed);
                }
                diag!(
                    "ocerz: REGTRAP[{}] rip={} ret-chain: {}",
                    libc::getpid(),
                    Hx((*cpu).rip),
                    Hx(ld8_or0((*cpu).gpr[RSP as usize]))
                );
                let mut fp = (*cpu).gpr[RBP as usize];
                let mut d = 0;
                while d < 40 && fp >= 0x10000 && readable(fp) && readable(fp.wrapping_add(8)) {
                    diag!(" {}", Hx(ld(fp.wrapping_add(8), 8)));
                    let nf = ld(fp, 8);
                    if nf <= fp {
                        break;
                    }
                    fp = nf;
                    d += 1;
                }
                diag!("\n");
                crate::cpu::cpu_dump(cpu, __stderrp);
                if crate::util::getenv(c"OCERZ_REGTRAP_DEREF").is_some() {
                    const RN: [&str; 16] = [
                        "rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13",
                        "r14", "r15",
                    ];
                    for g in 0..16 {
                        let base = (*cpu).gpr[g];
                        if base < 0x1000 || !readable(base) {
                            continue;
                        }
                        diag!("  [{}={}]", RN[g], Hx(base));
                        let mut o = -0x20i64;
                        while o < 0x40 {
                            let at = base.wrapping_add(o as u64);
                            if o == 0 {
                                diag!(" |");
                            }
                            if readable(at) {
                                diag!(" {:+}:{:016x}", o, ld(at, 8));
                            }
                            o += 8;
                        }
                        diag!("\n");
                    }
                }
                break;
            }
            ti += 1;
        }
    }
}

/// The OCERZ_RIPTRAP block of `ocerz_interp_step`.
///
/// # Safety
///
/// `cpu` and `vm` must be valid.
unsafe fn riptrap(vm: *mut Vm, cpu: *mut Cpu) {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        if NTRAPS.load(Ordering::Relaxed) < 0 {
            let mut tmp = [0u64; 8];
            let n = parse_trap_list(c"OCERZ_RIPTRAP", &mut tmp);
            for (i, v) in tmp.iter().enumerate() {
                TRAPS[i].store(*v, Ordering::Relaxed);
            }
            NTRAPS.store(n as i32, Ordering::Relaxed);
        }
        let ntraps = NTRAPS.load(Ordering::Relaxed);
        let mut traphit = false;
        for ti in 0..ntraps {
            let t = TRAPS[ti as usize].load(Ordering::Relaxed);
            if t != 0 && (*cpu).rip == t {
                traphit = true;
                break;
            }
        }
        if !traphit {
            return;
        }
        let g = &(*cpu).gpr;
        let tid = ld8_or0((*cpu).gs_base.wrapping_add(0x18));
        let mut c = 0u64;
        if let Some(mb) = crate::util::getenv(c"OCERZ_MACDRVDUMP") {
            let base = libc::strtoull(mb.as_ptr(), core::ptr::null_mut(), 0);
            let slot = base.wrapping_add(0x560f0);
            if readable(slot) {
                let ctrl = ld(slot, 8);
                if ctrl != 0 && readable(ctrl.wrapping_add(0x10)) {
                    let arr = ld(ctrl.wrapping_add(0x10), 8);
                    if arr != 0 && readable(arr.wrapping_add(0x20)) {
                        c = ld(arr.wrapping_add(0x20), 8) >> 32;
                    }
                }
            }
        }
        let rbp = g[RBP as usize];
        let rdi = g[RDI as usize];
        let rax = g[RAX as usize];
        let f = ld8_or0(rbp.wrapping_sub(0x58));
        let blk = if f != 0 && readable(f.wrapping_add(0x28)) {
            ld(f.wrapping_add(0x28), 8)
        } else {
            0
        };
        let b = ld8_or0(rdi.wrapping_add(0x28));
        let inv = if b != 0 && readable(b.wrapping_add(0x10)) {
            ld(b.wrapping_add(0x10), 8)
        } else {
            0
        };
        diag!(
            "ocerz: RIPTRAP rip={} tid={} acnt={} fwd2={} blk={} c20={} c28={} inv={} dst={} dstv={} rdi={} r13={} byref={} user={} rsi={} rdx={} rax={} rbx={} rsp={} ret0={} ic={}\n",
            Hx((*cpu).rip),
            Hx(tid),
            Hx(c),
            Hx(f),
            Hx(blk),
            Hx(ld8_or0(rdi.wrapping_add(0x20))),
            Hx(ld8_or0(rdi.wrapping_add(0x28))),
            Hx(inv),
            Hx(rax),
            Hx(if readable(rax.wrapping_add(0x18)) {
                ld(rax.wrapping_add(0x18), 1)
            } else {
                0xff
            }),
            Hx(rdi),
            Hx(g[R13 as usize]),
            Hx(ld8_or0(rdi.wrapping_add(0x38))),
            Hx(ld8_or0(rdi.wrapping_add(0x30))),
            Hx(g[RSI as usize]),
            Hx(g[RDX as usize]),
            Hx(rax),
            Hx(g[RBX as usize]),
            Hx(g[RSP as usize]),
            Hx(ld(g[RSP as usize], 8)),
            Hx((*vm).insn_count)
        );
    }
}

/// The report `ocerz_interp_step` prints when the bytes at rip do not decode.
///
/// # Safety
///
/// `cpu` must be valid.
unsafe fn decode_failure(cpu: *mut Cpu, rc: i32) {
    // SAFETY: the caller guarantees `cpu`.
    unsafe {
        let rip = (*cpu).rip;
        diag!(
            "ocerz: fatal: decode failed ({}, {} mode) at rip={}\n  bytes: ",
            rc,
            if (*cpu).mode32 != 0 { "i386" } else { "long" },
            Hx(rip)
        );
        dump_raw_bytes(rip, 15);
        let rsp = (*cpu).gpr[RSP as usize];
        diag!(
            "\n  [rsp]={} [rsp+8]={} rbp-ret={}\n",
            Hx(ld(rsp, 8)),
            Hx(ld(rsp.wrapping_add(8), 8)),
            Hx(ld((*cpu).gpr[RBP as usize].wrapping_add(8), 8))
        );
        let mut base = 0u64;
        let mod_ = crate::dyld::dyld_name_for_addr(rip, &mut base);
        diag!(
            "  rip committed={} prot={} module={}+{}\n",
            crate::mem::ocerz_addr_committed(rip),
            crate::mem::ocerz_addr_prot(rip),
            if mod_.is_null() {
                Cow::Borrowed("(none)")
            } else {
                cstr_lossy(mod_)
            },
            if mod_.is_null() { 0 } else { rip.wrapping_sub(base) }.pipe_hx()
        );
        let mut h = [0u64; 16];
        let nh = crate::vm::vm_riphist(h.as_mut_ptr(), 16);
        diag!("  guest riphist:");
        for v in &h[..nh as usize] {
            diag!(" {}", Hx(*v));
        }
        diag!("\n");
        let dreg = match crate::util::getenv(c"OCERZ_FAULTDUMP") {
            Some(s) => libc::atoi(s.as_ptr()) as i64,
            None => -1,
        };
        if (0..16).contains(&dreg) {
            let base = (*cpu).gpr[dreg as usize] & !0x7u64;
            diag!("  FAULTDUMP r{}={}:", dreg, Hx((*cpu).gpr[dreg as usize]));
            for i in 0..32u64 {
                let a = base.wrapping_add(i * 8);
                if (i & 3) == 0 {
                    diag!("\n    {}:", Hx(a));
                }
                if readable(a) && readable(a.wrapping_add(7)) {
                    diag!(" {:016x}", ld(a, 8));
                } else {
                    diag!(" ????????????????");
                }
            }
            diag!("\n");
        }
        diag!(
            "  signals: usr1 rcvd={} delivered={}  usr2 rcvd={}  in_handler={}  cpu#{}\n",
            (*cpu).sig_host_rcvd[libc::SIGUSR1 as usize],
            (*cpu).sig_delivered[libc::SIGUSR1 as usize],
            (*cpu).sig_host_rcvd[libc::SIGUSR2 as usize],
            (*cpu).in_sighandler,
            (*cpu).cpu_number as u32
        );
        if !(*cpu).btrace.is_null() {
            let bn = (*cpu).btrace_n;
            let m = (1u32 << 16) - 1;
            diag!("  BTRACE n={}:", bn);
            let mut k = 1u32;
            while k <= 96 && k <= bn {
                diag!(" {}", Hx(*(*cpu).btrace.add((bn.wrapping_sub(k) & m) as usize)));
                k += 1;
            }
            diag!("\n");
        }
        if crate::util::getenv(c"OCERZ_V8DUMP").is_some() {
            let r13 = (*cpu).gpr[13];
            let r12 = (*cpu).gpr[12];
            let tp = ld8_or0(r13.wrapping_add(0x4c40));
            diag!("  V8DUMP [r13+0x4c40]={}", Hx(tp));
            for i in 0..24u64 {
                let a = tp.wrapping_add(i * 8);
                if (i & 3) == 0 {
                    diag!("\n    table[{:2}]:", i);
                }
                if tp != 0 && readable(a) && readable(a.wrapping_add(7)) {
                    diag!(" {:016x}", ld(a, 8));
                } else {
                    diag!(" ????????????????");
                }
            }
            diag!("\n  V8DUMP bytecode array r12={}:", Hx(r12));
            for i in -1i64..8 {
                let a = r12.wrapping_add((i * 8) as u64).wrapping_sub(1);
                if readable(a) && readable(a.wrapping_add(7)) {
                    diag!(" {:016x}", ld(a, 8));
                } else {
                    diag!(" ????????????????");
                }
            }
            diag!("\n");
        }
    }
}

/// `mod ? cpu->rip - base : 0ull` printed with `%#llx`.
trait PipeHx {
    fn pipe_hx(self) -> Hx;
}

impl PipeHx for u64 {
    fn pipe_hx(self) -> Hx {
        Hx(self)
    }
}

/// Port of C `ocerz_interp_step` (src/interp.c:1431).
///
/// # Safety
///
/// `vm` and `cpu` must be valid.
pub unsafe fn interp_step(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        exclog_hooks(cpu);
        regtrap(cpu);
        riptrap(vm, cpu);

        crate::flags::ocerz_flags_materialize(cpu);
        if (*cpu).rip.wrapping_sub(DYLDAPI_LO) < (DYLDAPI_HI - DYLDAPI_LO) {
            return crate::dyldapi::ocerz_dyldapi_dispatch(vm, cpu);
        }

        let mut insn = X86Insn::default();
        let code = ocerz_g2h((*cpu).rip) as *const u8;
        let mut rc = decode::decode_mode(code, 15, (*cpu).rip, &mut insn, (*cpu).mode32 as i32);
        if rc != crate::types::OK {
            decode_failure(cpu, rc);
            return STEP_FATAL as i32;
        }

        (*vm).insn_count += 1;

        if (*vm).trace != 0 {
            let mut buf = [0 as c_char; 128];
            decode::format_insn(&insn, buf.as_mut_ptr(), buf.len());
            diag!("ocerz: {}: {}\n", Hx((*cpu).rip), cstr_lossy(buf.as_ptr()));
        }
        if STEPLOG.load(Ordering::Relaxed) < 0 {
            STEPLOG.store(
                crate::util::getenv(c"OCERZ_STEPLOG").is_some() as i32,
                Ordering::Relaxed,
            );
        }
        if STEPLOG.load(Ordering::Relaxed) != 0 {
            diag!("STEP {}", Hx((*cpu).rip));
            for i in 0..16 {
                diag!(" {:x}", (*cpu).gpr[i]);
            }
            diag!("\n");
        }

        (*cpu).cur_rip = (*cpu).rip;
        (*cpu).rip = (*cpu).rip.wrapping_add(insn.len as u64);
        if insn.mode32 != 0 {
            (*cpu).rip = (*cpu).rip as u32 as u64;
        }
        rc = interp_exec(vm, cpu, &insn);
        if (*cpu).mode32 != 0 {
            (*cpu).rip = (*cpu).rip as u32 as u64;
        }
        rc
    }
}

/// Port of C `ocerz_interp_exec` (src/interp.c:1742).
///
/// # Safety
///
/// `vm`, `cpu` and `insnp` must be valid.
pub unsafe fn interp_exec(vm: *mut Vm, cpu: *mut Cpu, insnp: *const X86Insn) -> i32 {
    // SAFETY: the caller guarantees the pointers.
    unsafe {
        let ins = &*insnp;
        match ins.op as u32 {
            OP_MOV | OP_MOVZX | OP_MOVSX | OP_MOVSXD | OP_LEA | OP_XCHG | OP_BSWAP | OP_CMOVCC | OP_SETCC => {
                return op_mov_family(vm, cpu, insnp);
            }

            OP_PUSH | OP_POP | OP_PUSHF | OP_POPF | OP_LAHF | OP_SAHF | OP_LEAVE => {
                return op_stack(vm, cpu, insnp);
            }

            OP_CBW | OP_CWD => return op_cbw_cwd(vm, cpu, insnp),

            OP_ADD | OP_ADC | OP_SUB | OP_SBB | OP_AND | OP_OR | OP_XOR | OP_CMP | OP_TEST => {
                return op_arith(vm, cpu, insnp);
            }

            OP_INC | OP_DEC | OP_NEG | OP_NOT => return op_incdecnegnot(vm, cpu, insnp),

            OP_MUL | OP_IMUL => return op_mul(vm, cpu, insnp),

            OP_DIV | OP_IDIV => return op_div(vm, cpu, insnp),

            OP_SHL | OP_SHR | OP_SAR => return op_shift(vm, cpu, insnp),

            OP_ROL | OP_ROR | OP_RCL | OP_RCR => return op_rotate(vm, cpu, insnp),

            OP_SHLD | OP_SHRD => return op_shiftd(vm, cpu, insnp),

            OP_JMP | OP_JCC | OP_JRCXZ | OP_LOOP | OP_LOOPE | OP_LOOPNE | OP_CALL | OP_RET | OP_IRET | OP_JMPF
            | OP_CALLF | OP_RETF | OP_MOVSEG | OP_MOVFROMSEG => return op_branch(vm, cpu, insnp),

            OP_XADD | OP_CMPXCHG | OP_CMPXCHGXB => return op_atomic(vm, cpu, insnp),

            OP_PUSHA | OP_POPA | OP_PUSHSEG | OP_POPSEG | OP_DAA | OP_DAS | OP_AAA | OP_AAS | OP_AAM | OP_AAD
            | OP_SALC | OP_BOUND | OP_INTO | OP_LES | OP_LDS => return op_i386(vm, cpu, insnp),

            OP_CLC | OP_STC | OP_CMC | OP_CLD | OP_STD => return op_flagctl(vm, cpu, insnp),

            OP_NOP | OP_PAUSE | OP_PREFETCH | OP_CLFLUSH => return STEP_OK as i32,

            OP_MFENCE | OP_LFENCE | OP_SFENCE => {
                core::sync::atomic::fence(Ordering::SeqCst);
                return STEP_OK as i32;
            }

            OP_INT3 => {
                if TRAPLOG.load(Ordering::Relaxed) < 0 {
                    TRAPLOG.store(
                        crate::util::getenv(c"OCERZ_TRAPLOG").is_some() as i32,
                        Ordering::Relaxed,
                    );
                }
                if TRAPLOG.load(Ordering::Relaxed) != 0 {
                    let ip = (*cpu).rip.wrapping_add(GUEST_BASE.load(Ordering::Relaxed)) as usize as *const u8;
                    diag!(
                        "ocerz: INT3 pid={} rip={} bytes={:02x} {:02x} {:02x} {:02x} {:02x} {:02x} {:02x} {:02x}\n",
                        libc::getpid(),
                        Hx((*cpu).rip),
                        *ip,
                        *ip.add(1),
                        *ip.add(2),
                        *ip.add(3),
                        *ip.add(4),
                        *ip.add(5),
                        *ip.add(6),
                        *ip.add(7)
                    );
                }
                if crate::syscall::ocerz_signal_deliver(cpu, crate::syscall::SIGTRAP as i32, (*cpu).rip, 0, 0) != 0 {
                    return STEP_OK as i32;
                }
                return trap_fatal(insnp, "guest breakpoint/interrupt");
            }
            OP_INT => {
                if ins.mode32 != 0 && crate::m32::M32_ACTIVE.load(Ordering::Relaxed) != 0 && ins.ops[0].imm == 0x80 {
                    return crate::m32_selfload::m32_raw_syscall(vm, cpu, 0);
                }
                return trap_fatal(insnp, "guest breakpoint/interrupt");
            }

            OP_SYSENTER => {
                if ins.mode32 != 0 && crate::m32::M32_ACTIVE.load(Ordering::Relaxed) != 0 {
                    return crate::m32_selfload::m32_raw_syscall(vm, cpu, 1);
                }
                return unimpl(vm, cpu, insnp, c"sysenter outside an i386 program".as_ptr());
            }

            OP_UD2 => {
                if crate::syscall::ocerz_is_wqthread_exit(ins.rip) != 0 {
                    (*cpu).terminated = 1;
                    return STEP_OK as i32;
                }
                if crate::util::getenv(c"OCERZ_UD2DUMP").is_some() {
                    crate::vm::recov_dump(__stderrp);
                    let gs = (*cpu).gs_base;
                    let gate = (*cpu).gpr[RDX as usize];
                    diag!(
                        "ocerz: UD2DUMP rip={} gs_base={} gs+0x18={} gate={} gate[0]={} rdi={} rsi={} r14={}\n",
                        Hx(ins.rip),
                        Hx(gs),
                        Hx(ld(gs.wrapping_add(0x18), 8)),
                        Hx(gate),
                        Hx(if gate != 0 { ld(gate, 8) } else { 0 }),
                        Hx((*cpu).gpr[RDI as usize]),
                        Hx((*cpu).gpr[RSI as usize]),
                        Hx((*cpu).gpr[R14 as usize])
                    );
                    let mut fp = (*cpu).gpr[RBP as usize];
                    diag!("ocerz: UD2DUMP bt:");
                    let mut d = 0;
                    while d < 16 && fp >= 0x3_0000_0000 {
                        diag!(" {}", Hx(ld(fp.wrapping_add(8), 8)));
                        let nf = ld(fp, 8);
                        if nf <= fp {
                            break;
                        }
                        fp = nf;
                        d += 1;
                    }
                    diag!("\n");
                }
                return trap_fatal(insnp, "guest UD2 (undefined instruction)");
            }

            OP_HLT => return trap_fatal(insnp, "guest HLT"),

            OP_SYSCALL => {
                if ins.mode32 != 0 {
                    return unimpl(vm, cpu, insnp, c"syscall in 32-bit mode".as_ptr());
                }
                if crate::syscall::signal_before_syscall(cpu, ins.rip) != 0 {
                    return STEP_OK as i32;
                }
                (*cpu).gpr[RCX as usize] = (*cpu).rip;
                (*cpu).gpr[R11 as usize] = (*cpu).rflags & 0x3c7fd7;
                return crate::syscall::ocerz_handle_syscall(vm, cpu);
            }

            _ => {}
        }

        let mut rc = crate::interp_ext::interp_ext(vm, cpu, insnp);
        if rc == crate::types::EUNSUP && ins.op as u32 >= OP_SSE_FIRST {
            rc = crate::interp_sse::interp_sse(vm, cpu, insnp);
        }
        if rc == crate::types::EUNSUP {
            return unimpl(vm, cpu, insnp, c"no handler".as_ptr());
        }
        rc
    }
}
