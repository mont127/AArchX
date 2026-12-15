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
use crate::vm::GuestCall;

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

// TODO(port): C macro OCERZ_ABI_ROUND_MASK = 0xc00000ull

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

/// Port of C `ocerz_abi_round_swap` (include/ocerz/abi.h).
pub fn abi_round_swap(mode: u64) -> u64 {
    todo!("port ocerz_abi_round_swap")
}

/// Port of C `ocerz_abi_round_of_mxcsr` (include/ocerz/abi.h).
pub fn abi_round_of_mxcsr(mxcsr: u32) -> u64 {
    todo!("port ocerz_abi_round_of_mxcsr")
}

/// C `ABI_GUEST_INT_REGS` (src/abi.c:280).
const ABI_GUEST_INT_REGS: u64 = 6u64;

/// C `ABI_GUEST_FP_REGS` (src/abi.c:281).
const ABI_GUEST_FP_REGS: u64 = 8u64;

/// C `ABI_HOST_INT_REGS` (src/abi.c:282).
const ABI_HOST_INT_REGS: u64 = 8u64;

/// C `ABI_HOST_FP_REGS` (src/abi.c:283).
const ABI_HOST_FP_REGS: u64 = 8u64;

/// C `ABI_HOST_HFA_MAX` (src/abi.c:284).
const ABI_HOST_HFA_MAX: u64 = 4u64;

/// C `ABI_STRUCT_DEPTH` (src/abi.c:285).
const ABI_STRUCT_DEPTH: u64 = 8u64;

/// C `ABI_SMALL_STRUCT` (src/abi.c:286).
const ABI_SMALL_STRUCT: u64 = 16u64;

// TODO(port): initializer at src/abi.c:288
/// C `static const uint8_t[6] abi_guest_int_reg` (src/abi.c:288).
static ABI_GUEST_INT_REG: crate::util::RacyCell<[u8; 6]> =
    // SAFETY: all-zero bytes are a valid `[u8; 6]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `abi_is_scalar_class` (src/abi.c:292).
fn abi_is_scalar_class(c: c_char) -> i32 {
    todo!("port abi_is_scalar_class")
}

/// Port of C `abi_is_arg_class` (src/abi.c:303).
fn abi_is_arg_class(c: c_char) -> i32 {
    todo!("port abi_is_arg_class")
}

/// Port of C `abi_is_ret_class` (src/abi.c:308).
fn abi_is_ret_class(c: c_char) -> i32 {
    todo!("port abi_is_ret_class")
}

/// Port of C `abi_is_fp` (src/abi.c:313).
fn abi_is_fp(c: c_char) -> i32 {
    todo!("port abi_is_fp")
}

/// Port of C `abi_f80_to_double` (src/abi.c:318).
fn abi_f80_to_double(mant: u64, se: u16) -> f64 {
    todo!("port abi_f80_to_double")
}

/// Port of C `abi_class_size` (src/abi.c:331).
fn abi_class_size(c: c_char) -> i32 {
    todo!("port abi_class_size")
}

/// Port of C `abi_align_up` (src/abi.c:345).
fn abi_align_up(n: usize, align: usize) -> usize {
    todo!("port abi_align_up")
}

/// Port of C `abi_reject` (src/abi.c:350).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_reject(notation: *const c_char, c: c_char) {
    todo!("port abi_reject")
}

/// Port of C `abi_parse_struct` (src/abi.c:362).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_parse_struct(
    notation: *const c_char,
    cursor: *mut *const c_char,
    depth: i32,
    st: *mut AbiStruct,
    size_out: *mut usize,
    align_out: *mut usize,
) -> i32 {
    todo!("port abi_parse_struct")
}

/// Port of C `abi_parse_layout` (src/abi.c:436).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_parse_layout(notation: *const c_char, cursor: *mut *const c_char, out: *mut AbiStruct) -> i32 {
    todo!("port abi_parse_layout")
}

/// Port of C `abi_parse_callback` (src/abi.c:451).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_parse_callback(notation: *const c_char, index: i32, cursor: *mut *const c_char, out: *mut c_char) -> i32 {
    todo!("port abi_parse_callback")
}

/// Port of C `abi_parse_block` (src/abi.c:508).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_parse_block(notation: *const c_char, index: i32, cursor: *mut *const c_char, out: *mut c_char) -> i32 {
    todo!("port abi_parse_block")
}

/// Port of C `ocerz_abi_parse` (src/abi.c:570).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_parse(notation: *const c_char, out: *mut AbiSig) -> i32 {
    todo!("port ocerz_abi_parse")
}

/// Port of C `abi_struct_valid` (src/abi.c:654).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_struct_valid(st: *const AbiStruct) -> i32 {
    todo!("port abi_struct_valid")
}

/// Port of C `abi_hfa` (src/abi.c:685).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_hfa(st: *const AbiStruct) -> c_char {
    todo!("port abi_hfa")
}

/// Port of C `abi_host_indirect` (src/abi.c:697).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_host_indirect(st: *const AbiStruct) -> i32 {
    todo!("port abi_host_indirect")
}

/// Port of C `abi_sysv_classify` (src/abi.c:702).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_sysv_classify(st: *const AbiStruct, cls: *mut c_char, nint: *mut i32, nsse: *mut i32) -> i32 {
    todo!("port abi_sysv_classify")
}

/// Port of C `abi_struct_words` (src/abi.c:724).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_struct_words(st: *const AbiStruct) -> usize {
    todo!("port abi_struct_words")
}

/// Port of C `abi_word` (src/abi.c:729).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_word(buf: *const u8, at: usize, len: usize) -> u64 {
    todo!("port abi_word")
}

/// Port of C `abi_put_word` (src/abi.c:736).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_put_word(buf: *mut u8, at: usize, w: u64, len: usize) {
    todo!("port abi_put_word")
}

/// Port of C `abi_zero_tail` (src/abi.c:741).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_zero_tail(st: *const AbiStruct, buf: *mut u8) {
    todo!("port abi_zero_tail")
}

/// Port of C `abi_struct_pointers` (src/abi.c:746).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_struct_pointers(st: *const AbiStruct, buf: *mut u8, to_host: i32) {
    todo!("port abi_struct_pointers")
}

/// Port of C `abi_guest_read` (src/abi.c:758).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_guest_read(gaddr: u64, buf: *mut u8, len: usize) {
    todo!("port abi_guest_read")
}

/// Port of C `abi_guest_write` (src/abi.c:767).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_guest_write(gaddr: u64, buf: *const u8, len: usize) {
    todo!("port abi_guest_write")
}

/// Port of C `abi_narrow` (src/abi.c:776).
fn abi_narrow(c: c_char, raw: u64) -> u64 {
    todo!("port abi_narrow")
}

/// C `ABI_DTIME_MONOTONIC` (src/abi.c:790).
const ABI_DTIME_MONOTONIC: u64 = 1u64 << 63u64;

/// C `ABI_DTIME_WALL` (src/abi.c:791).
const ABI_DTIME_WALL: u64 = 1u64 << 62u64;

/// C `static mach_timebase_info_data_t g_abi_timebase` (src/abi.c:793).
static G_ABI_TIMEBASE: crate::util::RacyCell<crate::sys_raw::MachTimebaseInfo> =
    // SAFETY: all-zero bytes are a valid `crate::sys_raw::MachTimebaseInfo`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/abi.c:794
/// C `static pthread_once_t g_abi_timebase_once` (src/abi.c:794).
static G_ABI_TIMEBASE_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `abi_timebase_init` (src/abi.c:796).
fn abi_timebase_init() {
    todo!("port abi_timebase_init")
}

/// Port of C `abi_dtime` (src/abi.c:803).
fn abi_dtime(t: u64, to_host: i32) -> u64 {
    todo!("port abi_dtime")
}

/// Port of C `ocerz_abi_dtime_to_host` (src/abi.c:817).
pub fn abi_dtime_to_host(t: u64) -> u64 {
    todo!("port ocerz_abi_dtime_to_host")
}

/// Port of C `ocerz_abi_dtime_to_guest` (src/abi.c:822).
pub fn abi_dtime_to_guest(t: u64) -> u64 {
    todo!("port ocerz_abi_dtime_to_guest")
}

/// Port of C `abi_host_stack_at` (src/abi.c:827).
fn abi_host_stack_at(off: usize, size: i32) -> usize {
    todo!("port abi_host_stack_at")
}

/// Port of C `abi_push_host_bytes` (src/abi.c:832).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_push_host_bytes(call: *mut AbiCall, off: *mut usize, bytes: *const u8, len: usize, align: usize) -> i32 {
    todo!("port abi_push_host_bytes")
}

/// Port of C `abi_push_host_stack` (src/abi.c:845).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_push_host_stack(call: *mut AbiCall, off: *mut usize, val: u64, size: i32) -> i32 {
    todo!("port abi_push_host_stack")
}

/// Port of C `abi_pull_host_stack` (src/abi.c:853).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_pull_host_stack(stack: *const u8, off: *mut usize, size: i32) -> u64 {
    todo!("port abi_pull_host_stack")
}

/// Port of C `abi_pull_host_bytes` (src/abi.c:864).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_pull_host_bytes(stack: *const u8, off: *mut usize, bytes: *mut u8, len: usize, align: usize) {
    todo!("port abi_pull_host_bytes")
}

/// Port of C `abi_guest_struct_in` (src/abi.c:873).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_guest_struct_in(
    st: *const AbiStruct,
    cpu: *const Cpu,
    gi: *mut i32,
    gf: *mut i32,
    gslot: *mut i32,
    buf: *mut u8,
) {
    todo!("port abi_guest_struct_in")
}

/// Port of C `abi_guest_next` (src/abi.c:895).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_guest_next(cpu: *const Cpu, fp: i32, gi: *mut i32, gf: *mut i32, gslot: *mut i32) -> u64 {
    todo!("port abi_guest_next")
}

/// Port of C `abi_host_struct_out` (src/abi.c:904).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_host_struct_out(st: *const AbiStruct, buf: *const u8, call: *mut AbiCall, off: *mut usize) -> i32 {
    todo!("port abi_host_struct_out")
}

/// Port of C `abi_read_guest` (src/abi.c:943).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_read_guest_local(sig: *const AbiSig, cpu: *const Cpu, call: *mut AbiCall) -> i32 {
    todo!("port abi_read_guest")
}

/// Port of C `ocerz_abi_read_guest` (src/abi.c:1050).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_read_guest(sig: *const AbiSig, cpu: *const Cpu, call: *mut AbiCall) -> i32 {
    todo!("port ocerz_abi_read_guest")
}

/// Port of C `ocerz_abi_release_owned` (src/abi.c:1061).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_release_owned(call: *mut AbiCall) {
    todo!("port ocerz_abi_release_owned")
}

/// Port of C `ocerz_abi_va_start` (src/abi.c:1070).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_va_start(named: *const AbiSig, cpu: *const Cpu, va: *mut AbiVaList) -> i32 {
    todo!("port ocerz_abi_va_start")
}

/// Port of C `ocerz_abi_va_arg` (src/abi.c:1101).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_va_arg(va: *mut AbiVaList, cpu: *const Cpu, cls: c_char, out: *mut u64) -> i32 {
    todo!("port ocerz_abi_va_arg")
}

/// Port of C `abi_guest_struct_result` (src/abi.c:1127).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_guest_struct_result(st: *const AbiStruct, cpu: *mut Cpu, call: *const AbiCall) {
    todo!("port abi_guest_struct_result")
}

/// Port of C `abi_write_scalar_result` (src/abi.c:1167).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_write_scalar_result(ret: c_char, cpu: *mut Cpu, rx0: u64, rv0: u64) {
    todo!("port abi_write_scalar_result")
}

/// Port of C `abi_function_to_guest` (src/abi.c:1200).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_function_to_guest(native: u64, notation: *const c_char) -> u64 {
    todo!("port abi_function_to_guest")
}

/// Port of C `ocerz_abi_write_result` (src/abi.c:1217).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_write_result(sig: *const AbiSig, cpu: *mut Cpu, call: *const AbiCall) {
    todo!("port ocerz_abi_write_result")
}

/// Port of C `ocerz_abi_register_only` (src/abi.c:1263).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_register_only(sig: *const AbiSig) -> i32 {
    todo!("port ocerz_abi_register_only")
}

/// Port of C `ocerz_abi_xmm_contract` (src/abi.c:1280).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_xmm_contract(sig: *const AbiSig, in_: *mut u16, out: *mut u16) {
    todo!("port ocerz_abi_xmm_contract")
}

/// Port of C `ocerz_abi_perform_registers` (src/abi.c:1301).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_perform_registers(sig: *const AbiSig, fn_: *const c_void, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_abi_perform_registers")
}

/// Port of C `abi_perform_general` (src/abi.c:1328).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_perform_general(sig: *const AbiSig, fn_: *const c_void, cpu: *mut Cpu, borrowed: i32) -> i32 {
    todo!("port abi_perform_general")
}

/// Port of C `ocerz_abi_perform` (src/abi.c:1346).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_perform(sig: *const AbiSig, fn_: *const c_void, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_abi_perform")
}

/// Port of C `ocerz_abi_perform_borrowed` (src/abi.c:1357).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_perform_borrowed(sig: *const AbiSig, fn_: *const c_void, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_abi_perform_borrowed")
}

/// C `AbiShape` (abi.c:1368).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AbiShape {
    pub next: *mut AbiShape,
    pub sig: AbiSig,
    pub notation: [c_char; 0],
}

const _: () = {
    assert!(core::mem::offset_of!(AbiShape, next) == 0);
    assert!(core::mem::offset_of!(AbiShape, sig) == 8);
    assert!(core::mem::offset_of!(AbiShape, notation) == 1460);
    assert!(core::mem::size_of::<AbiShape>() == 1464);
    assert!(core::mem::align_of::<AbiShape>() == 8);
};

impl Default for AbiShape {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `AbiCallback` (abi.c:1374).
#[repr(C)]
#[derive(Debug)]
pub struct AbiCallback {
    pub guest_fn: u64,
    pub shape: *const AbiShape,
    pub next: u32,
    pub used: AtomicI32,
}

const _: () = {
    assert!(core::mem::offset_of!(AbiCallback, guest_fn) == 0);
    assert!(core::mem::offset_of!(AbiCallback, shape) == 8);
    assert!(core::mem::offset_of!(AbiCallback, next) == 16);
    assert!(core::mem::offset_of!(AbiCallback, used) == 20);
    assert!(core::mem::size_of::<AbiCallback>() == 24);
    assert!(core::mem::align_of::<AbiCallback>() == 8);
};

impl Default for AbiCallback {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `ABI_SHAPE_BUCKETS` (src/abi.c:1381).
const ABI_SHAPE_BUCKETS: u64 = 1024u64;

/// C `ABI_CB_BUCKETS` (src/abi.c:1382).
const ABI_CB_BUCKETS: u64 = 16384u64;

/// C `static AbiCallback[65536] g_abi_cb` (src/abi.c:1384).
static G_ABI_CB: crate::util::RacyCell<[AbiCallback; 65536]> =
    // SAFETY: all-zero bytes are a valid `[AbiCallback; 65536]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static unsigned int g_abi_cb_n` (src/abi.c:1385).
static G_ABI_CB_N: AtomicU32 = AtomicU32::new(0);

/// C `static AbiShape *[1024] g_abi_shapes` (src/abi.c:1386).
static G_ABI_SHAPES: crate::util::RacyCell<[*mut AbiShape; 1024]> =
    // SAFETY: all-zero bytes are a valid `[*mut AbiShape; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t[16384] g_abi_cb_bucket` (src/abi.c:1387).
static G_ABI_CB_BUCKET: crate::util::RacyCell<[u32; 16384]> =
    // SAFETY: all-zero bytes are a valid `[u32; 16384]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/abi.c:1388
/// C `static pthread_mutex_t g_abi_cb_lock` (src/abi.c:1388).
static G_ABI_CB_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_abi_postfork_child` (src/abi.c:1390).
pub fn abi_postfork_child() {
    todo!("port ocerz_abi_postfork_child")
}

/// Port of C `abi_callback_capacity` (src/abi.c:1396).
fn abi_callback_capacity() -> u32 {
    todo!("port abi_callback_capacity")
}

/// Port of C `abi_callback_address` (src/abi.c:1403).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_callback_address(slot: u32) -> *mut c_void {
    todo!("port abi_callback_address")
}

/// Port of C `abi_notation_hash` (src/abi.c:1408).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_notation_hash(s: *const c_char) -> u32 {
    todo!("port abi_notation_hash")
}

/// Port of C `abi_callback_hash` (src/abi.c:1416).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_callback_hash(guest_fn: u64, shape: *const AbiShape) -> u32 {
    todo!("port abi_callback_hash")
}

/// Port of C `abi_shape_locked` (src/abi.c:1422).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_shape_locked(guest_fn: u64, notation: *const c_char, len: usize) -> *const AbiShape {
    todo!("port abi_shape_locked")
}

/// Port of C `ocerz_abi_callback_intern` (src/abi.c:1455).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_callback_intern(guest_fn: u64, notation: *const c_char) -> *mut c_void {
    todo!("port ocerz_abi_callback_intern")
}

/// Port of C `ocerz_abi_callback_sig` (src/abi.c:1508).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_callback_sig(slot_address: *const c_void, guest_fn: *mut u64) -> *const AbiSig {
    todo!("port ocerz_abi_callback_sig")
}

thread_local! {
    /// C `static __thread uint64_t t_bounce_target` (src/abi.c:1534).
    static T_BOUNCE_TARGET: core::cell::Cell<u64> = const { core::cell::Cell::new(0) };
}

/// Port of C `ocerz_abi_bounce` (src/abi.c:1536).
pub fn abi_bounce(a0: u64, a1: u64, a2: u64, a3: u64, a4: u64, a5: u64) -> u64 {
    todo!("port ocerz_abi_bounce")
}

/// Port of C `ocerz_abi_bounce_from_fault` (src/abi.c:1562).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_bounce_from_fault(guest_fn: u64, pc_out: *mut u64) -> i32 {
    todo!("port ocerz_abi_bounce_from_fault")
}

/// Port of C `ocerz_abi_is_guest_code` (src/abi.c:1588).
pub fn abi_is_guest_code(gptr: u64) -> i32 {
    todo!("port ocerz_abi_is_guest_code")
}

/// Port of C `ocerz_abi_callback_convert` (src/abi.c:1612).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_callback_convert(gptr: u64, notation: *const c_char, out: *mut u64) -> i32 {
    todo!("port ocerz_abi_callback_convert")
}

/// Port of C `abi_host_struct_in` (src/abi.c:1631).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_host_struct_in(
    st: *const AbiStruct,
    x: *const u64,
    v: *const u64,
    stack: *const u8,
    nx: *mut i32,
    nv: *mut i32,
    off: *mut usize,
    buf: *mut u8,
) -> i32 {
    todo!("port abi_host_struct_in")
}

/// Port of C `abi_guest_struct_out` (src/abi.c:1680).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_guest_struct_out(
    st: *const AbiStruct,
    buf: *const u8,
    call: *mut GuestCall,
    gi: *mut i32,
    gf: *mut i32,
) -> i32 {
    todo!("port abi_guest_struct_out")
}

/// Port of C `abi_host_struct_result` (src/abi.c:1707).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_host_struct_result(
    st: *const AbiStruct,
    call: *const GuestCall,
    guest_ret: u64,
    x8: *mut c_void,
    out_x: *mut u64,
    out_v: *mut u64,
) {
    todo!("port abi_host_struct_result")
}

/// Port of C `abi_callback_dispatch` (src/abi.c:1741).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn abi_callback_dispatch_local(
    slot: u32,
    x: *const u64,
    v: *const u64,
    stack: *const u8,
    x8: *mut c_void,
    out_x: *mut u64,
    out_v: *mut u64,
    entered_errno: i32,
    gs_out: *mut u64,
) {
    todo!("port abi_callback_dispatch")
}

/// C `static OcerzAbiForeignDispatch g_abi_foreign` (src/abi.c:1953).
static G_ABI_FOREIGN: crate::util::RacyCell<AbiForeignDispatch> =
    // SAFETY: all-zero bytes are a valid `AbiForeignDispatch`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_abi_callback_reserve` (src/abi.c:1955).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn abi_callback_reserve(dispatch: AbiForeignDispatch, slot_out: *mut u32) -> *mut c_void {
    todo!("port ocerz_abi_callback_reserve")
}

/// Port of C `ocerz_abi_callback_dispatch` (src/abi.c:1974).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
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
    todo!("port ocerz_abi_callback_dispatch")
}
