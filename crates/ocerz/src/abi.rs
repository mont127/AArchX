//! The signature-driven half of the crossing: guest registers in, host call
//! frame out, result back.
//!
//! ocerz/abi.h states the notation and why a signature is needed at all; what
//! follows is what this file knows that the header does not, and that the code
//! below cannot say for itself.
//!
//! ---- four counters, not one ----
//! Each side walks its arguments with a pair of independent counters, an integer
//! one and a floating-point one, and a third for what no longer fits.  So the
//! guest side of L(dpdpdp) takes its pointers from rdi, rsi, rdx and its doubles
//! from xmm0, xmm1, xmm2, while the host side takes the same pointers into x0,
//! x1, x2 and the same doubles into v0, v1, v2 - the argument's position tells
//! you nothing about where it lives on either side, and the two sides do not
//! even run out at the same point: the guest has six integer registers against
//! the host's eight, so a seventh integer argument is on the guest's stack and
//! still in a host register.  Everything here is a consequence of that.
//!
//! A structure moves the counters by more than one and moves them differently
//! on each side.  System V asks for all of a structure's eightbytes at once and,
//! when they are not all free, stacks the structure and leaves both counters
//! where they were.  Apple's arm64 does the same test against its own registers
//! but, on failure, sets the counter it failed on to eight, so every later
//! argument of that kind is stacked too.  The guest counters are therefore
//! passed by address into the structure helpers and only ever advanced there,
//! and the host counters live in OcerzAbiCall, where a spill writes the eight.
//!
//! ---- the two stacks are not laid out alike ----
//! The x86-64 psABI rounds every stacked argument up to an eightbyte, so the
//! guest's overflow is a plain array of 8-byte slots starting above the return
//! address, and a stacked float sits in the low half of a full slot.  Apple's
//! arm64 deliberately drops that rule: a stacked argument consumes exactly its
//! own size at its own alignment, so two stacked ints occupy eight bytes
//! together, a stacked float after a stacked double lands at offset 8, not 16,
//! and a char, a short and a char after eight integer arguments sit at 0, 2 and
//! 4.  clang bears this out on both sides - it emits `pushq $101; pushq $102`
//! for the x86 pair and `mov x8,#101; movk x8,#102,lsl #32; str x8,[sp]` for the
//! arm64 one, and strb, strh, strb for the narrow three, which the callee reads
//! back with ldrsb and ldrsh at the same offsets; ocerz/abi.h lists the layouts
//! that were checked.  Size and alignment are the same number for every scalar
//! class, so abi_host_stack_at takes only the one.  A stacked structure is a
//! block with its own two numbers: an aggregate of floats or doubles is its
//! bytes at its member's size, a small structure of any other kind is one or
//! two whole words at 8, and a large one is not stacked at all, only the pointer
//! to its copy.  OcerzAbiCall.stack is therefore filled as a byte buffer under
//! its uint64_t type; nstack is how many eightbytes of it the assembly must
//! copy, and keeping sp 16-byte aligned is the assembly's business, not this
//! file's.
//!
//! ---- bit patterns, and who extends ----
//! A float or double is moved as the raw 64 bits of its slot, a float being the
//! low 32 of them, which is both where x86 leaves a float in an xmm and where
//! arm64 reads s0 out of v0; nothing is converted, so a signalling NaN or an
//! unnormal crosses unchanged.  Integers narrower than 64 bits are a different
//! matter: x86-64 leaves the bits of an argument register above the argument's
//! width unspecified and Apple's arm64 makes the CALLER responsible for
//! extending, so a 32-, 16- or 8-bit class is taken from the low bits of the
//! guest's slot and re-extended here to 64, signed for i, h and b and unsigned
//! for u, H and B, rather than passed on as it was found.  abi_narrow is the one
//! place that extends, and every narrow value goes through it on every path: a
//! guest argument on its way to x or the host stack, a native callee's x0 on its
//! way to rax, a native caller's x register or stack bytes on their way to a
//! guest register or eightbyte, and a guest's rax on its way to x0.  Extending
//! only as far as the receiving ABI promises would do for a receiver that keeps
//! its promise; extending to 64 makes the value the same whichever width the
//! other side reads it at.
//!
//! ---- structures are bytes ----
//! A structure never passes through abi_narrow.  Each path gathers it into a
//! buffer laid out exactly as the structure, whole words at a time from
//! registers and stack eightbytes or bytes from Apple's packed stack, converts
//! its p members in place, and scatters the buffer again.  The buffer's tail past
//! the structure's size, up to the next eightbyte, is zeroed after every gather,
//! so a register word or stack eightbyte written from it holds zero above the
//! structure rather than whatever the other side left there.  Classification is
//! recomputed from the layout on every crossing, a loop over at most sixteen
//! members, rather than cached in the signature, so a hand-built signature
//! cannot carry a classification that disagrees with its own layout, and
//! abi_struct_valid is the gate that layout passes first.  Sixteen members
//! cannot reach 256 bytes: each member starts at most fifteen bytes past the
//! start of the one before, since it is at most eight bytes long and every
//! rounding in between is to a power of two no greater than eight, so a layout
//! ends by 240 and a byte fits every offset.  The copies an arm64 callee is
//! given for a structure over sixteen bytes are whole words of
//! OcerzAbiCall.mem, which holds sixteen copies of a 256-byte structure, one for
//! every argument a signature can have, so it cannot run out.
//!
//! ---- the rounding mode ----
//! The guest's MXCSR rounding control is mirrored into the host FPCR, by
//! ocerz_apply_mxcsr_round, so that emulated SSE rounds the way the guest asked.
//! A host libm compiled for the default mode inherits that FPCR when called, and
//! would quietly return a differently rounded result; so the crossing saves the
//! live mode, puts the host back to round-to-nearest for the duration, and
//! restores it afterwards.  Saving the live mode is the same as re-deriving it
//! from cpu->mxcsr, because that is where it came from, and it has the advantage
//! of surviving a callee that changes the mode - the guest resumes in the mode
//! it was running in either way.  A bridged fesetround, whose whole purpose is
//! to change the mode, would need its own handling and does not have it.
//!
//! The mode is read from FPCR directly and written back only when its rounding
//! bits are not already the ones wanted, before the call and again after it.
//! Reading FPCR costs nothing measurable; writing it cost about four
//! nanoseconds, and fegetround with two fesetround calls around every crossing
//! came to about ten, a fifth of a crossing, for a mode that is almost always
//! already round-to-nearest.  A callback into guest code swaps the guest's mode
//! in and the host's back out the same way.
//!
//! ---- a crossing of registers only ----
//! A signature of scalars that fit System V's argument registers fits Apple's
//! too, since arm64 has two more integer registers and as many floating-point
//! ones, and nothing about it touches either stack.  ocerz_abi_perform_registers
//! makes that crossing with eight words for each register bank and nothing else:
//! no OcerzAbiCall, which at over five kilobytes costs a stack probe on every
//! call, no zeroing of it, and no class checks, which the signature passed when
//! it was parsed.  Every narrowing, pointer conversion and result rule is the
//! general path's, through the same abi_narrow and the same result writer.
//! ocerz_abi_perform chooses between the two paths on every call and the bridge
//! chooses once per descriptor; the general path lives in its own function so
//! that its frame is not paid for by the register path.
//!
//! ---- results and return codes ----
//! A result goes back where x86 looks for it: rax for the integer and pointer
//! classes, the low bits of xmm0 for f and d, with xmm0's upper bits cleared so
//! the value is deterministic rather than whatever the last emulated SSE op
//! left.  A v result zeroes rax, so a guest that wrongly reads a result gets a
//! stable zero instead of a host register's leftovers.  A structure result is
//! gathered from x0 and x1, from v0 to v3, or from the x8 buffer inside
//! OcerzAbiCall, and scattered to rax, rdx, xmm0 and xmm1 by class, with an xmm's
//! upper half cleared the same way, or written through the result pointer the
//! guest passed in rdi, which is what rax then holds.  The guest's pointer is
//! never handed to native code as x8: the native callee writes into ocerz's own
//! buffer, and only the copy touches guest memory.  Pointers convert in both
//! directions with null passing through untouched, for the reasons src/bridge.c
//! sets out.  ocerz_abi_parse and ocerz_abi_read_guest report OCERZ_OK or a
//! negative OCERZ_E*, while ocerz_abi_perform is on the dispatch path and
//! reports an OCERZ_STEP_* the way ocerz_bridge_invoke does; the two agree that
//! success is zero.  ocerz_abi_read_guest zeroes OcerzAbiCall only up to the
//! result buffer, because the two buffers are most of its size and every byte
//! of them that is read has been written first.
//!
//! ---- a callback's address is its identity ----
//! An argument of class c is interned rather than converted: the guest function
//! and the notation in its braces are written into the next free entry of a
//! fixed table, and the entry's index picks the trampoline in the assembled bank
//! whose address the native callee receives.  The table is searched before it is
//! extended, so one function under one notation gets one address on every
//! crossing, and that is a requirement rather than an economy.  Native code is
//! entitled to compare callback pointers - to find a registered observer again
//! by its address, to refuse a second registration of one it already holds, to
//! remove exactly the function it was given - and every one of those breaks
//! quietly if each crossing mints a fresh address.  The same function under two
//! notations gets two addresses, because the two slots convert their arguments
//! differently and are, from the native side, two different functions.  Its
//! braces are matched by depth rather than by the first closing brace, since a
//! structure inside it closes its own.
//!
//! The bank has 65536 slots, because every method of every Objective-C class a
//! guest defines is one (src/objcclass.c), and a real application has thousands.
//! So an entry is small: the guest function, a pointer to a parsed signature, a
//! hash chain link and the used flag, 24 bytes, where embedding the parsed
//! signature made it 1464 and the table six megabytes at a sixteenth of the
//! size.  A signature is parsed once per distinct notation, into a shape that
//! holds the notation and its OcerzAbiSig, and every entry of that notation
//! points at the same shape; methods share notations heavily, so a few hundred
//! shapes serve tens of thousands of slots.  A notation that does not parse, or
//! that names a callback of its own, gets no shape and no entry.  An interned
//! notation may be up to OCERZ_ABI_CALLBACK_NOTATION_MAX characters, since a
//! method's signature is often longer than a nested one may be.  The search is a
//! hash of the function and the shape into 16384 chains of entry indices, so
//! interning stays constant-time as the bank fills.  ocerz_abi_callback_sig
//! answers the signature and guest function a slot address is bound to, and
//! two slots of one notation answer the same signature.
//!
//! ---- a function pointer that is already native ----
//! ocerz_abi_is_guest_code asks the cheap questions first, because it runs on
//! every crossing that carries a callback.  The guest reservation is a range
//! compare and covers what ocerz maps for the guest, its images and stacks
//! among it, so the common case never leaves it.  The host shared cache is one
//! more range compare and covers CoreFoundation and everything else a guest
//! could have copied a native function pointer out of.  Only what is in neither
//! goes to dladdr, a lookup through dyld's image list; it answers correctly for
//! the cache as well, so the cache test changes nothing but the cost.  An
//! address dladdr does not know counts as guest code, since an image mapped by
//! ocerz's own loader is one dyld has never heard of, and erring that way leaves
//! such a pointer interned exactly as every c argument was before the question
//! was asked.  The trampoline bank is inside ocerz's image, so a slot address
//! comes back from the converter as itself and is never bound to a second slot.
//!
//! ---- a slot is never given back ----
//! Nothing says when native code has let go of a function pointer.  qsort has by
//! the time it returns, but atexit, a framework's notification centre or a
//! container holding a comparator keeps the pointer for as long as it likes and
//! never announces that it is done.  Reusing a slot would therefore redirect a
//! native call still owed to one guest function into another, possibly under a
//! different signature, which is a wrong answer with nothing to point at it.  So
//! a full table is a named refusal, the crossing that wanted the slot does not
//! happen, and the message says how many slots there were so the number can be
//! judged rather than guessed.
//!
//! The table, its chains and the shapes are extended under a mutex, because two
//! guest threads can intern at once and must neither take the same entry nor
//! bind one function twice.  The table is read without one, because the
//! dispatcher runs on every call native code makes, on whatever thread native
//! code makes it from.  That is safe because an entry is written completely -
//! function, shape, chain link - before its used flag is set, a shape is
//! complete before any entry points at it and is never freed or written again,
//! the flag is set before the entry's address leaves the table, and an entry is
//! never written again; a dispatcher that sees the flag sees everything behind
//! it.
//!
//! ---- running the guest from inside native code ----
//! The dispatcher is the forward crossing turned round.  It reads the slot's
//! signature against the native caller's x and v registers and against the
//! caller's stack packed by Apple's rule above, with the same alignment
//! arithmetic the forward path uses to build such a stack, then places each value
//! where System V wants it, a stacked guest argument being a full eightbyte.  The
//! guest function runs on the calling thread's guest cpu, below its stack pointer
//! and past its 128-byte red zone, with the guest's MXCSR rounding reapplied for
//! the duration and the host's mode put back afterwards - the mirror image of
//! the forward crossing, which lends native code the default mode.  If the guest
//! has already asked to exit, nothing runs, and if it asks while the callback is
//! running, whatever the callback left is dropped: native code is only finishing
//! its loop, and a zero is as good an answer as any.
//!
//! A guest function returning a MEMORY structure is handed space for it carved
//! from the top of that same region, the stack top moving down past it before
//! the arguments are laid out below, so the space outlives the call and nothing
//! the call pushes can reach it.  The result is read back from that space rather
//! than through whatever the guest left in rax.  A native caller expecting its
//! result through x8 and passing none is refused before the guest runs, because
//! the result would have nowhere to go.
//!
//! While the guest runs, the thread's bridge frame is saved and cleared.  That
//! frame is what the crash handler reads to decide that a fault belongs to
//! native code, and for this stretch the thread is executing guest code again: a
//! comparator that follows a bad pointer is taking an ordinary guest fault, with
//! a recovery the guest call installs for itself, and a frame left raised would
//! have the handler blame qsort and stop a process that was fine.  Save and
//! restore bracket the guest call with nothing between them that can return, and
//! a recovered fault lands inside the guest call rather than past it, so the
//! restore always runs.
//!
//! ---- a thread with no guest cpu ----
//! Native frameworks start threads of their own - a queue's workers, an audio
//! render thread - and call function pointers they were handed earlier from
//! them.  Such a thread has no x86 register state and no guest stack to run on,
//! and borrowing another thread's cpu would overwrite the state of a guest
//! thread that is running.  So the dispatcher gives it a cpu of its own, through
//! ocerz_thread_attach, the first time such a thread calls a guest function, and
//! the same cpu on every call after; it is refused by name only when no
//! personality can be attached at all, which means there is no guest process to
//! attach it to.  Every refusal of the dispatcher's returns zero in x0, x1 and
//! d0 to d3 and writes nothing through x8, so the native caller at least reads a
//! defined value, and every one is printed whatever the verbosity: a malformed
//! notation is a bug in a table fixed when ocerz is built, while a callback
//! refused at run time is a wrong answer handed to native code that carries on
//! regardless.

use core::ffi::{CStr, c_char, c_void};
use core::mem::MaybeUninit;
use core::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use core::sync::atomic::{AtomicI32, AtomicPtr, AtomicU32, AtomicU64};
use std::ffi::CString;

use crate::abicall::{ocerz_abi_call_native, ocerz_abi_callback_bank, ocerz_abi_callback_bank_end};
use crate::cpu::{Cpu, R8, R9, RAX, RCX, RDI, RDX, RSI, RSP};
use crate::interp::{STEP_FATAL, STEP_OK};
use crate::mem::{g2h, h2g, ld, ocerz_st};
use crate::types::{EFORMAT, ETOOLONG, EUNDEF, EUNSUP, Hx, OK};
use crate::util::{cbuf, cstr_bytes, getenv};
use crate::vm::{GuestCall, Vm};
use crate::{diag, env_set, ocerz_fatal, ocerz_log};

/// C `OCERZ_ABI_MAX_ARGS`.
pub const ABI_MAX_ARGS: u64 = 16u64;

/// C `OCERZ_ABI_MAX_STACK`.
pub const ABI_MAX_STACK: u64 = 64u64;

/// C `OCERZ_ABI_CB_MAX`.
pub const ABI_CB_MAX: u64 = 48u64;

/// C `OCERZ_ABI_CALLBACK_SLOTS`.
pub const ABI_CALLBACK_SLOTS: u64 = 65536u64;

/// C `OCERZ_ABI_CALLBACK_NOTATION_MAX`.
pub const ABI_CALLBACK_NOTATION_MAX: u64 = 256u64;

/// C `OCERZ_ABI_CALLBACK_STRIDE`.
pub const ABI_CALLBACK_STRIDE: u64 = 8u64;

/// C `OCERZ_ABI_STRUCT_MEMBERS`.
pub const ABI_STRUCT_MEMBERS: u64 = 16u64;

/// C `OCERZ_ABI_STRUCT_BYTES`.
pub const ABI_STRUCT_BYTES: u64 = 256u64;

/// C `OCERZ_ABI_ROUND_MASK`: the rounding bits of FPCR.
pub const ABI_ROUND_MASK: u64 = 0xc00000;

/// C `OCERZ_ABI_ROUND_NEAREST`.
pub const ABI_ROUND_NEAREST: u64 = 0u64;

/// C typedef `OcerzAbiForeignDispatch`.
pub type AbiForeignDispatch =
    Option<unsafe extern "C" fn(u32, *const u64, *const u64, *const u8, *mut c_void, *mut u64, *mut u64)>;

/// C `OcerzAbiStruct` (abi.h:385).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AbiStruct {
    pub size: u16,
    pub align: u8,
    pub nmember: u8,
    pub member: [c_char; 16],
    pub offset: [u8; 16],
}

const _: () = {
    assert!(core::mem::offset_of!(AbiStruct, size) == 0);
    assert!(core::mem::offset_of!(AbiStruct, align) == 2);
    assert!(core::mem::offset_of!(AbiStruct, nmember) == 3);
    assert!(core::mem::offset_of!(AbiStruct, member) == 4);
    assert!(core::mem::offset_of!(AbiStruct, offset) == 20);
    assert!(core::mem::size_of::<AbiStruct>() == 36);
    assert!(core::mem::align_of::<AbiStruct>() == 2);
};

impl Default for AbiStruct {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzAbiSig` (abi.h:393).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AbiSig {
    pub ret: c_char,
    pub arg: [c_char; 16],
    pub cb: [[c_char; 48]; 16],
    pub nargs: i32,
    pub ret_struct: AbiStruct,
    pub arg_struct: [AbiStruct; 16],
    pub ret_cb: [c_char; 48],
}

const _: () = {
    assert!(core::mem::offset_of!(AbiSig, ret) == 0);
    assert!(core::mem::offset_of!(AbiSig, arg) == 1);
    assert!(core::mem::offset_of!(AbiSig, cb) == 17);
    assert!(core::mem::offset_of!(AbiSig, nargs) == 788);
    assert!(core::mem::offset_of!(AbiSig, ret_struct) == 792);
    assert!(core::mem::offset_of!(AbiSig, arg_struct) == 828);
    assert!(core::mem::offset_of!(AbiSig, ret_cb) == 1404);
    assert!(core::mem::size_of::<AbiSig>() == 1452);
    assert!(core::mem::align_of::<AbiSig>() == 4);
};

impl Default for AbiSig {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzAbiCall` (abi.h:403).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AbiCall {
    pub x: [u64; 8],
    pub v: [u64; 8],
    pub stack: [u64; 64],
    pub nx: i32,
    pub nv: i32,
    pub nstack: i32,
    pub nmem: i32,
    pub x8: *mut c_void,
    pub guest_ret: u64,
    pub owned: [u64; 16],
    pub nowned: i32,
    pub borrowed: i32,
    pub rx: [u64; 2],
    pub rv: [u64; 4],
    pub ret: [u64; 32],
    pub mem: [u64; 512],
}

const _: () = {
    assert!(core::mem::offset_of!(AbiCall, x) == 0);
    assert!(core::mem::offset_of!(AbiCall, v) == 64);
    assert!(core::mem::offset_of!(AbiCall, stack) == 128);
    assert!(core::mem::offset_of!(AbiCall, nx) == 640);
    assert!(core::mem::offset_of!(AbiCall, nv) == 644);
    assert!(core::mem::offset_of!(AbiCall, nstack) == 648);
    assert!(core::mem::offset_of!(AbiCall, nmem) == 652);
    assert!(core::mem::offset_of!(AbiCall, x8) == 656);
    assert!(core::mem::offset_of!(AbiCall, guest_ret) == 664);
    assert!(core::mem::offset_of!(AbiCall, owned) == 672);
    assert!(core::mem::offset_of!(AbiCall, nowned) == 800);
    assert!(core::mem::offset_of!(AbiCall, borrowed) == 804);
    assert!(core::mem::offset_of!(AbiCall, rx) == 808);
    assert!(core::mem::offset_of!(AbiCall, rv) == 824);
    assert!(core::mem::offset_of!(AbiCall, ret) == 856);
    assert!(core::mem::offset_of!(AbiCall, mem) == 1112);
    assert!(core::mem::size_of::<AbiCall>() == 5208);
    assert!(core::mem::align_of::<AbiCall>() == 8);
};

impl Default for AbiCall {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzAbiVaList` (abi.h:422).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AbiVaList {
    pub gi: i32,
    pub gf: i32,
    pub gslot: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(AbiVaList, gi) == 0);
    assert!(core::mem::offset_of!(AbiVaList, gf) == 4);
    assert!(core::mem::offset_of!(AbiVaList, gslot) == 8);
    assert!(core::mem::size_of::<AbiVaList>() == 12);
    assert!(core::mem::align_of::<AbiVaList>() == 4);
};

impl Default for AbiVaList {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ocerz_abi_round_swap` (include/ocerz/abi.h): sets FPCR's rounding bits, writing only when they differ,
/// and returns the FPCR read.
pub fn abi_round_swap(mode: u64) -> u64 {
    let fpcr: u64;
    // SAFETY: reading FPCR has no effect.
    unsafe { core::arch::asm!("mrs {}, fpcr", out(reg) fpcr, options(nomem, nostack)) };
    if fpcr & ABI_ROUND_MASK != mode {
        let new = (fpcr & !ABI_ROUND_MASK) | mode;
        // SAFETY: only the rounding mode changes, and the caller restores it.
        unsafe { core::arch::asm!("msr fpcr, {}", in(reg) new, options(nostack)) };
    }
    fpcr
}

/// Port of C `ocerz_abi_round_of_mxcsr` (include/ocerz/abi.h): the FPCR rounding bits for an MXCSR.
pub fn abi_round_of_mxcsr(mxcsr: u32) -> u64 {
    const MODE: [u64; 4] = [0, 0x80_0000, 0x40_0000, 0xc0_0000];
    MODE[(mxcsr >> 13 & 3) as usize]
}

const ABI_GUEST_INT_REGS: usize = 6;
const ABI_GUEST_FP_REGS: usize = 8;
const ABI_HOST_INT_REGS: usize = 8;
const ABI_HOST_FP_REGS: usize = 8;
const ABI_HOST_HFA_MAX: u8 = 4;
const ABI_STRUCT_DEPTH: u32 = 8;
const ABI_SMALL_STRUCT: u16 = 16;

/// A structure's bytes, with room past its end for whole words.
type StructBuf = [u8; ABI_STRUCT_BYTES as usize + 16];

const ABI_GUEST_INT_REG: [u32; ABI_GUEST_INT_REGS] = [RDI, RSI, RDX, RCX, R8, R9];

fn abi_is_scalar_class(c: u8) -> bool {
    matches!(
        c,
        b'b' | b'B' | b'h' | b'H' | b'i' | b'u' | b'l' | b'L' | b'T' | b'p' | b'f' | b'd'
    )
}

fn abi_is_arg_class(c: u8) -> bool {
    matches!(c, b'c' | b'k' | b'{' | b'D') || abi_is_scalar_class(c)
}

fn abi_is_ret_class(c: u8) -> bool {
    c == b'v' || abi_is_arg_class(c)
}

fn abi_is_fp(c: u8) -> bool {
    matches!(c, b'f' | b'd' | b'D')
}

fn abi_f80_to_double(mant: u64, se: u16) -> f64 {
    unsafe extern "C" {
        safe fn ldexp(x: f64, e: i32) -> f64;
    }
    let negative = se & 0x8000 != 0;
    let exp = i32::from(se & 0x7fff);
    let v = if exp == 0 && mant == 0 {
        0.0
    } else if exp == 0x7fff {
        if mant << 1 == 0 { f64::INFINITY } else { f64::NAN }
    } else {
        ldexp(mant as f64 / 9_223_372_036_854_775_808.0, exp - 16383)
    };
    if negative { -v } else { v }
}

fn abi_class_size(c: u8) -> usize {
    match c {
        b'b' | b'B' => 1,
        b'h' | b'H' => 2,
        b'i' | b'u' | b'f' => 4,
        _ => 8,
    }
}

fn abi_align_up(n: usize, align: usize) -> usize {
    n.next_multiple_of(align)
}

/// A notation being parsed.
struct Parser<'a> {
    s: &'a [u8],
    at: usize,
}

impl<'a> Parser<'a> {
    /// The character at the cursor, NUL at the end.
    fn peek(&self) -> u8 {
        self.s.get(self.at).copied().unwrap_or(0)
    }

    fn name(&self) -> std::borrow::Cow<'a, str> {
        String::from_utf8_lossy(self.s)
    }

    fn reject(&self, c: u8) {
        let n = self.name();
        match c {
            b'}' => ocerz_log!("abi: {} closes a structure it never opened\n", n),
            b'v' => ocerz_log!("abi: {} uses v as an argument class, which is a result class only\n", n),
            0 => ocerz_log!("abi: {} ends where a class was expected\n", n),
            _ => ocerz_log!("abi: {} names a class '{}' that does not exist\n", n, c as char),
        }
    }

    /// The members of the structure whose brace is at the cursor, into `st`: its size and alignment.
    fn structure(&mut self, depth: u32, st: &mut AbiStruct) -> Result<(usize, usize), i32> {
        self.at += 1;
        let (mut off, mut align, mut count) = (0, 1, 0);
        if depth > ABI_STRUCT_DEPTH {
            ocerz_log!(
                "abi: {} nests structures more than {} deep\n",
                self.name(),
                ABI_STRUCT_DEPTH
            );
            return Err(EUNSUP);
        }
        while self.peek() != b'}' {
            let c = self.peek();
            if c == b'{' {
                let first = usize::from(st.nmember);
                let (nsize, nalign) = self.structure(depth + 1, st)?;
                off = abi_align_up(off, nalign);
                for k in first..usize::from(st.nmember) {
                    st.offset[k] = st.offset[k].wrapping_add(off as u8);
                }
                off += nsize;
                align = align.max(nalign);
            } else if abi_is_scalar_class(c) {
                let size = abi_class_size(c);
                let n = usize::from(st.nmember);
                if n >= ABI_STRUCT_MEMBERS as usize {
                    ocerz_log!(
                        "abi: {} has a structure with more than the {} members one may have\n",
                        self.name(),
                        ABI_STRUCT_MEMBERS
                    );
                    return Err(ETOOLONG);
                }
                off = abi_align_up(off, size);
                st.member[n] = c as c_char;
                st.offset[n] = off as u8;
                st.nmember += 1;
                off += size;
                align = align.max(size);
                self.at += 1;
            } else if c == b'v' {
                ocerz_log!(
                    "abi: {} puts v inside a structure, where only a result may be void\n",
                    self.name()
                );
                return Err(EUNSUP);
            } else if c == b'c' {
                ocerz_log!(
                    "abi: {} puts a callback inside a structure, which this engine does not carry\n",
                    self.name()
                );
                return Err(EUNSUP);
            } else if c == b'k' {
                ocerz_log!(
                    "abi: {} puts a block inside a structure, which this engine does not carry\n",
                    self.name()
                );
                return Err(EUNSUP);
            } else if c == 0 {
                ocerz_log!("abi: {} opens a structure and never closes it\n", self.name());
                return Err(EFORMAT);
            } else {
                ocerz_log!(
                    "abi: {} has '{}' inside a structure, which is no member class\n",
                    self.name(),
                    c as char
                );
                return Err(EFORMAT);
            }
            count += 1;
        }
        if count == 0 {
            ocerz_log!("abi: {} has a structure with no members\n", self.name());
            return Err(EFORMAT);
        }
        self.at += 1;
        Ok((abi_align_up(off, align), align))
    }

    fn layout(&mut self) -> Result<AbiStruct, i32> {
        let mut st = AbiStruct::default();
        let (size, align) = self.structure(1, &mut st)?;
        st.size = size as u16;
        st.align = align as u8;
        Ok(st)
    }

    /// The text in the braces at the cursor, matched by depth.
    fn braces(&self) -> Option<Option<&'a [u8]>> {
        if self.peek() != b'{' {
            return None;
        }
        let open = self.at + 1;
        let mut depth = 0;
        for (i, &c) in self.s.iter().enumerate().skip(open) {
            if c == b'{' {
                depth += 1;
            } else if c == b'}' {
                if depth == 0 {
                    return Some(Some(&self.s[open..i]));
                }
                depth -= 1;
            }
        }
        Some(None)
    }

    fn callback(&mut self, index: i32, out: &mut [c_char; ABI_CB_MAX as usize]) -> Result<(), i32> {
        let n = self.name();
        let Some(body) = self.braces() else {
            ocerz_log!(
                "abi: {} gives argument {} class c with no signature in braces after it\n",
                n,
                index
            );
            return Err(EFORMAT);
        };
        let Some(nested) = body else {
            ocerz_log!(
                "abi: {} opens a callback signature for argument {} and never closes it\n",
                n,
                index
            );
            return Err(EFORMAT);
        };
        if nested.contains(&b'c') {
            ocerz_log!(
                "abi: {} gives callback argument {} a signature that takes a callback of its own\n",
                n,
                index
            );
            return Err(EUNSUP);
        }
        if nested.len() >= ABI_CB_MAX as usize {
            ocerz_log!(
                "abi: {} gives callback argument {} a signature longer than the {} characters one may have\n",
                n,
                index,
                ABI_CB_MAX - 1
            );
            return Err(ETOOLONG);
        }
        if let Err(rc) = parse(nested) {
            ocerz_log!(
                "abi: {} gives callback argument {} the signature {}, which does not parse\n",
                n,
                index,
                String::from_utf8_lossy(nested)
            );
            return Err(rc);
        }
        crate::util::cbuf_set(out, nested);
        self.at += nested.len() + 2;
        Ok(())
    }

    fn block(&mut self, index: i32, out: &mut [c_char; ABI_CB_MAX as usize]) -> Result<(), i32> {
        let n = self.name();
        let what = if index < 0 {
            "its result".to_string()
        } else {
            format!("argument {index}")
        };
        let Some(body) = self.braces() else {
            ocerz_log!(
                "abi: {} gives {} class k with no signature in braces after it\n",
                n,
                what
            );
            return Err(EFORMAT);
        };
        let Some(nested) = body else {
            ocerz_log!("abi: {} opens a block signature for {} and never closes it\n", n, what);
            return Err(EFORMAT);
        };
        if nested.contains(&b'c') {
            ocerz_log!(
                "abi: {} gives the block in {} a signature that takes a callback\n",
                n,
                what
            );
            return Err(EUNSUP);
        }
        if nested.len() >= ABI_CB_MAX as usize {
            ocerz_log!(
                "abi: {} gives the block in {} a signature longer than the {} characters one may have\n",
                n,
                what,
                ABI_CB_MAX - 1
            );
            return Err(ETOOLONG);
        }
        if !nested.is_empty() {
            if let Err(rc) = parse(nested) {
                ocerz_log!(
                    "abi: {} gives the block in {} the signature {}, which does not parse\n",
                    n,
                    what,
                    String::from_utf8_lossy(nested)
                );
                return Err(rc);
            }
        }
        crate::util::cbuf_set(out, nested);
        self.at += nested.len() + 2;
        Ok(())
    }
}

/// The signature written `notation`.
fn parse(notation: &[u8]) -> Result<AbiSig, i32> {
    let mut p = Parser { s: notation, at: 0 };
    let mut sig = AbiSig::default();
    let ret = p.peek();
    if !abi_is_ret_class(ret) {
        p.reject(ret);
        return Err(EUNSUP);
    }
    sig.ret = ret as c_char;
    if ret == b'{' {
        sig.ret_struct = p.layout()?;
    } else {
        p.at += 1;
        if ret == b'k' {
            p.block(-1, &mut sig.ret_cb)?;
        } else if ret == b'c' {
            p.callback(-1, &mut sig.ret_cb)?;
        }
    }
    if p.peek() != b'(' {
        ocerz_log!("abi: {} has no argument list\n", p.name());
        return Err(EFORMAT);
    }
    p.at += 1;
    while p.peek() != 0 && p.peek() != b')' {
        let c = p.peek();
        if !abi_is_arg_class(c) {
            p.reject(c);
            return Err(EUNSUP);
        }
        if sig.nargs >= ABI_MAX_ARGS as i32 {
            ocerz_log!(
                "abi: {} has more than the {} arguments this engine carries\n",
                p.name(),
                ABI_MAX_ARGS
            );
            return Err(ETOOLONG);
        }
        let i = sig.nargs as usize;
        if c == b'{' {
            sig.arg_struct[i] = p.layout()?;
        } else {
            p.at += 1;
            if c == b'c' {
                p.callback(sig.nargs, &mut sig.cb[i])?;
            } else if c == b'k' {
                p.block(sig.nargs, &mut sig.cb[i])?;
            }
        }
        sig.arg[i] = c as c_char;
        sig.nargs += 1;
    }
    if p.peek() != b')' {
        ocerz_log!("abi: {} has no closing parenthesis\n", p.name());
        return Err(EFORMAT);
    }
    p.at += 1;
    if p.peek() != 0 {
        ocerz_log!(
            "abi: {} has {} after its argument list\n",
            p.name(),
            String::from_utf8_lossy(&p.s[p.at..])
        );
        return Err(EFORMAT);
    }
    Ok(sig)
}

/// Port of C `ocerz_abi_parse` (src/abi.c:570).
///
/// # Safety
///
/// `notation` null or a C string, `out` null or writable.
pub unsafe fn abi_parse(notation: *const c_char, out: *mut AbiSig) -> i32 {
    if notation.is_null() || out.is_null() {
        return EUNDEF;
    }
    // SAFETY: per the contract.
    match parse(unsafe { cstr_bytes(notation) }) {
        Ok(sig) => {
            // SAFETY: per the contract.
            unsafe { out.write(sig) };
            OK
        }
        Err(rc) => rc,
    }
}

/// The member classes and offsets of a structure.
fn members(st: &AbiStruct) -> impl Iterator<Item = (u8, usize)> + '_ {
    st.member
        .iter()
        .zip(&st.offset)
        .take(usize::from(st.nmember))
        .map(|(&c, &o)| (c as u8, usize::from(o)))
}

/// Whether the layout is one some notation describes.
fn abi_struct_valid(st: &AbiStruct) -> bool {
    if st.nmember < 1 || u64::from(st.nmember) > ABI_STRUCT_MEMBERS {
        return false;
    }
    if st.size == 0 || u64::from(st.size) > ABI_STRUCT_BYTES {
        return false;
    }
    let (mut align, mut end, mut starts) = (1, 0, 0u64);
    for (c, at) in members(st) {
        if !abi_is_scalar_class(c) {
            return false;
        }
        let size = abi_class_size(c);
        if at % size != 0 || at < end {
            return false;
        }
        end = at + size;
        align = align.max(size);
        starts |= 1 << (at / 8);
    }
    let size = usize::from(st.size);
    if end > size || usize::from(st.align) != align || size % align != 0 {
        return false;
    }
    !(st.size <= ABI_SMALL_STRUCT && starts != if st.size > 8 { 3 } else { 1 })
}

/// The class of a homogeneous floating-point aggregate, or 0.
fn abi_hfa(st: &AbiStruct) -> u8 {
    let c = st.member[0] as u8;
    if st.nmember > ABI_HOST_HFA_MAX || !abi_is_fp(c) || members(st).any(|(m, _)| m != c) {
        return 0;
    }
    c
}

fn abi_host_indirect(st: &AbiStruct) -> bool {
    st.size > ABI_SMALL_STRUCT && abi_hfa(st) == 0
}

/// The System V classes of a structure's eightbytes and how many there are, 0 for one passed in memory.
fn abi_sysv_classify(st: &AbiStruct) -> ([u8; 2], usize, usize, usize) {
    let mut cls = [b'S'; 2];
    if st.size > ABI_SMALL_STRUCT {
        return (cls, 0, 0, 0);
    }
    let n = usize::from(st.size).div_ceil(8);
    for (c, at) in members(st) {
        if !abi_is_fp(c) {
            cls[(at / 8).min(1)] = b'I';
        }
    }
    let nint = cls[..n].iter().filter(|&&c| c == b'I').count();
    (cls, n, nint, n - nint)
}

fn abi_struct_words(st: &AbiStruct) -> usize {
    usize::from(st.size).div_ceil(8)
}

fn abi_word(buf: &[u8], at: usize, len: usize) -> u64 {
    let mut w = [0; 8];
    w[..len].copy_from_slice(&buf[at..at + len]);
    u64::from_le_bytes(w)
}

fn abi_put_word(buf: &mut [u8], at: usize, w: u64, len: usize) {
    buf[at..at + len].copy_from_slice(&w.to_le_bytes()[..len]);
}

fn abi_zero_tail(st: &AbiStruct, buf: &mut [u8]) {
    buf[usize::from(st.size)..abi_struct_words(st) * 8].fill(0);
}

/// The host address of guest pointer `p`, null kept null.
fn to_host(p: u64) -> u64 {
    if p != 0 { g2h(p) as u64 } else { 0 }
}

/// The guest address of host pointer `p`, null kept null.
fn to_guest(p: u64) -> u64 {
    // SAFETY: the address is only converted.
    if p != 0 { unsafe { h2g(p as *const c_void) } } else { 0 }
}

/// Converts the structure's p members between the guest and host views.
fn abi_struct_pointers(st: &AbiStruct, buf: &mut [u8], host: bool) {
    for (c, at) in members(st) {
        if c != b'p' {
            continue;
        }
        let w = abi_word(buf, at, 8);
        abi_put_word(buf, at, if host { to_host(w) } else { to_guest(w) }, 8);
    }
}

fn abi_guest_read(gaddr: u64, buf: &mut [u8]) {
    let mut chunks = buf.chunks_exact_mut(8);
    let mut at = 0;
    for c in &mut chunks {
        c.copy_from_slice(&ld(gaddr + at, 8).to_le_bytes());
        at += 8;
    }
    for b in chunks.into_remainder() {
        *b = ld(gaddr + at, 1) as u8;
        at += 1;
    }
}

fn abi_guest_write(gaddr: u64, buf: &[u8]) {
    let chunks = buf.chunks_exact(8);
    let rest = chunks.remainder();
    let mut at = 0;
    for c in chunks {
        ocerz_st(gaddr + at, 8, abi_word(c, 0, 8));
        at += 8;
    }
    for &b in rest {
        ocerz_st(gaddr + at, 1, b.into());
        at += 1;
    }
}

fn abi_narrow(c: u8, raw: u64) -> u64 {
    match c {
        b'b' => raw as i8 as u64,
        b'B' => u64::from(raw as u8),
        b'h' => raw as i16 as u64,
        b'H' => u64::from(raw as u16),
        b'i' => raw as i32 as u64,
        b'u' | b'f' => u64::from(raw as u32),
        _ => raw,
    }
}

const ABI_DTIME_MONOTONIC: u64 = 1 << 63;
const ABI_DTIME_WALL: u64 = 1 << 62;

/// The host's mach timebase, (numer, denom).
fn abi_timebase() -> (u32, u32) {
    unsafe extern "C" {
        fn mach_timebase_info(info: *mut crate::sys_raw::MachTimebaseInfo) -> i32;
    }
    static TB: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
    *TB.get_or_init(|| {
        let mut t = crate::sys_raw::MachTimebaseInfo::default();
        // SAFETY: a local structure.
        unsafe { mach_timebase_info(&raw mut t) };
        if t.numer == 0 || t.denom == 0 {
            (1, 1)
        } else {
            (t.numer, t.denom)
        }
    })
}

/// A dispatch_time_t converted between the guest's units and the host's.
fn abi_dtime(t: u64, host: bool) -> u64 {
    if t == 0 || t & (ABI_DTIME_MONOTONIC | ABI_DTIME_WALL) == (ABI_DTIME_MONOTONIC | ABI_DTIME_WALL) {
        return t;
    }
    let (clock, v) = (t & ABI_DTIME_MONOTONIC, t & !ABI_DTIME_MONOTONIC);
    if v >= ABI_DTIME_WALL {
        return t;
    }
    let (numer, denom) = abi_timebase();
    let (mul, div) = if host { (denom, numer) } else { (numer, denom) };
    let s = u128::from(v) * u128::from(mul) / u128::from(div);
    let s = if s >= u128::from(ABI_DTIME_WALL) {
        ABI_DTIME_WALL - 1
    } else {
        s as u64
    };
    s | clock
}

/// Port of C `ocerz_abi_dtime_to_host` (src/abi.c:841).
pub fn abi_dtime_to_host(t: u64) -> u64 {
    abi_dtime(t, true)
}

/// Port of C `ocerz_abi_dtime_to_guest` (src/abi.c:846).
pub fn abi_dtime_to_guest(t: u64) -> u64 {
    abi_dtime(t, false)
}

/// The bytes of a call's host stack block.
fn call_stack(call: &mut AbiCall) -> &mut [u8] {
    let len = size_of_val(&call.stack);
    // SAFETY: the words as bytes.
    unsafe { core::slice::from_raw_parts_mut(call.stack.as_mut_ptr().cast(), len) }
}

/// Appends `bytes` to the host stack block at Apple's packed offset.
fn abi_push_host_bytes(call: &mut AbiCall, off: &mut usize, bytes: &[u8], align: usize) -> Result<(), i32> {
    let at = abi_align_up(*off, align);
    let stack = call_stack(call);
    let dst = stack.get_mut(at..at + bytes.len()).ok_or(ETOOLONG)?;
    dst.copy_from_slice(bytes);
    *off = at + bytes.len();
    Ok(())
}

fn abi_push_host_stack(call: &mut AbiCall, off: &mut usize, val: u64, size: usize) -> Result<(), i32> {
    abi_push_host_bytes(call, off, &val.to_le_bytes()[..size], size)
}

/// Takes `bytes` from a native caller's packed stack.
///
/// # Safety
///
/// The caller stacked them there.
unsafe fn abi_pull_host_bytes(stack: *const u8, off: &mut usize, bytes: &mut [u8], align: usize) {
    let at = abi_align_up(*off, align);
    // SAFETY: per the contract.
    unsafe { core::ptr::copy_nonoverlapping(stack.add(at), bytes.as_mut_ptr(), bytes.len()) };
    *off = at + bytes.len();
}

/// # Safety
///
/// As [`abi_pull_host_bytes`].
unsafe fn abi_pull_host_stack(stack: *const u8, off: &mut usize, size: usize) -> u64 {
    let mut w = [0; 8];
    // SAFETY: per the contract.
    unsafe { abi_pull_host_bytes(stack, off, &mut w[..size], size) };
    u64::from_le_bytes(w)
}

/// The guest's stack slot `slot` above the return address.
fn guest_slot(cpu: &Cpu, slot: i32) -> u64 {
    cpu.gpr[RSP as usize] + 8 + 8 * slot as u64
}

fn abi_guest_struct_in(st: &AbiStruct, cpu: &Cpu, va: &mut AbiVaList, buf: &mut [u8]) {
    let (cls, n, nint, nsse) = abi_sysv_classify(st);
    if n != 0 && va.gi as usize + nint <= ABI_GUEST_INT_REGS && va.gf as usize + nsse <= ABI_GUEST_FP_REGS {
        for (k, &c) in cls[..n].iter().enumerate() {
            let w = if c == b'I' {
                va.gi += 1;
                cpu.gpr[ABI_GUEST_INT_REG[va.gi as usize - 1] as usize]
            } else {
                va.gf += 1;
                cpu.xmm.0[va.gf as usize - 1].lo
            };
            abi_put_word(buf, 8 * k, w, 8);
        }
    } else {
        for k in 0..abi_struct_words(st) {
            abi_put_word(buf, 8 * k, ld(guest_slot(cpu, va.gslot), 8), 8);
            va.gslot += 1;
        }
    }
    abi_zero_tail(st, buf);
}

fn abi_guest_next(cpu: &Cpu, fp: bool, va: &mut AbiVaList) -> u64 {
    if fp && (va.gf as usize) < ABI_GUEST_FP_REGS {
        va.gf += 1;
        return cpu.xmm.0[va.gf as usize - 1].lo;
    }
    if !fp && (va.gi as usize) < ABI_GUEST_INT_REGS {
        va.gi += 1;
        return cpu.gpr[ABI_GUEST_INT_REG[va.gi as usize - 1] as usize];
    }
    va.gslot += 1;
    ld(guest_slot(cpu, va.gslot - 1), 8)
}

/// A long double from the next even stack slot, as a double's bits.
fn abi_guest_long_double(cpu: &Cpu, va: &mut AbiVaList) -> u64 {
    va.gslot += va.gslot & 1;
    let at = guest_slot(cpu, va.gslot);
    let d = abi_f80_to_double(ld(at, 8), ld(at + 8, 2) as u16);
    va.gslot += 2;
    d.to_bits()
}

/// Puts a structure argument where Apple's arm64 passes it.
fn abi_host_struct_out(st: &AbiStruct, buf: &[u8], call: &mut AbiCall, off: &mut usize) -> Result<(), i32> {
    let hfa = abi_hfa(st);
    let words = abi_struct_words(st);
    let size = usize::from(st.size);
    if hfa != 0 {
        let step = abi_class_size(hfa);
        if call.nv as usize + usize::from(st.nmember) <= ABI_HOST_FP_REGS {
            for k in 0..usize::from(st.nmember) {
                call.v[call.nv as usize] = abi_word(buf, k * step, step);
                call.nv += 1;
            }
            return Ok(());
        }
        call.nv = ABI_HOST_FP_REGS as i32;
        return abi_push_host_bytes(call, off, &buf[..size], step);
    }
    if st.size > ABI_SMALL_STRUCT {
        let first = call.nmem as usize;
        call.nmem += words as i32;
        for k in 0..words {
            call.mem[first + k] = abi_word(buf, 8 * k, (size - 8 * k).min(8));
        }
        let ptr = (&raw mut call.mem[first]) as u64;
        if (call.nx as usize) < ABI_HOST_INT_REGS {
            call.x[call.nx as usize] = ptr;
            call.nx += 1;
            return Ok(());
        }
        return abi_push_host_stack(call, off, ptr, 8);
    }
    if call.nx as usize + words <= ABI_HOST_INT_REGS {
        for k in 0..words {
            call.x[call.nx as usize] = abi_word(buf, 8 * k, 8);
            call.nx += 1;
        }
        return Ok(());
    }
    call.nx = ABI_HOST_INT_REGS as i32;
    abi_push_host_bytes(call, off, &buf[..words * 8], 8)
}

/// The call to make for the guest's arguments.
///
/// # Safety
///
/// The guest's arguments readable.
unsafe fn read_guest(sig: &AbiSig, cpu: &Cpu, call: &mut AbiCall) -> Result<(), i32> {
    if sig.nargs < 0 || sig.nargs > ABI_MAX_ARGS as i32 {
        return Err(ETOOLONG);
    }
    let ret = sig.ret as u8;
    if !abi_is_ret_class(ret) {
        ocerz_log!("abi: result has class '{}', which no signature can name\n", ret as char);
        return Err(EUNSUP);
    }
    if ret == b'{' && !abi_struct_valid(&sig.ret_struct) {
        ocerz_log!("abi: the result structure has a layout no notation describes\n");
        return Err(EUNSUP);
    }
    // SAFETY: the words before the result buffer are integers and a pointer.
    unsafe {
        core::ptr::write_bytes(
            core::ptr::from_mut(call).cast::<u8>(),
            0,
            core::mem::offset_of!(AbiCall, ret),
        )
    };
    let mut va = AbiVaList::default();
    let mut host_off = 0;
    if ret == b'{' {
        if sig.ret_struct.size > ABI_SMALL_STRUCT {
            call.guest_ret = abi_guest_next(cpu, false, &mut va);
        }
        if abi_host_indirect(&sig.ret_struct) {
            call.x8 = call.ret.as_mut_ptr().cast();
        }
    }
    let window = size_of_val(&call.stack);
    for i in 0..sig.nargs as usize {
        let c = sig.arg[i] as u8;
        let fp = abi_is_fp(c);
        if !abi_is_arg_class(c) {
            ocerz_log!(
                "abi: argument {} has class '{}', which no signature can name\n",
                i,
                c as char
            );
            return Err(EUNSUP);
        }
        if c == b'{' {
            let st = &sig.arg_struct[i];
            let mut buf: StructBuf = [0; ABI_STRUCT_BYTES as usize + 16];
            if !abi_struct_valid(st) {
                ocerz_log!(
                    "abi: argument {} is a structure with a layout no notation describes\n",
                    i
                );
                return Err(EUNSUP);
            }
            abi_guest_struct_in(st, cpu, &mut va, &mut buf);
            abi_struct_pointers(st, &mut buf, true);
            if abi_host_struct_out(st, &buf, call, &mut host_off).is_err() {
                ocerz_log!(
                    "abi: argument {} spills past the {}-byte host argument window\n",
                    i,
                    window
                );
                return Err(ETOOLONG);
            }
            continue;
        }
        let raw = if c == b'D' {
            abi_guest_long_double(cpu, &mut va)
        } else {
            abi_guest_next(cpu, fp, &mut va)
        };
        let val = match c {
            b'p' => to_host(raw),
            b'c' => {
                let mut func = 0;
                // SAFETY: the signature's callback notation is a C string.
                if unsafe { abi_callback_convert(raw, sig.cb[i].as_ptr(), &raw mut func) } != OK {
                    diag!(
                        "ocerz: abi: argument {i} is guest function {}, which could not be bound to a callback \
                         trampoline, so the call is refused\n",
                        Hx(raw)
                    );
                    return Err(EUNSUP);
                }
                to_host(func)
            }
            b'k' => {
                let (mut val, mut owned) = (0, 0);
                // SAFETY: the signature's block notation is a C string.
                let rc =
                    unsafe { crate::blocks::block_to_native(raw, sig.cb[i].as_ptr(), &raw mut val, &raw mut owned) };
                if rc != OK {
                    diag!(
                        "ocerz: abi: argument {i} is block {}, which could not be made a block native code can call, \
                         so the call is refused\n",
                        Hx(raw)
                    );
                    return Err(EUNSUP);
                }
                if owned != 0 {
                    call.owned[call.nowned as usize] = owned;
                    call.nowned += 1;
                }
                val
            }
            b'T' => abi_dtime(raw, true),
            _ => abi_narrow(c, raw),
        };
        if fp && (call.nv as usize) < ABI_HOST_FP_REGS {
            call.v[call.nv as usize] = val;
            call.nv += 1;
        } else if !fp && (call.nx as usize) < ABI_HOST_INT_REGS {
            call.x[call.nx as usize] = val;
            call.nx += 1;
        } else if abi_push_host_stack(call, &mut host_off, val, abi_class_size(c)).is_err() {
            ocerz_log!(
                "abi: argument {} spills past the {}-byte host argument window\n",
                i,
                window
            );
            return Err(ETOOLONG);
        }
    }
    call.nstack = host_off.div_ceil(8) as i32;
    Ok(())
}

/// Port of C `ocerz_abi_read_guest` (src/abi.c:1096).
///
/// # Safety
///
/// Each null or valid; the guest's arguments readable.
pub unsafe fn abi_read_guest(sig: *const AbiSig, cpu: *const Cpu, call: *mut AbiCall) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if sig.is_null() || cpu.is_null() || call.is_null() {
            return EUNDEF;
        }
        (*call).nowned = 0;
        match read_guest(&*sig, &*cpu, &mut *call) {
            Ok(()) => OK,
            Err(rc) => {
                abi_release_owned(call);
                rc
            }
        }
    }
}

/// Port of C `ocerz_abi_release_owned` (src/abi.c:1108).
///
/// # Safety
///
/// `call` null or a call record.
pub unsafe fn abi_release_owned(call: *mut AbiCall) {
    // SAFETY: per the contract.
    let Some(call) = (unsafe { call.as_mut() }) else { return };
    for &b in call.owned[..call.nowned as usize].iter().rev() {
        crate::blocks::block_release(b);
    }
    call.nowned = 0;
}

/// Port of C `ocerz_abi_va_start` (src/abi.c:1117).
///
/// # Safety
///
/// Each null or valid.
pub unsafe fn abi_va_start(named: *const AbiSig, cpu: *const Cpu, va: *mut AbiVaList) -> i32 {
    // SAFETY: per the contract.
    let (Some(named), Some(cpu), Some(va)) = (unsafe { named.as_ref() }, unsafe { cpu.as_ref() }, unsafe {
        va.as_mut()
    }) else {
        return EUNDEF;
    };
    if named.nargs < 0 || named.nargs > ABI_MAX_ARGS as i32 {
        return ETOOLONG;
    }
    *va = AbiVaList::default();
    if named.ret as u8 == b'{' {
        if !abi_struct_valid(&named.ret_struct) {
            return EUNSUP;
        }
        if named.ret_struct.size > ABI_SMALL_STRUCT {
            va.gi += 1;
        }
    }
    for i in 0..named.nargs as usize {
        let c = named.arg[i] as u8;
        if c == b'{' {
            let mut buf: StructBuf = [0; ABI_STRUCT_BYTES as usize + 16];
            if !abi_struct_valid(&named.arg_struct[i]) {
                return EUNSUP;
            }
            abi_guest_struct_in(&named.arg_struct[i], cpu, va, &mut buf);
        } else if abi_is_arg_class(c) {
            abi_guest_next(cpu, abi_is_fp(c), va);
        } else {
            return EUNSUP;
        }
    }
    OK
}

/// Port of C `ocerz_abi_va_arg` (src/abi.c:1149).
///
/// # Safety
///
/// Each null or valid.
pub unsafe fn abi_va_arg(va: *mut AbiVaList, cpu: *const Cpu, cls: c_char, out: *mut u64) -> i32 {
    // SAFETY: per the contract.
    let (Some(va), Some(cpu), Some(out)) = (unsafe { va.as_mut() }, unsafe { cpu.as_ref() }, unsafe { out.as_mut() })
    else {
        return EUNDEF;
    };
    *out = 0;
    let cls = cls as u8;
    if !matches!(cls, b'i' | b'u' | b'l' | b'L' | b'p' | b'd' | b'D') {
        return EUNSUP;
    }
    // a long double is never in a register: the next even stack slot holds its 80 bits, and the host's long double is
    // a double, which is what comes out (as for a named D argument)
    if cls == b'D' {
        *out = abi_guest_long_double(cpu, va);
        return OK;
    }
    let raw = abi_guest_next(cpu, cls == b'd', va);
    *out = if cls == b'p' {
        to_host(raw)
    } else {
        abi_narrow(cls, raw)
    };
    OK
}

fn abi_guest_struct_result(st: &AbiStruct, cpu: &mut Cpu, call: &AbiCall) {
    const REG: [u32; 2] = [RAX, RDX];
    let mut buf: StructBuf = [0; ABI_STRUCT_BYTES as usize + 16];
    let hfa = abi_hfa(st);
    let size = usize::from(st.size);
    let words = |src: &[u64], buf: &mut [u8]| {
        for (k, &w) in src.iter().enumerate().take(size.div_ceil(8)) {
            abi_put_word(buf, 8 * k, w, (size - 8 * k).min(8));
        }
    };
    if hfa != 0 {
        let step = abi_class_size(hfa);
        for k in 0..usize::from(st.nmember) {
            abi_put_word(&mut buf, k * step, call.rv[k], step);
        }
    } else if st.size > ABI_SMALL_STRUCT {
        words(&call.ret, &mut buf);
    } else {
        words(&call.rx, &mut buf);
    }
    abi_struct_pointers(st, &mut buf, false);
    let (cls, n, _, _) = abi_sysv_classify(st);
    if n == 0 {
        abi_guest_write(call.guest_ret, &buf[..size]);
        cpu.gpr[RAX as usize] = call.guest_ret;
        return;
    }
    let (mut ri, mut si) = (0, 0);
    for (k, &c) in cls[..n].iter().enumerate() {
        let w = abi_word(&buf, 8 * k, 8);
        if c == b'I' {
            cpu.gpr[REG[ri] as usize] = w;
            ri += 1;
        } else {
            cpu.xmm.0[si].lo = w;
            cpu.xmm.0[si].hi = 0;
            si += 1;
        }
    }
}

/// Returns to the guest's caller.
fn guest_return(cpu: &mut Cpu) {
    let rsp = cpu.gpr[RSP as usize];
    cpu.rip = ld(rsp, 8);
    cpu.gpr[RSP as usize] = rsp + 8;
}

fn abi_set_xmm0(cpu: &mut Cpu, v: u64) {
    cpu.xmm.0[0].lo = v;
    cpu.xmm.0[0].hi = 0;
}

fn abi_write_scalar_result(ret: u8, cpu: &mut Cpu, rx0: u64, rv0: u64) {
    match ret {
        b'v' => cpu.gpr[RAX as usize] = 0,
        b'p' => cpu.gpr[RAX as usize] = to_guest(rx0),
        b'T' => cpu.gpr[RAX as usize] = abi_dtime(rx0, false),
        b'f' => abi_set_xmm0(cpu, u64::from(rv0 as u32)),
        b'd' => abi_set_xmm0(cpu, rv0),
        _ => cpu.gpr[RAX as usize] = abi_narrow(ret, rx0),
    }
    guest_return(cpu);
}

/// A function a native call answers: the guest's own when it is one of ocerz's callbacks onto guest code, guest code
/// itself, or else a thunk the guest can call, made once per native function.
///
/// # Safety
///
/// `notation` a C string.
unsafe fn abi_function_to_guest(native: u64, notation: *const c_char) -> u64 {
    if native == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let mut guest = 0;
        if !abi_callback_sig(native as *const c_void, &raw mut guest).is_null() && guest != 0 {
            return guest;
        }
        let as_guest = to_guest(native);
        if abi_is_guest_code(as_guest) != 0 {
            return as_guest;
        }
        let thunk =
            crate::bridge::bridge_native_thunk(native as *const c_void, c"(returned function)".as_ptr(), notation);
        if thunk == 0 {
            diag!(
                "ocerz: abi: native code returned function {} ({}), and no thunk could be made for the guest to call \
                 it, so the guest is handed null\n",
                Hx(native),
                crate::util::cs(notation)
            );
        }
        thunk
    }
}

/// Port of C `ocerz_abi_write_result` (src/abi.c:1223).
///
/// # Safety
///
/// Each null or valid; a structure result's guest pointer writable.
pub unsafe fn abi_write_result(sig: *const AbiSig, cpu: *mut Cpu, call: *const AbiCall) {
    // SAFETY: per the contract.
    unsafe {
        let (Some(sig), Some(cpu), Some(call)) = (sig.as_ref(), cpu.as_mut(), call.as_ref()) else {
            return;
        };
        match sig.ret as u8 {
            b'D' => {
                crate::x87::x87_push(cpu, f64::from_bits(call.rv[0]));
                guest_return(cpu);
            }
            b'c' => {
                cpu.gpr[RAX as usize] = abi_function_to_guest(call.rx[0], sig.ret_cb.as_ptr());
                guest_return(cpu);
            }
            b'k' => {
                let mut g = 0;
                let rc =
                    crate::blocks::block_result_to_guest(call.rx[0], sig.ret_cb.as_ptr(), call.borrowed, &raw mut g);
                if rc != OK {
                    diag!(
                        "ocerz: abi: native code returned block {}, which could not be made a block guest code can \
                         call, so the guest is handed null\n",
                        Hx(call.rx[0])
                    );
                }
                cpu.gpr[RAX as usize] = g;
                guest_return(cpu);
            }
            b'{' => {
                abi_guest_struct_result(&sig.ret_struct, cpu, call);
                guest_return(cpu);
            }
            ret => abi_write_scalar_result(ret, cpu, call.rx[0], call.rv[0]),
        }
    }
}

fn register_only(sig: &AbiSig) -> bool {
    if sig.nargs < 0 || sig.nargs > ABI_MAX_ARGS as i32 {
        return false;
    }
    let ret = sig.ret as u8;
    if ret != b'v' && !abi_is_scalar_class(ret) {
        return false;
    }
    let (mut ni, mut nf) = (0, 0);
    sig.arg[..sig.nargs as usize].iter().all(|&c| {
        let c = c as u8;
        if !abi_is_scalar_class(c) {
            return false;
        }
        if abi_is_fp(c) {
            nf += 1;
        } else {
            ni += 1;
        }
        nf <= ABI_GUEST_FP_REGS && ni <= ABI_GUEST_INT_REGS
    })
}

/// Port of C `ocerz_abi_register_only` (src/abi.c:1281).
///
/// # Safety
///
/// `sig` null or valid.
pub unsafe fn abi_register_only(sig: *const AbiSig) -> i32 {
    // SAFETY: per the contract.
    i32::from(unsafe { sig.as_ref() }.is_some_and(register_only))
}

/// Port of C `ocerz_abi_xmm_contract` (src/abi.c:1299): the xmm registers the arguments are read from and the result
/// is written to.
///
/// # Safety
///
/// `sig` null or valid, `in_` and `out` writable.
pub unsafe fn abi_xmm_contract(sig: *const AbiSig, in_: *mut u16, out: *mut u16) {
    let (mut read, mut written) = (0u16, 0);
    let mut nf = 0;
    // SAFETY: per the contract.
    if let Some(sig) = unsafe { sig.as_ref() } {
        for &c in sig.arg.iter().take(sig.nargs.max(0) as usize) {
            let c = c as u8;
            if c == b'{' {
                read = (1 << ABI_GUEST_FP_REGS) - 1;
                nf = ABI_GUEST_FP_REGS;
            } else if abi_is_fp(c) && nf < ABI_GUEST_FP_REGS {
                read |= 1 << nf;
                nf += 1;
            }
        }
        written = match sig.ret as u8 {
            b'f' | b'd' => 1,
            b'{' => 3,
            _ => 0,
        };
    }
    // SAFETY: per the contract.
    unsafe {
        *in_ = read;
        *out = written;
    }
}

/// Port of C `ocerz_abi_perform_registers` (src/abi.c:1321).
///
/// # Safety
///
/// `sig` one [`abi_register_only`] accepts, `func` a native function of it, `cpu` valid.
pub unsafe fn abi_perform_registers(sig: *const AbiSig, func: *const c_void, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (sig, cpu) = (&*sig, &mut *cpu);
        let mut x = [0u64; ABI_HOST_INT_REGS];
        let mut v = [0u64; ABI_HOST_FP_REGS];
        let (mut rx, mut rv) = ([0u64; 2], [0u64; 4]);
        let (mut gi, mut gf) = (0, 0);
        for &c in &sig.arg[..sig.nargs as usize] {
            let c = c as u8;
            if abi_is_fp(c) {
                v[gf] = abi_narrow(c, cpu.xmm.0[gf].lo);
                gf += 1;
            } else {
                let raw = cpu.gpr[ABI_GUEST_INT_REG[gi] as usize];
                x[gi] = match c {
                    b'p' => to_host(raw),
                    b'T' => abi_dtime(raw, true),
                    _ => abi_narrow(c, raw),
                };
                gi += 1;
            }
        }
        let fpcr = abi_round_swap(ABI_ROUND_NEAREST);
        ocerz_abi_call_native(
            func,
            x.as_ptr(),
            v.as_ptr(),
            core::ptr::null(),
            0,
            core::ptr::null_mut(),
            rx.as_mut_ptr(),
            rv.as_mut_ptr(),
        );
        abi_round_swap(fpcr & ABI_ROUND_MASK);
        abi_write_scalar_result(sig.ret as u8, cpu, rx[0], rv[0]);
    }
    STEP_OK as i32
}

/// # Safety
///
/// As [`abi_perform`].
#[inline(never)]
unsafe fn abi_perform_general(sig: *const AbiSig, func: *const c_void, cpu: *mut Cpu, borrowed: i32) -> i32 {
    let mut call = MaybeUninit::<AbiCall>::zeroed();
    // SAFETY: an all-zero call record is valid; per the contract.
    unsafe {
        let call = call.assume_init_mut();
        if abi_read_guest(sig, cpu, call) != OK {
            return STEP_FATAL as i32;
        }
        call.borrowed = borrowed;
        let fpcr = abi_round_swap(ABI_ROUND_NEAREST);
        ocerz_abi_call_native(
            func,
            call.x.as_ptr(),
            call.v.as_ptr(),
            call.stack.as_ptr(),
            call.nstack as u64 * 8,
            call.x8,
            call.rx.as_mut_ptr(),
            call.rv.as_mut_ptr(),
        );
        abi_round_swap(fpcr & ABI_ROUND_MASK);
        abi_write_result(sig, cpu, call);
        abi_release_owned(call);
    }
    STEP_OK as i32
}

/// # Safety
///
/// As [`abi_perform`].
unsafe fn perform(sig: *const AbiSig, func: *const c_void, cpu: *mut Cpu, borrowed: i32) -> i32 {
    if sig.is_null() || func.is_null() || cpu.is_null() {
        ocerz_fatal!("abi: a crossing with no signature, no address or no cpu\n");
        return STEP_FATAL as i32;
    }
    // SAFETY: per the contract.
    unsafe {
        if register_only(&*sig) {
            abi_perform_registers(sig, func, cpu)
        } else {
            abi_perform_general(sig, func, cpu, borrowed)
        }
    }
}

/// Port of C `ocerz_abi_perform` (src/abi.c:1370): the guest's call made into the native `func`.
///
/// # Safety
///
/// `sig` a parsed signature of `func`, `cpu` at the guest's call.
pub unsafe fn abi_perform(sig: *const AbiSig, func: *const c_void, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { perform(sig, func, cpu, 0) }
}

/// Port of C `ocerz_abi_perform_borrowed` (src/abi.c:1381): [`abi_perform`] for a call whose block result the caller
/// borrows.
///
/// # Safety
///
/// As [`abi_perform`].
pub unsafe fn abi_perform_borrowed(sig: *const AbiSig, func: *const c_void, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { perform(sig, func, cpu, 1) }
}

/// One notation parsed once.  Never freed or changed once published.
struct AbiShape {
    next: *const AbiShape,
    sig: AbiSig,
    notation: CString,
}

/// One slot of the callback bank.  `used` is 0, 1 for a guest function, 2 for a foreign dispatcher.
struct AbiCallback {
    guest_fn: AtomicU64,
    shape: AtomicPtr<AbiShape>,
    /// 1 + the next slot of the hash chain.
    next: AtomicU32,
    used: AtomicI32,
}

const ABI_SHAPE_BUCKETS: usize = 1024;
const ABI_CB_BUCKETS: usize = 16384;

static G_ABI_CB: [AbiCallback; ABI_CALLBACK_SLOTS as usize] = [const {
    AbiCallback {
        guest_fn: AtomicU64::new(0),
        shape: AtomicPtr::new(core::ptr::null_mut()),
        next: AtomicU32::new(0),
        used: AtomicI32::new(0),
    }
}; ABI_CALLBACK_SLOTS as usize];
static G_ABI_CB_N: AtomicU32 = AtomicU32::new(0);
static G_ABI_SHAPES: [AtomicPtr<AbiShape>; ABI_SHAPE_BUCKETS] =
    [const { AtomicPtr::new(core::ptr::null_mut()) }; ABI_SHAPE_BUCKETS];
static G_ABI_CB_BUCKET: [AtomicU32; ABI_CB_BUCKETS] = [const { AtomicU32::new(0) }; ABI_CB_BUCKETS];
static G_ABI_CB_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Runs `f` under the interning lock.
fn abi_locked<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: a static initialised mutex, unlocked by the same thread.
    unsafe {
        libc::pthread_mutex_lock(G_ABI_CB_LOCK.get());
        let r = f();
        libc::pthread_mutex_unlock(G_ABI_CB_LOCK.get());
        r
    }
}

/// Port of C `ocerz_abi_postfork_child` (src/abi.c:1421).
pub fn abi_postfork_child() {
    // SAFETY: the child has one thread.
    unsafe { *G_ABI_CB_LOCK.get() = libc::PTHREAD_MUTEX_INITIALIZER };
}

fn bank_start() -> usize {
    ocerz_abi_callback_bank.as_ptr() as usize
}

fn abi_callback_capacity() -> u32 {
    let n = (ocerz_abi_callback_bank_end.as_ptr() as usize - bank_start()) / ABI_CALLBACK_STRIDE as usize;
    n.min(ABI_CALLBACK_SLOTS as usize) as u32
}

fn abi_callback_address(slot: u32) -> *mut c_void {
    (bank_start() + slot as usize * ABI_CALLBACK_STRIDE as usize) as *mut c_void
}

fn abi_notation_hash(s: &[u8]) -> u32 {
    s.iter()
        .fold(2_166_136_261u32, |h, &c| (h ^ u32::from(c)).wrapping_mul(16_777_619))
}

fn abi_callback_hash(guest_fn: u64, shape: *const AbiShape) -> usize {
    let k = guest_fn.wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ (shape as u64 >> 4).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
    (k ^ (k >> 31)) as usize & (ABI_CB_BUCKETS - 1)
}

/// The shape of `notation`, parsed the first time.  With the lock.
fn abi_shape_locked(guest_fn: u64, notation: &[u8]) -> Option<*const AbiShape> {
    let head = &G_ABI_SHAPES[abi_notation_hash(notation) as usize & (ABI_SHAPE_BUCKETS - 1)];
    let mut s = head.load(Relaxed).cast_const();
    // SAFETY: published shapes live for ever.
    while let Some(shape) = unsafe { s.as_ref() } {
        if shape.notation.as_bytes() == notation {
            return Some(s);
        }
        s = shape.next;
    }
    let shown = String::from_utf8_lossy(notation);
    let Ok(sig) = parse(notation) else {
        ocerz_log!(
            "abi: callback {} is declared {}, which does not parse\n",
            Hx(guest_fn),
            shown
        );
        return None;
    };
    if sig.arg[..sig.nargs as usize].contains(&(b'c' as c_char)) {
        ocerz_log!(
            "abi: callback {} is declared {}, which takes a callback of its own\n",
            Hx(guest_fn),
            shown
        );
        return None;
    }
    let made = Box::into_raw(Box::new(AbiShape {
        next: head.load(Relaxed),
        sig,
        notation: CString::new(notation).ok()?,
    }));
    head.store(made, Release);
    Some(made)
}

/// Port of C `ocerz_abi_callback_intern` (src/abi.c:1488): the bank slot bound to guest function `guest_fn` under
/// `notation`.
///
/// # Safety
///
/// `notation` null or a C string.
pub unsafe fn abi_callback_intern(guest_fn: u64, notation: *const c_char) -> *mut c_void {
    let none = core::ptr::null_mut();
    if guest_fn == 0 || notation.is_null() {
        ocerz_log!("abi: a callback with no guest function or no signature cannot be interned\n");
        return none;
    }
    // SAFETY: per the contract.
    let notation = unsafe { cstr_bytes(notation) };
    if notation.len() >= ABI_CALLBACK_NOTATION_MAX as usize {
        ocerz_log!(
            "abi: callback {} has a signature longer than the {} characters one may have\n",
            Hx(guest_fn),
            ABI_CALLBACK_NOTATION_MAX - 1
        );
        return none;
    }
    abi_locked(|| {
        let Some(shape) = abi_shape_locked(guest_fn, notation) else {
            return none;
        };
        let bucket = &G_ABI_CB_BUCKET[abi_callback_hash(guest_fn, shape)];
        let mut k = bucket.load(Relaxed);
        while k != 0 {
            let e = &G_ABI_CB[k as usize - 1];
            if e.guest_fn.load(Relaxed) == guest_fn && e.shape.load(Relaxed).cast_const() == shape {
                return abi_callback_address(k - 1);
            }
            k = e.next.load(Relaxed);
        }
        let cap = abi_callback_capacity();
        let slot = G_ABI_CB_N.load(Relaxed);
        if slot >= cap {
            diag!(
                "ocerz: abi: the callback bank is exhausted: all {cap} slots are bound, so guest function {} declared \
                 {} gets none\n",
                Hx(guest_fn),
                String::from_utf8_lossy(notation)
            );
            return none;
        }
        let e = &G_ABI_CB[slot as usize];
        e.guest_fn.store(guest_fn, Relaxed);
        e.shape.store(shape.cast_mut(), Relaxed);
        e.next.store(bucket.load(Relaxed), Relaxed);
        e.used.store(1, Release);
        bucket.store(slot + 1, Relaxed);
        G_ABI_CB_N.store(slot + 1, Relaxed);
        abi_callback_address(slot)
    })
}

/// Port of C `ocerz_abi_callback_sig` (src/abi.c:1542): the signature and guest function a slot address is bound to.
///
/// # Safety
///
/// `guest_fn` null or writable.
pub unsafe fn abi_callback_sig(slot_address: *const c_void, guest_fn: *mut u64) -> *const AbiSig {
    let none = core::ptr::null();
    let (a, lo) = (slot_address as usize, bank_start());
    // SAFETY: per the contract.
    let mut guest_fn = unsafe { guest_fn.as_mut() };
    if let Some(g) = guest_fn.as_deref_mut() {
        *g = 0;
    }
    if a < lo || (a - lo) % ABI_CALLBACK_STRIDE as usize != 0 {
        return none;
    }
    let slot = (a - lo) / ABI_CALLBACK_STRIDE as usize;
    if slot >= abi_callback_capacity() as usize || G_ABI_CB[slot].used.load(Acquire) != 1 {
        return none;
    }
    let e = &G_ABI_CB[slot];
    if let Some(g) = guest_fn {
        *g = e.guest_fn.load(Relaxed);
    }
    // SAFETY: a used slot's shape lives for ever.
    unsafe { &raw const (*e.shape.load(Relaxed)).sig }
}

thread_local! {
    static T_BOUNCE_TARGET: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
}

/// The guest cpu of this thread, attaching one if it has none.
fn current_or_attached_cpu() -> *mut Cpu {
    let cpu = crate::vm::vm_current_cpu();
    if !cpu.is_null() {
        return cpu;
    }
    // SAFETY: the process VM.
    unsafe { crate::vm::thread_attach(crate::vm::vm_process()) }
}

/// Runs guest function `func` on `cpu` below its stack, as native code's callee.
///
/// # Safety
///
/// `cpu` this thread's, `call` a filled record.
unsafe fn run_callback(vm: *mut Vm, cpu: *mut Cpu, func: u64, call: &mut GuestCall, stack_top: u64) -> i32 {
    let mut saved = MaybeUninit::<crate::bridge::BridgeFrame>::zeroed();
    // SAFETY: per the contract; the frame is saved and restored around the guest call.
    unsafe {
        crate::bridge::bridge_guest_enter(saved.as_mut_ptr());
        let fpcr = abi_round_swap(abi_round_of_mxcsr((*cpu).mxcsr));
        let rc = crate::vm::vm_call_abi(vm, func, call, stack_top);
        abi_round_swap(fpcr & ABI_ROUND_MASK);
        crate::bridge::bridge_guest_leave(saved.as_ptr());
        rc
    }
}

/// Port of C `ocerz_abi_bounce` (src/abi.c:1578): where a native call into guest code is resumed.
pub extern "C" fn abi_bounce(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> u64 {
    let target = T_BOUNCE_TARGET.get();
    let cpu = current_or_attached_cpu();
    // SAFETY: this thread's cpu.
    unsafe {
        if cpu.is_null() || (*cpu).vm.is_null() || (*(*cpu).vm).exited != 0 || target == 0 {
            return 0;
        }
        let mut call: GuestCall = MaybeUninit::zeroed().assume_init();
        call.gpr = [a0, a1, a2, a3, a4, a5];
        let stack_top = ((*cpu).gpr[RSP as usize] - 128) & !0xf;
        run_callback((*cpu).vm, cpu, target, &mut call, stack_top);
        call.rax
    }
}

/// Port of C `ocerz_abi_bounce_from_fault` (src/abi.c:1609).
///
/// Native code that calls a guest function directly.  A crossing converts every guest function a signature says it
/// passes, but a program can also store an x86 function pointer where native code reads one: HandBrake points
/// stderr->_write at its own function to collect its log, and in native mode stderr is the host's FILE, so libc's
/// _swrite jumped into x86 code.  The fault that jump takes resumes the thread in ocerz_abi_bounce with the native
/// call's registers as they were, so the guest function runs as a callback with x0 to x5 as rdi to r9, and its rax goes
/// back to the native caller as x0.  That is right for a function taking only integers and pointers, which is every
/// libc hook of this kind; one taking floating point or a structure by value cannot be told apart and gets garbage
/// there.  Each such function is named once on stderr.  OCERZ_NO_NATIVE_BOUNCE=1 lets the fault stop the process.
///
/// # Safety
///
/// `pc_out` writable; called from the fault handler.
pub unsafe fn abi_bounce_from_fault(guest_fn: u64, pc_out: *mut u64) -> i32 {
    if env_set!(c"OCERZ_NO_NATIVE_BOUNCE") || abi_is_guest_code(guest_fn) == 0 {
        return 0;
    }
    static NAMED: [AtomicU64; 64] = [const { AtomicU64::new(0) }; 64];
    static NNAMED: AtomicU32 = AtomicU32::new(0);
    let n = (NNAMED.load(Relaxed) as usize).min(64);
    if !NAMED[..n].iter().any(|a| a.load(Relaxed) == guest_fn) {
        if n < 64 {
            NAMED[n].store(guest_fn, Relaxed);
            NNAMED.store(n as u32 + 1, Relaxed);
        }
        diag!(
            "ocerz: native: native code called guest function {} directly; it runs with its integer arguments\n",
            Hx(guest_fn)
        );
    }
    T_BOUNCE_TARGET.set(guest_fn);
    let bounce: extern "C" fn(u64, u64, u64, u64, u64, u64) -> u64 = abi_bounce;
    // SAFETY: per the contract.
    unsafe { *pc_out = bounce as usize as u64 };
    1
}

/// Port of C `ocerz_abi_is_guest_code` (src/abi.c:1634).
pub fn abi_is_guest_code(gptr: u64) -> i32 {
    unsafe extern "C" {
        fn _dyld_get_shared_cache_range(length: *mut usize) -> *const c_void;
    }
    if gptr < 0x10000 {
        return 0;
    }
    let host = g2h(gptr).cast::<c_void>().cast_const();
    // SAFETY: the address is only compared and looked up.
    unsafe {
        if crate::mem::host_in_guest_reservation(host) != 0 {
            return 1;
        }
        // Native mode maps everything the guest runs inside the arena, synthesized system libraries included.
        // Anonymous memory outside it is native code dyld never registered (libobjc's imp_implementationWithBlock
        // trampolines, a host's own JIT), and taking that for x86 ran arm64 bytes as guest code.
        if crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32 {
            return 0;
        }
        let mut cache_len = 0;
        let cache = _dyld_get_shared_cache_range(&raw mut cache_len);
        if !cache.is_null() && (host as usize).wrapping_sub(cache as usize) < cache_len {
            return 0;
        }
        let mut info: libc::Dl_info = core::mem::zeroed();
        i32::from(libc::dladdr(host, &raw mut info) == 0)
    }
}

/// Port of C `ocerz_abi_callback_convert` (src/abi.c:1658): what native code is to be handed for guest function `gptr`.
///
/// # Safety
///
/// `notation` a C string, `out` null or writable.
pub unsafe fn abi_callback_convert(gptr: u64, notation: *const c_char, out: *mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let Some(out) = out.as_mut() else { return EUNDEF };
        *out = 0;
        if gptr == 0 {
            return OK;
        }
        if abi_is_guest_code(gptr) == 0 {
            *out = gptr;
            return OK;
        }
        let tramp = abi_callback_intern(gptr, notation);
        if tramp.is_null() {
            return EUNSUP;
        }
        *out = h2g(tramp);
        OK
    }
}

/// Gathers a structure argument of a native caller.
///
/// # Safety
///
/// `x`, `v` eight words, `stack` null or the caller's.
unsafe fn abi_host_struct_in(
    st: &AbiStruct,
    x: &[u64; 8],
    v: &[u64; 8],
    stack: *const u8,
    nx: &mut usize,
    nv: &mut usize,
    off: &mut usize,
    buf: &mut [u8],
) -> Result<(), i32> {
    let hfa = abi_hfa(st);
    let words = abi_struct_words(st);
    let size = usize::from(st.size);
    buf[..words * 8].fill(0);
    // SAFETY: per the contract.
    unsafe {
        if hfa != 0 {
            let step = abi_class_size(hfa);
            if *nv + usize::from(st.nmember) <= ABI_HOST_FP_REGS {
                for k in 0..usize::from(st.nmember) {
                    abi_put_word(buf, k * step, v[*nv], step);
                    *nv += 1;
                }
                return Ok(());
            }
            *nv = ABI_HOST_FP_REGS;
            if stack.is_null() {
                return Err(EUNDEF);
            }
            abi_pull_host_bytes(stack, off, &mut buf[..size], step);
            return Ok(());
        }
        if st.size > ABI_SMALL_STRUCT {
            let ptr = if *nx < ABI_HOST_INT_REGS {
                *nx += 1;
                x[*nx - 1]
            } else if !stack.is_null() {
                abi_pull_host_stack(stack, off, 8)
            } else {
                return Err(EUNDEF);
            };
            if ptr == 0 {
                return Err(EFORMAT);
            }
            core::ptr::copy_nonoverlapping(ptr as *const u8, buf.as_mut_ptr(), size);
            return Ok(());
        }
        if *nx + words <= ABI_HOST_INT_REGS {
            for k in 0..words {
                abi_put_word(buf, 8 * k, x[*nx], 8);
                *nx += 1;
            }
        } else {
            *nx = ABI_HOST_INT_REGS;
            if stack.is_null() {
                return Err(EUNDEF);
            }
            abi_pull_host_bytes(stack, off, &mut buf[..words * 8], 8);
        }
    }
    abi_zero_tail(st, buf);
    Ok(())
}

/// Puts a structure argument where System V passes it; false when the guest's stack block is full.
fn abi_guest_struct_out(st: &AbiStruct, buf: &[u8], call: &mut GuestCall, gi: &mut usize, gf: &mut usize) -> bool {
    let (cls, n, nint, nsse) = abi_sysv_classify(st);
    if n != 0 && *gi + nint <= ABI_GUEST_INT_REGS && *gf + nsse <= ABI_GUEST_FP_REGS {
        for (k, &c) in cls[..n].iter().enumerate() {
            let w = abi_word(buf, 8 * k, 8);
            if c == b'I' {
                call.gpr[*gi] = w;
                *gi += 1;
            } else {
                call.xmm[*gf] = w;
                *gf += 1;
            }
        }
        return true;
    }
    let words = abi_struct_words(st);
    if call.nstack as usize + words > call.stack.len() {
        return false;
    }
    for k in 0..words {
        call.stack[call.nstack as usize] = abi_word(buf, 8 * k, 8);
        call.nstack += 1;
    }
    true
}

/// Writes a guest callee's structure result where the native caller expects it.
///
/// # Safety
///
/// `x8` writable for a large structure.
unsafe fn abi_host_struct_result(
    st: &AbiStruct,
    call: &GuestCall,
    guest_ret: u64,
    x8: *mut c_void,
    out_x: &mut [u64; 2],
    out_v: &mut [u64; 4],
) {
    let mut buf: StructBuf = [0; ABI_STRUCT_BYTES as usize + 16];
    let size = usize::from(st.size);
    let (cls, n, _, _) = abi_sysv_classify(st);
    if n == 0 {
        abi_guest_read(guest_ret, &mut buf[..size]);
    } else {
        let ireg = [call.rax, call.rdx];
        let sreg = [call.xmm0, call.xmm1];
        let (mut ri, mut si) = (0, 0);
        for (k, &c) in cls[..n].iter().enumerate() {
            let w = if c == b'I' {
                ri += 1;
                ireg[ri - 1]
            } else {
                si += 1;
                sreg[si - 1]
            };
            abi_put_word(&mut buf, 8 * k, w, 8);
        }
        abi_zero_tail(st, &mut buf);
    }
    abi_struct_pointers(st, &mut buf, true);
    let hfa = abi_hfa(st);
    if hfa != 0 {
        let step = abi_class_size(hfa);
        for k in 0..usize::from(st.nmember) {
            out_v[k] = abi_word(&buf, k * step, step);
        }
    } else if st.size > ABI_SMALL_STRUCT {
        // SAFETY: per the contract.
        unsafe { core::ptr::copy_nonoverlapping(buf.as_ptr(), x8.cast::<u8>(), size) };
    } else {
        out_x[0] = abi_word(&buf, 0, 8);
        out_x[1] = abi_word(&buf, 8, 8);
    }
}

/// The arguments and results of a native call into the bank.
struct NativeCall<'a> {
    x: &'a [u64; 8],
    v: &'a [u64; 8],
    stack: *const u8,
    x8: *mut c_void,
    out_x: &'a mut [u64; 2],
    out_v: &'a mut [u64; 4],
}

/// Port of C `abi_callback_dispatch` (src/abi.c:1777).
///
/// # Safety
///
/// The native caller's registers and stack.
unsafe fn dispatch_callback(slot: u32, n: NativeCall<'_>, entered_errno: i32, gs_out: &mut u64) {
    let used = G_ABI_CB.get(slot as usize).map_or(0, |e| e.used.load(Acquire));
    if used == 0 {
        diag!(
            "ocerz: abi: native code called callback slot {slot}, {}\n",
            if u64::from(slot) >= ABI_CALLBACK_SLOTS {
                "which lies outside the bank"
            } else {
                "to which no guest function was ever bound"
            }
        );
        return;
    }
    let e = &G_ABI_CB[slot as usize];
    let func = e.guest_fn.load(Relaxed);
    // SAFETY: a used slot's shape lives for ever.
    let shape = unsafe { &*e.shape.load(Relaxed) };
    let sig = &shape.sig;
    let notation = shape.notation.to_string_lossy();
    let what = || format!("guest function {} (callback slot {slot}, {notation})", Hx(func));

    if shape.notation.as_bytes().contains(&b'D') {
        diag!(
            "ocerz: abi: native code called {}, and a long double does not cross in that direction\n",
            what()
        );
        return;
    }
    let ret = sig.ret as u8;
    if ret == b'{' && abi_host_indirect(&sig.ret_struct) && n.x8.is_null() {
        diag!(
            "ocerz: abi: {} returns a structure through x8, and its native caller passed no buffer there\n",
            what()
        );
        return;
    }
    let cpu = current_or_attached_cpu();
    if cpu.is_null() {
        diag!(
            "ocerz: abi: native code called {} on a thread with no guest cpu, and no guest personality could be \
             attached to it\n",
            what()
        );
        return;
    }
    // SAFETY: this thread's cpu.
    let (vm, gs_base, rsp) = unsafe { ((*cpu).vm, (*cpu).gs_base, (*cpu).gpr[RSP as usize]) };
    // SAFETY: the cpu's VM.
    if vm.is_null() || unsafe { (*vm).exited } != 0 {
        return;
    }
    if gs_base != 0 {
        *gs_out = gs_base;
        ocerz_st(gs_base + crate::dyld::ERRNO_SLOT, 4, u64::from(entered_errno as u32));
    }

    // SAFETY: all-zero is a valid call record.
    let mut call: GuestCall = unsafe { MaybeUninit::zeroed().assume_init() };
    let mut owned = Vec::new();
    let (mut nx, mut nv, mut gi, mut gf) = (0, 0, 0, 0);
    let mut off = 0;
    let mut stack_top = (rsp - 128) & !0xf;
    let mut guest_ret = 0;
    if ret == b'{' && sig.ret_struct.size > ABI_SMALL_STRUCT {
        stack_top = (stack_top - u64::from(sig.ret_struct.size)) & !0xf;
        guest_ret = stack_top;
        call.gpr[gi] = guest_ret;
        gi += 1;
    }
    let slots = call.stack.len();
    let release = |owned: &[u64]| {
        for &b in owned.iter().rev() {
            crate::blocks::block_release(b);
        }
    };

    for i in 0..sig.nargs as usize {
        let c = sig.arg[i] as u8;
        let fp = abi_is_fp(c);
        if c == b'{' {
            let st = &sig.arg_struct[i];
            let mut buf: StructBuf = [0; ABI_STRUCT_BYTES as usize + 16];
            // SAFETY: per the contract.
            let got = unsafe { abi_host_struct_in(st, n.x, n.v, n.stack, &mut nx, &mut nv, &mut off, &mut buf) };
            if let Err(rc) = got {
                diag!(
                    "ocerz: abi: {} takes structure argument {i} {}\n",
                    what(),
                    if rc == EFORMAT {
                        "through a copy, and the native caller passed a null address"
                    } else {
                        "from the native caller's stack, and no stack was passed"
                    }
                );
                return release(&owned);
            }
            abi_struct_pointers(st, &mut buf, false);
            if !abi_guest_struct_out(st, &buf, &mut call, &mut gi, &mut gf) {
                diag!(
                    "ocerz: abi: {} stacks more than the {slots} eightbytes a guest call carries\n",
                    what()
                );
                return release(&owned);
            }
            continue;
        }
        let raw = if fp && nv < ABI_HOST_FP_REGS {
            nv += 1;
            n.v[nv - 1]
        } else if !fp && nx < ABI_HOST_INT_REGS {
            nx += 1;
            n.x[nx - 1]
        } else if !n.stack.is_null() {
            // SAFETY: the caller stacked it.
            unsafe { abi_pull_host_stack(n.stack, &mut off, abi_class_size(c)) }
        } else {
            diag!(
                "ocerz: abi: {} takes argument {i} from the native caller's stack, and no stack was passed\n",
                what()
            );
            return release(&owned);
        };
        let val = match c {
            b'p' => to_guest(raw),
            b'k' => {
                let (mut val, mut made) = (0, 0);
                // SAFETY: the signature's block notation is a C string.
                let rc = unsafe { crate::blocks::block_to_guest(raw, sig.cb[i].as_ptr(), &raw mut val, &raw mut made) };
                if rc != OK {
                    diag!(
                        "ocerz: abi: {} is handed native block {} as argument {i}, which could not be made a block \
                         guest code can call\n",
                        what(),
                        Hx(raw)
                    );
                    return release(&owned);
                }
                if made != 0 {
                    owned.push(made);
                }
                val
            }
            b'T' => abi_dtime(raw, false),
            _ => abi_narrow(c, raw),
        };
        if fp && gf < ABI_GUEST_FP_REGS {
            call.xmm[gf] = val;
            gf += 1;
        } else if !fp && gi < ABI_GUEST_INT_REGS {
            call.gpr[gi] = val;
            gi += 1;
        } else if (call.nstack as usize) < slots {
            call.stack[call.nstack as usize] = val;
            call.nstack += 1;
        } else {
            diag!(
                "ocerz: abi: {} stacks more than the {slots} eightbytes a guest call carries\n",
                what()
            );
            return release(&owned);
        }
    }

    // SAFETY: this thread's cpu and a filled record.
    let rc = unsafe { run_callback(vm, cpu, func, &mut call, stack_top) };
    // SAFETY: the cpu's VM.
    if rc != OK || unsafe { (*vm).exited } != 0 {
        return release(&owned);
    }
    // SAFETY: the signature's notations are C strings, x8 is the caller's buffer.
    unsafe {
        match ret {
            b'v' => {}
            b'c' => {
                let mut native = call.rax;
                if native != 0
                    && abi_is_guest_code(native) != 0
                    && abi_callback_convert(native, sig.ret_cb.as_ptr(), &raw mut native) != OK
                {
                    diag!(
                        "ocerz: abi: {} returned function {}, which could not be bound for native code, so native \
                         code is handed null\n",
                        what(),
                        Hx(call.rax)
                    );
                    native = 0;
                }
                n.out_x[0] = to_host(native);
            }
            b'k' => {
                if crate::blocks::block_result_to_native(call.rax, sig.ret_cb.as_ptr(), &raw mut n.out_x[0]) != OK {
                    diag!(
                        "ocerz: abi: {} returned block {}, which could not be made a block native code can call, so \
                         native code is handed null\n",
                        what(),
                        Hx(call.rax)
                    );
                }
            }
            b'{' => abi_host_struct_result(&sig.ret_struct, &call, guest_ret, n.x8, n.out_x, n.out_v),
            b'p' => n.out_x[0] = to_host(call.rax),
            b'f' => n.out_v[0] = u64::from(call.xmm0 as u32),
            b'd' => n.out_v[0] = call.xmm0,
            b'T' => n.out_x[0] = abi_dtime(call.rax, true),
            _ => n.out_x[0] = abi_narrow(ret, call.rax),
        }
    }
    release(&owned);
}

/// The dispatcher of the reserved slots.
static G_ABI_FOREIGN: AtomicPtr<()> = AtomicPtr::new(core::ptr::null_mut());

/// Port of C `ocerz_abi_callback_reserve` (src/abi.c:1945): a slot whose calls go to `dispatch`.
///
/// # Safety
///
/// `slot_out` writable.
pub unsafe fn abi_callback_reserve(dispatch: AbiForeignDispatch, slot_out: *mut u32) -> *mut c_void {
    abi_locked(|| {
        let cap = abi_callback_capacity();
        let slot = G_ABI_CB_N.load(Relaxed);
        if slot >= cap {
            diag!("ocerz: abi: the callback bank is exhausted ({cap} slots)\n");
            return core::ptr::null_mut();
        }
        G_ABI_CB_N.store(slot + 1, Relaxed);
        G_ABI_FOREIGN.store(dispatch.map_or(core::ptr::null_mut(), |f| f as *mut ()), Release);
        G_ABI_CB[slot as usize].used.store(2, Release);
        // SAFETY: per the contract.
        unsafe { *slot_out = slot };
        abi_callback_address(slot)
    })
}

/// Port of C `ocerz_abi_callback_dispatch` (src/abi.c:1964): where the bank's trampolines arrive.
///
/// # Safety
///
/// Called only from abicall.s with the native caller's registers.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_abi_callback_dispatch(
    slot: u32,
    x: *const u64,
    v: *const u64,
    stack: *const u8,
    x8: *mut c_void,
    out_x: *mut u64,
    out_v: *mut u64,
) {
    // SAFETY: per the contract.
    unsafe {
        if G_ABI_CB.get(slot as usize).is_some_and(|e| e.used.load(Acquire) == 2) {
            let f = G_ABI_FOREIGN.load(Acquire);
            if let Some(f) = core::mem::transmute::<*mut (), AbiForeignDispatch>(f) {
                f(slot, x, v, stack, x8, out_x, out_v);
            }
            return;
        }
        let entered = *libc::__error();
        let mut gs = 0;
        if x.is_null() || v.is_null() || out_x.is_null() || out_v.is_null() {
            diag!("ocerz: abi: callback slot {slot} was dispatched without its argument or result words\n");
        } else {
            let (out_x, out_v) = (&mut *out_x.cast::<[u64; 2]>(), &mut *out_v.cast::<[u64; 4]>());
            *out_x = [0; 2];
            *out_v = [0; 4];
            let call = NativeCall {
                x: &*x.cast(),
                v: &*v.cast(),
                stack,
                x8,
                out_x,
                out_v,
            };
            dispatch_callback(slot, call, entered, &mut gs);
        }
        *libc::__error() = if gs != 0 {
            ld(gs + crate::dyld::ERRNO_SLOT, 4) as i32
        } else {
            entered
        };
    }
}
