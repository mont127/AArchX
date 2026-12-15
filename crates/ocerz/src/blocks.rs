//! Blocks in both directions between x86 guest code and native arm64 code.
//!
//! ocerz/blocks.h states what each conversion builds and why; what follows is
//! what this file knows that the header does not.
//!
//! ---- one layout, two instruction sets ----
//! libclosure's Block_layout is isa, a 32-bit flags word, 32 bits reserved,
//! invoke and descriptor, then the captures; its descriptor is reserved and
//! size, then copy and dispose when BLOCK_HAS_COPY_DISPOSE is set, then the
//! signature and the extended layout when BLOCK_HAS_SIGNATURE is.  A __block
//! variable's Block_byref is isa, forwarding, flags and size, then keep and
//! destroy when BLOCK_BYREF_HAS_COPY_DISPOSE is set, then a layout when
//! BLOCK_BYREF_LAYOUT_EXTENDED is.  clang lays all of these down identically
//! for x86_64 and arm64, with identical flags: an ARC heap block with captures
//! is 0xc1000006 on both, a global block 0x50000000.  So every word here is read
//! the same whichever side made the block, and only the function words need
//! converting.  A block whose flags carry BLOCK_SMALL_DESCRIPTOR has a relative
//! descriptor no x86 compiler emits; its signature is asked of the native
//! _Block_signature, and it is never taken for one of this file's wrappers.
//!
//! ---- the wrappers' descriptors ----
//! A wrapper's descriptor is a libclosure descriptor followed by fields of this
//! file's own, which native code never reads: the notation the wrapped block's
//! invoke is called under, parsed, and for a native wrapper the callback slot
//! already bound for it.  A native wrapper's descriptor is kept per guest
//! descriptor, because every block of one literal shares its descriptor and its
//! invoke function, so the notation is converted and the slot interned once per
//! literal rather than once per crossing; a guest view's is kept per native
//! signature string, or per declared notation for a native block without one.
//! Descriptors are never freed.  A notation that does not convert still makes a
//! descriptor, marked dead with the reason: the wrapper is made and handed over,
//! and only calling it stops the process by name, because native code and guest
//! code both hand blocks around that nobody ever calls.
//!
//! ---- lifetime ----
//! Every wrapper is a heap or a global block with native helpers, so its
//! lifetime is libclosure's own: its count lives in its flags, native
//! _Block_copy raises it, native _Block_release lowers it and at zero calls the
//! dispose helper and frees it.  The dispose helper takes the wrapper out of
//! the table that maps what it wraps to it, but only if the table still names
//! this wrapper, and then releases what it wrapped, outside the table's lock:
//! that release can run a guest dispose helper, which can convert blocks of its
//! own.  A lookup retains a wrapper it finds with _Block_tryRetain, which
//! refuses one whose count has already reached zero, so a wrapper on its way out
//! is replaced in the table rather than revived.  Global blocks, on either side,
//! never die, and neither do their wrappers.
//!
//! ---- a guest stack block ----
//! A stack block cannot be wrapped as it is, because the wrapper may outlive the
//! guest frame the block lives in, and it cannot be handed to the native
//! _Block_copy, which would call its x86 copy helper as arm64 code.  So
//! ocerz_block_copy_guest does what _Block_copy does, in the same order: copy
//! the block's bytes to the heap, reset its count to one, and run the copy
//! helper from the old block to the new, then set the new block's isa.  The
//! helper runs through a callback slot, the same way native code runs a guest
//! callback, so it runs as guest code on the calling thread and its own calls
//! to _Block_object_assign come back here.  The copy's descriptor is a shadow of
//! the guest's, kept per guest descriptor, whose copy and dispose words are
//! slots for the guest's helpers: the guest's own descriptor is in the guest's
//! constant data and is never written, and with the shadow in place the native
//! _Block_release that frees the copy runs the guest's dispose helper as guest
//! code instead of as arm64 code.  The same is done for a __block variable
//! still on the stack whose keep and destroy helpers are guest code, the heap
//! copy holding slots for them, and the stack variable's forwarding pointer is
//! pointed at the copy as libclosure does, so the guest frame's own accesses,
//! which go through forwarding, see the variable the blocks see.  Under a low
//! shadow (native Wine) a variable on a stack below 12 GB forwards to a guest
//! address libclosure cannot follow, so the forwarding word is rewritten to its
//! host alias first, which the guest reads as the same memory.
//!
//! ---- calling a guest view ----
//! A guest view's invoke is a trampoline ocerz wrote into a guest page, twelve
//! bytes of the same shape as a synthesized library's stubs, so the JIT's fast
//! call reaches ocerz_block_invoke_trap from inside translated code as it
//! reaches any bridged function.  The view is in rdi, or in rsi behind a
//! structure result's pointer, and it is found by its invoke word.  The call
//! goes to the native block's invoke under the notation in the view's
//! descriptor, whose first argument unwraps the view, as a crossing like any
//! other: a bridge frame names it while native code runs, a block result is
//! borrowed, and pending guest signals are delivered on the way out.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::abi::AbiSig;
use crate::cpu::Cpu;
use crate::vm::Vm;

/// C `OCERZ_BLOCK_NOTATION_MAX`.
pub const BLOCK_NOTATION_MAX: u64 = 256u64;

/// C `BLK_DEALLOCATING` (src/blocks.c:99).
const BLK_DEALLOCATING: u64 = 0x0001u64;

// TODO(port): C macro BLK_REFCOUNT_MASK = 0xfffe (src/blocks.c:100)

/// C `BLK_SMALL_DESCRIPTOR` (src/blocks.c:101).
const BLK_SMALL_DESCRIPTOR: u64 = 1u64 << 22u64;

/// C `BLK_NEEDS_FREE` (src/blocks.c:102).
const BLK_NEEDS_FREE: u64 = 1u64 << 24u64;

/// C `BLK_HAS_COPY_DISPOSE` (src/blocks.c:103).
const BLK_HAS_COPY_DISPOSE: u64 = 1u64 << 25u64;

/// C `BLK_IS_GLOBAL` (src/blocks.c:104).
const BLK_IS_GLOBAL: u64 = 1u64 << 28u64;

/// C `BLK_USE_STRET` (src/blocks.c:105).
const BLK_USE_STRET: u64 = 1u64 << 29u64;

/// C `BLK_HAS_SIGNATURE` (src/blocks.c:106).
const BLK_HAS_SIGNATURE: u64 = 1u64 << 30u64;

/// C `BLK_BYREF_NEEDS_FREE` (src/blocks.c:107).
const BLK_BYREF_NEEDS_FREE: u64 = 1u64 << 24u64;

/// C `BLK_BYREF_HAS_COPY_DISPOSE` (src/blocks.c:108).
const BLK_BYREF_HAS_COPY_DISPOSE: u64 = 1u64 << 25u64;

/// C `BLK_BYREF_LAYOUT_EXTENDED` (src/blocks.c:109).
const BLK_BYREF_LAYOUT_EXTENDED: u64 = 1u64 << 28u64;

/// C `BLK_FIELD_IS_BLOCK` (src/blocks.c:110).
const BLK_FIELD_IS_BLOCK: u64 = 7u64;

/// C `BLK_FIELD_IS_BYREF` (src/blocks.c:111).
const BLK_FIELD_IS_BYREF: u64 = 8u64;

/// C `BLK_FIELD_IS_WEAK` (src/blocks.c:112).
const BLK_FIELD_IS_WEAK: u64 = 16u64;

/// C `BLK_ALL_COPY_DISPOSE_FLAGS` (src/blocks.c:113).
const BLK_ALL_COPY_DISPOSE_FLAGS: u64 = 0x9fu64;

/// C `BLK_BUCKETS` (src/blocks.c:114).
const BLK_BUCKETS: u64 = 1024u64;

/// C `BLK_MAX_SIZE` (src/blocks.c:115).
const BLK_MAX_SIZE: u64 = 1u64 << 24u64;

/// C `BlkLayout` (blocks.c:121).
#[repr(C)]
#[derive(Debug)]
pub struct BlkLayout {
    pub isa: *mut c_void,
    pub flags: AtomicI32,
    pub reserved: i32,
    pub invoke: *mut c_void,
    pub desc: *const c_void,
    pub inner: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(BlkLayout, isa) == 0);
    assert!(core::mem::offset_of!(BlkLayout, flags) == 8);
    assert!(core::mem::offset_of!(BlkLayout, reserved) == 12);
    assert!(core::mem::offset_of!(BlkLayout, invoke) == 16);
    assert!(core::mem::offset_of!(BlkLayout, desc) == 24);
    assert!(core::mem::offset_of!(BlkLayout, inner) == 32);
    assert!(core::mem::size_of::<BlkLayout>() == 40);
    assert!(core::mem::align_of::<BlkLayout>() == 8);
};

impl Default for BlkLayout {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `BlkByref` (blocks.c:130).
#[repr(C)]
#[derive(Debug)]
pub struct BlkByref {
    pub isa: *mut c_void,
    pub forwarding: *mut BlkByref,
    pub flags: AtomicI32,
    pub size: u32,
    pub keep: u64,
    pub destroy: u64,
    pub layout: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(BlkByref, isa) == 0);
    assert!(core::mem::offset_of!(BlkByref, forwarding) == 8);
    assert!(core::mem::offset_of!(BlkByref, flags) == 16);
    assert!(core::mem::offset_of!(BlkByref, size) == 20);
    assert!(core::mem::offset_of!(BlkByref, keep) == 24);
    assert!(core::mem::offset_of!(BlkByref, destroy) == 32);
    assert!(core::mem::offset_of!(BlkByref, layout) == 40);
    assert!(core::mem::size_of::<BlkByref>() == 48);
    assert!(core::mem::align_of::<BlkByref>() == 8);
};

impl Default for BlkByref {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `BlkDesc` (blocks.c:140).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BlkDesc {
    pub reserved: u64,
    pub size: u64,
    pub copy: Option<unsafe extern "C" fn(*mut c_void, *const c_void)>,
    pub dispose: Option<unsafe extern "C" fn(*const c_void)>,
    pub signature: *const c_char,
    pub layout: *const c_char,
    pub dead: *const c_char,
    pub slot: *mut c_void,
    pub slot_for: u64,
    pub sig: AbiSig,
    pub notation: [c_char; 256],
}

const _: () = {
    assert!(core::mem::offset_of!(BlkDesc, reserved) == 0);
    assert!(core::mem::offset_of!(BlkDesc, size) == 8);
    assert!(core::mem::offset_of!(BlkDesc, copy) == 16);
    assert!(core::mem::offset_of!(BlkDesc, dispose) == 24);
    assert!(core::mem::offset_of!(BlkDesc, signature) == 32);
    assert!(core::mem::offset_of!(BlkDesc, layout) == 40);
    assert!(core::mem::offset_of!(BlkDesc, dead) == 48);
    assert!(core::mem::offset_of!(BlkDesc, slot) == 56);
    assert!(core::mem::offset_of!(BlkDesc, slot_for) == 64);
    assert!(core::mem::offset_of!(BlkDesc, sig) == 72);
    assert!(core::mem::offset_of!(BlkDesc, notation) == 1524);
    assert!(core::mem::size_of::<BlkDesc>() == 1784);
    assert!(core::mem::align_of::<BlkDesc>() == 8);
};

impl Default for BlkDesc {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `BlkNode` (blocks.c:154).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BlkNode {
    pub next: *mut BlkNode,
    pub key: u64,
    pub val: *mut c_void,
    pub name: [c_char; 0],
}

const _: () = {
    assert!(core::mem::offset_of!(BlkNode, next) == 0);
    assert!(core::mem::offset_of!(BlkNode, key) == 8);
    assert!(core::mem::offset_of!(BlkNode, val) == 16);
    assert!(core::mem::offset_of!(BlkNode, name) == 24);
    assert!(core::mem::size_of::<BlkNode>() == 24);
    assert!(core::mem::align_of::<BlkNode>() == 8);
};

impl Default for BlkNode {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `BlkMap` (blocks.c:161).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BlkMap {
    pub bucket: [*mut BlkNode; 1024],
}

const _: () = {
    assert!(core::mem::offset_of!(BlkMap, bucket) == 0);
    assert!(core::mem::size_of::<BlkMap>() == 8192);
    assert!(core::mem::align_of::<BlkMap>() == 8);
};

impl Default for BlkMap {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/blocks.c:165
/// C `static pthread_mutex_t g_blk_lock` (src/blocks.c:165).
static G_BLK_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static BlkMap g_blk_live_native` (src/blocks.c:166).
static G_BLK_LIVE_NATIVE: crate::util::RacyCell<BlkMap> =
    // SAFETY: all-zero bytes are a valid `BlkMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static BlkMap g_blk_live_view` (src/blocks.c:167).
static G_BLK_LIVE_VIEW: crate::util::RacyCell<BlkMap> =
    // SAFETY: all-zero bytes are a valid `BlkMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static BlkMap g_blk_global_native` (src/blocks.c:168).
static G_BLK_GLOBAL_NATIVE: crate::util::RacyCell<BlkMap> =
    // SAFETY: all-zero bytes are a valid `BlkMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static BlkMap g_blk_global_view` (src/blocks.c:169).
static G_BLK_GLOBAL_VIEW: crate::util::RacyCell<BlkMap> =
    // SAFETY: all-zero bytes are a valid `BlkMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static BlkMap g_blk_native_desc` (src/blocks.c:170).
static G_BLK_NATIVE_DESC: crate::util::RacyCell<BlkMap> =
    // SAFETY: all-zero bytes are a valid `BlkMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static BlkMap g_blk_view_desc` (src/blocks.c:171).
static G_BLK_VIEW_DESC: crate::util::RacyCell<BlkMap> =
    // SAFETY: all-zero bytes are a valid `BlkMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static BlkMap g_blk_shadow` (src/blocks.c:172).
static G_BLK_SHADOW: crate::util::RacyCell<BlkMap> =
    // SAFETY: all-zero bytes are a valid `BlkMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static BlkNode * g_blk_native_desc_named` (src/blocks.c:173).
static G_BLK_NATIVE_DESC_NAMED: core::sync::atomic::AtomicPtr<BlkNode> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static BlkNode * g_blk_view_desc_named` (src/blocks.c:174).
static G_BLK_VIEW_DESC_NAMED: core::sync::atomic::AtomicPtr<BlkNode> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static _Atomic(uint64_t) g_blk_thunk` (src/blocks.c:175).
static G_BLK_THUNK: crate::util::RacyCell<AtomicU64> =
    // SAFETY: all-zero bytes are a valid `AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `blk_hash` (src/blocks.c:182).
fn blk_hash(key: u64) -> u32 {
    todo!("port blk_hash")
}

/// Port of C `blk_map_get` (src/blocks.c:188).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_map_get(m: *const BlkMap, key: u64) -> *mut c_void {
    todo!("port blk_map_get")
}

/// Port of C `blk_map_put` (src/blocks.c:196).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_map_put(m: *mut BlkMap, key: u64, val: *mut c_void) -> i32 {
    todo!("port blk_map_put")
}

/// Port of C `blk_map_drop` (src/blocks.c:215).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_map_drop(m: *mut BlkMap, key: u64, val: *const c_void) {
    todo!("port blk_map_drop")
}

/// Port of C `blk_host` (src/blocks.c:230).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_host(block: u64) -> *mut BlkLayout {
    todo!("port blk_host")
}

/// Port of C `blk_guest` (src/blocks.c:235).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_guest(host: *const c_void) -> u64 {
    todo!("port blk_guest")
}

/// Port of C `blk_thunk` (src/blocks.c:240).
fn blk_thunk() -> u64 {
    todo!("port blk_thunk")
}

/// Port of C `blk_is_view` (src/blocks.c:251).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_is_view(b: *const BlkLayout) -> i32 {
    todo!("port blk_is_view")
}

/// Port of C `blk_signature` (src/blocks.c:257).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_signature(b: *const BlkLayout, guest: i32) -> *const c_char {
    todo!("port blk_signature")
}

/// Port of C `ocerz_block_native_wrapper` (src/blocks.c:271).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn block_native_wrapper(block: u64, inner: *mut u64) -> i32 {
    todo!("port ocerz_block_native_wrapper")
}

/// Port of C `ocerz_block_guest_view` (src/blocks.c:289).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn block_guest_view(block: u64, inner: *mut u64) -> i32 {
    todo!("port ocerz_block_guest_view")
}

/// Port of C `ocerz_block_is_guest_object` (src/blocks.c:303).
pub fn block_is_guest_object(obj: u64) -> i32 {
    todo!("port ocerz_block_is_guest_object")
}

/// Port of C `ocerz_block_is_guest` (src/blocks.c:315).
pub fn block_is_guest(block: u64) -> i32 {
    todo!("port ocerz_block_is_guest")
}

/// Port of C `blk_insert_self` (src/blocks.c:322).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_insert_self(declared: *const c_char, out: *mut c_char, outlen: usize) -> i32 {
    todo!("port blk_insert_self")
}

/// Port of C `ocerz_block_invoke_notation` (src/blocks.c:346).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn block_invoke_notation(
    encoding: *const c_char,
    declared: *const c_char,
    out: *mut c_char,
    outlen: usize,
) -> i32 {
    todo!("port ocerz_block_invoke_notation")
}

/// Port of C `blk_notation_refusal` (src/blocks.c:372).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_notation_refusal(rc: i32) -> *const c_char {
    todo!("port blk_notation_refusal")
}

/// Port of C `blk_desc_fill` (src/blocks.c:381).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_desc_fill(d: *mut BlkDesc, encoding: *const c_char, declared: *const c_char) {
    todo!("port blk_desc_fill")
}

/// Port of C `blk_desc_locked` (src/blocks.c:390).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_desc_locked(
    map: *mut BlkMap,
    named: *mut *mut BlkNode,
    key: u64,
    encoding: *const c_char,
    declared: *const c_char,
    view: i32,
) -> *mut BlkDesc {
    todo!("port blk_desc_locked")
}

/// Port of C `blk_native_desc_locked` (src/blocks.c:433).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_native_desc_locked(
    g: *const BlkLayout,
    encoding: *const c_char,
    declared: *const c_char,
) -> *mut BlkDesc {
    todo!("port blk_native_desc_locked")
}

/// Port of C `blk_view_desc_locked` (src/blocks.c:439).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_view_desc_locked(encoding: *const c_char, declared: *const c_char) -> *mut BlkDesc {
    todo!("port blk_view_desc_locked")
}

/// Port of C `blk_dead_call` (src/blocks.c:445).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_dead_call(what: *const c_char, d: *const BlkDesc) {
    todo!("port blk_dead_call")
}

/// Port of C `blk_dead_invoke` (src/blocks.c:454).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_dead_invoke(block: *mut c_void) {
    todo!("port blk_dead_invoke")
}

/// Port of C `blk_native_invoke_locked` (src/blocks.c:460).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_native_invoke_locked(d: *mut BlkDesc, g: *const BlkLayout) -> *mut c_void {
    todo!("port blk_native_invoke_locked")
}

/// Port of C `blk_make` (src/blocks.c:478).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_make(isa: *mut c_void, flags: i32, invoke: *mut c_void, d: *const BlkDesc, inner: u64) -> *mut BlkLayout {
    todo!("port blk_make")
}

/// Port of C `blk_wrapper_flags` (src/blocks.c:492).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_wrapper_flags(inner: *const BlkLayout, d: *const BlkDesc, global: i32) -> i32 {
    todo!("port blk_wrapper_flags")
}

/// Port of C `blk_wrap_guest` (src/blocks.c:500).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_wrap_guest(g: *mut BlkLayout, declared: *const c_char, out: *mut u64, owned: *mut u64) -> i32 {
    todo!("port blk_wrap_guest")
}

/// Port of C `ocerz_block_to_native` (src/blocks.c:538).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn block_to_native(gblock: u64, declared: *const c_char, out: *mut u64, owned: *mut u64) -> i32 {
    todo!("port ocerz_block_to_native")
}

/// Port of C `blk_view_native` (src/blocks.c:570).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_view_native(n: *mut BlkLayout, declared: *const c_char, out: *mut u64, owned: *mut u64) -> i32 {
    todo!("port blk_view_native")
}

/// Port of C `ocerz_block_to_guest` (src/blocks.c:613).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn block_to_guest(nblock: u64, declared: *const c_char, out: *mut u64, owned: *mut u64) -> i32 {
    todo!("port ocerz_block_to_guest")
}

/// Port of C `ocerz_block_release` (src/blocks.c:645).
pub fn block_release(block: u64) {
    todo!("port ocerz_block_release")
}

/// Port of C `blk_autorelease` (src/blocks.c:651).
fn blk_autorelease(block: u64) {
    todo!("port blk_autorelease")
}

/// Port of C `ocerz_block_result_to_guest` (src/blocks.c:663).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn block_result_to_guest(nblock: u64, declared: *const c_char, borrowed: i32, out: *mut u64) -> i32 {
    todo!("port ocerz_block_result_to_guest")
}

/// Port of C `ocerz_block_result_to_native` (src/blocks.c:685).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn block_result_to_native(gblock: u64, declared: *const c_char, out: *mut u64) -> i32 {
    todo!("port ocerz_block_result_to_native")
}

/// Port of C `blk_native_copy_helper` (src/blocks.c:694).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_native_copy_helper(dst: *mut c_void, src: *const c_void) {
    todo!("port blk_native_copy_helper")
}

/// Port of C `blk_native_dispose_helper` (src/blocks.c:702).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_native_dispose_helper(block: *const c_void) {
    todo!("port blk_native_dispose_helper")
}

/// Port of C `blk_view_copy_helper` (src/blocks.c:711).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_view_copy_helper(dst: *mut c_void, src: *const c_void) {
    todo!("port blk_view_copy_helper")
}

/// Port of C `blk_view_dispose_helper` (src/blocks.c:718).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_view_dispose_helper(block: *const c_void) {
    todo!("port blk_view_dispose_helper")
}

/// Port of C `blk_helper_slot` (src/blocks.c:727).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_helper_slot(fn_: u64, notation: *const c_char, out: *mut u64) -> i32 {
    todo!("port blk_helper_slot")
}

/// Port of C `blk_shadow` (src/blocks.c:738).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_shadow(gdesc: u64, flags: i32) -> *const u64 {
    todo!("port blk_shadow")
}

/// Port of C `blk_stop` (src/blocks.c:773).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_stop(fmt: *const c_char, a: u64) {
    todo!("port blk_stop")
}

/// Port of C `ocerz_block_copy_guest` (src/blocks.c:782).
pub fn block_copy_guest(gblock: u64) -> u64 {
    todo!("port ocerz_block_copy_guest")
}

/// Port of C `blk_byref_copy` (src/blocks.c:815).
fn blk_byref_copy(gsrc: u64, flags: i32) -> u64 {
    todo!("port blk_byref_copy")
}

/// Port of C `blk_return` (src/blocks.c:850).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_return(cpu: *mut Cpu, rax: u64) {
    todo!("port blk_return")
}

/// Port of C `blk_settle` (src/blocks.c:858).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn blk_settle(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port blk_settle")
}

/// Port of C `ocerz_block_special_copy` (src/blocks.c:865).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn block_special_copy(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_block_special_copy")
}

/// Port of C `ocerz_block_special_object_assign` (src/blocks.c:871).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn block_special_object_assign(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_block_special_object_assign")
}

/// Port of C `ocerz_block_invoke_trap` (src/blocks.c:892).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn block_invoke_trap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_block_invoke_trap")
}
