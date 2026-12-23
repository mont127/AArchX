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
//! symbol that is a proper prefix of another - _read inside _readv and _readdir -
//! becomes an interior node that also carries a terminal.  An edge is a span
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
//! points it at the last component of the guest's `argv[0]` before the guest runs,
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

use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU8, AtomicU64};
use std::ffi::{CString, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use crate::apidb::{ApiEntry, ApiKind, ApiLibrary};
use crate::bridge::BridgeFn;
use crate::cpu::{Cpu, RSP};
use crate::dyldapi::{BRIDGE_OFF, DYLDAPI_LO};
use crate::interp::{STEP_EXIT, STEP_FATAL, STEP_OK};
use crate::mem::{g2h, ld, ocerz_map_anywhere, ocerz_st};
use crate::types::{Hx, OK};
use crate::util::{cbuf, cstr_bytes, getenv};
use crate::vm::Vm;
use crate::{diag, ocerz_fatal, ocerz_log};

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
pub const BRIDGE_UNIMPL_EXIT: u64 = 72;

/// Looks a host symbol up in the host library of an install name.
pub type VdylibHostSym = Option<unsafe extern "C" fn(*const c_char, *const c_char) -> *mut c_void>;

const VD_PAGE: u64 = 4096;
const VD_STUB_STRIDE: u64 = 16;
const VD_SLOT_BYTES: u64 = 8;
const VD_ULEB_WIDTH: usize = 5;
const VD_ULEB_ABS_WIDTH: usize = 10;
const VD_INDEX_BITS: u32 = 20;
const VD_INDEX_MASK: u32 = (1 << VD_INDEX_BITS) - 1;
const VD_LIBS_MAX: usize = 1 << (32 - VD_INDEX_BITS);
const VD_INTERNAL_ORD: u32 = VD_LIBS_MAX as u32 - 1;
const VD_TRAMP_SLOTS: u64 = 0x800;
const VD_LEAF_LIBRARY: &[u8] = b"/usr/lib/libSystem.B.dylib";
const VD_LEAF_WRITE_MAX: u64 = 16384;

/// The "not implemented" answer in a library's cache of descriptors.
fn vd_none() -> *mut BridgeFn {
    core::ptr::without_provenance_mut(1)
}

type Handler = unsafe fn(*mut Vm, *mut Cpu) -> i32;

/// ocerz's own trampolines, numbered as the `VDYLIB_TRAMP_*` constants.
const VD_INTERNAL: [(&CStr, Handler); 7] = [
    (c"(native block invoke)", crate::blocks::block_invoke_trap),
    (c"(native IMP)", crate::objcbridge::objc_imp_trap),
    (c"(native function)", crate::bridge::bridge_thunk_trap),
    (c"(Objective-C exception type false)", crate::objcbridge::objc_eh_false),
    (
        c"(Objective-C exception type match)",
        crate::objcbridge::objc_eh_do_catch,
    ),
    (
        c"(Objective-C exception destructor)",
        crate::objcbridge::objc_eh_destroy,
    ),
    (
        c"(Objective-C uncaught exception)",
        crate::objcbridge::objc_eh_terminate,
    ),
];

/// [`crate::bridge::bridge_host_symbol`] with the C calling convention.
unsafe extern "C" fn host_symbol(install_name: *const c_char, host_sym: *const c_char) -> *mut c_void {
    // SAFETY: per the contract.
    unsafe { crate::bridge::bridge_host_symbol(install_name, host_sym) }
}

// ---- the fillers of a library's own variables ----

type LateFill = unsafe fn(u64, u32, *const c_char, *const c_char, VdylibHostSym);

#[derive(Clone, Copy)]
enum Filler {
    /// Fills the slot's bytes when the image is built.
    Fill(fn(&mut [u8])),
    /// Writes the guest slot once the image is loaded.
    Late(LateFill),
}

fn vd_fill_stack_guard(slot: &mut [u8]) {
    let mut live = false;
    while !live && slot.len() > 1 {
        // SAFETY: the slot's bytes past the first.
        unsafe { libc::arc4random_buf(slot[1..].as_mut_ptr().cast(), slot.len() - 1) };
        live = slot[1..].iter().any(|&b| b != 0);
    }
    if let Some(first) = slot.first_mut() {
        *first = 0;
    }
}

fn vd_fill_value(slot: &mut [u8], value: u64) {
    for (i, b) in slot.iter_mut().enumerate() {
        *b = if i < 8 { (value >> (8 * i)) as u8 } else { 0 };
    }
}

fn vd_fill_page_size(slot: &mut [u8]) {
    vd_fill_value(slot, crate::mem::GUEST_PAGE_SIZE);
}

fn vd_fill_page_mask(slot: &mut [u8]) {
    vd_fill_value(slot, crate::mem::GUEST_PAGE_SIZE - 1);
}

fn vd_fill_page_shift(slot: &mut [u8]) {
    vd_fill_value(slot, 12);
}

fn vd_fill_fe_env(slot: &mut [u8], mxcsr: u32) {
    slot.fill(0);
    if slot.len() >= 8 {
        slot[0] = 0x7f;
        slot[1] = 0x03;
        slot[4..8].copy_from_slice(&mxcsr.to_le_bytes());
    }
}

fn vd_fill_fe_dfl_env(slot: &mut [u8]) {
    vd_fill_fe_env(slot, 0x1f80);
}

fn vd_fill_fe_dfl_daz_env(slot: &mut [u8]) {
    vd_fill_fe_env(slot, 0x9fc0);
}

fn vd_fill_zero(slot: &mut [u8]) {
    slot.fill(0);
}

const VD_GSS_OID_X86: u64 = 12;

/// The x86 copies of the host's GSS object identifiers.
struct Gss {
    page: u64,
    used: u64,
    /// (host address, guest copy)
    oids: Vec<(usize, u64)>,
}

static G_VD_GSS: Mutex<Gss> = Mutex::new(Gss {
    page: 0,
    used: 0,
    oids: Vec::new(),
});

fn vd_gss_alloc_locked(gss: &mut Gss, size: u64) -> u64 {
    let size = (size + 15) & !15;
    if gss.page == 0 || gss.used + size > crate::mem::GUEST_PAGE_SIZE {
        gss.page = ocerz_map_anywhere(crate::mem::GUEST_PAGE_SIZE, libc::PROT_READ | libc::PROT_WRITE);
        gss.used = 0;
        if gss.page == 0 {
            return 0;
        }
    }
    let at = gss.page + gss.used;
    gss.used += size;
    at
}

/// Writes the x86 layout of the gss_OID_desc at `host` to guest `to`.
///
/// # Safety
///
/// `host` a gss_OID_desc.
unsafe fn vd_gss_write_oid(to: u64, host: *const u8) {
    // SAFETY: per the contract.
    let (length, elements) = unsafe {
        (
            host.cast::<u32>().read_unaligned(),
            host.add(8).cast::<u64>().read_unaligned(),
        )
    };
    // SAFETY: the address is only converted.
    let g = if elements != 0 {
        // SAFETY: the address is one of the image's own.
        unsafe { crate::mem::h2g(elements as *const c_void) }
    } else {
        0
    };
    ocerz_st(to, 4, length.into());
    ocerz_st(to + 4, 8, g);
}

/// # Safety
///
/// `host` null or a gss_OID_desc.
unsafe fn vd_gss_oid_locked(gss: &mut Gss, host: *const c_void) -> u64 {
    if host.is_null() {
        return 0;
    }
    if let Some(&(_, at)) = gss.oids.iter().find(|&&(h, _)| h == host as usize) {
        return at;
    }
    let at = vd_gss_alloc_locked(gss, VD_GSS_OID_X86);
    if at == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe { vd_gss_write_oid(at, host.cast()) };
    if gss.oids.len() < 256 {
        gss.oids.push((host as usize, at));
    }
    at
}

/// The host variable an export stands for, or null.
///
/// # Safety
///
/// The names C strings.
unsafe fn vd_gss_host_var(
    install_name: *const c_char,
    export_name: *const c_char,
    host_sym: VdylibHostSym,
) -> *const c_void {
    // SAFETY: per the contract; the export name starts with its underscore.
    unsafe {
        let at = host_sym.map_or(core::ptr::null_mut(), |f| f(install_name, export_name.add(1)));
        if at.is_null() {
            ocerz_log!(
                "vdylib: {} has no {} on this host; its x86 copy is zero\n",
                crate::util::cs(install_name),
                crate::util::cs(export_name)
            );
        }
        at
    }
}

unsafe fn vd_fill_gss_oid_desc(
    slot: u64,
    size: u32,
    install_name: *const c_char,
    export_name: *const c_char,
    host_sym: VdylibHostSym,
) {
    // SAFETY: the names are C strings and the host variable a gss_OID_desc.
    unsafe {
        let host = vd_gss_host_var(install_name, export_name, host_sym);
        if !host.is_null() && u64::from(size) >= VD_GSS_OID_X86 {
            vd_gss_write_oid(slot, host.cast());
        }
    }
}

unsafe fn vd_fill_gss_oid_ptr(
    slot: u64,
    size: u32,
    install_name: *const c_char,
    export_name: *const c_char,
    host_sym: VdylibHostSym,
) {
    // SAFETY: the names are C strings and the host variable a gss_OID.
    let g = unsafe {
        let host = vd_gss_host_var(install_name, export_name, host_sym).cast::<*const c_void>();
        let mut gss = G_VD_GSS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if host.is_null() {
            0
        } else {
            vd_gss_oid_locked(&mut gss, *host)
        }
    };
    if size >= 8 {
        ocerz_st(slot, 8, g);
    }
}

unsafe fn vd_fill_gss_oid_set_ptr(
    slot: u64,
    size: u32,
    install_name: *const c_char,
    export_name: *const c_char,
    host_sym: VdylibHostSym,
) {
    let mut g = 0;
    // SAFETY: the names are C strings and the host variable a gss_OID_set of `count` descriptors.
    unsafe {
        let host = vd_gss_host_var(install_name, export_name, host_sym).cast::<*const u8>();
        let set = if host.is_null() { core::ptr::null() } else { *host };
        let mut gss = G_VD_GSS.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        if !set.is_null() {
            let count = set.cast::<u64>().read_unaligned();
            let elements = set.add(8).cast::<*const u8>().read_unaligned();
            let array = if count != 0 && !elements.is_null() && count < 64 {
                vd_gss_alloc_locked(&mut gss, count * VD_GSS_OID_X86)
            } else {
                0
            };
            if array != 0 {
                for k in 0..count {
                    vd_gss_write_oid(array + k * VD_GSS_OID_X86, elements.add(k as usize * 16));
                }
            }
            g = vd_gss_alloc_locked(&mut gss, 16);
            if g != 0 {
                ocerz_st(g, 8, if array != 0 { count } else { 0 });
                ocerz_st(g + 8, 8, array);
            }
        }
    }
    if size >= 8 {
        ocerz_st(slot, 8, g);
    }
}

fn vd_filler(name: &[u8]) -> Option<Filler> {
    Some(match name {
        b"stack_guard" => Filler::Fill(vd_fill_stack_guard),
        b"zero" => Filler::Fill(vd_fill_zero),
        b"page_size" => Filler::Fill(vd_fill_page_size),
        b"page_mask" => Filler::Fill(vd_fill_page_mask),
        b"page_shift" => Filler::Fill(vd_fill_page_shift),
        b"fe_dfl_env" => Filler::Fill(vd_fill_fe_dfl_env),
        b"fe_dfl_daz_env" => Filler::Fill(vd_fill_fe_dfl_daz_env),
        b"objc_ehtype_vtable" => Filler::Late(crate::objcbridge::objc_fill_ehtype_vtable),
        b"objc_ehtype" => Filler::Late(crate::objcbridge::objc_fill_ehtype),
        b"gss_oid_desc" => Filler::Late(vd_fill_gss_oid_desc),
        b"gss_oid_ptr" => Filler::Late(vd_fill_gss_oid_ptr),
        b"gss_oid_set_ptr" => Filler::Late(vd_fill_gss_oid_set_ptr),
        _ => return None,
    })
}

/// Data exports no header declares: (library, export, host symbol).
const VD_LEGACY: [(&[u8], &CStr, &CStr); 2] = [
    (
        b"/System/Library/Frameworks/CoreLocation.framework/Versions/A/CoreLocation",
        c"_kCLLocationAccuracyBest",
        c"kCLLocationAccuracyBest",
    ),
    (
        b"/System/Library/Frameworks/CoreLocation.framework/Versions/A/CoreLocation",
        c"_kCLLocationAccuracyHundredMeters",
        c"kCLLocationAccuracyHundredMeters",
    ),
];
const VD_LEGACY_MAX: usize = 8;

// ---- the registered libraries ----

/// A synthesized library: its database and what its exports have resolved to.
struct VdLib {
    api: &'static ApiLibrary,
    ordinal: u32,
    /// The descriptor of each export: null before it is looked up, [`vd_none`] when there is none.
    descriptors: Box<[AtomicPtr<BridgeFn>]>,
    native_missed: Box<[AtomicBool]>,
}

impl VdLib {
    fn entries(&self) -> &'static [ApiEntry] {
        // SAFETY: a parsed library's entries live for ever.
        unsafe { entries(self.api) }
    }

    fn name(&self) -> std::borrow::Cow<'static, str> {
        // SAFETY: a parsed library's install name is a C string.
        unsafe { crate::util::cs(self.api.install_name) }
    }
}

/// # Safety
///
/// `api` a parsed library.
unsafe fn entries(api: &ApiLibrary) -> &'static [ApiEntry] {
    if api.nentries <= 0 {
        return &[];
    }
    // SAFETY: per the contract.
    unsafe { core::slice::from_raw_parts(api.entries, api.nentries as usize) }
}

/// A C string of a parsed library.
fn text(p: *const c_char) -> &'static [u8] {
    // SAFETY: a parsed library's strings live for ever.
    unsafe { cstr_bytes(p) }
}

static G_VD_LIBS: [AtomicPtr<VdLib>; VD_LIBS_MAX] = [const { AtomicPtr::new(core::ptr::null_mut()) }; VD_LIBS_MAX];
static G_VD_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `ocerz_vdylib_postfork_child` (src/vdylib.c:600).
pub fn vdylib_postfork_child() {
    // SAFETY: the forking thread is the only one in the child.
    unsafe { *G_VD_LOCK.get() = libc::PTHREAD_MUTEX_INITIALIZER };
}

/// The database files of the version directory, sorted by name.
fn vd_files() -> &'static [Vec<u8>] {
    static FILES: OnceLock<Vec<Vec<u8>>> = OnceLock::new();
    FILES.get_or_init(|| {
        // SAFETY: a C string or null.
        let dir = unsafe { cstr_bytes(crate::apidb::apidb_dir()) };
        if dir.is_empty() {
            return Vec::new();
        }
        let mut files: Vec<Vec<u8>> = std::fs::read_dir(OsStr::from_bytes(dir))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().as_bytes().to_vec())
            .filter(|n| n.first() != Some(&b'.') && n.len() > 4 && n.ends_with(b".api"))
            .collect();
        files.sort_unstable();
        files
    })
}

/// The position of the library's database file, which numbers its export ids.
fn vd_ordinal(api: &ApiLibrary) -> Option<usize> {
    let path = text(api.path);
    let base = path.rsplit(|&c| c == b'/').next().unwrap_or(path);
    vd_files().binary_search_by(|f| f.as_slice().cmp(base)).ok()
}

/// The library synthesized for `install_name`, registered the first time.
///
/// # Safety
///
/// `install_name` a C string.
unsafe fn vd_lib(install_name: *const c_char) -> Option<&'static VdLib> {
    // SAFETY: per the contract; a parsed library lives for ever.
    let api = unsafe { crate::apidb::apidb_library(install_name).as_ref() }?;
    // SAFETY: a C string.
    let shown = unsafe { crate::util::cs(install_name) };
    let Some(ord) = vd_ordinal(api).filter(|&o| o < VD_INTERNAL_ORD as usize) else {
        // SAFETY: C strings or null.
        unsafe {
            let dir = crate::apidb::apidb_dir();
            ocerz_fatal!(
                "virtual {}: {} is not one of the first {} files of {}\n",
                shown,
                crate::util::cs(api.path),
                VD_INTERNAL_ORD,
                if dir.is_null() {
                    "(none)".into()
                } else {
                    crate::util::cs(dir)
                }
            );
        }
        return None;
    };
    if api.nentries as u64 > u64::from(VD_INDEX_MASK) + 1 {
        ocerz_fatal!(
            "virtual {} declares {} exports, and an export id has room for {}\n",
            shown,
            api.nentries,
            VD_INDEX_MASK + 1
        );
        return None;
    }
    let slot = &G_VD_LIBS[ord];
    // SAFETY: published libraries are never freed.
    if let Some(lib) = unsafe { slot.load(Acquire).as_ref() } {
        return Some(lib);
    }
    // SAFETY: a static mutex; the library is published under it.
    unsafe {
        libc::pthread_mutex_lock(G_VD_LOCK.get());
        let mut lib = slot.load(Acquire);
        if lib.is_null() {
            let n = (api.nentries.max(0) as usize).max(1);
            lib = Box::into_raw(Box::new(VdLib {
                api,
                ordinal: ord as u32,
                descriptors: (0..n).map(|_| AtomicPtr::new(core::ptr::null_mut())).collect(),
                native_missed: (0..n).map(|_| AtomicBool::new(false)).collect(),
            }));
            slot.store(lib, Release);
        }
        libc::pthread_mutex_unlock(G_VD_LOCK.get());
        lib.as_ref()
    }
}

/// Port of C `ocerz_vdylib_have` (src/vdylib.c:692).
///
/// # Safety
///
/// `install_name` null or a C string.
pub unsafe fn vdylib_have(install_name: *const c_char) -> i32 {
    // SAFETY: per the contract.
    i32::from(!unsafe { crate::apidb::apidb_library(install_name) }.is_null())
}

fn vd_has_stub(kind: ApiKind) -> bool {
    matches!(kind, ApiKind::Fn | ApiKind::Special | ApiKind::Stub)
}

/// The library and entry an export id of a stub names.
fn vd_lib_of_id(id: u64) -> Option<(&'static VdLib, &'static ApiEntry)> {
    let id = u32::try_from(id).ok()?;
    let slot = &G_VD_LIBS[(id >> VD_INDEX_BITS) as usize];
    // SAFETY: published libraries are never freed.
    let lib = unsafe { slot.load(Acquire).as_ref() }?;
    let e = lib.entries().get((id & VD_INDEX_MASK) as usize)?;
    vd_has_stub(e.kind).then_some((lib, e))
}

fn vd_internal_of_id(id: u64) -> Option<(&'static CStr, Handler)> {
    let id = u32::try_from(id).ok()?;
    if id >> VD_INDEX_BITS != VD_INTERNAL_ORD {
        return None;
    }
    VD_INTERNAL.get((id & VD_INDEX_MASK) as usize).copied()
}

/// Port of C `ocerz_vdylib_export_name` (src/vdylib.c:723).
///
/// # Safety
///
/// `lib_out`, `sym_out` null or writable.
pub unsafe fn vdylib_export_name(id: u64, lib_out: *mut *const c_char, sym_out: *mut *const c_char) -> i32 {
    let found = vd_internal_of_id(id)
        .map(|(name, _)| (c"ocerz".as_ptr(), name.as_ptr()))
        .or_else(|| vd_lib_of_id(id).map(|(lib, e)| (lib.api.install_name, e.export_name)));
    let Some((lib, sym)) = found else { return 0 };
    // SAFETY: per the contract.
    unsafe {
        if !lib_out.is_null() {
            *lib_out = lib;
        }
        if !sym_out.is_null() {
            *sym_out = sym;
        }
    }
    1
}

// ---- building an image ----

fn put32(b: &mut [u8], at: usize, v: u32) {
    b[at..at + 4].copy_from_slice(&v.to_le_bytes());
}

fn put64(b: &mut [u8], at: usize, v: u64) {
    b[at..at + 8].copy_from_slice(&v.to_le_bytes());
}

fn put(b: &mut [u8], at: usize, bytes: &[u8]) {
    b[at..at + bytes.len()].copy_from_slice(bytes);
}

fn round_up(v: u64, align: u64) -> u64 {
    (v + align - 1) & !(align - 1)
}

/// A ULEB128 of exactly `p.len()` bytes.
fn vd_uleb_fixed(p: &mut [u8], v: u64) {
    let width = p.len();
    for (i, b) in p.iter_mut().enumerate() {
        let group = v.checked_shr(7 * i as u32).unwrap_or(0) as u8 & 0x7f;
        *b = if i + 1 < width { group | 0x80 } else { group };
    }
}

fn vd_term_width(absolute: bool) -> usize {
    if absolute { VD_ULEB_ABS_WIDTH } else { VD_ULEB_WIDTH }
}

/// One export to be laid out in the trie.
struct VdSym {
    name: &'static [u8],
    addr: u64,
    absolute: bool,
}

#[derive(Default)]
struct VdNode {
    /// The export ending here: (address, absolute).
    terminal: Option<(u64, bool)>,
    children: Vec<(&'static [u8], usize)>,
    off: usize,
}

/// The trie of the sorted, distinct `syms[lo..hi]`, which share `depth` characters; nodes in preorder.
fn vd_trie_build(nodes: &mut Vec<VdNode>, syms: &[VdSym], lo: usize, hi: usize, depth: usize) -> Option<usize> {
    let me = nodes.len();
    nodes.push(VdNode::default());
    let mut i = lo;
    if i < hi && syms[lo].name.len() == depth {
        nodes[me].terminal = Some((syms[lo].addr, syms[lo].absolute));
        i = lo + 1;
    }
    while i < hi {
        let mut j = i + 1;
        while j < hi && syms[j].name.get(depth) == syms[i].name.get(depth) {
            j += 1;
        }
        let (a, b) = (syms[i].name, syms[j - 1].name);
        let lcp = depth + a[depth..].iter().zip(&b[depth..]).take_while(|(x, y)| x == y).count();
        if lcp == depth {
            return None;
        }
        let kid = vd_trie_build(nodes, syms, i, j, lcp)?;
        nodes[me].children.push((&a[depth..lcp], kid));
        i = j;
    }
    Some(me)
}

/// Places the nodes; the trie's size, `None` when a node has more than 255 children.
fn vd_trie_layout(nodes: &mut [VdNode]) -> Option<usize> {
    let mut off = 0;
    for n in nodes {
        if n.children.len() > 255 {
            return None;
        }
        n.off = off;
        off += 2
            + n.terminal.map_or(0, |(_, abs)| 1 + vd_term_width(abs))
            + n.children
                .iter()
                .map(|(edge, _)| edge.len() + 1 + VD_ULEB_WIDTH)
                .sum::<usize>();
    }
    Some(off)
}

fn vd_trie_emit(nodes: &[VdNode], out: &mut [u8]) {
    for n in nodes {
        let mut p = n.off;
        if let Some((addr, absolute)) = n.terminal {
            let w = vd_term_width(absolute);
            out[p] = 1 + w as u8;
            // EXPORT_SYMBOL_FLAGS_KIND_ABSOLUTE
            out[p + 1] = if absolute { 2 } else { 0 };
            vd_uleb_fixed(&mut out[p + 2..p + 2 + w], addr);
            p += 2 + w;
        } else {
            out[p] = 0;
            p += 1;
        }
        out[p] = n.children.len() as u8;
        p += 1;
        for &(edge, child) in &n.children {
            put(out, p, edge);
            p += edge.len();
            out[p] = 0;
            p += 1;
            vd_uleb_fixed(&mut out[p..p + VD_ULEB_WIDTH], nodes[child].off as u64);
            p += VD_ULEB_WIDTH;
        }
    }
}

struct Segment {
    name: &'static str,
    vmaddr: u64,
    size: u64,
    prot: u32,
}

struct Section {
    sect: &'static str,
    addr: u64,
    size: u64,
    align: u32,
    flags: u32,
}

/// An LC_SEGMENT_64 with its one section at `at`, the segment's file offset being its address.
fn vd_write_segment(b: &mut [u8], at: usize, seg: Segment, sec: Section) {
    put32(b, at, crate::macho::LC_SEGMENT_64);
    put32(b, at + 4, 72 + 80);
    put(b, at + 8, seg.name.as_bytes());
    put64(b, at + 24, seg.vmaddr);
    put64(b, at + 32, seg.size);
    put64(b, at + 40, seg.vmaddr);
    put64(b, at + 48, seg.size);
    put32(b, at + 56, seg.prot);
    put32(b, at + 60, seg.prot);
    put32(b, at + 64, 1);
    let s = at + 72;
    put(b, s, sec.sect.as_bytes());
    put(b, s + 16, seg.name.as_bytes());
    put64(b, s + 32, sec.addr);
    put64(b, s + 40, sec.size);
    put32(b, s + 48, sec.addr as u32);
    put32(b, s + 52, sec.align);
    put32(b, s + 64, sec.flags);
}

/// Whether the export's stub keeps r11.
fn vd_keeps_r11(e: &ApiEntry) -> bool {
    e.kind == ApiKind::Special && matches!(text(e.handler), b"tlv_bootstrap" | b"chkstk")
}

/// A host value an image holds that is outside the shared cache: the entry, or `VD_KEPT_LEGACY` and the legacy row.
type KeptOut = (u32, u64);

const VD_KEPT_LEGACY: u32 = 0x8000_0000;
const VD_KEPT_MAGIC: [u8; 8] = *b"oczvdy1\0";
/// The size of the header of a kept image, and of the part that identifies it.
const VD_KEPT_HDR: usize = 112;
const VD_KEPT_IDENTITY: usize = 84;

/// The arm64 shared cache's range.
fn shared_cache() -> (u64, u64) {
    unsafe extern "C" {
        fn _dyld_get_shared_cache_range(length: *mut usize) -> *const c_void;
    }
    let mut len = 0;
    // SAFETY: a local.
    let base = unsafe { _dyld_get_shared_cache_range(&raw mut len) };
    (base as u64, len as u64)
}

fn vd_kept_name(install_name: &[u8], make: bool) -> Option<PathBuf> {
    let mut dir = [0 as c_char; libc::PATH_MAX as usize];
    // SAFETY: a C string and a local buffer.
    let on =
        unsafe { crate::tcache::tcache_side_dir(c"vdylib".as_ptr(), i32::from(make), dir.as_mut_ptr(), dir.len()) };
    if on == 0 {
        return None;
    }
    let leaf = install_name.rsplit(|&c| c == b'/').next().unwrap_or(install_name);
    let h = install_name.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &c| {
        (h ^ u64::from(c)).wrapping_mul(0x100_0000_01b3)
    });
    let name = [cbuf(&dir), b"/", leaf, format!(".{h:016x}.bin").as_bytes()].concat();
    (name.len() < libc::PATH_MAX as usize).then(|| PathBuf::from(OsStr::from_bytes(&name)))
}

/// Everything up to nvar: what a kept image has to match to be used.
fn vd_kept_identity(lib: &VdLib) -> Option<[u8; VD_KEPT_HDR]> {
    unsafe extern "C" {
        fn _dyld_get_shared_cache_uuid(uuid: *mut u8) -> bool;
    }
    let mut h = [0; VD_KEPT_HDR];
    let (base, len) = shared_cache();
    let mut uuid = [0; 16];
    // SAFETY: sixteen bytes.
    if base == 0 || len == 0 || !unsafe { _dyld_get_shared_cache_uuid(uuid.as_mut_ptr()) } {
        return None;
    }
    let st = std::fs::metadata(OsStr::from_bytes(text(lib.api.path))).ok()?;
    put(&mut h, 0, &VD_KEPT_MAGIC);
    put64(&mut h, 8, st.size());
    put64(&mut h, 16, st.mtime() as u64);
    put64(&mut h, 24, st.mtime_nsec() as u64);
    put64(&mut h, 32, st.ino());
    put64(&mut h, 40, st.dev());
    put(&mut h, 48, &uuid);
    put64(&mut h, 64, base);
    put64(&mut h, 72, len);
    put32(&mut h, 80, lib.ordinal);
    Some(h)
}

// A build looks every data export up in the host library, sorts every name and lays out a trie: Foundation's 1548
// lookups alone took 2 ms, and the builds were about half of what a native launch spent before the guest ran.  Nothing
// in an image changes from one launch to the next but its var slots and its host addresses, and the host addresses are
// the arm64 shared cache's, which stays in one place until the Mac restarts.  So an image built with
// ocerz_bridge_host_symbol is written, var slots zeroed, beside the translation cache's store
// (<store>/vdylib/<leaf>.<hash of the install name>.bin), under the identity of its database file, its ordinal and the
// shared cache's UUID and address, with the var slots' entries and offsets.  A later launch that finds the same identity
// reads the image back and runs only the fillers, so ___stack_chk_guard is still drawn per process.  A host value
// outside the shared cache, an absolute symbol like libobjc's isa masks or anything else, is written down with the entry
// it came from, looked up again on load, and the image is built afresh if it differs.  A build opens the host library at
// its first lookup, which runs that library's initializers there and then; a kept image whose build looked anything up
// opens it at the same point.  With the translation cache off (the tests) nothing is kept.
fn vd_keep_image(lib: &VdLib, image: &[u8], var_addr: &[u64], outv: &[KeptOut], looked: bool) {
    let (Some(mut h), Some(name)) = (vd_kept_identity(lib), vd_kept_name(text(lib.api.install_name), true)) else {
        return;
    };
    let entries = lib.entries();
    let vars: Vec<usize> = (0..entries.len())
        .filter(|&k| entries[k].kind == ApiKind::Var)
        .collect();
    let image_at = round_up((VD_KEPT_HDR + vars.len() * 8 + outv.len() * 16) as u64, 16) as usize;
    put32(&mut h, 84, vars.len() as u32);
    put32(&mut h, 88, outv.len() as u32);
    put32(&mut h, 92, u32::from(looked));
    put64(&mut h, 96, image.len() as u64);
    put64(&mut h, 104, image_at as u64);
    let mut out = vec![0u8; image_at + image.len()];
    put(&mut out, 0, &h);
    for (j, &k) in vars.iter().enumerate() {
        put32(&mut out, VD_KEPT_HDR + j * 8, k as u32);
        put32(&mut out, VD_KEPT_HDR + j * 8 + 4, var_addr[k] as u32);
    }
    for (j, &(which, value)) in outv.iter().enumerate() {
        let at = VD_KEPT_HDR + vars.len() * 8 + j * 16;
        put32(&mut out, at, which);
        put64(&mut out, at + 8, value);
    }
    put(&mut out, image_at, image);
    // no process's canary on disk
    for &k in &vars {
        let at = image_at + var_addr[k] as usize;
        out[at..at + entries[k].bytes as usize].fill(0);
    }
    let mut tmp = name.clone().into_os_string();
    tmp.push(format!(".{}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let wrote = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(&tmp)
        .map(|mut f| std::io::Write::write_all(&mut f, &out).is_ok());
    if let Ok(wrote) = wrote
        && (!wrote || std::fs::rename(&tmp, &name).is_err())
    {
        let _ = std::fs::remove_file(&tmp);
    }
}

fn get32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn get64(b: &[u8], at: usize) -> u64 {
    u64::from(get32(b, at)) | u64::from(get32(b, at + 4)) << 32
}

/// The kept image of `lib`, its fillers run.
///
/// # Safety
///
/// Native mode: the host library may be opened.
unsafe fn vd_kept_image(lib: &VdLib) -> Option<Vec<u8>> {
    let install_name = text(lib.api.install_name);
    let file = std::fs::read(vd_kept_name(install_name, false)?).ok()?;
    let want = vd_kept_identity(lib)?;
    let entries = lib.entries();
    if file.len() < VD_KEPT_HDR || file[..VD_KEPT_IDENTITY] != want[..VD_KEPT_IDENTITY] {
        return None;
    }
    let (nvar, nout) = (get32(&file, 84) as usize, get32(&file, 88) as usize);
    let looked = get32(&file, 92) != 0;
    let (total, image_at) = (get64(&file, 96), get64(&file, 104));
    if nvar > entries.len()
        || nout > entries.len() + VD_LEGACY_MAX
        || total == 0
        || total > u64::from(u32::MAX)
        || image_at < (VD_KEPT_HDR + nvar * 8 + nout * 16) as u64
        || image_at.checked_add(total) != Some(file.len() as u64)
    {
        return None;
    }
    let mut image = file[image_at as usize..].to_vec();
    let mut vars = Vec::with_capacity(nvar);
    for j in 0..nvar {
        let k = get32(&file, VD_KEPT_HDR + j * 8) as usize;
        let off = get32(&file, VD_KEPT_HDR + j * 8 + 4) as usize;
        let e = entries.get(k).filter(|e| e.kind == ApiKind::Var)?;
        let filler = vd_filler(text(e.filler))?;
        if off as u64 + u64::from(e.bytes) > total {
            return None;
        }
        vars.push((filler, off, e.bytes as usize));
    }
    for j in 0..nout {
        let at = VD_KEPT_HDR + nvar * 8 + j * 16;
        let (which, value) = (get32(&file, at), get64(&file, at + 8));
        let w = (which & !VD_KEPT_LEGACY) as usize;
        let host = if which & VD_KEPT_LEGACY == 0 {
            entries.get(w).filter(|e| e.kind == ApiKind::Data).map(|e| e.host)
        } else {
            VD_LEGACY
                .get(w)
                .filter(|row| row.0 == install_name)
                .map(|row| row.2.as_ptr())
        };
        // SAFETY: C strings.
        let now = host.map(|h| unsafe { crate::bridge::bridge_host_symbol(lib.api.install_name, h) } as u64);
        if now != Some(value) {
            ocerz_log!(
                "vdylib: the kept image of {} is stale: {} is not where it was\n",
                lib.name(),
                // SAFETY: a C string.
                host.map_or("an entry".into(), |h| unsafe { crate::util::cs(h) })
            );
            return None;
        }
    }
    for (filler, off, len) in vars {
        if let Filler::Fill(fill) = filler {
            fill(&mut image[off..off + len]);
        }
    }
    if looked {
        // SAFETY: a C string.
        unsafe { crate::bridge::bridge_host_library(lib.api.install_name) };
    }
    ocerz_log!("vdylib: {} from its kept image, {} bytes\n", lib.name(), total);
    Some(image)
}

/// The image of `lib`, its data exports looked up with `host_sym`.
///
/// # Safety
///
/// `host_sym` as [`VdylibHostSym`] says.
unsafe fn vd_build(lib: &VdLib, host_sym: VdylibHostSym, keep: bool) -> Option<Vec<u8>> {
    let host_sym = host_sym.unwrap_or(host_symbol);
    let api = lib.api;
    let name = lib.name();
    let entries = lib.entries();
    let n = entries.iter().filter(|e| vd_has_stub(e.kind)).count() as u64;
    let nv = entries.iter().filter(|e| e.kind == ApiKind::Var).count();

    let install_name = text(api.install_name);
    let name_len = install_name.len() + 1;
    let id_cmdsize = round_up(24 + name_len as u64, 8) as u32;
    let (seg_cmdsize, trie_cmdsize) = (72 + 80, 16);
    let sizeofcmds = 2 * seg_cmdsize + id_cmdsize + trie_cmdsize;
    let hdr_size = 32;

    let stubs_off = round_up(u64::from(hdr_size + sizeofcmds), VD_STUB_STRIDE);
    let stubs_size = n * VD_STUB_STRIDE;
    let text_size = round_up(stubs_off + stubs_size, VD_PAGE);
    let slots_off = text_size;
    let vars_off = round_up(slots_off + n * VD_SLOT_BYTES, VD_SLOT_BYTES);

    let (cache_lo, cache_len) = if keep { shared_cache() } else { (0, 0) };
    let keep = keep && cache_lo != 0;
    let outside_cache = |a: u64| a < cache_lo || a >= cache_lo + cache_len;
    let mut outv: Vec<KeptOut> = Vec::new();

    let mut var_addr = vec![0u64; entries.len()];
    let mut syms: Vec<VdSym> = Vec::with_capacity(entries.len() + VD_LEGACY.len());
    let (mut missed, mut looked) = (0, 0);
    let mut vars_end = vars_off;
    let mut stub_index = 0;
    for (k, e) in entries.iter().enumerate() {
        let export = text(e.export_name);
        if vd_has_stub(e.kind) {
            syms.push(VdSym {
                name: export,
                addr: stubs_off + stub_index * VD_STUB_STRIDE,
                absolute: false,
            });
            stub_index += 1;
        } else if e.kind == ApiKind::Var {
            if vd_filler(text(e.filler)).is_none() {
                ocerz_fatal!(
                    "virtual {}: {} asks for the filler {}, which ocerz does not have\n",
                    name,
                    String::from_utf8_lossy(export),
                    String::from_utf8_lossy(text(e.filler))
                );
                return None;
            }
            if e.bytes == 0 {
                ocerz_fatal!(
                    "virtual {}: {} is a data slot of no bytes\n",
                    name,
                    String::from_utf8_lossy(export)
                );
                return None;
            }
            var_addr[k] = vars_end;
            vars_end += round_up(e.bytes.into(), VD_SLOT_BYTES);
            syms.push(VdSym {
                name: export,
                addr: var_addr[k],
                absolute: false,
            });
        } else if e.kind == ApiKind::Data {
            looked += 1;
            // SAFETY: per the contract.
            let host = unsafe { host_sym(api.install_name, e.host) } as u64;
            if host == 0 {
                if !lib.native_missed[k].swap(true, Relaxed) {
                    ocerz_log!(
                        "vdylib: host {} has no {}, so virtual {} does not export {}\n",
                        name,
                        String::from_utf8_lossy(text(e.host)),
                        name,
                        String::from_utf8_lossy(export)
                    );
                }
                missed += 1;
                continue;
            }
            syms.push(VdSym {
                name: export,
                addr: host,
                absolute: true,
            });
            if keep && outside_cache(host) {
                outv.push((k as u32, host));
            }
        }
    }
    for (li, &(row_lib, export, host_name)) in VD_LEGACY.iter().enumerate() {
        if row_lib != install_name {
            continue;
        }
        looked += 1;
        // SAFETY: per the contract.
        let host = unsafe { host_sym(api.install_name, host_name.as_ptr()) } as u64;
        if host == 0 {
            ocerz_log!(
                "vdylib: host {} has no {}, so virtual {} does not export {}\n",
                name,
                host_name.to_string_lossy(),
                name,
                export.to_string_lossy()
            );
            continue;
        }
        syms.push(VdSym {
            name: export.to_bytes(),
            addr: host,
            absolute: true,
        });
        if keep && outside_cache(host) {
            outv.push((VD_KEPT_LEGACY | li as u32, host));
        }
    }

    let data_used = vars_end - slots_off;
    let data_size = round_up(data_used.max(1), VD_PAGE);
    let trie_off = slots_off + data_size;

    syms.sort_unstable_by(|a, b| a.name.cmp(b.name));
    if let Some(w) = syms.windows(2).find(|w| w[0].name == w[1].name) {
        ocerz_fatal!(
            "virtual {} exports {} twice\n",
            name,
            String::from_utf8_lossy(w[1].name)
        );
        return None;
    }
    let mut nodes = Vec::with_capacity(2 * syms.len() + 2);
    if vd_trie_build(&mut nodes, &syms, 0, syms.len(), 0).is_none() {
        ocerz_fatal!("virtual {} cannot be laid out as an export trie\n", name);
        return None;
    }
    let Some(trie_size) = vd_trie_layout(&mut nodes) else {
        ocerz_fatal!("virtual {} has a trie node with more than 255 children\n", name);
        return None;
    };
    let total = trie_off + trie_size as u64;
    if total > u64::from(u32::MAX) {
        ocerz_fatal!(
            "virtual {} would be {} bytes, past what 32-bit file offsets reach\n",
            name,
            total
        );
        return None;
    }
    let mut b = vec![0u8; total as usize];

    // MH_MAGIC_64, CPU_TYPE_X86_64, CPU_SUBTYPE_X86_64_ALL, MH_DYLIB, four commands,
    // MH_NOUNDEFS | MH_DYLDLINK | MH_TWOLEVEL
    for (i, v) in [crate::macho::MH_MAGIC_64, 0x0100_0007, 3, 6, 4, sizeofcmds, 0x85, 0]
        .into_iter()
        .enumerate()
    {
        put32(&mut b, 4 * i, v);
    }
    let mut lc = hdr_size as usize;
    vd_write_segment(
        &mut b,
        lc,
        // VM_PROT_READ | VM_PROT_EXECUTE
        Segment {
            name: "__TEXT",
            vmaddr: 0,
            size: text_size,
            prot: 5,
        },
        // S_REGULAR | S_ATTR_PURE_INSTRUCTIONS | S_ATTR_SOME_INSTRUCTIONS
        Section {
            sect: "__text",
            addr: stubs_off,
            size: stubs_size,
            align: 4,
            flags: 0x8000_0400,
        },
    );
    lc += seg_cmdsize as usize;
    vd_write_segment(
        &mut b,
        lc,
        // VM_PROT_READ | VM_PROT_WRITE
        Segment {
            name: "__DATA",
            vmaddr: slots_off,
            size: data_size,
            prot: 3,
        },
        Section {
            sect: "__data",
            addr: slots_off,
            size: data_used,
            align: 3,
            flags: 0,
        },
    );
    lc += seg_cmdsize as usize;
    put32(&mut b, lc, crate::macho::LC_ID_DYLIB);
    put32(&mut b, lc + 4, id_cmdsize);
    put32(&mut b, lc + 8, 24);
    put32(&mut b, lc + 12, 1);
    put32(&mut b, lc + 16, 0x10000);
    put32(&mut b, lc + 20, 0x10000);
    put(&mut b, lc + 24, install_name);
    lc += id_cmdsize as usize;
    put32(&mut b, lc, crate::macho::LC_DYLD_EXPORTS_TRIE);
    put32(&mut b, lc + 4, trie_cmdsize);
    put32(&mut b, lc + 8, trie_off as u32);
    put32(&mut b, lc + 12, trie_size as u32);
    vd_trie_emit(&nodes, &mut b[trie_off as usize..]);

    let base = lib.ordinal << VD_INDEX_BITS;
    let mut stub_index = 0;
    for (k, e) in entries.iter().enumerate() {
        if e.kind == ApiKind::Var {
            let at = var_addr[k] as usize;
            let slot = &mut b[at..at + e.bytes as usize];
            match vd_filler(text(e.filler)) {
                Some(Filler::Fill(fill)) => fill(slot),
                _ => slot.fill(0),
            }
            continue;
        }
        if !vd_has_stub(e.kind) {
            continue;
        }
        let stub_addr = stubs_off + stub_index * VD_STUB_STRIDE;
        let slot_addr = slots_off + stub_index * VD_SLOT_BYTES;
        stub_index += 1;
        let mut s = [0xccu8; VD_STUB_STRIDE as usize];
        let mut at = 0;
        if vd_keeps_r11(e) {
            // push r11
            s[..2].copy_from_slice(&[0x41, 0x53]);
            at = 2;
        }
        // mov r11d, id; jmp qword [rip + slot]
        s[at..at + 2].copy_from_slice(&[0x41, 0xbb]);
        put32(&mut s, at + 2, base | k as u32);
        s[at + 6..at + 8].copy_from_slice(&[0xff, 0x25]);
        at += 8;
        let rel = slot_addr as i64 - (stub_addr as i64 + at as i64 + 4);
        put32(&mut s, at, rel as i32 as u32);
        put(&mut b, stub_addr as usize, &s);
        put64(&mut b, slot_addr as usize, DYLDAPI_LO + BRIDGE_OFF);
    }

    let m = syms.len();
    ocerz_log!(
        "vdylib: built {} from {} with {} exports ({} functions, {} data, {} native, {} native missing), {} bytes \
         (text {} data {} trie {} at {})\n",
        name,
        String::from_utf8_lossy(text(api.path)),
        m,
        n,
        nv,
        m as i64 - n as i64 - nv as i64,
        missed,
        total,
        text_size,
        data_size,
        trie_size,
        trie_off
    );
    if keep {
        vd_keep_image(lib, &b, &var_addr, &outv, looked != 0);
    }
    Some(b)
}

/// The image as a malloc'd buffer.
///
/// # Safety
///
/// `len_out` null or writable.
unsafe fn vd_give(image: Option<Vec<u8>>, len_out: *mut usize) -> *mut u8 {
    let Some(image) = image else {
        return core::ptr::null_mut();
    };
    // SAFETY: a new allocation of the image's length; per the contract.
    unsafe {
        let p = libc::malloc(image.len()).cast::<u8>();
        if p.is_null() {
            ocerz_fatal!("out of memory building a virtual library\n");
            return p;
        }
        core::ptr::copy_nonoverlapping(image.as_ptr(), p, image.len());
        if !len_out.is_null() {
            *len_out = image.len();
        }
        p
    }
}

/// Port of C `ocerz_vdylib_image_with` (src/vdylib.c:1388).
///
/// # Safety
///
/// `install_name` a C string, `len_out` null or writable.
pub unsafe fn vdylib_image_with(install_name: *const c_char, host_sym: VdylibHostSym, len_out: *mut usize) -> *mut u8 {
    // SAFETY: per the contract.
    unsafe {
        let image = vd_lib(install_name).and_then(|lib| vd_build(lib, host_sym, false));
        vd_give(image, len_out)
    }
}

/// Port of C `ocerz_vdylib_image` (src/vdylib.c:1394): the synthesized library for `install_name`.
///
/// # Safety
///
/// `install_name` a C string, `len_out` null or writable.
pub unsafe fn vdylib_image(install_name: *const c_char, len_out: *mut usize) -> *mut u8 {
    // SAFETY: per the contract.
    unsafe {
        let image =
            vd_lib(install_name).and_then(|lib| vd_kept_image(lib).or_else(|| vd_build(lib, Some(host_symbol), true)));
        vd_give(image, len_out)
    }
}

// ---- dispatch ----

/// # Safety
///
/// `cpu` this thread's.
unsafe fn vd_errno_enter(cpu: *const Cpu) {
    // SAFETY: per the contract.
    unsafe {
        if (*cpu).gs_base != 0 {
            *libc::__error() = ld((*cpu).gs_base + crate::dyld::ERRNO_SLOT, 4) as i32;
        }
    }
}

/// # Safety
///
/// `cpu` this thread's.
unsafe fn vd_errno_leave(cpu: *const Cpu) {
    // SAFETY: per the contract.
    unsafe {
        if (*cpu).gs_base != 0 {
            ocerz_st(
                (*cpu).gs_base + crate::dyld::ERRNO_SLOT,
                4,
                u64::from(*libc::__error() as u32),
            );
        }
    }
}

/// The two ways into a crossing, counted for OCERZ_BRIDGESTAT only: from inside a translated block, and by the trap.
static G_VD_COUNTING: AtomicU8 = AtomicU8::new(0);
static G_VD_IN_BLOCK: AtomicU64 = AtomicU64::new(0);
static G_VD_TRAPPED: AtomicU64 = AtomicU64::new(0);

/// Port of C `ocerz_vdylib_ways` (src/vdylib.c:1420).
///
/// # Safety
///
/// Both writable.
pub unsafe fn vdylib_ways(in_block: *mut u64, trapped: *mut u64) {
    // SAFETY: per the contract.
    unsafe {
        *in_block = G_VD_IN_BLOCK.load(Relaxed);
        *trapped = G_VD_TRAPPED.load(Relaxed);
    }
}

extern "C" fn bridge_report_at_exit() {
    crate::bridge::bridge_report();
}

/// # Safety
///
/// `vm`, `cpu` at a stub's trap.
unsafe fn vd_dispatch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    static HOOKED: OnceLock<()> = OnceLock::new();
    HOOKED.get_or_init(|| {
        if getenv(c"OCERZ_BRIDGESTAT").is_some() {
            G_VD_COUNTING.store(1, Relaxed);
            // SAFETY: a plain function.
            unsafe { libc::atexit(bridge_report_at_exit) };
        }
    });
    // SAFETY: per the contract.
    unsafe {
        let id = (*cpu).gpr[11] & 0xffff_ffff;
        let afp = crate::cpu::AFP_CROSSING.load(Relaxed) != 0;
        if let Some((_, handler)) = vd_internal_of_id(id) {
            if afp {
                crate::cpu::afp_native_clear();
            }
            vd_errno_enter(cpu);
            let rc = handler(vm, cpu);
            vd_errno_leave(cpu);
            return rc;
        }
        let Some((lib, e)) = vd_lib_of_id(id) else {
            diag!(
                "ocerz: bridge: export id {} is not one a synthesized library minted\n",
                Hx(id)
            );
            libc::exit(BRIDGE_UNIMPL_EXIT as i32);
        };
        let k = (e as *const ApiEntry).offset_from(lib.api.entries) as usize;
        let slot = &lib.descriptors[k];
        let mut func = slot.load(Acquire);
        if func.is_null() {
            func = crate::bridge::bridge_lookup(lib.api.install_name, e.export_name).cast_mut();
            if func.is_null() {
                func = vd_none();
            }
            slot.store(func, Release);
        }
        if func != vd_none() {
            // Host code runs with FPCR.AH clear (cpu.rs), except libm's: the bit changes only the NaNs it hands back,
            // to the ones x86's libm would, and a loop of sin calls between additions would otherwise write FPCR twice
            // a round, which doubled its time.
            if afp && crate::bridge::bridge_fn_keeps_ah(func) == 0 {
                crate::cpu::afp_native_clear();
            }
            vd_errno_enter(cpu);
            let rc = crate::bridge::bridge_invoke(vm, cpu, func);
            vd_errno_leave(cpu);
            return rc;
        }

        let caller = ld((*cpu).gpr[RSP as usize], 8);
        let mut base = 0;
        let image = crate::dyld::dyld_name_for_addr(caller, &raw mut base);
        diag!(
            "ocerz: bridge: {} {} not implemented\n",
            lib.name(),
            String::from_utf8_lossy(text(e.export_name))
        );
        diag!(
            "ocerz:   called from {}, {}+{}, in '{}'\n",
            Hx(caller),
            if image.is_null() {
                "an unknown image".into()
            } else {
                crate::util::cs(image)
            },
            Hx(caller.wrapping_sub(base)),
            String::from_utf8_lossy(cbuf(&*crate::globals::CMDLINE_SUMMARY.get()))
        );
        libc::exit(BRIDGE_UNIMPL_EXIT as i32);
    }
}

/// Port of C `ocerz_vdylib_dispatch` (src/vdylib.c:1509).
///
/// # Safety
///
/// `vm`, `cpu` at a stub's trap.
pub unsafe fn vdylib_dispatch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    if G_VD_COUNTING.load(Relaxed) != 0 {
        G_VD_TRAPPED.fetch_add(1, Relaxed);
    }
    // SAFETY: per the contract.
    unsafe { vd_dispatch(vm, cpu) }
}

/// Port of C `ocerz_vdylib_xmm_contract` (src/vdylib.c:1516).
///
/// # Safety
///
/// `in_`, `out` null or writable.
pub unsafe fn vdylib_xmm_contract(id: u64, in_: *mut u16, out: *mut u16) -> i32 {
    if in_.is_null() || out.is_null() {
        return 0;
    }
    let all = || {
        // SAFETY: per the contract.
        unsafe {
            *in_ = 0xff;
            *out = 0x3;
        }
        1
    };
    if vd_internal_of_id(id).is_some() {
        return all();
    }
    let Some((_, e)) = vd_lib_of_id(id) else { return 0 };
    if e.kind == ApiKind::Fn {
        let mut sig = crate::abi::AbiSig::default();
        // SAFETY: a C string and a signature to fill; per the contract.
        unsafe {
            if e.sig.is_null() || crate::abi::abi_parse(e.sig, &raw mut sig) != OK {
                return 0;
            }
            crate::abi::abi_xmm_contract(&raw const sig, in_, out);
        }
        return 1;
    }
    if e.kind == ApiKind::Special && !e.handler.is_null() && !matches!(text(e.handler), b"tlv_bootstrap" | b"chkstk") {
        return all();
    }
    0
}

/// The exports of libSystem that have a routine of their own in asm/leaf.s: (export, host, signature, routine, the
/// largest rdx it may write).
fn vd_leaves() -> [(&'static str, &'static str, &'static str, unsafe extern "C" fn(), u64); 11] {
    use crate::leaf::*;
    let w = VD_LEAF_WRITE_MAX;
    [
        ("_strlen", "strlen", "L(p)", ocerz_leaf_strlen, 0),
        ("_strnlen", "strnlen", "L(pL)", ocerz_leaf_strnlen, 0),
        ("_strcmp", "strcmp", "i(pp)", ocerz_leaf_strcmp, 0),
        ("_strncmp", "strncmp", "i(ppL)", ocerz_leaf_strncmp, 0),
        ("_memcmp", "memcmp", "i(ppL)", ocerz_leaf_memcmp, 0),
        ("_bcmp", "bcmp", "i(ppL)", ocerz_leaf_memcmp, 0),
        ("_strchr", "strchr", "p(pi)", ocerz_leaf_strchr, 0),
        ("_memchr", "memchr", "p(piL)", ocerz_leaf_memchr, 0),
        ("_memcpy", "memcpy", "p(ppL)", ocerz_leaf_memmove, w),
        ("_memmove", "memmove", "p(ppL)", ocerz_leaf_memmove, w),
        ("_memset", "memset", "p(piL)", ocerz_leaf_memset, w),
    ]
}

/// Port of C `ocerz_vdylib_leaf` (src/vdylib.c:1581).
///
/// # Safety
///
/// `rdx_limit` null or writable.
pub unsafe fn vdylib_leaf(id: u64, rdx_limit: *mut u64) -> *const c_void {
    let none = core::ptr::null();
    let Some((lib, e)) = vd_lib_of_id(id) else { return none };
    if rdx_limit.is_null()
        || e.kind != ApiKind::Fn
        || e.host.is_null()
        || e.sig.is_null()
        || e.nstructs != 0
        || e.ninplace != 0
        || text(lib.api.install_name) != VD_LEAF_LIBRARY
    {
        return none;
    }
    for (export, host, sig, routine, limit) in vd_leaves() {
        if text(e.export_name) == export.as_bytes() {
            if text(e.host) != host.as_bytes() || text(e.sig) != sig.as_bytes() {
                return none;
            }
            // SAFETY: per the contract.
            unsafe { *rdx_limit = limit };
            return routine as *const c_void;
        }
    }
    none
}

/// Whether export `e` is the special one answered by `handler`.
fn is_special(e: &ApiEntry, handler: &[u8]) -> bool {
    e.kind == ApiKind::Special && !e.handler.is_null() && text(e.handler) == handler
}

/// Port of C `ocerz_vdylib_trap_only` (src/vdylib.c:1593).
pub fn vdylib_trap_only(id: u64) -> i32 {
    i32::from(vd_lib_of_id(id).is_some_and(|(_, e)| is_special(e, b"fork")))
}

/// Port of C `ocerz_vdylib_fastcall_answer` (src/vdylib.c:1599).
///
/// # Safety
///
/// `vm`, `cpu` this thread's.
pub unsafe fn vdylib_fastcall_answer(vm: *mut Vm, cpu: *mut Cpu, rc: i32, rsp0: u64, epoch: u64) -> i32 {
    // SAFETY: per the contract; the flags other threads set are read as they stand.
    unsafe {
        let rsp = (*cpu).gpr[RSP as usize];
        if rc == STEP_OK as i32
            && rsp.wrapping_sub(rsp0).wrapping_sub(8) <= 8
            && (*cpu).rip == ld(rsp - 8, 8)
            && (&raw const (*cpu).interrupt).read_volatile() == 0
            && (&raw const (*cpu).terminated).read_volatile() == 0
            && (&raw const (*vm).exited).read_volatile() == 0
            && (&raw const (*cpu).suspend_count).read_volatile() == 0
            && (*cpu).interp_once == 0
            && crate::jit::jit_retire_epoch() == epoch
        {
            return 0;
        }
    }
    if rc == STEP_EXIT as i32 || rc == STEP_FATAL as i32 {
        return rc + 1;
    }
    STEP_OK as i32 + 1
}

/// Port of C `ocerz_vdylib_fastcall` (src/vdylib.c:1612): a crossing made from inside a translated block.
///
/// # Safety
///
/// `vm`, `cpu` this thread's, at a stub.
pub unsafe extern "C" fn vdylib_fastcall(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    if G_VD_COUNTING.load(Relaxed) != 0 {
        G_VD_IN_BLOCK.fetch_add(1, Relaxed);
    }
    let epoch = crate::jit::jit_retire_epoch();
    // SAFETY: per the contract.
    unsafe {
        let rsp0 = (*cpu).gpr[RSP as usize];
        (*cpu).rip = DYLDAPI_LO + BRIDGE_OFF;
        if (*cpu).cc_op != crate::flags::CC_NONE {
            crate::flags::ocerz_flags_materialize(cpu);
        }
        let rc = vd_dispatch(vm, cpu);
        vdylib_fastcall_answer(vm, cpu, rc, rsp0, epoch)
    }
}

/// Port of C `ocerz_vdylib_is_handler` (src/vdylib.c:1626).
///
/// # Safety
///
/// `handler` a C string.
pub unsafe fn vdylib_is_handler(id: u64, handler: *const c_char) -> i32 {
    // SAFETY: per the contract.
    let handler = unsafe { cstr_bytes(handler) };
    i32::from(vd_lib_of_id(id).is_some_and(|(_, e)| is_special(e, handler)))
}

/// Port of C `ocerz_vdylib_late_fill` (src/vdylib.c:1633): runs the fillers that need the loaded image.
///
/// # Safety
///
/// `install_name` a C string, `slot_of` callable with `ctx`.
pub unsafe fn vdylib_late_fill(
    install_name: *const c_char,
    slot_of: Option<unsafe extern "C" fn(*mut c_void, *const c_char) -> u64>,
    ctx: *mut c_void,
) {
    // SAFETY: per the contract.
    unsafe {
        let (Some(lib), Some(slot_of)) = (vd_lib(install_name), slot_of) else {
            return;
        };
        for e in lib.entries() {
            if e.kind != ApiKind::Var {
                continue;
            }
            let Some(Filler::Late(late)) = vd_filler(text(e.filler)) else {
                continue;
            };
            let slot = slot_of(ctx, e.export_name);
            if slot != 0 {
                late(slot, e.bytes, lib.api.install_name, e.export_name, Some(host_symbol));
            }
        }
    }
}

static G_VD_TRAMP_PAGE: AtomicU64 = AtomicU64::new(0);
static G_VD_TRAMP_LOCK: Mutex<()> = Mutex::new(());

/// A page of ocerz's own trampolines.
fn vd_tramp_page() -> u64 {
    let size = crate::mem::GUEST_PAGE_SIZE;
    let made = ocerz_map_anywhere(size, libc::PROT_READ | libc::PROT_WRITE);
    if made == 0 {
        return 0;
    }
    // SAFETY: a fresh guest page, not yet published.
    let buf = unsafe { core::slice::from_raw_parts_mut(g2h(made).cast::<u8>(), size as usize) };
    buf.fill(0xcc);
    for k in 0..VD_INTERNAL.len() {
        let at = k * VD_STUB_STRIDE as usize;
        let slot = VD_TRAMP_SLOTS + k as u64 * VD_SLOT_BYTES;
        // mov r11d, id; jmp qword [rip + slot]
        buf[at..at + 2].copy_from_slice(&[0x41, 0xbb]);
        put32(buf, at + 2, (VD_INTERNAL_ORD << VD_INDEX_BITS) | k as u32);
        buf[at + 6..at + 8].copy_from_slice(&[0xff, 0x25]);
        put32(buf, at + 8, (slot as i64 - (at as i64 + 12)) as i32 as u32);
        put64(buf, slot as usize, DYLDAPI_LO + BRIDGE_OFF);
    }
    if crate::mem::protect(made, size, libc::PROT_READ | libc::PROT_EXEC) == OK {
        made
    } else {
        crate::mem::unmap(made, size);
        0
    }
}

/// Port of C `ocerz_vdylib_trampoline` (src/vdylib.c:1655): the guest address of trampoline `which`, or 0.
pub fn vdylib_trampoline(which: u32) -> u64 {
    if which as usize >= VD_INTERNAL.len() {
        return 0;
    }
    let mut page = G_VD_TRAMP_PAGE.load(Acquire);
    if page == 0 {
        let _guard = G_VD_TRAMP_LOCK.lock();
        page = G_VD_TRAMP_PAGE.load(Acquire);
        if page == 0 {
            page = vd_tramp_page();
            if page == 0 {
                diag!("ocerz: vdylib: no read-only guest page could be set up for ocerz's own trampolines\n");
                return 0;
            }
            G_VD_TRAMP_PAGE.store(page, Release);
        }
    }
    page + u64::from(which) * VD_STUB_STRIDE
}
