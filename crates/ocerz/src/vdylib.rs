//! Building the synthesized x86_64 system libraries.
//!
//! ---- what an image is made of ----
//! Nothing about a library is compiled in here.  ocerz_apidb_library hands back
//! the parsed database file for an install name, and the builder walks its
//! entries in file order: a fn, special or stub record becomes a function stub,
//! a var record becomes a slot in __DATA filled by a filler this file knows by
//! name, and a data record becomes an absolute export naming the host's own
//! variable.  shape and struct records are the bridge's business and never reach
//! the image.  ocerz_vdylib_have is exactly the question whether native mode has
//! a database file for the install name, so a library is synthesized precisely
//! when there is a file describing it.
//!
//! ---- the file that is never a file ----
//! An image here is laid out exactly as a linker would lay it on disk: header,
//! load commands and stubs filling __TEXT from offset zero, then __DATA with the
//! jump slots and after them the data exports, then the export trie past the
//! end of both.  The loader never reopens anything - map_segments memcpys out
//! of DynImage.slice and the trie walker reads that same buffer - so the buffer
//! IS the file, and keeping the file layout honest is what lets the image flow
//! through mapping, binding, dlopen and dladdr with no special case anywhere.
//! __TEXT has to be the segment with fileoff 0 and a non-zero filesize, because
//! that pair is how map_segments picks the text segment out and derives the
//! image's base from it.  __TEXT starts at vmaddr zero and every segment is 4 KB
//! aligned in both file and memory, so a symbol's offset in the trie is also its
//! offset in the buffer, and the loader's slide is the whole of the image's load
//! address.
//!
//! Every size is computed from the entries.  __TEXT is as many pages as the
//! header, the load commands and one stub per function take, __DATA as many as
//! the jump slots and the var slots take and never less than one, and the trie
//! as many bytes as its nodes need, so a library of five thousand exports is
//! built the same way as one of fifty.  The only bound is the one the
//! formats impose: an image is addressed with 32-bit file offsets, and an export
//! id carries its entry index in twenty bits.
//!
//! __TEXT is emitted with read+execute in BOTH maxprot and initprot.  Only one
//! of the two is really consulted - protect_ro_segments reads the word at
//! segment offset 56, which is maxprot rather than the initprot its local is
//! named for - and a segment named __TEXT is re-protected only when that word
//! has read and execute and not write.  Writing 5 into both means the stubs end
//! up executable-not-writable whichever word is meant, instead of staying in
//! the writable state every image is mapped in.
//!
//! The trie deliberately sits outside every segment.  Nothing maps it into
//! guest memory and nothing needs to: the only reader is the host-side walker,
//! which indexes the host buffer by the LC_DYLD_EXPORTS_TRIE dataoff.  Giving
//! it a __LINKEDIT segment would only cost the guest address space.
//!
//! ---- why the trie's numbers are fixed width ----
//! Every child edge in an export trie carries the absolute offset of the child
//! node from the start of the trie, so a node's size depends on how wide its
//! children's offsets encode, and those offsets depend on the sizes of the
//! nodes before them.  Encoding offsets minimally therefore means iterating to
//! a fixed point that is not guaranteed to settle.  Instead every offset
//! and every terminal address is emitted as a padded ULEB128 of fixed width,
//! high bit set on every byte but the last: redundant padding is legal ULEB and
//! the walker decodes it correctly because it keeps shifting while the high bit
//! is set.  Offsets, and the terminals of stubs and data slots, are five bytes,
//! which carry 35 bits, more than a 32-bit file offset can reach.  A native
//! data terminal carries a host address instead, and the image's size puts no
//! bound on that: the host's libraries sit wherever the kernel mapped them, and
//! an address past 2^35 written into five bytes would lose its top bits without
//! a word of complaint.  Those terminals are ten bytes, which is every bit a
//! 64-bit value has, the tenth byte holding bit 63 alone.  With every width
//! known up front - a terminal's kind comes from the record, and no width
//! depends on the value written into it - a node's size is known before
//! anything is placed, so layout is one pass over the nodes and emission is a
//! second, with no back-patching at all.  The same choice fixes a terminal at
//! one flags byte plus its address bytes, so the terminal size a node declares
//! is 6 for a stub or a slot and 11 for native data, a single ULEB byte either
//! way, and an image's layout does not move whatever addresses the host hands
//! back.
//!
//! The trie is a real radix trie, not a flat list of full names.  The walker
//! takes the FIRST child whose edge matches under strncmp, so with a flat root
//! the edge _write would swallow a lookup of _writev, consume six characters
//! and dead-end on a childless node.  Children of a node are therefore keyed by
//! distinct first characters, a shared prefix becomes an edge of its own, and a
//! symbol that is a proper prefix of another - _read inside _readv and _readdir
//! - becomes an interior node that also carries a terminal.  An edge is a span
//! of the name it came from rather than a copy, so no name is too long to be an
//! edge, and a trie over n names has at most 2n + 1 nodes, which is what is
//! allocated for it.
//!
//! ---- why twelve bytes at a stride of sixteen ----
//! A stub is mov r11d, imm32 (six bytes) then jmp qword [rip + rel32] (six
//! more).  Twelve is all the instructions need, but they are placed every
//! sixteen so a stub's address is its index shifted, which keeps the trie
//! addresses, the jump displacements and the __DATA slot for a given export all
//! derivable from one number; the four bytes of slack are filled with int3 so a
//! stray branch into the padding stops instead of quietly executing the zeros
//! that would otherwise be there.  The jump is rip-relative and the slot it
//! reads holds a constant, the one address in the dyld-API trap window that
//! means "bridge", so nothing in a synthesized image is position-dependent and
//! the image needs no rebases, no binds and no chained fixups: __TEXT and
//! __DATA slide together, and a displacement between them computed at build
//! time is still correct at every load address.
//!
//! ---- the exports that are not functions ----
//! Not every name a program imports from libSystem is one it calls.  A
//! stack-protected function copies the value at ___stack_chk_guard onto its
//! frame in the prologue and compares the copy against it again before it
//! returns, and both are loads through the pointer the loader bound, not
//! calls.  clang turns the protector on by default, so almost every ordinary
//! program imports that symbol whether its author asked for it or not, and an
//! image that lacks it refuses to bind the program at all.
//!
//! So a var record is a name, a size and a filler, given a slot in __DATA after
//! the last jump slot, each slot starting on an 8-byte boundary, with __DATA's
//! size taking the slots in and the trie moving past them.  Its trie terminal
//! is the slot's offset from the image start, the same thing a function's
//! terminal is for its stub, so the trie walker and the loader cannot tell the
//! two kinds apart and neither needed a change: the guest's GOT entry is bound
//! to the slot's address and the guest reads through it.  A var export has no
//! stub and no export id, because nothing ever branches to it.  The filler is
//! named in the record and looked up in a table here, because what fills a slot
//! is code; a name the table does not have refuses the image rather than
//! leaving the slot zero, since a record that asked for a canary and got zeroes
//! would be quietly weaker than it says.
//!
//! ---- the canary ----
//! The stack_guard filler draws ___stack_chk_guard from arc4random_buf every
//! time an image is built.  It does not have to agree with the host's own guard
//! or with anything else: the only thing a guest ever compares it with is the
//! copy its own prologue took, and the handler behind ___stack_chk_fail stops
//! the run without comparing anything.  The loader builds a given install name
//! once, so a running guest only ever sees one value.
//!
//! ---- the default floating-point environments ----
//! The fe_dfl_env and fe_dfl_daz_env fillers write the sixteen bytes of x86's
//! _FE_DFL_ENV and _FE_DFL_DISABLE_SSE_DENORMS_ENV: control word 0x037f, status
//! 0, and MXCSR 0x1f80, or 0x9fc0 with flush-to-zero and denormals-are-zero,
//! the values x86 libm's own copies hold under Rosetta.  The host's are arm64
//! fenv_t objects, a different structure, and fesetenv here is ocerz's
//! (src/sysbridge.c), which reads the guest's copy.
//!
//! ---- GSS object identifiers ----
//! On x86 the GSS and Kerberos headers lay their structures out under
//! pack(2), so a gss_OID_desc, a 32-bit length and a pointer to the
//! identifier's bytes, is twelve bytes with the pointer at offset four, where
//! arm64 has sixteen with it at eight.  A program names the descriptors GSS
//! exports, __gss_krb5_mechanism_oid_desc and the rest, through macros such as
//! GSS_KRB5_MECHANISM, and Kerberos also exports pointers to them and to
//! descriptor sets.  The gss_oid_desc filler writes the x86 descriptor of the
//! host's one, its pointer leading to the host's bytes, which have no layout;
//! gss_oid_ptr writes a pointer to such a descriptor in guest memory, and
//! gss_oid_set_ptr one to a gss_OID_set_desc whose elements are an array of
//! them at x86's twelve-byte stride.  A converted copy is made once per host
//! descriptor and never freed, as the host's are constants.
//!
//! ---- the page size ----
//! The page_size, page_mask and page_shift fillers write 4096, 4095 and 12.
//! They stand behind vm_page_size and its relatives, which on this host hold
//! 16384: an Intel Mac has 4 KB pages, x86 programs are compiled knowing it, and
//! one that reads the host's value in one place and its own constant in another
//! fails its own consistency checks.  ocerz's memory layer already gives the
//! guest 4 KB pages over the host's.
//!
//! Its lowest byte is always zero.  x86 is little-endian and the copy sits above
//! the locals it guards, so the lowest byte is the first one an overrun climbing
//! out of a buffer reaches.  A string copy can write a zero only as its
//! terminator, so it cannot rewrite that byte and carry on to the saved frame
//! pointer and return address with the guard still matching; and a string read
//! that runs off the end of an unterminated buffer, which is how a guard usually
//! leaks into output, stops there before it has shown any of the other seven.
//! The host's own guard zeroes its second byte instead, which stops a copy just
//! as well, gives up one byte to a read, and in exchange notices an off-by-one
//! that writes nothing but a terminator; either is sound, and nothing ever
//! compares the two.  The other seven bytes are drawn again in the rare case
//! they all come back zero, since an all-zero guard is reproduced exactly by
//! any overrun that writes zeroes.
//!
//! ---- the data symbols that must not be slots ----
//! libSystem has other data that compiled programs reach for directly: _environ,
//! ___progname, __DefaultRuneLocale, and ___stdoutp and ___stderrp, which are
//! what stdout and stderr expand to.  None of them can be a var record, because
//! each is a variable native code also reads or writes on its own account, and
//! a guest slot beside it is a second copy that goes stale the first time either
//! side writes.  _environ is what native getenv, setenv and execvp walk, and it
//! points at the host's environment, not at the one on the guest's initial
//! stack.  ___progname is what native getprogname, err and warn print, and ocerz
//! points it at the last component of the guest's argv[0] before the guest runs,
//! as it does NXArgv and NXArgc (bridge.c).  ___stdoutp and ___stderrp are the
//! streams native printf, puts
//! and perror write through; a program that assigns stdout expects printf to
//! follow it, and a slot holding anything but the native stream hands native
//! stdio a FILE it never opened.  __DefaultRuneLocale is a 3208-byte table that
//! carries pointers into host memory and has to agree with native __maskrune,
//! so a copy is wrong on both counts, and a zeroed one silently answers false to
//! every ctype question.  A database that does not export one of them leaves a
//! program importing it failing to bind and saying which name it wanted, and a
//! refusal that names itself is better than a value that is wrong without
//! saying so.
//!
//! ---- the exports that are the host's own variables ----
//! CoreFoundation exports data a guest reaches by address, and the address is
//! the part that matters.  A CFSTR literal is a structure the compiler lays down
//! in the guest's own __cfstring section, and its first word is bound to
//! ___CFConstantStringClassReference: that word is the isa by which native
//! CoreFoundation and the Objective-C runtime recognize the literal as a string
//! at all.  kCFTypeArrayCallBacks and its dictionary siblings are handed over by
//! address, and CoreFoundation may compare the pointer it is given against the
//! address of its own.  A slot here holding a copy of either is a second object
//! at a second address: an isa naming a class nobody registered, and a callbacks
//! structure whose address nothing recognizes.  Some such names would survive a
//! copy - kCFBooleanTrue and kCFRunLoopDefaultMode are constant pointers to
//! objects that never move - but one rule for every native name is simpler than
//! deciding name by name, and costs nothing.
//!
//! So a data record's trie terminal is the host variable's own address with
//! EXPORT_SYMBOL_FLAGS_KIND_ABSOLUTE set.  The address is what the host lookup,
//! ocerz_bridge_host_symbol unless the caller supplies another, answers for the
//! record's host symbol in the library whose install name the file names.  The
//! trie walker returns an absolute terminal's value as it stands instead of
//! adding the load address, so every bind path that asks it - bind opcodes and
//! chained fixups alike - writes the native address into the guest's GOT entry
//! or isa word.  That address is usable from guest code only because the loader
//! asks for a virtual image in native mode alone, and native mode runs in the
//! identity map, where a host address is a guest address.  A native export
//! takes no stub, no slot, no export id and no byte of either segment: its trie
//! entry is all of it.
//!
//! A name the host lookup does not find is left out of the trie, and said once
//! per process through OCERZ_LOG however many times the image is built.  An
//! absolute export of zero would bind the guest's reference to a null pointer
//! that faults somewhere far from the import that caused it; an export that is
//! absent puts the name in the loader's unresolved-import report, and the run
//! stops with 71 before the guest has executed an instruction.
//!
//! ---- export ids ----
//! An export id is the library's ordinal in its top twelve bits and the entry's
//! index in its file in the low twenty.  The ordinal is the position of the
//! library's file among the .api files of the version directory in use, sorted
//! by name, read once per process.  That makes an id a function of the database
//! alone: numbering libraries as they were first loaded would number them by
//! whichever one a guest happened to name first - a program linking
//! CoreFoundation lists it ahead of libSystem - so the same libSystem would
//! carry different ids, and be different bytes, from one guest to the next.
//! Numbered by the directory, libSystem's stubs are the same in every process
//! that reads the same database, and an id means the same export in every run.
//! Indices of var and data entries are simply never minted, since neither has a
//! stub.
//!
//! ---- what happens after the trap ----
//! The trap lands in ocerz_vdylib_dispatch, which splits the export id into the
//! library and the entry it was minted from and asks the bridge whether it
//! knows how to perform that call for real.  If it does, the call is made there
//! and the guest goes on with the result in the registers x86 code expects.  If
//! it does not - a stub record, or a fn whose host symbol will not resolve - the
//! export names itself and the run stops with 72.
//!
//! The answer is cached in the library's own table, one atomic word per entry,
//! with a marker for an answer of no.  The bridge resolves by name, and this
//! dispatch is on the path of every call a guest makes into a virtual library,
//! so resolving per call would put a hash lookup in front of memcpy - a cost
//! that hides in a microbenchmark and does not hide in a program that calls
//! memcpy a million times.  Two threads that race to fill the same word store
//! the same pointer, because the bridge makes each descriptor once.
//!
//! Translated code reaches the same dispatch without the trap, through
//! ocerz_vdylib_fastcall.  What it has to decide on top is whether translated
//! code may carry on as though a function had returned.  It notes rsp and the
//! JIT's retirement count, performs the dispatch, and answers zero only if the
//! result is an ordinary step, rip is the word just below the new rsp and rsp
//! rose by eight or, for the r11-keeping stubs, sixteen, nothing asks the thread
//! to stop or to interpret its next instruction, and no translation was retired
//! in the meantime.  Everything else, a delivered signal among it, goes back
//! through the dispatcher exactly as the trap path would have.  The xmm contract
//! the translator asks for comes from the same database record: a fn record's
//! signature names the argument and result registers, a special reads the eight
//! argument registers and writes the two result ones, and __tlv_bootstrap and
//! ___chkstk_darwin, whose callers rely on every register surviving, have no
//! contract.
//!
//! ---- the stubs that keep r11 ----
//! An ordinary export's stub loads its id into r11, which is free to do: r11 is
//! a scratch register in the System V ABI and every linker stub on the platform
//! clobbers it.  __tlv_bootstrap is not an ordinary function.  It is the thunk a
//! thread-local variable's descriptor calls, and that calling convention keeps
//! every register but rax, so clang does hold live values in r11 across a
//! thread-local access; a program that loaded one thread-local into r11 and then
//! touched another read back garbage.  The stack probe ___chkstk_darwin has the
//! same contract for the same reason: clang calls it from a function prologue
//! and expects every register back.  The stub of a special record whose handler
//! is tlv_bootstrap or chkstk therefore pushes r11 before loading the id, which
//! still fits the sixteen-byte stride, and those handlers put r11 back from the
//! stack before they return.  Keying the push on the handler rather than on the
//! export's name keeps the two halves of that convention in one record.
//!
//! ---- ocerz's own trampolines ----
//! A native block the guest holds needs an invoke word the guest can call, and
//! that has to be x86 code that traps, with nothing any library exports behind
//! it.  So the last library ordinal belongs to no file: vd_lib refuses a
//! database file that would take it, and its entry indices name handlers in a
//! table here.  ocerz_vdylib_trampoline writes one page of guest memory the
//! first time it is asked, a stub of an export's shape per handler with its
//! jump slot at the page's middle, and makes the page read-only and executable,
//! so the dispatcher, the JIT's fast call and the xmm contract meet an id they
//! know how to treat, the contract being a special's.
//!
//! ---- dyld_stub_binder ----
//! A binary linked with classic lazy binding, which is every Intel binary built
//! for a macOS older than 12, imports dyld_stub_binder from libSystem whether or
//! not it ever reaches it: its __stub_helper entries jump there to bind a lazy
//! pointer on first call.  The loader applies lazy binds eagerly, so a helper
//! runs only for a lazy flat-namespace import nothing loaded at launch defined,
//! and the special (bridge.c, ocerz_dyld_lazy_bind) binds that on its first call
//! as dyld does.  Its name is the one symbol with no leading underscore, because
//! dyld defines it in assembly rather than in C.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::apidb::ApiEntry;
use crate::apidb::ApiKind;
use crate::apidb::ApiLibrary;
use crate::cpu::Cpu;
use crate::vm::Vm;

/// C `OCERZ_VDYLIB_TRAMP_BLOCK_INVOKE`.
pub const VDYLIB_TRAMP_BLOCK_INVOKE: u32 = 0;

/// C `OCERZ_VDYLIB_TRAMP_NATIVE_IMP`.
pub const VDYLIB_TRAMP_NATIVE_IMP: u32 = 1;

/// C `OCERZ_VDYLIB_TRAMP_NATIVE_FN`.
pub const VDYLIB_TRAMP_NATIVE_FN: u32 = 2;

/// C `OCERZ_VDYLIB_TRAMP_OBJC_EH_FALSE`.
pub const VDYLIB_TRAMP_OBJC_EH_FALSE: u32 = 3;

/// C `OCERZ_VDYLIB_TRAMP_OBJC_EH_DO_CATCH`.
pub const VDYLIB_TRAMP_OBJC_EH_DO_CATCH: u32 = 4;

/// C `OCERZ_VDYLIB_TRAMP_OBJC_EH_DESTROY`.
pub const VDYLIB_TRAMP_OBJC_EH_DESTROY: u32 = 5;

/// C `OCERZ_VDYLIB_TRAMP_OBJC_EH_TERMINATE`.
pub const VDYLIB_TRAMP_OBJC_EH_TERMINATE: u32 = 6;

/// C `OCERZ_BRIDGE_UNIMPL_EXIT`.
pub const BRIDGE_UNIMPL_EXIT: u64 = 72u64;

/// C typedef `OcerzVdylibHostSym`.
pub type VdylibHostSym = Option<unsafe extern "C" fn(*const c_char, *const c_char) -> *mut c_void>;

/// C `VD_PAGE` (src/vdylib.c:342).
const VD_PAGE: u64 = 4096u64;

/// C `VD_STUB_STRIDE` (src/vdylib.c:343).
const VD_STUB_STRIDE: u64 = 16u64;

/// C `VD_STUB_BYTES` (src/vdylib.c:344).
const VD_STUB_BYTES: u64 = 12u64;

/// C `VD_SLOT_BYTES` (src/vdylib.c:345).
const VD_SLOT_BYTES: u64 = 8u64;

/// C `VD_ULEB_WIDTH` (src/vdylib.c:346).
const VD_ULEB_WIDTH: u64 = 5u64;

/// C `VD_ULEB_ABS_WIDTH` (src/vdylib.c:347).
const VD_ULEB_ABS_WIDTH: u64 = 10u64;

/// C `VD_INDEX_BITS` (src/vdylib.c:349).
const VD_INDEX_BITS: u64 = 20u64;

/// C `VD_INDEX_MASK` (src/vdylib.c:350).
const VD_INDEX_MASK: u64 = (1u64 << VD_INDEX_BITS) - 1u64;

/// C `VD_LIBS_MAX` (src/vdylib.c:351).
const VD_LIBS_MAX: u64 = 1u64 << (32u64 - VD_INDEX_BITS);

// TODO(port): C macro VD_NONE = ( ( const struct OcerzBridgeFn * ) ( uintptr_t ) 1 ) (src/vdylib.c:353)

/// C `VD_INTERNAL_ORD` (src/vdylib.c:354).
const VD_INTERNAL_ORD: u64 = VD_LIBS_MAX - 1u64;

/// C `VD_TRAMP_SLOTS` (src/vdylib.c:355).
const VD_TRAMP_SLOTS: u64 = 0x800u64;

/// C `VD_LEAF_LIBRARY` (src/vdylib.c:356).
const VD_LEAF_LIBRARY: &core::ffi::CStr = c"/usr/lib/libSystem.B.dylib";

/// C `VD_LEAF_WRITE_MAX` (src/vdylib.c:357).
const VD_LEAF_WRITE_MAX: u64 = 16384u64;

/// C `VdInternal` (vdylib.c:359).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VdInternal {
    pub name: *const c_char,
    pub handler: Option<unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32>,
}

const _: () = {
    assert!(core::mem::offset_of!(VdInternal, name) == 0);
    assert!(core::mem::offset_of!(VdInternal, handler) == 8);
    assert!(core::mem::size_of::<VdInternal>() == 16);
    assert!(core::mem::align_of::<VdInternal>() == 8);
};

impl Default for VdInternal {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/vdylib.c:364
/// C `static const VdInternal[7] g_vd_internal` (src/vdylib.c:364).
static G_VD_INTERNAL: crate::util::RacyCell<[VdInternal; 7]> =
    // SAFETY: all-zero bytes are a valid `[VdInternal; 7]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): C macro VD_NINTERNAL = ( ( uint32_t ) ( sizeof g_vd_internal / sizeof g_vd_internal [ 0 ] ) ) (src/vdylib.c:374)

/// C `static _Atomic(uint64_t) g_vd_tramp_page` (src/vdylib.c:376).
static G_VD_TRAMP_PAGE: crate::util::RacyCell<AtomicU64> =
    // SAFETY: all-zero bytes are a valid `AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/vdylib.c:377
/// C `static pthread_mutex_t g_vd_tramp_lock` (src/vdylib.c:377).
static G_VD_TRAMP_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `VdFiller` (vdylib.c:379).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VdFiller {
    pub name: *const c_char,
    pub fill: Option<unsafe extern "C" fn(*mut u8, u32)>,
    pub late: Option<unsafe extern "C" fn(u64, u32, *const c_char, *const c_char, VdylibHostSym)>,
}

const _: () = {
    assert!(core::mem::offset_of!(VdFiller, name) == 0);
    assert!(core::mem::offset_of!(VdFiller, fill) == 8);
    assert!(core::mem::offset_of!(VdFiller, late) == 16);
    assert!(core::mem::size_of::<VdFiller>() == 24);
    assert!(core::mem::align_of::<VdFiller>() == 8);
};

impl Default for VdFiller {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `vd_fill_stack_guard` (src/vdylib.c:386).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_stack_guard(slot: *mut u8, size: u32) {
    todo!("port vd_fill_stack_guard")
}

/// Port of C `vd_fill_value` (src/vdylib.c:397).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_value(slot: *mut u8, size: u32, value: u64) {
    todo!("port vd_fill_value")
}

/// Port of C `vd_fill_page_size` (src/vdylib.c:403).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_page_size(slot: *mut u8, size: u32) {
    todo!("port vd_fill_page_size")
}

/// Port of C `vd_fill_page_mask` (src/vdylib.c:408).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_page_mask(slot: *mut u8, size: u32) {
    todo!("port vd_fill_page_mask")
}

/// Port of C `vd_fill_page_shift` (src/vdylib.c:413).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_page_shift(slot: *mut u8, size: u32) {
    todo!("port vd_fill_page_shift")
}

/// Port of C `vd_fill_fe_env` (src/vdylib.c:418).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_fe_env(slot: *mut u8, size: u32, mxcsr: u32) {
    todo!("port vd_fill_fe_env")
}

/// Port of C `vd_fill_fe_dfl_env` (src/vdylib.c:428).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_fe_dfl_env(slot: *mut u8, size: u32) {
    todo!("port vd_fill_fe_dfl_env")
}

/// Port of C `vd_fill_fe_dfl_daz_env` (src/vdylib.c:433).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_fe_dfl_daz_env(slot: *mut u8, size: u32) {
    todo!("port vd_fill_fe_dfl_daz_env")
}

/// C `VD_GSS_OID_X86` (src/vdylib.c:438).
const VD_GSS_OID_X86: u64 = 12u64;

// TODO(port): initializer at src/vdylib.c:440
/// C `static pthread_mutex_t g_vd_gss_lock` (src/vdylib.c:440).
static G_VD_GSS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t g_vd_gss_page` (src/vdylib.c:441).
static G_VD_GSS_PAGE: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_vd_gss_used` (src/vdylib.c:441).
static G_VD_GSS_USED: AtomicU64 = AtomicU64::new(0);

/// C `static const void *[256] g_vd_gss_host` (src/vdylib.c:442).
static G_VD_GSS_HOST: crate::util::RacyCell<[*const c_void; 256]> =
    // SAFETY: all-zero bytes are a valid `[*const c_void; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t[256] g_vd_gss_guest` (src/vdylib.c:443).
static G_VD_GSS_GUEST: crate::util::RacyCell<[u64; 256]> =
    // SAFETY: all-zero bytes are a valid `[u64; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_vd_gss_n` (src/vdylib.c:444).
static G_VD_GSS_N: AtomicI32 = AtomicI32::new(0);

/// Port of C `vd_gss_alloc_locked` (src/vdylib.c:446).
fn vd_gss_alloc_locked(size: u32) -> u64 {
    todo!("port vd_gss_alloc_locked")
}

/// Port of C `vd_gss_write_oid` (src/vdylib.c:460).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_gss_write_oid(to: *mut u8, host: *const u8) {
    todo!("port vd_gss_write_oid")
}

/// Port of C `vd_gss_oid_locked` (src/vdylib.c:471).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_gss_oid_locked(host: *const c_void) -> u64 {
    todo!("port vd_gss_oid_locked")
}

/// Port of C `vd_gss_host_var` (src/vdylib.c:489).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_gss_host_var(
    install_name: *const c_char,
    export_name: *const c_char,
    host_sym: VdylibHostSym,
) -> *const c_void {
    todo!("port vd_gss_host_var")
}

/// Port of C `vd_fill_gss_oid_desc` (src/vdylib.c:498).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_gss_oid_desc(
    slot: u64,
    size: u32,
    install_name: *const c_char,
    export_name: *const c_char,
    host_sym: VdylibHostSym,
) {
    todo!("port vd_fill_gss_oid_desc")
}

/// Port of C `vd_fill_gss_oid_ptr` (src/vdylib.c:506).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_gss_oid_ptr(
    slot: u64,
    size: u32,
    install_name: *const c_char,
    export_name: *const c_char,
    host_sym: VdylibHostSym,
) {
    todo!("port vd_fill_gss_oid_ptr")
}

/// Port of C `vd_fill_gss_oid_set_ptr` (src/vdylib.c:519).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_gss_oid_set_ptr(
    slot: u64,
    size: u32,
    install_name: *const c_char,
    export_name: *const c_char,
    host_sym: VdylibHostSym,
) {
    todo!("port vd_fill_gss_oid_set_ptr")
}

/// Port of C `vd_fill_zero` (src/vdylib.c:545).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_fill_zero(slot: *mut u8, size: u32) {
    todo!("port vd_fill_zero")
}

// TODO(port): initializer at src/vdylib.c:550
/// C `static const VdFiller[12] g_vd_fillers` (src/vdylib.c:550).
static G_VD_FILLERS: crate::util::RacyCell<[VdFiller; 12]> =
    // SAFETY: all-zero bytes are a valid `[VdFiller; 12]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `vd_filler` (src/vdylib.c:565).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_filler(name: *const c_char) -> *const VdFiller {
    todo!("port vd_filler")
}

/// C `VD_LEGACY_MAX` (src/vdylib.c:573).
const VD_LEGACY_MAX: u64 = 8u64;

/// C `struct (unnamed at /Users/maitr/AArchX/src/vdylib.c:575:14)` (vdylib.c:575).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GVdLegacyT {
    pub lib: *const c_char,
    pub export_name: *const c_char,
    pub host: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(GVdLegacyT, lib) == 0);
    assert!(core::mem::offset_of!(GVdLegacyT, export_name) == 8);
    assert!(core::mem::offset_of!(GVdLegacyT, host) == 16);
    assert!(core::mem::size_of::<GVdLegacyT>() == 24);
    assert!(core::mem::align_of::<GVdLegacyT>() == 8);
};

impl Default for GVdLegacyT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/vdylib.c:579
/// C `static const struct (unnamed struct at /Users/maitr/AArchX/src/vdylib.c:575:14)[2] g_vd_legacy` (src/vdylib.c:579).
static G_VD_LEGACY: crate::util::RacyCell<[GVdLegacyT; 2]> =
    // SAFETY: all-zero bytes are a valid `[GVdLegacyT; 2]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `VdLib` (vdylib.c:586).
#[repr(C)]
#[derive(Debug)]
pub struct VdLib {
    pub api: *const ApiLibrary,
    pub ordinal: u32,
    pub fn_: *mut AtomicU64,
    pub native_missed: *mut AtomicU8,
}

const _: () = {
    assert!(core::mem::offset_of!(VdLib, api) == 0);
    assert!(core::mem::offset_of!(VdLib, ordinal) == 8);
    assert!(core::mem::offset_of!(VdLib, fn_) == 16);
    assert!(core::mem::offset_of!(VdLib, native_missed) == 24);
    assert!(core::mem::size_of::<VdLib>() == 32);
    assert!(core::mem::align_of::<VdLib>() == 8);
};

impl Default for VdLib {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static _Atomic(VdLib *)[4096] g_vd_libs` (src/vdylib.c:593).
static G_VD_LIBS: crate::util::RacyCell<[/* _Atomic VdLib * */ AtomicU64; 4096]> =
    // SAFETY: all-zero bytes are a valid `[/* _Atomic VdLib * */ AtomicU64; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/vdylib.c:594
/// C `static pthread_mutex_t g_vd_lock` (src/vdylib.c:594).
static G_VD_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_vdylib_postfork_child` (src/vdylib.c:596).
pub fn vdylib_postfork_child() {
    todo!("port ocerz_vdylib_postfork_child")
}

/// C `static char ** g_vd_files` (src/vdylib.c:601).
static G_VD_FILES: core::sync::atomic::AtomicPtr<*mut c_char> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_vd_nfiles` (src/vdylib.c:602).
static G_VD_NFILES: AtomicI32 = AtomicI32::new(0);

/// C `static _Atomic(int) g_vd_listed` (src/vdylib.c:603).
static G_VD_LISTED: crate::util::RacyCell<AtomicI32> =
    // SAFETY: all-zero bytes are a valid `AtomicI32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `vd_name_cmp` (src/vdylib.c:605).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_name_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port vd_name_cmp")
}

/// Port of C `vd_list_files_locked` (src/vdylib.c:610).
fn vd_list_files_locked() {
    todo!("port vd_list_files_locked")
}

/// Port of C `vd_ordinal` (src/vdylib.c:643).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_ordinal(api: *const ApiLibrary) -> i32 {
    todo!("port vd_ordinal")
}

/// Port of C `vd_lib` (src/vdylib.c:657).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_lib(install_name: *const c_char) -> *mut VdLib {
    todo!("port vd_lib")
}

/// Port of C `ocerz_vdylib_have` (src/vdylib.c:702).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_have(install_name: *const c_char) -> i32 {
    todo!("port ocerz_vdylib_have")
}

/// Port of C `vd_has_stub` (src/vdylib.c:707).
fn vd_has_stub(kind: ApiKind) -> i32 {
    todo!("port vd_has_stub")
}

/// Port of C `vd_lib_of_id` (src/vdylib.c:712).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_lib_of_id(id: u64, entry_out: *mut *const ApiEntry) -> *mut VdLib {
    todo!("port vd_lib_of_id")
}

/// Port of C `vd_internal_of_id` (src/vdylib.c:725).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_internal_of_id(id: u64) -> *const VdInternal {
    todo!("port vd_internal_of_id")
}

/// Port of C `ocerz_vdylib_export_name` (src/vdylib.c:733).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_export_name(id: u64, lib_out: *mut *const c_char, sym_out: *mut *const c_char) -> i32 {
    todo!("port ocerz_vdylib_export_name")
}

/// Port of C `wr32` (src/vdylib.c:754).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn wr32(p: *mut u8, v: u32) {
    todo!("port wr32")
}

/// Port of C `wr64` (src/vdylib.c:762).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn wr64(p: *mut u8, v: u64) {
    todo!("port wr64")
}

/// Port of C `vd_round_up` (src/vdylib.c:768).
fn vd_round_up(v: u64, align: u64) -> u64 {
    todo!("port vd_round_up")
}

/// Port of C `vd_uleb_fixed` (src/vdylib.c:773).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_uleb_fixed(p: *mut u8, v: u64, width: u32) {
    todo!("port vd_uleb_fixed")
}

/// Port of C `vd_term_width` (src/vdylib.c:780).
fn vd_term_width(absolute: i32) -> u32 {
    todo!("port vd_term_width")
}

/// C `VdSym` (vdylib.c:785).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VdSym {
    pub name: *const c_char,
    pub addr: u64,
    pub absolute: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(VdSym, name) == 0);
    assert!(core::mem::offset_of!(VdSym, addr) == 8);
    assert!(core::mem::offset_of!(VdSym, absolute) == 16);
    assert!(core::mem::size_of::<VdSym>() == 24);
    assert!(core::mem::align_of::<VdSym>() == 8);
};

impl Default for VdSym {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `VdNode` (vdylib.c:791).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VdNode {
    pub edge: *const c_char,
    pub elen: usize,
    pub first_child: i32,
    pub next_sibling: i32,
    pub terminal: i32,
    pub absolute: i32,
    pub addr: u64,
    pub off: u64,
    pub size: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(VdNode, edge) == 0);
    assert!(core::mem::offset_of!(VdNode, elen) == 8);
    assert!(core::mem::offset_of!(VdNode, first_child) == 16);
    assert!(core::mem::offset_of!(VdNode, next_sibling) == 20);
    assert!(core::mem::offset_of!(VdNode, terminal) == 24);
    assert!(core::mem::offset_of!(VdNode, absolute) == 28);
    assert!(core::mem::offset_of!(VdNode, addr) == 32);
    assert!(core::mem::offset_of!(VdNode, off) == 40);
    assert!(core::mem::offset_of!(VdNode, size) == 48);
    assert!(core::mem::size_of::<VdNode>() == 56);
    assert!(core::mem::align_of::<VdNode>() == 8);
};

impl Default for VdNode {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `VdTrie` (vdylib.c:803).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VdTrie {
    pub node: *mut VdNode,
    pub n: i32,
    pub cap: i32,
    pub overflow: i32,
    pub sym: *const VdSym,
}

const _: () = {
    assert!(core::mem::offset_of!(VdTrie, node) == 0);
    assert!(core::mem::offset_of!(VdTrie, n) == 8);
    assert!(core::mem::offset_of!(VdTrie, cap) == 12);
    assert!(core::mem::offset_of!(VdTrie, overflow) == 16);
    assert!(core::mem::offset_of!(VdTrie, sym) == 24);
    assert!(core::mem::size_of::<VdTrie>() == 32);
    assert!(core::mem::align_of::<VdTrie>() == 8);
};

impl Default for VdTrie {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `vd_sym_cmp` (src/vdylib.c:811).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_sym_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port vd_sym_cmp")
}

/// Port of C `vd_node_new` (src/vdylib.c:818).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_node_new(t: *mut VdTrie) -> i32 {
    todo!("port vd_node_new")
}

/// Port of C `vd_trie_build` (src/vdylib.c:832).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_trie_build(t: *mut VdTrie, lo: i32, hi: i32, depth: usize) -> i32 {
    todo!("port vd_trie_build")
}

/// Port of C `vd_trie_layout` (src/vdylib.c:876).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_trie_layout(t: *mut VdTrie) -> u64 {
    todo!("port vd_trie_layout")
}

/// Port of C `vd_trie_emit` (src/vdylib.c:902).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_trie_emit(t: *const VdTrie, out: *mut u8) {
    todo!("port vd_trie_emit")
}

/// Port of C `vd_write_segment` (src/vdylib.c:930).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_write_segment(
    p: *mut u8,
    cmdsize: u32,
    name: *const c_char,
    vmaddr: u64,
    vmsize: u64,
    fileoff: u64,
    filesize: u64,
    prot: u32,
    nsects: u32,
) {
    todo!("port vd_write_segment")
}

/// Port of C `vd_write_section` (src/vdylib.c:947).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_write_section(
    p: *mut u8,
    sect: *const c_char,
    seg: *const c_char,
    addr: u64,
    size: u64,
    off: u32,
    align: u32,
    flags: u32,
) {
    todo!("port vd_write_section")
}

/// Port of C `vd_keeps_r11` (src/vdylib.c:965).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_keeps_r11(e: *const ApiEntry) -> i32 {
    todo!("port vd_keeps_r11")
}

/// C `VdKeptHdr` (vdylib.c:993).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VdKeptHdr {
    pub magic: [c_char; 8],
    pub src_size: u64,
    pub src_mtime_s: u64,
    pub src_mtime_ns: u64,
    pub src_ino: u64,
    pub src_dev: u64,
    pub cache_uuid: [u8; 16],
    pub cache_base: u64,
    pub cache_len: u64,
    pub ordinal: u32,
    pub nvar: u32,
    pub nout: u32,
    pub looked: u32,
    pub total: u64,
    pub image_at: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(VdKeptHdr, magic) == 0);
    assert!(core::mem::offset_of!(VdKeptHdr, src_size) == 8);
    assert!(core::mem::offset_of!(VdKeptHdr, src_mtime_s) == 16);
    assert!(core::mem::offset_of!(VdKeptHdr, src_mtime_ns) == 24);
    assert!(core::mem::offset_of!(VdKeptHdr, src_ino) == 32);
    assert!(core::mem::offset_of!(VdKeptHdr, src_dev) == 40);
    assert!(core::mem::offset_of!(VdKeptHdr, cache_uuid) == 48);
    assert!(core::mem::offset_of!(VdKeptHdr, cache_base) == 64);
    assert!(core::mem::offset_of!(VdKeptHdr, cache_len) == 72);
    assert!(core::mem::offset_of!(VdKeptHdr, ordinal) == 80);
    assert!(core::mem::offset_of!(VdKeptHdr, nvar) == 84);
    assert!(core::mem::offset_of!(VdKeptHdr, nout) == 88);
    assert!(core::mem::offset_of!(VdKeptHdr, looked) == 92);
    assert!(core::mem::offset_of!(VdKeptHdr, total) == 96);
    assert!(core::mem::offset_of!(VdKeptHdr, image_at) == 104);
    assert!(core::mem::size_of::<VdKeptHdr>() == 112);
    assert!(core::mem::align_of::<VdKeptHdr>() == 8);
};

impl Default for VdKeptHdr {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `VdKeptVar` (vdylib.c:1003).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VdKeptVar {
    pub entry: u32,
    pub off: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(VdKeptVar, entry) == 0);
    assert!(core::mem::offset_of!(VdKeptVar, off) == 4);
    assert!(core::mem::size_of::<VdKeptVar>() == 8);
    assert!(core::mem::align_of::<VdKeptVar>() == 4);
};

impl Default for VdKeptVar {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `VdKeptOut` (vdylib.c:1009).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct VdKeptOut {
    pub which: u32,
    pub pad: u32,
    pub value: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(VdKeptOut, which) == 0);
    assert!(core::mem::offset_of!(VdKeptOut, pad) == 4);
    assert!(core::mem::offset_of!(VdKeptOut, value) == 8);
    assert!(core::mem::size_of::<VdKeptOut>() == 16);
    assert!(core::mem::align_of::<VdKeptOut>() == 8);
};

impl Default for VdKeptOut {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `VD_KEPT_LEGACY` (src/vdylib.c:1014).
const VD_KEPT_LEGACY: u64 = 0x80000000u64;

// TODO(port): initializer at src/vdylib.c:1016
/// C `static const char[8] vd_kept_magic` (src/vdylib.c:1016).
static VD_KEPT_MAGIC: crate::util::RacyCell<[c_char; 8]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `vd_kept_name` (src/vdylib.c:1021).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_kept_name(install_name: *const c_char, make: i32, out: *mut c_char, n: usize) -> i32 {
    todo!("port vd_kept_name")
}

/// Port of C `vd_kept_identity` (src/vdylib.c:1036).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_kept_identity(lib: *const VdLib, h: *mut VdKeptHdr) -> i32 {
    todo!("port vd_kept_identity")
}

/// Port of C `vd_keep_image` (src/vdylib.c:1056).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_keep_image(
    lib: *const VdLib,
    buf: *const u8,
    total: u64,
    var_addr: *const u64,
    outv: *const VdKeptOut,
    nout: u32,
    looked: i32,
) {
    todo!("port vd_keep_image")
}

/// Port of C `vd_kept_image` (src/vdylib.c:1099).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_kept_image(install_name: *const c_char, len_out: *mut usize) -> *mut u8 {
    todo!("port vd_kept_image")
}

/// Port of C `vd_build` (src/vdylib.c:1171).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_build(install_name: *const c_char, host_sym: VdylibHostSym, len_out: *mut usize, keep: i32) -> *mut u8 {
    todo!("port vd_build")
}

/// Port of C `ocerz_vdylib_image_with` (src/vdylib.c:1423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_image_with(install_name: *const c_char, host_sym: VdylibHostSym, len_out: *mut usize) -> *mut u8 {
    todo!("port ocerz_vdylib_image_with")
}

/// Port of C `ocerz_vdylib_image` (src/vdylib.c:1429).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_image(install_name: *const c_char, len_out: *mut usize) -> *mut u8 {
    todo!("port ocerz_vdylib_image")
}

/// Port of C `vd_errno_enter` (src/vdylib.c:1435).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_errno_enter(cpu: *const Cpu) {
    todo!("port vd_errno_enter")
}

/// Port of C `vd_errno_leave` (src/vdylib.c:1441).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_errno_leave(cpu: *const Cpu) {
    todo!("port vd_errno_leave")
}

/// C `static int g_vd_counting` (src/vdylib.c:1448).
static G_VD_COUNTING: AtomicI32 = AtomicI32::new(0);

/// C `static _Atomic(uint64_t) g_vd_in_block` (src/vdylib.c:1449).
static G_VD_IN_BLOCK: crate::util::RacyCell<AtomicU64> =
    // SAFETY: all-zero bytes are a valid `AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(uint64_t) g_vd_trapped` (src/vdylib.c:1449).
static G_VD_TRAPPED: crate::util::RacyCell<AtomicU64> =
    // SAFETY: all-zero bytes are a valid `AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_vdylib_ways` (src/vdylib.c:1451).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_ways(in_block: *mut u64, trapped: *mut u64) {
    todo!("port ocerz_vdylib_ways")
}

/// Port of C `vd_dispatch` (src/vdylib.c:1457).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_dispatch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port vd_dispatch")
}

/// Port of C `vd_dispatch_host_fpcr` (src/vdylib.c:1521).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn vd_dispatch_host_fpcr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port vd_dispatch_host_fpcr")
}

/// Port of C `ocerz_vdylib_dispatch` (src/vdylib.c:1526).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_dispatch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_vdylib_dispatch")
}

/// Port of C `ocerz_vdylib_xmm_contract` (src/vdylib.c:1533).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_xmm_contract(id: u64, in_: *mut u16, out: *mut u16) -> i32 {
    todo!("port ocerz_vdylib_xmm_contract")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/vdylib.c:1559:14)` (vdylib.c:1559).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GVdLeafT {
    pub export_name: *const c_char,
    pub host: *const c_char,
    pub sig: *const c_char,
    pub routine: Option<unsafe extern "C" fn()>,
    pub rdx_limit: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GVdLeafT, export_name) == 0);
    assert!(core::mem::offset_of!(GVdLeafT, host) == 8);
    assert!(core::mem::offset_of!(GVdLeafT, sig) == 16);
    assert!(core::mem::offset_of!(GVdLeafT, routine) == 24);
    assert!(core::mem::offset_of!(GVdLeafT, rdx_limit) == 32);
    assert!(core::mem::size_of::<GVdLeafT>() == 40);
    assert!(core::mem::align_of::<GVdLeafT>() == 8);
};

impl Default for GVdLeafT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/vdylib.c:1565
/// C `static const struct (unnamed struct at /Users/maitr/AArchX/src/vdylib.c:1559:14)[11] g_vd_leaf` (src/vdylib.c:1565).
static G_VD_LEAF: crate::util::RacyCell<[GVdLeafT; 11]> =
    // SAFETY: all-zero bytes are a valid `[GVdLeafT; 11]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_vdylib_leaf` (src/vdylib.c:1579).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_leaf(id: u64, rdx_limit: *mut u64) -> *const c_void {
    todo!("port ocerz_vdylib_leaf")
}

/// Port of C `ocerz_vdylib_trap_only` (src/vdylib.c:1596).
pub fn vdylib_trap_only(id: u64) -> i32 {
    todo!("port ocerz_vdylib_trap_only")
}

/// Port of C `ocerz_vdylib_fastcall_answer` (src/vdylib.c:1603).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_fastcall_answer(vm: *mut Vm, cpu: *mut Cpu, rc: i32, rsp0: u64, epoch: u64) -> i32 {
    todo!("port ocerz_vdylib_fastcall_answer")
}

/// Port of C `ocerz_vdylib_fastcall` (src/vdylib.c:1615).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_fastcall(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_vdylib_fastcall")
}

/// Port of C `ocerz_vdylib_is_handler` (src/vdylib.c:1628).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_is_handler(id: u64, handler: *const c_char) -> i32 {
    todo!("port ocerz_vdylib_is_handler")
}

/// Port of C `ocerz_vdylib_late_fill` (src/vdylib.c:1634).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn vdylib_late_fill(
    install_name: *const c_char,
    slot_of: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> u64>,
    ctx: *mut c_void,
) {
    todo!("port ocerz_vdylib_late_fill")
}

/// Port of C `ocerz_vdylib_trampoline` (src/vdylib.c:1654).
pub fn vdylib_trampoline(which: u32) -> u64 {
    todo!("port ocerz_vdylib_trampoline")
}
