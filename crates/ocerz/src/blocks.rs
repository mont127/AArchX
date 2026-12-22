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

use core::ffi::{c_char, c_void};
use core::sync::atomic::Ordering::Relaxed;
use core::sync::atomic::{AtomicI32, AtomicU64};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, OnceLock};

use crate::abi::AbiSig;
use crate::cpu::{Cpu, RAX, RDI, RDX, RSI, RSP};
use crate::interp::STEP_OK;
use crate::mem::{g2h, h2g, ld, ocerz_st};
use crate::types::{EFORMAT, ENOMEM, EUNDEF, EUNSUP, Hx, OK};
use crate::util::{cbuf, cstr_bytes};
use crate::vm::Vm;
use crate::{diag, objcbridge};

/// C `OCERZ_BLOCK_NOTATION_MAX`.
pub const BLOCK_NOTATION_MAX: u64 = 256;

const BLK_DEALLOCATING: i32 = 0x0001;
const BLK_REFCOUNT_MASK: i32 = 0xfffe;
const BLK_SMALL_DESCRIPTOR: i32 = 1 << 22;
const BLK_NEEDS_FREE: i32 = 1 << 24;
const BLK_HAS_COPY_DISPOSE: i32 = 1 << 25;
const BLK_IS_GLOBAL: i32 = 1 << 28;
const BLK_USE_STRET: i32 = 1 << 29;
const BLK_HAS_SIGNATURE: i32 = 1 << 30;
const BLK_BYREF_NEEDS_FREE: i32 = 1 << 24;
const BLK_BYREF_HAS_COPY_DISPOSE: i32 = 1 << 25;
const BLK_BYREF_LAYOUT_EXTENDED: i32 = 1 << 28;
const BLK_FIELD_IS_BLOCK: u32 = 7;
const BLK_FIELD_IS_BYREF: u32 = 8;
const BLK_FIELD_IS_WEAK: u32 = 16;
const BLK_ALL_COPY_DISPOSE_FLAGS: u32 = 0x9f;
const BLK_MAX_SIZE: u64 = 1 << 24;

unsafe extern "C" {
    static _NSConcreteStackBlock: [*mut c_void; 32];
    static _NSConcreteMallocBlock: [*mut c_void; 32];
    static _NSConcreteGlobalBlock: [*mut c_void; 32];
    fn _Block_copy(block: *const c_void) -> *mut c_void;
    fn _Block_release(block: *const c_void);
    fn _Block_signature(block: *mut c_void) -> *const c_char;
    fn _Block_tryRetain(block: *const c_void) -> bool;
    fn _Block_object_assign(dst: *mut c_void, object: *const c_void, flags: i32);
}

fn stack_block_isa() -> u64 {
    (&raw const _NSConcreteStackBlock) as u64
}

fn malloc_block_isa() -> u64 {
    (&raw const _NSConcreteMallocBlock) as u64
}

fn global_block_isa() -> u64 {
    (&raw const _NSConcreteGlobalBlock) as u64
}

/// libclosure's Block_layout, the fifth word being this file's one capture.
#[repr(C)]
struct BlkLayout {
    isa: u64,
    flags: AtomicI32,
    reserved: i32,
    invoke: u64,
    desc: u64,
    inner: u64,
}

/// A __block variable.
#[repr(C)]
struct BlkByref {
    isa: u64,
    forwarding: u64,
    flags: AtomicI32,
    size: u32,
    keep: u64,
    destroy: u64,
    layout: u64,
}

/// A wrapper's descriptor: libclosure's, followed by this file's own fields.
#[repr(C)]
struct BlkDesc {
    reserved: u64,
    size: u64,
    copy: extern "C" fn(*mut c_void, *const c_void),
    dispose: extern "C" fn(*const c_void),
    signature: *const c_char,
    layout: *const c_char,
    /// Why it cannot be called, or null.
    dead: Option<&'static str>,
    slot: u64,
    slot_for: u64,
    sig: AbiSig,
    notation: [c_char; BLOCK_NOTATION_MAX as usize],
}

/// The tables, all changed and read under the one lock.  Values are addresses.
#[derive(Default)]
struct Maps {
    live_native: HashMap<u64, u64>,
    live_view: HashMap<u64, u64>,
    global_native: HashMap<u64, u64>,
    global_view: HashMap<u64, u64>,
    native_desc: HashMap<u64, u64>,
    view_desc: HashMap<u64, u64>,
    shadow: HashMap<u64, u64>,
    native_desc_named: HashMap<(u64, Vec<u8>), u64>,
    view_desc_named: HashMap<(u64, Vec<u8>), u64>,
}

static G_BLK: LazyLock<Mutex<Maps>> = LazyLock::new(Mutex::default);
static G_BLK_THUNK: AtomicU64 = AtomicU64::new(0);

fn maps() -> MutexGuard<'static, Maps> {
    G_BLK.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The host view of guest block `block`.
///
/// # Safety
///
/// `block` a block, mapped.
unsafe fn blk_host<'a>(block: u64) -> &'a BlkLayout {
    // SAFETY: per the contract.
    unsafe { &*g2h(block).cast::<BlkLayout>() }
}

/// The guest address of the host block `host`, null kept null.
fn blk_guest(host: *const c_void) -> u64 {
    // SAFETY: the address is only converted.
    if host.is_null() { 0 } else { unsafe { h2g(host) } }
}

fn block_copy(block: u64) -> u64 {
    // SAFETY: `block` is the host address of a block.
    unsafe { _Block_copy(block as *const c_void) as u64 }
}

fn blk_thunk() -> u64 {
    let mut t = G_BLK_THUNK.load(Relaxed);
    if t == 0 {
        t = crate::vdylib::vdylib_trampoline(crate::vdylib::VDYLIB_TRAMP_BLOCK_INVOKE);
        if t != 0 {
            G_BLK_THUNK.store(t, Relaxed);
        }
    }
    t
}

fn blk_is_view(b: &BlkLayout) -> bool {
    let t = G_BLK_THUNK.load(Relaxed);
    t != 0 && b.invoke == t
}

fn is_guest_code(a: u64) -> bool {
    crate::abi::abi_is_guest_code(a) != 0
}

/// The type encoding the block carries, or null.
///
/// # Safety
///
/// `b` a block whose descriptor is a guest address when `guest`.
unsafe fn blk_signature(b: &BlkLayout, guest: bool) -> *const c_char {
    let none = core::ptr::null();
    let flags = b.flags.load(Relaxed);
    // SAFETY: per the contract.
    unsafe {
        if !guest && flags & BLK_SMALL_DESCRIPTOR != 0 {
            return _Block_signature(core::ptr::from_ref(b).cast_mut().cast());
        }
        if flags & BLK_HAS_SIGNATURE == 0 || b.desc == 0 {
            return none;
        }
        let d = if guest {
            g2h(b.desc).cast::<u64>().cast_const()
        } else {
            b.desc as *const u64
        };
        let sig = *d.add(if flags & BLK_HAS_COPY_DISPOSE != 0 { 4 } else { 2 });
        if sig == 0 {
            none
        } else if guest {
            g2h(sig).cast()
        } else {
            sig as *const c_char
        }
    }
}

/// The descriptor of one of this file's native wrappers, if `b` is one.
///
/// # Safety
///
/// `b` a block.
unsafe fn wrapper_inner(b: &BlkLayout) -> Option<u64> {
    let flags = b.flags.load(Relaxed);
    if flags & BLK_HAS_COPY_DISPOSE == 0 || flags & BLK_SMALL_DESCRIPTOR != 0 || b.desc == 0 {
        return None;
    }
    // SAFETY: a block with copy and dispose helpers has a descriptor of at least four words.
    let dispose = unsafe { *(b.desc as *const u64).add(3) };
    let ours: extern "C" fn(*const c_void) = blk_native_dispose_helper;
    (dispose == ours as usize as u64).then_some(b.inner)
}

/// Port of C `ocerz_block_native_wrapper` (src/blocks.c:187).
///
/// # Safety
///
/// `block` 0 or a block, `inner` null or writable.
pub unsafe fn block_native_wrapper(block: u64, inner: *mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let found = if block == 0 {
            None
        } else {
            wrapper_inner(blk_host(block))
        };
        if !inner.is_null() {
            *inner = found.unwrap_or(0);
        }
        i32::from(found.is_some())
    }
}

/// Port of C `ocerz_block_guest_view` (src/blocks.c:205).
///
/// # Safety
///
/// `block` 0 or a block, `inner` null or writable.
pub unsafe fn block_guest_view(block: u64, inner: *mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let found = if block == 0 {
            None
        } else {
            Some(blk_host(block)).filter(|b| blk_is_view(b)).map(|b| b.inner)
        };
        if !inner.is_null() {
            *inner = found.unwrap_or(0);
        }
        i32::from(found.is_some())
    }
}

/// Port of C `ocerz_block_is_guest_object` (src/blocks.c:218).
pub fn block_is_guest_object(obj: u64) -> i32 {
    if obj == 0 || obj & 7 != 0 {
        return 0;
    }
    // SAFETY: an object pointer.
    let b = unsafe { blk_host(obj) };
    if b.isa != stack_block_isa() && b.isa != malloc_block_isa() && b.isa != global_block_isa() {
        return 0;
    }
    i32::from(!blk_is_view(b) && is_guest_code(b.invoke))
}

/// Port of C `ocerz_block_is_guest` (src/blocks.c:230).
pub fn block_is_guest(block: u64) -> i32 {
    // SAFETY: a block.
    i32::from(block != 0 && is_guest_code(unsafe { blk_host(block) }.invoke))
}

/// `declared` with the block itself inserted as its first argument.
fn blk_insert_self(declared: &[u8], outlen: usize) -> Option<Vec<u8>> {
    let mut depth = 0;
    let open = declared.iter().position(|&c| {
        match c {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b'(' => return depth == 0,
            _ => {}
        }
        false
    })?;
    if declared.len() + 4 > outlen {
        return None;
    }
    Some([&declared[..=open], b"k{}", &declared[open + 1..]].concat())
}

/// The notation the invoke function of a block is called under: from its type encoding, or else from `declared`.
///
/// # Safety
///
/// `encoding` null or a C string.
unsafe fn invoke_notation(encoding: *const c_char, declared: &[u8], out: &mut [c_char]) -> Result<Box<AbiSig>, i32> {
    out[0] = 0;
    if !encoding.is_null() {
        let mut nargs = 0;
        // SAFETY: per the contract; `out` has room for its length.
        let rc = unsafe {
            objcbridge::objc_notation(
                encoding,
                out.as_mut_ptr(),
                out.len(),
                &raw mut nargs,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            )
        };
        if rc != objcbridge::OBJC_OK as i32 {
            return Err(EUNSUP);
        }
    } else if !declared.is_empty() {
        let inserted = blk_insert_self(declared, out.len()).ok_or(EFORMAT)?;
        crate::util::cbuf_set(out, &inserted);
    } else {
        return Err(EUNDEF);
    }
    let mut sig: Box<AbiSig> = Box::default();
    // SAFETY: a C string and a signature to fill.
    if unsafe { crate::abi::abi_parse(out.as_ptr(), &raw mut *sig) } != OK {
        return Err(EUNSUP);
    }
    if sig.nargs < 1 || sig.arg[0] as u8 != b'k' {
        return Err(EFORMAT);
    }
    if sig.arg[..sig.nargs as usize].contains(&(b'c' as c_char)) {
        return Err(EUNSUP);
    }
    Ok(sig)
}

/// Port of C `ocerz_block_invoke_notation` (src/blocks.c:259).
///
/// # Safety
///
/// `encoding` and `declared` null or C strings, `out` writable for `outlen`.
pub unsafe fn block_invoke_notation(
    encoding: *const c_char,
    declared: *const c_char,
    out: *mut c_char,
    outlen: usize,
) -> i32 {
    if out.is_null() || outlen == 0 {
        return EUNDEF;
    }
    // SAFETY: per the contract.
    unsafe {
        let out = core::slice::from_raw_parts_mut(out, outlen);
        invoke_notation(encoding, cstr_bytes(declared), out).map_or_else(|rc| rc, |_| OK)
    }
}

fn blk_notation_refusal(rc: i32) -> &'static str {
    match rc {
        EUNDEF => "it has no signature and its declaration gives none",
        EFORMAT => "its signature does not take the block itself as its first argument",
        _ => "its signature has a type the ABI engine does not carry",
    }
}

/// A new descriptor, never freed.
///
/// # Safety
///
/// `encoding` null or a C string that lives for ever.
unsafe fn blk_desc_new(encoding: *const c_char, declared: &[u8], view: bool) -> u64 {
    let copy: extern "C" fn(*mut c_void, *const c_void) = if view {
        blk_view_copy_helper
    } else {
        blk_native_copy_helper
    };
    let dispose: extern "C" fn(*const c_void) = if view {
        blk_view_dispose_helper
    } else {
        blk_native_dispose_helper
    };
    let mut d = Box::new(BlkDesc {
        reserved: 0,
        size: size_of::<BlkLayout>() as u64,
        copy,
        dispose,
        signature: encoding,
        layout: core::ptr::null(),
        dead: None,
        slot: 0,
        slot_for: 0,
        sig: AbiSig::default(),
        notation: [0; BLOCK_NOTATION_MAX as usize],
    });
    // SAFETY: per the contract.
    match unsafe { invoke_notation(encoding, declared, &mut d.notation) } {
        Ok(sig) => d.sig = *sig,
        Err(rc) => d.dead = Some(blk_notation_refusal(rc)),
    }
    Box::into_raw(d) as u64
}

/// The descriptor kept for `key` and its signature, or for `key` and `declared` when the block has none.
///
/// # Safety
///
/// As [`blk_desc_new`].
unsafe fn blk_desc_locked(m: &mut Maps, key: u64, encoding: *const c_char, declared: &[u8], view: bool) -> u64 {
    // SAFETY: per the contract.
    let make = || unsafe { blk_desc_new(encoding, declared, view) };
    if encoding.is_null() {
        let named = if view {
            &mut m.view_desc_named
        } else {
            &mut m.native_desc_named
        };
        *named.entry((key, declared.to_vec())).or_insert_with(make)
    } else {
        let map = if view { &mut m.view_desc } else { &mut m.native_desc };
        *map.entry(key).or_insert_with(make)
    }
}

/// Stops the process for a call of a block that cannot be called.
fn blk_dead_call(what: &str, d: Option<&BlkDesc>) -> ! {
    let signature = d.map(|d| d.signature).filter(|s| !s.is_null());
    // SAFETY: a descriptor's signature is a C string.
    let signature = signature.map_or("none".into(), |s| unsafe { crate::util::cs(s) });
    diag!(
        "ocerz: blocks: {what} was called, and it cannot be: {} (signature {signature})\n",
        d.and_then(|d| d.dead).unwrap_or("it was made without a descriptor")
    );
    // SAFETY: the process stops.
    unsafe { libc::exit(crate::vdylib::BRIDGE_UNIMPL_EXIT as i32) }
}

extern "C" fn blk_dead_invoke(block: *const c_void) {
    // SAFETY: the wrapper being called.
    let desc = unsafe { block.cast::<BlkLayout>().as_ref() }.map_or(0, |b| b.desc);
    // SAFETY: a wrapper's descriptor is a BlkDesc.
    blk_dead_call("a guest block handed to native code", unsafe {
        (desc as *const BlkDesc).as_ref()
    });
}

/// The callback slot the wrapper of guest block `g` is invoked through, 0 when there is none left.
///
/// # Safety
///
/// `d` a descriptor, under the lock.
unsafe fn blk_native_invoke_locked(d: *mut BlkDesc, g: &BlkLayout) -> u64 {
    let func = g.invoke;
    // SAFETY: per the contract.
    unsafe {
        let d = &mut *d;
        if d.dead.is_some() {
            let dead: extern "C" fn(*const c_void) = blk_dead_invoke;
            return dead as usize as u64;
        }
        if d.slot != 0 && d.slot_for == func {
            return d.slot;
        }
        let slot = crate::abi::abi_callback_intern(func, d.notation.as_ptr()) as u64;
        if slot == 0 {
            diag!(
                "ocerz: blocks: guest block invoke {} under {} got no callback slot\n",
                Hx(func),
                String::from_utf8_lossy(cbuf(&d.notation))
            );
            return 0;
        }
        d.slot = slot;
        d.slot_for = func;
        slot
    }
}

/// A malloc'd wrapper, 0 when there is no memory.
fn blk_make(isa: u64, flags: i32, invoke: u64, desc: u64, inner: u64) -> u64 {
    // SAFETY: a new allocation of one layout.
    unsafe {
        let w = libc::malloc(size_of::<BlkLayout>()).cast::<BlkLayout>();
        if !w.is_null() {
            w.write(BlkLayout {
                isa,
                flags: AtomicI32::new(flags),
                reserved: 0,
                invoke,
                desc,
                inner,
            });
        }
        w as u64
    }
}

/// # Safety
///
/// `d` a descriptor.
unsafe fn blk_wrapper_flags(inner: &BlkLayout, d: u64, global: bool) -> i32 {
    let mut flags = BLK_HAS_COPY_DISPOSE | (inner.flags.load(Relaxed) & BLK_USE_STRET);
    // SAFETY: per the contract.
    if !unsafe { (*(d as *const BlkDesc)).signature }.is_null() {
        flags |= BLK_HAS_SIGNATURE;
    }
    flags | if global { BLK_IS_GLOBAL } else { BLK_NEEDS_FREE | 2 }
}

/// The native wrapper of the guest block at `gblock`, which is on the heap or global.
///
/// # Safety
///
/// `gblock` such a block, `declared` null or a C string, the outs writable.
unsafe fn blk_wrap_guest(gblock: u64, declared: *const c_char, out: &mut u64, owned: &mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let g = blk_host(gblock);
        let global = g.flags.load(Relaxed) & BLK_IS_GLOBAL != 0;
        let key = core::ptr::from_ref(g) as u64;
        let encoding = blk_signature(g, true);
        let mut m = maps();
        let had = if global {
            m.global_native.get(&key)
        } else {
            m.live_native.get(&key)
        }
        .copied();
        if let Some(w) = had.filter(|&w| global || _Block_tryRetain(w as *const c_void)) {
            *out = w;
            *owned = if global { 0 } else { w };
            return OK;
        }
        let d = blk_desc_locked(&mut m, g.desc, encoding, cstr_bytes(declared), false);
        let invoke = blk_native_invoke_locked(d as *mut BlkDesc, g);
        let mut w = 0;
        if invoke != 0 {
            let isa = if global { global_block_isa() } else { malloc_block_isa() };
            w = blk_make(isa, blk_wrapper_flags(g, d, global), invoke, d, gblock);
            if w != 0 {
                if global {
                    m.global_native.insert(key, w);
                } else {
                    m.live_native.insert(key, w);
                    block_copy(key);
                }
            }
        }
        drop(m);
        if w == 0 {
            diag!(
                "ocerz: blocks: guest block {} could not be given a native wrapper\n",
                Hx(gblock)
            );
            return ENOMEM;
        }
        *out = w;
        *owned = if global { 0 } else { w };
    }
    OK
}

/// Port of C `ocerz_block_to_native` (src/blocks.c:496).
///
/// # Safety
///
/// `gblock` 0 or a block, `declared` null or a C string, `out` and `owned` null or writable.
pub unsafe fn block_to_native(gblock: u64, declared: *const c_char, out: *mut u64, owned: *mut u64) -> i32 {
    let mut scratch = 0;
    // SAFETY: per the contract.
    unsafe {
        let owned = owned.as_mut().unwrap_or(&mut scratch);
        *owned = 0;
        let Some(out) = out.as_mut() else { return EUNDEF };
        *out = 0;
        if gblock == 0 {
            return OK;
        }
        let g = blk_host(gblock);
        if blk_is_view(g) {
            *out = g.inner;
            return OK;
        }
        if !is_guest_code(g.invoke) {
            *out = core::ptr::from_ref(g) as u64;
            return OK;
        }
        if g.flags.load(Relaxed) & (BLK_IS_GLOBAL | BLK_NEEDS_FREE) != 0 {
            return blk_wrap_guest(gblock, declared, out, owned);
        }
        let copy = block_copy_guest(gblock);
        if copy == 0 {
            return ENOMEM;
        }
        let rc = blk_wrap_guest(copy, declared, out, owned);
        _Block_release(g2h(copy).cast());
        rc
    }
}

/// The guest view of the native heap or global block at `nblock`.
///
/// # Safety
///
/// `nblock` such a block, `declared` null or a C string.
unsafe fn blk_view_native(nblock: u64, declared: *const c_char, out: &mut u64, owned: &mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let n = &*(nblock as *const BlkLayout);
        let global = n.flags.load(Relaxed) & BLK_IS_GLOBAL != 0;
        let encoding = blk_signature(n, false);
        let thunk = blk_thunk();
        if thunk == 0 {
            diag!("ocerz: blocks: no guest page holds the trampoline a native block needs\n");
            return ENOMEM;
        }
        let mut m = maps();
        let had = if global {
            m.global_view.get(&nblock)
        } else {
            m.live_view.get(&nblock)
        }
        .copied();
        if let Some(v) = had.filter(|&v| global || _Block_tryRetain(v as *const c_void)) {
            *out = blk_guest(v as *const c_void);
            *owned = if global { 0 } else { v };
            return OK;
        }
        let d = blk_desc_locked(&mut m, encoding as u64, encoding, cstr_bytes(declared), true);
        let isa = if global { global_block_isa() } else { malloc_block_isa() };
        let v = blk_make(isa, blk_wrapper_flags(n, d, global), thunk, d, nblock);
        if v != 0 {
            if global {
                m.global_view.insert(nblock, v);
            } else {
                m.live_view.insert(nblock, v);
                block_copy(nblock);
            }
        }
        drop(m);
        if v == 0 {
            diag!("ocerz: blocks: native block {nblock:#x} could not be given a guest view\n");
            return ENOMEM;
        }
        *out = blk_guest(v as *const c_void);
        *owned = if global { 0 } else { v };
    }
    OK
}

/// Port of C `ocerz_block_to_guest` (src/blocks.c:570).
///
/// # Safety
///
/// `nblock` 0 or a native block, `declared` null or a C string, `out` and `owned` null or writable.
pub unsafe fn block_to_guest(nblock: u64, declared: *const c_char, out: *mut u64, owned: *mut u64) -> i32 {
    let mut scratch = 0;
    // SAFETY: per the contract.
    unsafe {
        let owned = owned.as_mut().unwrap_or(&mut scratch);
        *owned = 0;
        let Some(out) = out.as_mut() else { return EUNDEF };
        *out = 0;
        if nblock == 0 {
            return OK;
        }
        let n = &*(nblock as *const BlkLayout);
        let mut inner = 0;
        if block_native_wrapper(nblock, &raw mut inner) != 0 {
            *out = inner;
            return OK;
        }
        if is_guest_code(n.invoke) {
            *out = blk_guest(core::ptr::from_ref(n).cast());
            return OK;
        }
        if n.flags.load(Relaxed) & (BLK_IS_GLOBAL | BLK_NEEDS_FREE) != 0 {
            return blk_view_native(nblock, declared, out, owned);
        }
        let copy = block_copy(nblock);
        if copy == 0 {
            return ENOMEM;
        }
        let rc = blk_view_native(copy, declared, out, owned);
        _Block_release(copy as *const c_void);
        rc
    }
}

/// Port of C `ocerz_block_release` (src/blocks.c:645).
pub fn block_release(block: u64) {
    if block != 0 {
        // SAFETY: a reference the caller owns.
        unsafe { _Block_release(block as *const c_void) };
    }
}

fn blk_autorelease(block: u64) {
    static AUTORELEASE: OnceLock<usize> = OnceLock::new();
    // SAFETY: a C string.
    let f =
        *AUTORELEASE.get_or_init(|| unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"objc_autorelease".as_ptr()) } as usize);
    if f != 0 {
        // SAFETY: objc_autorelease has this type; `block` is an object.
        unsafe {
            let f: extern "C" fn(*mut c_void) -> *mut c_void = core::mem::transmute(f);
            f(block as *mut c_void);
        }
    }
}

/// Port of C `ocerz_block_result_to_guest` (src/blocks.c:663).
///
/// # Safety
///
/// As [`block_to_guest`].
pub unsafe fn block_result_to_guest(nblock: u64, declared: *const c_char, borrowed: i32, out: *mut u64) -> i32 {
    let (mut owned, mut inner) = (0, 0);
    // SAFETY: per the contract.
    unsafe {
        if out.is_null() {
            return EUNDEF;
        }
        *out = 0;
        let unwrapped = block_native_wrapper(nblock, &raw mut inner) != 0;
        let rc = block_to_guest(nblock, declared, out, &raw mut owned);
        if rc != OK {
            return rc;
        }
        if borrowed != 0 {
            if owned != 0 {
                blk_autorelease(owned);
            }
        } else if owned != 0 {
            _Block_release(nblock as *const c_void);
        } else if unwrapped {
            _Block_copy(g2h(inner).cast());
            _Block_release(nblock as *const c_void);
        }
    }
    OK
}

/// Port of C `ocerz_block_result_to_native` (src/blocks.c:685).
///
/// # Safety
///
/// As [`block_to_native`].
pub unsafe fn block_result_to_native(gblock: u64, declared: *const c_char, out: *mut u64) -> i32 {
    let mut owned = 0;
    // SAFETY: per the contract.
    let rc = unsafe { block_to_native(gblock, declared, out, &raw mut owned) };
    if rc == OK && owned != 0 {
        blk_autorelease(owned);
    }
    rc
}

extern "C" fn blk_native_copy_helper(dst: *mut c_void, src: *const c_void) {
    // SAFETY: libclosure hands two wrappers.
    unsafe {
        let inner = (*src.cast::<BlkLayout>()).inner;
        (*dst.cast::<BlkLayout>()).inner = inner;
        _Block_copy(g2h(inner).cast());
    }
}

extern "C" fn blk_native_dispose_helper(block: *const c_void) {
    // SAFETY: libclosure hands a wrapper that is dying.
    unsafe {
        let inner = g2h((*block.cast::<BlkLayout>()).inner).cast::<c_void>();
        let mut m = maps();
        if m.live_native.get(&(inner as u64)) == Some(&(block as u64)) {
            m.live_native.remove(&(inner as u64));
        }
        drop(m);
        _Block_release(inner);
    }
}

extern "C" fn blk_view_copy_helper(dst: *mut c_void, src: *const c_void) {
    // SAFETY: libclosure hands two views.
    unsafe { (*dst.cast::<BlkLayout>()).inner = block_copy((*src.cast::<BlkLayout>()).inner) };
}

extern "C" fn blk_view_dispose_helper(block: *const c_void) {
    // SAFETY: libclosure hands a view that is dying.
    unsafe {
        let inner = (*block.cast::<BlkLayout>()).inner;
        let mut m = maps();
        if m.live_view.get(&inner) == Some(&(block as u64)) {
            m.live_view.remove(&inner);
        }
        drop(m);
        _Block_release(inner as *const c_void);
    }
}

/// The host address native code calls for the guest helper `func` under `notation`.
fn blk_helper_slot(func: u64, notation: &core::ffi::CStr) -> Option<u64> {
    let mut out = 0;
    // SAFETY: a C string and a local.
    if unsafe { crate::abi::abi_callback_convert(func, notation.as_ptr(), &raw mut out) } != OK {
        diag!(
            "ocerz: blocks: guest helper {} could not be bound to a callback slot\n",
            Hx(func)
        );
        return None;
    }
    Some(if out != 0 { g2h(out) as u64 } else { 0 })
}

/// The shadow of the guest descriptor at `gdesc`, its helpers slots.
///
/// # Safety
///
/// `gdesc` a descriptor with copy and dispose words.
unsafe fn blk_shadow(gdesc: u64, flags: i32) -> Option<*const [u64; 6]> {
    let had = maps().shadow.get(&gdesc).copied();
    if let Some(s) = had {
        return Some(s as *const [u64; 6]);
    }
    let mut s = [0u64; 6];
    // SAFETY: per the contract.
    let d = |i: usize| unsafe { *g2h(gdesc).cast::<u64>().add(i) };
    s[0] = d(0);
    s[1] = d(1);
    s[2] = blk_helper_slot(d(2), c"v(pp)")?;
    s[3] = blk_helper_slot(d(3), c"v(p)")?;
    if flags & BLK_HAS_SIGNATURE != 0 {
        let sig = d(4);
        s[4] = if sig != 0 { g2h(sig) as u64 } else { 0 };
        s[5] = d(5);
    }
    let made = *maps()
        .shadow
        .entry(gdesc)
        .or_insert_with(|| Box::into_raw(Box::new(s)) as u64);
    Some(made as *const [u64; 6])
}

fn blk_stop(msg: std::fmt::Arguments<'_>) -> ! {
    diag!("ocerz: blocks: {msg}\n");
    // SAFETY: the process stops.
    unsafe { libc::exit(crate::vdylib::BRIDGE_UNIMPL_EXIT as i32) }
}

/// Port of C `ocerz_block_copy_guest` (src/blocks.c:771): _Block_copy, a guest stack block done guest-side.
pub fn block_copy_guest(gblock: u64) -> u64 {
    if gblock == 0 {
        return 0;
    }
    // SAFETY: a block.
    let b = unsafe { blk_host(gblock) };
    let host = core::ptr::from_ref(b);
    let flags = b.flags.load(Relaxed);
    if flags & (BLK_NEEDS_FREE | BLK_IS_GLOBAL) != 0 || blk_is_view(b) || !is_guest_code(b.invoke) {
        return blk_guest(block_copy(host as u64) as *const c_void);
    }
    let gdesc = b.desc;
    let size = if gdesc != 0 { ld(gdesc + 8, 8) } else { 0 };
    if !(32..=BLK_MAX_SIZE).contains(&size) {
        blk_stop(format_args!(
            "guest stack block {} has a descriptor ocerz cannot read, so it cannot be copied",
            Hx(gblock)
        ));
    }
    // SAFETY: the block is `size` bytes; the copy is that long.
    unsafe {
        let r = libc::malloc(size as usize).cast::<u8>();
        if r.is_null() {
            blk_stop(format_args!("no memory to copy guest block {}", Hx(gblock)));
        }
        core::ptr::copy(host.cast::<u8>(), r, size as usize);
        let r = r.cast::<BlkLayout>();
        (*r).flags.store(
            (flags & !(BLK_REFCOUNT_MASK | BLK_DEALLOCATING)) | BLK_NEEDS_FREE | 2,
            Relaxed,
        );
        if flags & BLK_HAS_COPY_DISPOSE != 0 {
            let Some(shadow) = blk_shadow(gdesc, flags) else {
                blk_stop(format_args!(
                    "guest block {} has helpers that could not be bound, so it cannot be copied",
                    Hx(gblock)
                ));
            };
            (*r).desc = shadow as u64;
            let copy: extern "C" fn(*mut c_void, *const c_void) = core::mem::transmute((*shadow)[2] as usize);
            copy(r.cast(), host.cast());
        }
        (*r).isa = malloc_block_isa();
        blk_guest(r.cast())
    }
}

/// `_Block_object_assign` for a __block variable, one still on the stack with guest helpers moved guest-side.
fn blk_byref_copy(gsrc: u64, flags: i32) -> u64 {
    let src = if gsrc != 0 {
        g2h(gsrc).cast::<BlkByref>()
    } else {
        core::ptr::null_mut()
    };
    // SAFETY: the guest's __block variable.
    unsafe {
        let mut fwd = core::ptr::null_mut::<BlkByref>();
        let mut sflags = 0;
        if !src.is_null() {
            sflags = (*src).flags.load(Relaxed);
            if (*src).forwarding != 0 {
                fwd = g2h((*src).forwarding).cast();
                if fwd as u64 != (*src).forwarding {
                    (*src).forwarding = fwd as u64;
                }
            }
        }
        if !fwd.is_null()
            && (*fwd).flags.load(Relaxed) & BLK_REFCOUNT_MASK == 0
            && sflags & BLK_BYREF_HAS_COPY_DISPOSE != 0
            && (is_guest_code((*src).keep) || is_guest_code((*src).destroy))
        {
            let size = u64::from((*src).size);
            if size < core::mem::offset_of!(BlkByref, layout) as u64 || size > BLK_MAX_SIZE {
                blk_stop(format_args!(
                    "guest __block variable {} has a size ocerz cannot copy",
                    Hx(gsrc)
                ));
            }
            let copy = libc::calloc(1, size as usize).cast::<BlkByref>();
            if copy.is_null() {
                blk_stop(format_args!("no memory to copy guest __block variable {}", Hx(gsrc)));
            }
            let (Some(keep), Some(destroy)) = (
                blk_helper_slot((*src).keep, c"v(pp)"),
                blk_helper_slot((*src).destroy, c"v(p)"),
            ) else {
                blk_stop(format_args!(
                    "guest __block variable {} has helpers that could not be bound",
                    Hx(gsrc)
                ));
            };
            (&raw mut (*copy).isa).write(0);
            (*copy).flags.store(sflags | BLK_BYREF_NEEDS_FREE | 4, Relaxed);
            (&raw mut (*copy).forwarding).write(copy as u64);
            (*src).forwarding = copy as u64;
            (&raw mut (*copy).size).write((*src).size);
            (&raw mut (*copy).keep).write(keep);
            (&raw mut (*copy).destroy).write(destroy);
            if sflags & BLK_BYREF_LAYOUT_EXTENDED != 0 && size >= size_of::<BlkByref>() as u64 {
                (&raw mut (*copy).layout).write((*src).layout);
            }
            let keep: extern "C" fn(*mut c_void, *mut c_void) = core::mem::transmute(keep as usize);
            keep(copy.cast(), src.cast());
            return blk_guest(copy.cast());
        }
        let mut dst = core::ptr::null_mut::<c_void>();
        _Block_object_assign((&raw mut dst).cast(), src.cast(), flags);
        blk_guest(dst)
    }
}

/// Returns `rax` to the guest's caller.
///
/// # Safety
///
/// `cpu` at a call.
unsafe fn blk_return(cpu: *mut Cpu, rax: u64) {
    // SAFETY: per the contract.
    unsafe {
        let rsp = (*cpu).gpr[RSP as usize];
        (*cpu).rip = ld(rsp, 8);
        (*cpu).gpr[RSP as usize] = rsp + 8;
        (*cpu).gpr[RAX as usize] = rax;
    }
}

/// Delivers guest signals that are pending on the way out of a crossing.
///
/// # Safety
///
/// `vm`, `cpu` valid.
unsafe fn blk_settle(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if crate::vm::ocerz_peek_pending_async_sig() != 0 || (*cpu).sig_pending & !(*cpu).sig_mask != 0 {
            crate::syscall::guest_deliver_pending(vm, cpu);
        }
    }
    STEP_OK as i32
}

/// Port of C `ocerz_block_special_copy` (src/blocks.c:865).
///
/// # Safety
///
/// `vm`, `cpu` valid, at the call.
pub unsafe fn block_special_copy(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        blk_return(cpu, block_copy_guest((*cpu).gpr[RDI as usize]));
        blk_settle(vm, cpu)
    }
}

/// Port of C `ocerz_block_special_object_assign` (src/blocks.c:871).
///
/// # Safety
///
/// As [`block_special_copy`].
pub unsafe fn block_special_object_assign(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let dst = (*cpu).gpr[RDI as usize];
        let src = (*cpu).gpr[RSI as usize];
        let flags = (*cpu).gpr[RDX as usize] as u32;
        const BYREF_WEAK: u32 = BLK_FIELD_IS_BYREF | BLK_FIELD_IS_WEAK;
        match flags & BLK_ALL_COPY_DISPOSE_FLAGS {
            BLK_FIELD_IS_BLOCK => ocerz_st(dst, 8, block_copy_guest(src)),
            BLK_FIELD_IS_BYREF | BYREF_WEAK => ocerz_st(dst, 8, blk_byref_copy(src, flags as i32)),
            _ => {
                let from = if src != 0 {
                    g2h(src).cast_const().cast()
                } else {
                    core::ptr::null()
                };
                _Block_object_assign(g2h(dst).cast(), from, flags as i32);
            }
        }
        blk_return(cpu, 0);
        blk_settle(vm, cpu)
    }
}

/// Port of C `ocerz_block_invoke_trap` (src/blocks.c:893): the guest called a native block's view.
///
/// # Safety
///
/// `vm`, `cpu` valid, at the call.
pub unsafe fn block_invoke_trap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut view = (*cpu).gpr[RDI as usize];
        if block_guest_view(view, core::ptr::null_mut()) == 0 {
            view = (*cpu).gpr[RSI as usize];
            if block_guest_view(view, core::ptr::null_mut()) == 0 {
                blk_stop(format_args!(
                    "the trampoline for native blocks was entered with no native block's guest view in rdi or rsi \
                     (rdi {})",
                    Hx((*cpu).gpr[RDI as usize])
                ));
            }
        }
        let v = blk_host(view);
        let d = &*(v.desc as *const BlkDesc);
        let n = &*(v.inner as *const BlkLayout);
        if d.dead.is_some() {
            blk_dead_call("a native block handed to guest code", Some(d));
        }
        let invoke = n.invoke as *const c_void;
        let mut outer = core::mem::MaybeUninit::<crate::bridge::BridgeFrame>::zeroed();
        crate::bridge::bridge_raise(
            outer.as_mut_ptr(),
            crate::bridge::BRIDGE_LIBSYSTEM.as_ptr(),
            c"(native block)".as_ptr(),
            d.notation.as_ptr(),
            invoke,
        );
        let rc = crate::abi::abi_perform_borrowed(&raw const d.sig, invoke, cpu);
        crate::bridge::bridge_lower(outer.as_ptr());
        if rc != STEP_OK as i32 {
            return rc;
        }
        blk_settle(vm, cpu)
    }
}
