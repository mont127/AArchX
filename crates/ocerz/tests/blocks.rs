//! Blocks crossing between guest x86 code and native arm64 code, checked from both sides with real guest code and native
//! blocks.
//!
//! The guest code is 120 bytes assembled by clang -arch x86_64 and copied into guest memory: an invoke that returns its
//! captured int plus its argument, a copy helper that copies that int and counts, a dispose helper that counts, a __block
//! keep helper that copies a word and counts, a destroy helper that counts, and two callers that jump through a block's
//! word at offset 16 with the block in rdi, or in rsi behind a structure result's pointer.  The VM runs it with the JIT
//! off, on a thread the test creates and attaches itself, since no VM is the process's in a harness.  The native blocks
//! are laid out as clang lays out its block literals (flags, descriptor and signature), so they are what a framework's are.
//!
//! The notation half runs first.  A block signature becomes its invoke's notation with the block itself as a first
//! argument of class k, a declared notation gets that first argument inserted, including after a structure or block result,
//! and a signature that does not start with the block, one with a type the engine refuses, a declared notation naming a
//! callback and a block with neither are refused.  The internal trampoline is checked as bytes.
//!
//! Guest to native.  Null stays null and a native block passes through.  A guest global block gets one global wrapper, the
//! same every time, that unwraps back to it and that native code can call.  A guest heap block gets a heap wrapper holding
//! one reference, the same wrapper while it lives with each lookup a reference of the caller's, and when the last of those
//! is released the guest block's count is back where it started.  A guest stack block with helpers is copied guest-side:
//! the copy is a malloc block whose helpers are callback slots bound to the guest's, the guest's copy helper runs once and
//! the captured word arrives, two copies share one shadow descriptor, and the native _Block_release that frees a copy runs
//! the guest's dispose helper.  A block with no signature is wrapped under a declared one when there is one, and when there
//! is none the wrapper is made and stops by name, exit 72, only when called.
//!
//! Native to guest.  A native heap block gets a guest view whose invoke is the trampoline and whose captured word is the
//! native block, which holds one native reference, is the same view while it lives, unwraps back to the native block, and
//! when guest code calls it through its word at offset 16 the trampoline traps and the native block runs with the guest's
//! argument.  A native global block gets a global view, and a native stack block a view of a copy that dies with the view.
//!
//! The runtime specials run against a hand-built cpu: _Block_copy of a guest stack block returns a heap copy in rax and
//! returns through the return address, _Block_object_assign of a block field stores a copy, and of a __block variable
//! still on the stack with helpers moves it to the heap guest-side.  A __block variable with no helpers goes to the native
//! function, which copies its bytes.

mod common;

use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicPtr, AtomicU64, Ordering::Relaxed};
use ocerz::abi::abi_callback_sig;
use ocerz::blocks::*;
use ocerz::cpu::{Cpu, RAX, RDI, RDX, RSI, RSP};
use ocerz::interp::STEP_OK;
use ocerz::mem::{g2h, h2g, ld, ocerz_st};
use ocerz::types::{EFORMAT, EUNDEF, EUNSUP, OK};
use ocerz::vdylib::*;
use ocerz::vm::{GuestCall, Vm, vm_call_abi};

const ARENA: u64 = 4 << 30;
const GUEST_SPAN: u64 = 0x10000;
const OFF_INVOKE: u64 = 0x10;
const OFF_COPY: u64 = 0x20;
const OFF_DISPOSE: u64 = 0x30;
const OFF_KEEP: u64 = 0x40;
const OFF_DESTROY: u64 = 0x50;
const OFF_CALL: u64 = 0x60;
const OFF_COPIES: u64 = 0x100;
const OFF_DISPOSES: u64 = 0x108;
const OFF_KEEPS: u64 = 0x110;
const OFF_DESTROYS: u64 = 0x118;
const OFF_BLOCKS: u64 = 0x1000;
const OFF_DESCS: u64 = 0x2000;
const OFF_STRINGS: u64 = 0x3000;
const OFF_STACK: u64 = 0x8000;
const RET_ADDR: u64 = 0x4433_2200;

const F_REFCOUNT: i32 = 0xfffe;
const F_NEEDS_FREE: i32 = 1 << 24;
const F_COPY_DISP: i32 = 1 << 25;
const F_GLOBAL: i32 = 1 << 28;
const F_SIGNATURE: i32 = 1 << 30;

#[rustfmt::skip]
const GUEST_CODE: [u8; 120] = [
    0x48, 0x89, 0xf8, 0xc3, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc,
    0x8b, 0x47, 0x20, 0x01, 0xf0, 0xc3, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc,
    0x8b, 0x46, 0x20, 0x89, 0x47, 0x20, 0x48, 0xff, 0x05, 0xd3, 0x00, 0x00, 0x00, 0xc3, 0xcc, 0xcc,
    0x48, 0xff, 0x05, 0xd1, 0x00, 0x00, 0x00, 0xc3, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc,
    0x48, 0x8b, 0x46, 0x28, 0x48, 0x89, 0x47, 0x28, 0x48, 0xff, 0x05, 0xc1, 0x00, 0x00, 0x00, 0xc3,
    0x48, 0xff, 0x05, 0xc1, 0x00, 0x00, 0x00, 0xc3, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc,
    0x48, 0x8b, 0x47, 0x10, 0xff, 0xe0, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc, 0xcc,
    0x48, 0x8b, 0x46, 0x10, 0xff, 0xe0, 0xcc, 0xcc,
];

unsafe extern "C" {
    static _NSConcreteMallocBlock: [*const c_void; 32];
    static _NSConcreteGlobalBlock: [*const c_void; 32];
    static _NSConcreteStackBlock: [*const c_void; 32];
    fn _Block_copy(block: *const c_void) -> *mut c_void;
    fn _Block_release(block: *const c_void);
    fn _Block_object_dispose(object: *const c_void, flags: i32);
}

fn malloc_isa() -> u64 {
    (&raw const _NSConcreteMallocBlock) as u64
}
fn global_isa() -> u64 {
    (&raw const _NSConcreteGlobalBlock) as u64
}
fn stack_isa() -> u64 {
    (&raw const _NSConcreteStackBlock) as u64
}

/// The block layout both sides share.
#[repr(C)]
#[derive(Clone, Copy)]
struct Blk {
    isa: u64,
    flags: i32,
    reserved: i32,
    invoke: u64,
    desc: u64,
    word: u64,
}

#[repr(C)]
struct Desc {
    reserved: u64,
    size: u64,
    signature: *const c_char,
    layout: u64,
}

// SAFETY: immutable.
unsafe impl Sync for Desc {}

static NATIVE_DESC: Desc = Desc {
    reserved: 0,
    size: size_of::<Blk>() as u64,
    signature: c"i12@?0i8".as_ptr(),
    layout: 0,
};

unsafe extern "C" fn add_capture(b: *const Blk, x: i32) -> i32 {
    // SAFETY: the block being invoked.
    x + unsafe { (*b).word } as i32
}

unsafe extern "C" fn mul_capture(b: *const Blk, x: i32) -> i32 {
    // SAFETY: the block being invoked.
    x * unsafe { (*b).word } as i32
}

/// A block literal of clang's: `invoke` over one captured int.
fn literal(isa: u64, flags: i32, invoke: unsafe extern "C" fn(*const Blk, i32) -> i32, word: u64) -> Blk {
    Blk {
        isa,
        flags: flags | F_SIGNATURE,
        reserved: 0,
        invoke: invoke as *const () as u64,
        desc: &raw const NATIVE_DESC as u64,
        word,
    }
}

static VM: AtomicPtr<Vm> = AtomicPtr::new(core::ptr::null_mut());
static GUEST: AtomicU64 = AtomicU64::new(0);

fn vm() -> *mut Vm {
    VM.load(Relaxed)
}

fn guest() -> u64 {
    GUEST.load(Relaxed)
}

fn blk(g: u64) -> Blk {
    // SAFETY: a block in guest memory.
    unsafe { g2h(g).cast::<Blk>().read_unaligned() }
}

fn words(g: u64) -> &'static mut [u64; 6] {
    // SAFETY: at least six words of guest memory, one thread at a time.
    unsafe { &mut *g2h(g).cast() }
}

fn counter(off: u64) -> u64 {
    ld(guest() + off, 8)
}

fn refcount(block: u64) -> i32 {
    // SAFETY: a live block.
    (unsafe { (*(block as *const Blk)).flags } & F_REFCOUNT) / 2
}

fn put_string(off: u64, s: &CStr) -> u64 {
    let at = guest() + OFF_STRINGS + off;
    common::put_guest(at, s.to_bytes_with_nul());
    at
}

fn put_desc(off: u64, size: u64, helpers: bool, sig: u64) -> u64 {
    let d = guest() + OFF_DESCS + off;
    let mut w = vec![0, size];
    if helpers {
        w.extend([guest() + OFF_COPY, guest() + OFF_DISPOSE]);
    }
    if sig != 0 {
        w.extend([sig, 0]);
    }
    for (i, v) in w.into_iter().enumerate() {
        ocerz_st(d + 8 * i as u64, 8, v);
    }
    d
}

fn fill_blk(b: *mut Blk, isa: u64, flags: i32, desc: u64, word: u64) {
    // SAFETY: a block's storage.
    unsafe {
        b.write(Blk {
            isa,
            flags,
            reserved: 0,
            invoke: guest() + OFF_INVOKE,
            desc,
            word,
        })
    };
}

fn guest_blk(off: u64, isa: u64, flags: i32, desc: u64, word: u64) -> u64 {
    let g = guest() + OFF_BLOCKS + off;
    fill_blk(g2h(g).cast(), isa, flags, desc, word);
    g
}

/// (rc, out, owned).
fn to_native(g: u64, declared: &CStr) -> (i32, u64, u64) {
    let (mut out, mut owned) = (1, 1);
    // SAFETY: a guest block or null, two writable locals.
    let rc = unsafe { block_to_native(g, declared.as_ptr(), &mut out, &mut owned) };
    (rc, out, owned)
}

fn to_guest(n: u64, declared: &CStr) -> (i32, u64, u64) {
    let (mut out, mut owned) = (1, 1);
    // SAFETY: a native block or null, two writable locals.
    let rc = unsafe { block_to_guest(n, declared.as_ptr(), &mut out, &mut owned) };
    (rc, out, owned)
}

fn result_to_guest(n: u64) -> (i32, u64) {
    let mut out = 0;
    // SAFETY: a native block, a writable local.
    let rc = unsafe { block_result_to_guest(n, c"".as_ptr(), 0, &mut out) };
    (rc, out)
}

fn wrapper_of(w: u64) -> Option<u64> {
    let mut inner = 0;
    // SAFETY: a block, a writable local.
    (unsafe { block_native_wrapper(w, &mut inner) } != 0).then_some(inner)
}

/// Whether the slot at `at` is bound to guest function `f`.
fn slot_bound(at: u64, f: u64) -> bool {
    let mut got = 0;
    // SAFETY: a slot address or not, a writable local.
    !unsafe { abi_callback_sig(at as *const c_void, &mut got) }.is_null() && got == f
}

fn call_native(block: u64, arg: i32) -> i32 {
    // SAFETY: a block whose invoke takes (block, int).
    unsafe {
        let f: unsafe extern "C" fn(u64, i32) -> i32 = core::mem::transmute((*(block as *const Blk)).invoke as usize);
        f(block, arg)
    }
}

fn call_guest(view: u64, arg: i32) -> i32 {
    // SAFETY: this thread's attached cpu.
    let rsp = unsafe { (*ocerz::vm::vm_current_cpu()).gpr[RSP as usize] };
    // SAFETY: a record of integers, valid zeroed.
    let mut call: GuestCall = unsafe { core::mem::zeroed() };
    call.gpr[0] = view;
    call.gpr[1] = u64::from(arg as u32);
    let top = (rsp - 128) & !0xf;
    // SAFETY: the harness VM and a guest function.
    let rc = unsafe { vm_call_abi(vm(), guest() + OFF_CALL, &mut call, top) };
    check!(rc == OK, "calling guest view {view:#x} from guest code returned {rc}");
    call.rax as i32
}

fn check_notation(enc: Option<&CStr>, declared: Option<&CStr>, want_rc: i32, want: &str) {
    let mut out = [0 as c_char; BLOCK_NOTATION_MAX as usize];
    let ptr = |s: Option<&CStr>| s.map_or(core::ptr::null(), CStr::as_ptr);
    // SAFETY: C strings or null and a buffer of its length.
    let (rc, got) = unsafe {
        let rc = block_invoke_notation(ptr(enc), ptr(declared), out.as_mut_ptr(), out.len());
        (
            rc,
            if rc == OK {
                CStr::from_ptr(out.as_ptr()).to_string_lossy().into_owned()
            } else {
                "-".into()
            },
        )
    };
    check!(
        rc == want_rc && (want_rc != OK || got == want),
        "invoke notation of {enc:?} declared {declared:?}: rc {rc} notation {got}, want rc {want_rc} notation {want}"
    );
}

fn test_notation() {
    let ok = |enc: Option<&CStr>, declared: Option<&CStr>, want: &str| check_notation(enc, declared, OK, want);
    ok(Some(c"i20@?0i8d12"), None, "i(k{}id)");
    ok(Some(c"v8@?0"), Some(c"v(L)"), "v(k{})");
    ok(Some(c"q24@?0@8@16"), None, "l(k{}pp)");
    ok(Some(c"v16@?0@?8"), None, "v(k{}k{})");
    ok(Some(c"c32@?0@8Q16^c24"), None, "b(k{}pLp)");
    ok(Some(c"{CGPoint=dd}8@?0"), None, "{dd}(k{})");
    ok(None, Some(c"v(L)"), "v(k{}L)");
    ok(None, Some(c"v()"), "v(k{})");
    ok(None, Some(c"{dd}(p)"), "{dd}(k{}p)");
    ok(None, Some(c"k{v()}(p)"), "k{v()}(k{}p)");
    check_notation(None, None, EUNDEF, "");
    check_notation(None, Some(c""), EUNDEF, "");
    check_notation(Some(c"v8i0"), None, EFORMAT, "");
    check_notation(Some(c"v8^v0"), None, EFORMAT, "");
    check_notation(Some(c"D8@?0"), None, EUNSUP, "");
    check_notation(None, Some(c"v(c{v()})"), EUNSUP, "");
    check_notation(None, Some(c"v(x)"), EUNSUP, "");
}

fn test_trampoline() {
    let t = vdylib_trampoline(VDYLIB_TRAMP_BLOCK_INVOKE);
    check!(t != 0, "the block trampoline has no address");
    if t == 0 {
        return;
    }
    check!(
        vdylib_trampoline(VDYLIB_TRAMP_BLOCK_INVOKE) == t,
        "asked twice, the block trampoline moved"
    );
    let (imp, f) = (
        vdylib_trampoline(VDYLIB_TRAMP_NATIVE_IMP),
        vdylib_trampoline(VDYLIB_TRAMP_NATIVE_FN),
    );
    check!(
        imp != 0 && f != 0 && imp != t && f != t && imp != f,
        "not three addresses: {t:#x} {imp:#x} {f:#x}"
    );
    check!(
        vdylib_trampoline(VDYLIB_TRAMP_OBJC_EH_TERMINATE + 1) == 0,
        "a trampoline past the table has an address"
    );
    // SAFETY: the trampoline's 12 bytes.
    let b = unsafe { g2h(t).cast::<[u8; 12]>().read() };
    let id = u32::from_le_bytes(b[2..6].try_into().unwrap());
    let rel = i32::from_le_bytes(b[8..12].try_into().unwrap());
    check!(
        b[0] == 0x41 && b[1] == 0xbb && b[6] == 0xff && b[7] == 0x25,
        "the trampoline is not mov r11d, imm32 then jmp [rip+disp32]: {b:02x?}"
    );
    check!(
        id == 0xfff0_0000,
        "the trampoline loads id {id:#x}, want the reserved ordinal's entry 0"
    );
    let slot = (t + 12).wrapping_add(i64::from(rel) as u64);
    let trap = ocerz::dyldapi::DYLDAPI_LO + ocerz::dyldapi::BRIDGE_OFF;
    check!(
        ld(slot, 8) == trap,
        "the trampoline's slot holds {:#x}, want the bridge's trap address",
        ld(slot, 8)
    );
    let name = |id: u32| {
        let (mut lib, mut sym) = (core::ptr::null(), core::ptr::null());
        // SAFETY: two writable locals; static names.
        unsafe {
            (vdylib_export_name(id.into(), &mut lib, &mut sym) != 0 && !lib.is_null())
                .then(|| CStr::from_ptr(lib).to_bytes())
        }
    };
    check!(
        name(id) == Some(b"ocerz"),
        "the reserved id is not named as ocerz's own"
    );
    let (mut inm, mut out) = (0, 0);
    // SAFETY: two writable locals.
    let contract = unsafe { vdylib_xmm_contract(id.into(), &mut inm, &mut out) };
    check!(
        contract != 0 && inm == 0xff && out == 0x3,
        "xmm contract {inm:#x}/{out:#x}, want 0xff/0x3"
    );
    let last = 0xfff0_0000 + VDYLIB_TRAMP_OBJC_EH_TERMINATE;
    check!(
        name(last) == Some(b"ocerz"),
        "the last reserved id is not named as ocerz's own"
    );
    // SAFETY: null out-parameters.
    let past = unsafe { vdylib_export_name((last + 1).into(), core::ptr::null_mut(), core::ptr::null_mut()) };
    check!(past == 0, "a reserved id past the table is named");
}

fn test_passthrough() {
    let (rc, out, owned) = to_native(0, c"");
    check!(rc == OK && out == 0 && owned == 0, "a null guest block became {out:#x}");
    let (rc, out, owned) = to_guest(0, c"");
    check!(
        rc == OK && out == 0 && owned == 0,
        "a null native block became {out:#x}"
    );

    let native = literal(global_isa(), F_GLOBAL, add_capture, 1);
    let n = &raw const native as u64;
    let (rc, out, owned) = to_native(n, c"");
    check!(
        rc == OK && out == n && owned == 0,
        "a native block handed to native code became {out:#x}"
    );
    check!(block_is_guest(n) == 0, "a native block is taken for a guest block");

    let g = guest_blk(0x000, global_isa(), F_GLOBAL, put_desc(0, 40, false, 0), 1);
    let (rc, out, owned) = to_guest(g, c"");
    check!(
        rc == OK && out == g && owned == 0,
        "a guest block handed to guest code became {out:#x}"
    );
    check!(block_is_guest(g) != 0, "a guest block is not taken for one");
}

fn test_guest_global() {
    let sig = put_string(0x000, c"i12@?0i8");
    let desc = put_desc(0x040, 40, false, sig);
    let g = guest_blk(0x040, global_isa(), F_GLOBAL | F_SIGNATURE, desc, 37);
    let (rc, w, owned) = to_native(g, c"");
    check!(
        rc == OK && w != 0 && w != g && owned == 0,
        "a guest global block gave wrapper {w:#x} owned {owned:#x}"
    );
    if w == 0 {
        return;
    }
    let b = blk_native(w);
    let want = F_GLOBAL | F_COPY_DISP | F_SIGNATURE;
    check!(
        b.isa == global_isa() && b.flags & want == want && b.flags & F_NEEDS_FREE == 0,
        "the global wrapper has isa {:#x} flags {:#x}",
        b.isa,
        b.flags
    );
    let (rc, w2, _) = to_native(g, c"");
    check!(
        rc == OK && w2 == w,
        "the same guest global block gave a second wrapper {w2:#x} after {w:#x}"
    );
    check!(wrapper_of(w) == Some(g), "the wrapper does not name its guest block");
    check!(block_is_guest(w) == 0, "the wrapper's invoke is taken for guest code");
    let (rc, back, owned) = to_guest(w, c"");
    check!(
        rc == OK && back == g && owned == 0,
        "the wrapper handed back became {back:#x}, want the guest block"
    );
    // SAFETY: the wrapper's descriptor.
    check!(
        // SAFETY: as the function asks: null where it is allowed, and otherwise live test data.
        unsafe { *(b.desc as *const u64).add(4) } == sig,
        "the wrapper's descriptor does not carry the signature"
    );
    // SAFETY: the wrapper is a block.
    unsafe {
        check!(
            _Block_copy(w as *const c_void) as u64 == w,
            "native _Block_copy of a global wrapper moved it"
        );
        _Block_release(w as *const c_void);
    }
    check!(
        call_native(w, 5) == 42,
        "native code calling the wrapper got {}, want 37 + 5",
        call_native(w, 5)
    );
}

/// A native block at host address `at`.
fn blk_native(at: u64) -> Blk {
    // SAFETY: a live block.
    unsafe { (at as *const Blk).read() }
}

fn test_guest_heap() {
    let sig = put_string(0x040, c"i12@?0i8");
    // SAFETY: a fresh allocation that the block runtime frees.
    let g = unsafe { libc::malloc(size_of::<Blk>()) }.cast::<Blk>();
    fill_blk(
        g,
        malloc_isa(),
        F_NEEDS_FREE | F_SIGNATURE | 2,
        put_desc(0x080, 40, false, sig),
        100,
    );
    // SAFETY: in the identity arena.
    let gg = unsafe { h2g(g.cast()) };
    let (rc, w, owned) = to_native(gg, c"");
    check!(
        rc == OK && w != 0 && owned == w,
        "a guest heap block gave wrapper {w:#x} owned {owned:#x}"
    );
    if w == 0 {
        return;
    }
    let b = blk_native(w);
    check!(
        b.isa == malloc_isa() && b.flags & F_NEEDS_FREE != 0 && refcount(w) == 1,
        "the heap wrapper has isa {:#x} flags {:#x}",
        b.isa,
        b.flags
    );
    let guest_count = || refcount(g as u64);
    check!(
        guest_count() == 2,
        "the guest block's count is {} with a wrapper holding it, want 2",
        guest_count()
    );
    let (rc, w2, owned2) = to_native(gg, c"");
    check!(
        rc == OK && w2 == w && owned2 == w,
        "the same live heap block gave {w2:#x} after {w:#x}"
    );
    check!(
        refcount(w) == 2,
        "a second lookup left the wrapper's count at {}, want 2",
        refcount(w)
    );
    check!(
        call_native(w, 11) == 111,
        "native code calling the heap wrapper got {}",
        call_native(w, 11)
    );
    block_release(owned2);
    block_release(owned);
    check!(
        guest_count() == 1,
        "with its wrapper released the guest block's count is {}, want 1",
        guest_count()
    );

    let (rc, w3, owned3) = to_native(gg, c"");
    check!(
        rc == OK && w3 != 0 && owned3 == w3 && guest_count() == 2,
        "a new wrapper holds count {}",
        guest_count()
    );
    check!(
        call_native(w3, 1) == 101,
        "the second heap wrapper answered {}",
        call_native(w3, 1)
    );

    let (rc, adopted) = result_to_guest(w3);
    check!(
        rc == OK && adopted == gg,
        "an adopted wrapper result became {adopted:#x}, want the guest block"
    );
    check!(
        guest_count() == 2,
        "adopting the wrapper's reference left the guest block at {}",
        guest_count()
    );
    // SAFETY: the two references held.
    unsafe {
        _Block_release(g.cast());
        _Block_release(g.cast());
    }
}

fn test_guest_stack() {
    let sig = put_string(0x080, c"i12@?0i8");
    let desc = put_desc(0x100, 40, true, sig);
    let s = guest_blk(0x080, stack_isa(), F_COPY_DISP | F_SIGNATURE, desc, 30);
    let (copies, disposes) = (counter(OFF_COPIES), counter(OFF_DISPOSES));
    let release = |g: u64| {
        // SAFETY: a heap copy of a guest block.
        unsafe { _Block_release(g2h(g).cast_const()) }
    };
    let flags_at = |g: u64| blk(g).flags;

    let c = block_copy_guest(s);
    check!(c != 0 && c != s, "copying a guest stack block gave {c:#x}");
    if c == 0 {
        return;
    }
    let cb = blk(c);
    let sigs = F_COPY_DISP | F_SIGNATURE;
    check!(
        cb.isa == malloc_isa()
            && cb.flags & F_NEEDS_FREE != 0
            && (cb.flags & F_REFCOUNT) / 2 == 1
            && cb.flags & sigs == sigs,
        "the copy has isa {:#x} flags {:#x}",
        cb.isa,
        cb.flags
    );
    check!(
        cb.word == 30 && cb.invoke == guest() + OFF_INVOKE,
        "the copy captured {}",
        cb.word
    );
    check!(
        counter(OFF_COPIES) == copies + 1,
        "the guest copy helper ran {} times",
        counter(OFF_COPIES) - copies
    );
    let sd = |i: usize| {
        // SAFETY: the shadow descriptor's words.
        unsafe { *(cb.desc as *const u64).add(i) }
    };
    check!(
        cb.desc != desc && sd(1) == 40 && sd(4) == sig,
        "the copy's descriptor is not a shadow of the guest's"
    );
    check!(
        slot_bound(sd(2), guest() + OFF_COPY),
        "the shadow's copy word is not bound to the guest's copy helper"
    );
    check!(
        slot_bound(sd(3), guest() + OFF_DISPOSE),
        "the shadow's dispose word is not bound to the guest's dispose"
    );
    let c2 = block_copy_guest(s);
    check!(
        c2 != 0 && blk(c2).desc == cb.desc,
        "a second copy got a second shadow descriptor"
    );
    check!(
        block_copy_guest(c) == c && (flags_at(c) & F_REFCOUNT) / 2 == 2,
        "copying the heap copy did not share it"
    );

    release(c);
    check!(
        counter(OFF_DISPOSES) == disposes,
        "a release that left a reference ran the dispose helper"
    );
    release(c);
    check!(
        counter(OFF_DISPOSES) == disposes + 1,
        "the last release ran dispose {}",
        counter(OFF_DISPOSES) - disposes
    );
    release(c2);

    let (copies, disposes) = (counter(OFF_COPIES), counter(OFF_DISPOSES));
    let (rc, w, owned) = to_native(s, c"");
    check!(
        rc == OK && w != 0 && owned == w,
        "a guest stack block gave wrapper {w:#x}"
    );
    let inner = wrapper_of(w);
    check!(
        inner.is_some_and(|i| i != s && blk(i).word == 30),
        "the stack block's wrapper does not hold a heap copy"
    );
    check!(
        counter(OFF_COPIES) == copies + 1,
        "wrapping ran the copy helper {} times",
        counter(OFF_COPIES) - copies
    );
    check!(
        call_native(w, 12) == 42,
        "native code calling the stack block's wrapper got {}",
        call_native(w, 12)
    );
    block_release(owned);
    check!(
        counter(OFF_DISPOSES) == disposes + 1,
        "releasing the wrapper ran dispose {}",
        counter(OFF_DISPOSES) - disposes
    );
}

fn test_unsigned() {
    let desc = put_desc(0x180, 40, false, 0);
    let g = guest_blk(0x100, global_isa(), F_GLOBAL, desc, 8);
    let (rc, w, _) = to_native(g, c"i(i)");
    check!(
        rc == OK && w != 0,
        "a guest block with no signature and a declared one was not wrapped"
    );
    if w != 0 {
        check!(
            call_native(w, 7) == 15,
            "the declared signature's wrapper answered {}",
            call_native(w, 7)
        );
    }
    let d = guest_blk(0x140, global_isa(), F_GLOBAL, desc, 8);
    let (rc, dw, _) = to_native(d, c"");
    check!(
        rc == OK && dw != 0,
        "a guest block with no signature at all was not wrapped"
    );
    if dw == 0 {
        return;
    }
    let mut fds = [0; 2];
    let mut err = [0u8; 1024];
    let mut status = 0;
    // SAFETY: the child calls the wrapper with its stderr in a pipe, and exits.
    let n = unsafe {
        assert_eq!(libc::pipe(fds.as_mut_ptr()), 0);
        libc::fflush(core::ptr::null_mut());
        let pid = libc::fork();
        if pid == 0 {
            libc::close(fds[0]);
            libc::dup2(fds[1], 2);
            call_native(dw, 1);
            libc::_exit(0);
        }
        libc::close(fds[1]);
        let n = libc::read(fds[0], err.as_mut_ptr().cast(), err.len());
        libc::close(fds[0]);
        libc::waitpid(pid, &mut status, 0);
        n.max(0) as usize
    };
    let text = String::from_utf8_lossy(&err[..n]);
    check!(
        libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 72 && text.contains("it has no signature"),
        "calling a wrapper of a block with no signature: status {status:#x}, stderr {text}"
    );
}

fn test_native_views() {
    let trampoline = vdylib_trampoline(VDYLIB_TRAMP_BLOCK_INVOKE);
    let on_stack = literal(stack_isa(), 0, mul_capture, 7);
    // SAFETY: a stack block literal.
    let heap = unsafe { _Block_copy((&raw const on_stack).cast()) };
    let n = heap as u64;
    let (rc, v, owned) = to_guest(n, c"");
    check!(
        rc == OK && v != 0 && owned == v,
        "a native heap block gave view {v:#x} owned {owned:#x}"
    );
    if v == 0 {
        return;
    }
    let vb = blk(v);
    check!(
        vb.invoke == trampoline && vb.word == n && vb.flags & F_NEEDS_FREE != 0 && (vb.flags & F_REFCOUNT) / 2 == 1,
        "the view has invoke {:#x} word {:#x} flags {:#x}",
        vb.invoke,
        vb.word,
        vb.flags
    );
    check!(
        refcount(n) == 2,
        "the native block's count is {} with a view holding it",
        refcount(n)
    );
    let (rc, v2, owned2) = to_guest(n, c"");
    check!(
        rc == OK && v2 == v && owned2 == v,
        "the same live native block gave view {v2:#x} after {v:#x}"
    );
    let mut inner = 0;
    // SAFETY: a view and a writable local.
    let named = unsafe { block_guest_view(v, &mut inner) };
    check!(named != 0 && inner == n, "the view does not name its native block");
    let (rc, back, owned_back) = to_native(v, c"");
    check!(
        rc == OK && back == n && owned_back == 0,
        "the view handed back to native code became {back:#x}"
    );
    check!(
        call_guest(v, 6) == 42,
        "guest code calling the view got {}, want 6 * 7",
        call_guest(v, 6)
    );
    block_release(owned2);
    block_release(owned);
    check!(
        refcount(n) == 1,
        "with its view released the native block's count is {}",
        refcount(n)
    );

    // SAFETY: a heap block.
    unsafe { _Block_copy(heap) };
    let (rc, adopted) = result_to_guest(n);
    check!(
        rc == OK && adopted != 0,
        "an adopted native result was not given a view"
    );
    check!(
        refcount(n) == 2,
        "adopting moved the native count to {}, want the result's own 2",
        refcount(n)
    );
    block_release(adopted);
    check!(
        refcount(n) == 1,
        "releasing the adopted view left the native block at {}",
        refcount(n)
    );
    // SAFETY: the last reference.
    unsafe { _Block_release(heap) };

    let global = literal(global_isa(), F_GLOBAL, add_capture, 1);
    let g = &raw const global as u64;
    let (rc, gv, owned) = to_guest(g, c"");
    check!(
        rc == OK && gv != 0 && owned == 0,
        "a native global block gave view {gv:#x} owned {owned:#x}"
    );
    let (rc, gv2, _) = to_guest(g, c"");
    check!(rc == OK && gv2 == gv, "a native global block gave a second view");
    if gv != 0 {
        let answer = call_guest(gv, 41);
        check!(
            blk(gv).flags & F_GLOBAL != 0 && answer == 42,
            "the global view is not global or answered {answer}"
        );
    }

    let stack = literal(stack_isa(), 0, add_capture, 3);
    let s = &raw const stack as u64;
    let (rc, sv, owned) = to_guest(s, c"");
    check!(
        rc == OK && sv != 0 && owned == sv,
        "a native stack block gave view {sv:#x}"
    );
    if sv != 0 {
        check!(blk(sv).word != s, "a native stack block's view holds the stack block");
        check!(
            call_guest(sv, 4) == 7,
            "guest code calling the stack block's view got {}",
            call_guest(sv, 4)
        );
        block_release(owned);
    }
}

fn prime_cpu(cpu: &mut Cpu, rdi: u64, rsi: u64, rdx: u64) {
    let rsp = guest() + OFF_STACK;
    ocerz_st(rsp, 8, RET_ADDR);
    cpu.gpr[RSP as usize] = rsp;
    cpu.gpr[RDI as usize] = rdi;
    cpu.gpr[RSI as usize] = rsi;
    cpu.gpr[RDX as usize] = rdx;
}

fn test_specials() {
    // SAFETY: a CPU of zeros, as the C harness's memset.
    let mut cpu: Box<Cpu> = unsafe { Box::new_zeroed().assume_init() };
    cpu.vm = vm().cast();
    let assign = |cpu: &mut Cpu| {
        // SAFETY: the harness VM and this CPU.
        unsafe { block_special_object_assign(vm(), cpu) }
    };
    let sig = put_string(0x0c0, c"i12@?0i8");
    let desc = put_desc(0x200, 40, true, sig);
    let s = guest_blk(0x180, stack_isa(), F_COPY_DISP | F_SIGNATURE, desc, 9);
    let copies = counter(OFF_COPIES);

    prime_cpu(&mut cpu, s, 0, 0);
    // SAFETY: the harness VM and this CPU.
    let rc = unsafe { block_special_copy(vm(), &mut *cpu) };
    let c = cpu.gpr[RAX as usize];
    check!(
        rc == STEP_OK as i32
            && c != 0
            && c != s
            && cpu.rip == RET_ADDR
            && cpu.gpr[RSP as usize] == guest() + OFF_STACK + 8,
        "_Block_copy of a guest stack block: rc {rc} rax {c:#x} rip {:#x}",
        cpu.rip
    );
    check!(
        counter(OFF_COPIES) == copies + 1 && c != 0 && blk(c).word == 9,
        "_Block_copy did not run the copy helper"
    );
    let release = |g: u64| {
        // SAFETY: a heap copy.
        unsafe { _Block_release(g2h(g).cast_const()) }
    };
    if c != 0 {
        release(c);
    }

    let dst = guest() + OFF_BLOCKS + 0x800;
    ocerz_st(dst, 8, 0);
    prime_cpu(&mut cpu, dst, s, 7);
    let rc = assign(&mut cpu);
    let f = ld(dst, 8);
    check!(
        rc == STEP_OK as i32 && f != 0 && f != s && blk(f).isa == malloc_isa() && cpu.rip == RET_ADDR,
        "_Block_object_assign of a block field stored {f:#x}"
    );
    if f != 0 {
        release(f);
    }

    let dispose = |g: u64| {
        // SAFETY: a __block variable.
        unsafe { _Block_object_dispose(g2h(g).cast_const(), 8) }
    };
    let byref = guest() + OFF_BLOCKS + 0x900;
    let br = words(byref);
    br.copy_from_slice(&[
        0,
        byref,
        F_COPY_DISP as u64 | 48 << 32,
        guest() + OFF_KEEP,
        guest() + OFF_DESTROY,
        0x1234,
    ]);
    let (keeps, destroys) = (counter(OFF_KEEPS), counter(OFF_DESTROYS));
    prime_cpu(&mut cpu, dst, byref, 8);
    assign(&mut cpu);
    let h = ld(dst, 8);
    let forwarded = if h != 0 { ld(h + 8, 8) } else { 0 };
    check!(
        h != 0 && h != byref && ld(byref + 8, 8) == h && forwarded == h,
        "moving a __block variable left forwarding {:#x} and the copy's {forwarded:#x}",
        ld(byref + 8, 8)
    );
    if h == 0 {
        return;
    }
    let hw = |i: usize| words(h)[i];
    let flags = || hw(2) as i32;
    check!(
        flags() & F_REFCOUNT == 4 && flags() & F_NEEDS_FREE != 0,
        "the heap __block variable has flags {:#x}, want NEEDS_FREE and a count of 2",
        flags()
    );
    check!(
        hw(5) == 0x1234 && counter(OFF_KEEPS) == keeps + 1,
        "keep ran {}",
        counter(OFF_KEEPS) - keeps
    );
    check!(
        slot_bound(hw(3), guest() + OFF_KEEP) && slot_bound(hw(4), guest() + OFF_DESTROY),
        "the heap __block variable's helpers are not slots bound to the guest's"
    );
    ocerz_st(dst, 8, 0);
    prime_cpu(&mut cpu, dst, byref, 8);
    assign(&mut cpu);
    check!(
        ld(dst, 8) == h && flags() & F_REFCOUNT == 6,
        "a second assign gave {:#x} flags {:#x}",
        ld(dst, 8),
        flags()
    );
    dispose(byref);
    dispose(byref);
    check!(counter(OFF_DESTROYS) == destroys, "destroy ran before the last dispose");
    dispose(byref);
    check!(
        counter(OFF_DESTROYS) == destroys + 1,
        "the last dispose ran destroy {}",
        counter(OFF_DESTROYS) - destroys
    );

    let plain = guest() + OFF_BLOCKS + 0xa00;
    for (i, v) in [0, plain, 32 << 32, 0x5678].into_iter().enumerate() {
        ocerz_st(plain + 8 * i as u64, 8, v);
    }
    prime_cpu(&mut cpu, dst, plain, 8);
    assign(&mut cpu);
    let ph = ld(dst, 8);
    check!(
        ph != 0 && ph != plain && ld(plain + 8, 8) == ph && ld(ph + 24, 8) == 0x5678,
        "a __block variable with no helpers was not copied by the native function"
    );
    dispose(plain);
    dispose(plain);
}

fn main() {
    common::require_no_arm_exec();
    assert_eq!(
        ocerz::mem::mem_init_identity(ARENA),
        ocerz::types::OK,
        "identity mem init"
    );
    let at = ocerz::mem::ocerz_map_anywhere(GUEST_SPAN, libc::PROT_READ | libc::PROT_WRITE);
    assert_ne!(at, 0, "guest page alloc failed");
    GUEST.store(at, Relaxed);
    common::put_guest(at, &GUEST_CODE);
    let mut vm_box = common::new_vm();
    vm_box.jit_enabled = 0;
    vm_box.jit_plain_mem.store(1, Relaxed);
    VM.store(Box::into_raw(vm_box), Relaxed);

    test_notation();
    test_trampoline();
    std::thread::spawn(|| {
        // SAFETY: the harness VM.
        let cpu = unsafe { ocerz::vm::thread_attach(vm()) };
        check!(
            !cpu.is_null(),
            "attaching a created thread to the test's VM returned null"
        );
        if cpu.is_null() {
            return;
        }
        test_passthrough();
        test_guest_global();
        test_guest_heap();
        test_guest_stack();
        test_unsigned();
        test_native_views();
        test_specials();
        ocerz::vm::thread_detach();
    })
    .join()
    .unwrap();
    common::report("blocks");
}
