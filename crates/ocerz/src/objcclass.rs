//! Objective-C classes, categories and protocols an x86 guest defines, made the
//! host's native arm64 runtime's own.
//!
//! In native mode no x86 libobjc exists, so nothing reads a guest image's class
//! lists the way the translated runtime does in cache mode.  A class the guest
//! compiled is a class_t in the guest's __DATA, and every reference the guest
//! holds to it - a class reference, a superclass reference for [super ...], a
//! GOT entry another guest image bound - is that class_t's address.  Native code
//! has to call the guest's methods too: NSSet asks a guest object for -hash, a
//! view asks for -drawRect:, the runtime itself sends +initialize and calls
//! .cxx_destruct.  ocerz_objcbridge_define_image makes each class, category and
//! protocol of one image known to the native runtime, after the loader has bound
//! the image's fixups and canonicalized its selectors and before any guest code
//! runs, and ocerz_objcbridge_run_loads calls the +load methods that definition
//! queued.
//!
//! ---- the class stays where the guest put it ----
//! objc_readClassPair realizes a compiler-emitted class pair in writable memory
//! without moving it: it answers the same pointer, registers the class by name,
//! realizes it against its superclass and slides its ivars.  So a guest class
//! keeps its address, and no class reference, superclass reference or bound
//! pointer is rewritten.  A probe in a plain arm64 process established the rest
//! before any of this was built.  The runtime realizes an untouched native
//! superclass itself.  A subclass of a class read this way works, super sends
//! included.  An NSView subclass whose ivar offset variable held 152 had it
//! slid to 536, arm64 NSView's size, and cacheDisplayInRect: called its
//! drawRect:.  Raw C function addresses as implementations need no pointer
//! authentication.  A duplicate name is not fatal: the runtime prints that the
//! class is implemented in both places, answers the new class, and keeps the
//! first for lookups by name, as it does for images dyld loads.  A class whose
//! superclass is a class_t the runtime has never seen is not refused either: the
//! call answers the class and the runtime aborts at realization with "Attempt to
//! use unknown class", which is why ocerz orders superclasses first and refuses
//! by name before the call.  class_t, class_ro_t, method_t, ivar_t, property_t,
//! category_t and protocol_t are laid out identically on x86_64 and arm64, both
//! being LP64, so the runtime reads the guest's structures as they are.
//!
//! Three words of the class_t and of its metaclass are written before the call.
//! The cache word becomes the native _objc_empty_cache, which the guest's import
//! already bound it to.  The word after it becomes zero: the x86 ABI calls it the
//! vtable and an older image binds _objc_empty_vtable there, while the arm64
//! runtime keeps its cache mask and flags in it.  And the data word, which on
//! disk points at the guest's class_ro_t, points at a copy of it on the host
//! heap whose method list and protocol list are replaced as below.  The guest's
//! own class_ro_t, in __objc_const, is never written.  The copy keeps the name,
//! flags, instance start and size, ivar list, ivar layouts and property list
//! exactly as the guest's, so the runtime reads ARC's ivarLayout and
//! weakIvarLayout as the compiler wrote them.  The runtime writes the low 32
//! bits of each ivar offset variable when it slides; an x86 compiler emits that
//! variable as 64 bits and reads all of them, and the upper half is zero on disk,
//! so the two agree.  A class whose layout is known when compiled, NSObject's
//! subclasses in one image, uses constant offsets instead, and NSObject is eight
//! bytes on both.
//!
//! ---- methods ----
//! Every method list, instance and class, is copied into an absolute list of
//! 24-byte entries on the host heap.  A relative list has to be copied anyway,
//! because its 32-bit offsets cannot reach a trampoline in ocerz's image, and a
//! relative list built by hand on the heap crashed the runtime's method scanner
//! at +initialize in the probe.  An entry's selector is sel_registerName of its
//! name, reached through the selector reference a relative entry names, already
//! canonical by then, or directly when the list says its selectors are direct.
//! A relative list of an image of the x86_64 shared cache (src/cacheguest.c)
//! says more: its selectors, and with flag 0x20000000 its type strings too, are
//! offsets from the one base the cache's Objective-C optimization header names,
//! @selector(🤯) in libobjc's __OBJC_RO, not from the entry, since a string
//! pooled there can lie gigabytes from an image in another subcache.
//! Its types are the guest's own string, so method_getTypeEncoding answers the
//! x86 encoding, and its implementation is a callback slot bound to the guest's
//! function under the notation ocerz_objc_method_notation converts those types
//! to.  That is ocerz_objc_notation, which reads c as b - an x86 BOOL is a
//! signed char, where arm64's bool is B, which it also reads as b - and q as l,
//! the way an LP64 compiler encodes long, and a method's first two arguments,
//! self and _cmd, must be pointers.  A slot is the same slot for the same
//! function and notation, so a getter shared by two lists is one address.
//!
//! A method whose types do not cross - a long double, a union, a bitfield, more
//! arguments than the ABI engine carries - does not keep its class out.  Its
//! implementation is one native function, the same for every such method, and
//! the class, selector, types, reason and guest function are recorded beside it;
//! called, it walks the receiver's classes for the record and stops with
//! OCERZ_BRIDGE_UNIMPL_EXIT naming the method and why.  A guest send of it needs
//! no crossing, and ocerz_objcbridge_dead_guest_imp hands objc_msgSend the guest
//! function: VLC's interface initializes its menu items with a vlc_value_t, a
//! union, by value.  A method the callback bank has no slot left for
//! is bound to it the same way, so a full bank is a named refusal when the method
//! is called and not before.  The records are an append-only list read without
//! a lock.
//!
//! ---- what is refused ----
//! A class is refused by name, and the process stopped, when its class_ro_t
//! already carries the flags only a running runtime sets; when its metaclass is
//! not a guest class marked as one; and when its superclass is a guest class
//! ocerz has not defined, including one in a chain of superclasses that comes
//! back to itself.  A class whose superclass is null without its class_ro_t
//! saying it is a root, which is what a weak-linked superclass the host lacks
//! leaves, is left out with a log line the way the native runtime leaves it
//! unrealized.  A root class is defined: the Swift runtime's own root,
//! Swift._SwiftObject, is one, and every Swift class descends from it.  Within an image the class
//! list is put in superclass order first: the classes are sorted by address and
//! each chain is walked to the first superclass outside the list, so a subclass
//! listed before its superclass waits for it.  A superclass in another guest
//! image is already defined, since the loader defines a dylib as it loads it and
//! loads dependencies first.
//!
//! ---- Swift classes ----
//! A Swift class is an Objective-C class with Swift metadata around it.  The
//! low bits of its data word say so, 2 for the stable ABI, and Swift's own
//! fields follow the class_t, among them its flags, instance size, type
//! descriptor and vtable.  The word just before the class_t is its value
//! witness table and the one before that its destroy function.  The guest's x86
//! libswiftCore reads and writes all of it (src/objcbridge.c says where that
//! library comes from), and the native runtime needs only the Objective-C part.
//! So a Swift class is defined like any other, and the data word that points at
//! the copy keeps the Swift bits, which the guest's runtime tests to tell a
//! Swift class from a pure Objective-C one and the native runtime to know it
//! has one.  Three things differ.
//!
//! A class whose class_ro_t has a Swift metadata initializer, flag 0x40, is
//! incomplete on disk.  The guest's runtime completes it on first use and then
//! registers it through _objc_realizeClassFromSwift, so it waits instead of
//! being defined at image load, and a subclass of a waiting class in the same
//! list waits with it; ocerz_objcbridge_prepare_class installs the pair when the
//! runtime's call arrives.  The copy of its class_ro_t has the flag cleared, so
//! the native runtime never calls the initializer, an x86 function, itself.
//! ocerz_objc_read_ro reads the initializer's address from the word after the
//! 72 bytes.
//!
//! The native runtime knows only classes it was told about, and the Swift
//! runtime reaches some without passing anything ocerz watches.  A generic
//! class the compiler specialized ahead of time, _ContiguousArrayStorage of one
//! element type for instance, is in no class list: its metadata accessor hands
//! it straight to objc_opt_self, and the native runtime stops with "Attempt to
//! use unknown class".  ocerz_objcbridge_ensure_object and
//! ocerz_objcbridge_ensure_class define such a class, superclasses first, the
//! first time a special or a send hands it, or an object of it, to the native
//! runtime (src/objcbridge.c).
//!
//! Two Swift runtimes share the process.  Native Foundation loads the native
//! libswiftCore and the guest brings its own, and both define the same
//! Objective-C classes: Swift._SwiftObject, the string, array, dictionary and
//! set storage, __SwiftValue and the __SwiftNativeNS*Base roots, 42 in all, and
//! libswiftDispatch's work item and fourteen of the Foundation overlay's besides.
//! Each pair has to stay two classes, because the Swift metadata around each is
//! its own runtime's, x86 code on one side and arm64 on the other.
//! objc_readClassPair registers the guest's copy, prints that the class is
//! implemented in both places, and keeps answering the native class for its
//! name.  That is right for native code and wrong for the guest.  The guest
//! runtime's swift_stdlib_connectNSBaseClasses looks up __SwiftNativeNSStringBase
//! and its five siblings and NSString and the other Foundation roots with
//! objc_lookUpClass, and moves each base from NSObject to under its root with
//! class_setSuperclass.  It moved the native bases instead, so a guest string
//! reached native Foundation as an NSObject with no
//! stringByReplacingOccurrencesOfString:withString:, and a guest array failed
//! NSArray's own type check.  So once objc_readClassPair has registered a guest
//! class from an image loaded out of a guest root, oc_note_twin asks the native
//! runtime for the class of that name, and when the answer is a native class it
//! records the pair, and the pair of metaclasses; the guest's objc_getClass,
//! objc_lookUpClass, objc_getRequiredClass, objc_getMetaClass and
//! NSClassFromString then answer the guest's class where the native runtime
//! answered its twin
//! (ocerz_objcbridge_guest_twin, src/objcbridge.c).  The name was just
//! registered, so the lookup cannot miss and never reaches the guest's getClass
//! hook while the definitions' lock is held, and the table has a lock of its
//! own, so a guest's lookup never waits for a class being defined.  The guest
//! runtime calls swift_stdlib_connectNSBaseClasses lazily from its own bridging
//! code, but the Foundation overlay is a Swift 5.0 build whose inlined array
//! bridging predates that call, and on a Mac other Swift code in the process
//! has always made it first.  So the +load runners call it once, as guest code,
//! as soon as the guest libswiftCore is loaded and the +load methods have run,
//! before any initializer.  Only a guest root's images get twins, because only
//! they stand in for system libraries.  An application's own class that shares
//! a system class's name is the duplicate natively: a native arm64 program
//! defining its own NSConcreteNotification gets Foundation's from
//! objc_getClass, objc_lookUpClass and NSClassFromString, and so does the
//! guest.  The "implemented in both" lines still print: renaming either copy
//! would change what class_getName answers.  What they warn of is now left
//! only where native code looks one of these classes up by name and is handed
//! a guest object of it, which does not match.
//!
//! The last difference is the end of an object's life.  Both runtimes keep a
//! Swift object's reference count in the same 64-bit header word, and the
//! native libobjc passes a Swift object's retains and releases to the native
//! swift_retain and swift_release.  That is right until a release reaches zero,
//! when the native runtime calls the class's destroy function, which is x86
//! code.  An autorelease pool drained natively ends there, and so does any
//! native holder of a guest Swift object letting go of the last reference.  The
//! call faults, since guest code is not executable to the host, and the fault
//! handler in src/vm.c asks ocerz_objcbridge_swift_destroy_fault whether the
//! fault is exactly this: a pc inside the guest reservation, and an object in
//! x20, the arm64 register Swift passes a destroy function its object in, whose
//! isa has that pc as its destroy word.  The three words are read with
//! mach_vm_read_overwrite, since a signal handler must not fault on a bad x20.
//! When they match, the handler resumes the thread in
//! ocerz_objcbridge_swift_destroy with the object and the function, as though
//! the native runtime had called that: it runs the guest function with the
//! object in R13, the x86-64 register for the same purpose, on the thread's
//! guest cpu, attaching one to a native thread the way a callback does, and
//! returns to the native runtime's return address.  Any other jump into guest
//! memory still stops with the bridge-fault report.  A guest's own objc_release
//! avoids the fault altogether: ocerz_objcbridge_guest_swift_object recognizes
//! a guest Swift object by a raw isa, the stable Swift bit in its data word, the
//! Swift-refcounting flag in its class flags, and a destroy function inside the
//! guest reservation, which separates the guest's classes from native Swift
//! ones a framework hands back, and src/objcbridge.c sends such a release to the
//! guest's swift_release.
//!
//! ---- categories ----
//! __objc_catlist and then __objc_catlist2 are applied in list order.  Each
//! instance method is class_replaceMethod on the class, which adds the method
//! when the class itself has none of that name, overriding a superclass's, and
//! replaces the implementation of the class's own when it has one; the last
//! category in the lists wins, as natively.  Class methods go to the metaclass
//! the same way, protocols through class_addProtocol, properties through
//! class_addProperty, and class properties to the metaclass when the image
//! info's flag says category_t carries them.  A property the class or a
//! superclass already declares keeps that declaration.  class_replaceProperty
//! would rewrite the declaration it finds, on whichever class in the chain it
//! finds it, and a native class's property list lies in the shared cache,
//! read-only: the Swift runtime an app bundles for systems before 10.14.4
//! declares count again on classes under NSArray, NSDictionary and NSSet, and
//! the NSObject protocol's properties again on NSNumber, NSDictionary and Core
//! Data's classes, and iGlance stopped with a bus error while that libswiftCore
//! loaded.  Natively the category's declaration would come first for
//! class_getProperty; here the one already there does, which differs at most
//! in the attribute string.  A category may be on a native class or on a
//! guest class defined earlier.  One whose class is null, as a category on a
//! missing weak-linked class is, is left out with a log line; one on a guest
//! class ocerz has not defined is refused by name.  The static linker already
//! merges a category into its class's own method lists when both are in one
//! image, so such a category arrives as the class's own methods.
//!
//! ---- protocols ----
//! A guest image carries its own protocol_t for every protocol it names,
//! NSObject and NSCopying included, and none of them is an object the native
//! runtime knows.  Each one in __objc_protolist, and each one a list or
//! reference names, is resolved once: objc_getProtocol by name when the host has
//! it, and otherwise objc_allocateProtocol, with the protocols it adopts
//! resolved and registered first - protocol_addProtocol refuses one still under
//! construction - its four method description lists added with the guest's
//! types, its instance and class properties, and objc_registerProtocol.  The
//! runtime has no call that sets a protocol's extended method types, the
//! encodings that spell out a block argument's own arguments and which
//! NSXPCInterface refuses a protocol without, so before the protocol is
//! registered the guest's array of them is copied, as host pointers, into the
//! word the runtime's own protocol_t keeps them in, at offset 72 when the
//! protocol's size says it has that word.  The runtime indexes that array by
//! position across the four method lists in the order they were added, which is
//! the order the compiler lays them down in.  Every
//! word of __objc_protorefs, which is what @protocol compiles to, is rewritten to
//! the native protocol, and a class's protocol list is copied with native
//! protocols in it.
//!
//! ---- +load ----
//! The runtime calls +load only for images dyld loaded, so ocerz queues them.
//! For each class __objc_nlclslist names, its guest superclasses are queued
//! first, each class once, with the +load of the class's own class_ro_t - never
//! a category's - and then each category __objc_nlcatlist names that has a
//! +load of its own.  ocerz_objcbridge_run_loads runs the queue in that order
//! inside one native autorelease pool, calling each guest implementation
//! directly as guest code on the current thread, the class in rdi and the load
//! selector in rsi, which is how the runtime calls one.  The loader runs it
//! once, after every load-time image is defined and before main, so a
//! dependency's +load methods run before its dependents'.  A +load stays in the
//! method lists as well, as natively.  +initialize needs nothing: the runtime
//! sends it lazily through the method list like any other message.
//!
//! ---- lifetime ----
//! An image, by header address, is defined once.  Nothing here is ever freed:
//! the copies are what the runtime reads for as long as the class exists, which
//! is the life of the process.  The tables are guarded by one mutex, which the
//! loader and the Swift paths above both take.  .cxx_construct and .cxx_destruct are ordinary methods;
//! the runtime calls them with the object as the only argument, so the slot hands
//! the guest whatever x1 held as _cmd, which neither reads.  An image a dlopen
//! loads is defined the same way, after all of its fixups have bound, and every
//! +load its definition queues is tagged with that image, so
//! ocerz_objcbridge_run_image_loads can run one image's +load methods just before
//! that image's initializers and leave any other image's queued, which is dyld's
//! order: every new image mapped into the runtime first, then each one's +load
//! and initializers, dependencies first.  A plug-in whose class subclasses a class
//! of the main executable finds it defined, because the main image was defined
//! before main ran.  OCERZ_OBJCLOG prints each class, category, protocol and method as it is
//! defined, each method that cannot cross, each +load as it runs, and each guest
//! class that has a native twin.

use crate::abi::AbiSig;
use crate::bridge::BridgeFrame;
use crate::cpu::{Cpu, RSP};
use crate::diag;
use crate::env_set;
use crate::mem::{g2h, h2g, ld, ocerz_st};
use crate::objcbridge::{
    OBJC_BAD_LIST, OBJC_CYCLE, OBJC_ENGINE, OBJC_LIBOBJC, OBJC_NOT_METHOD, OBJC_NULL, OBJC_OK, ObjcAttribute,
    ObjcCategory, ObjcClass, ObjcIvar, ObjcList, ObjcMethod, ObjcProperty, ObjcProtocol, ObjcRo,
};
use crate::types::{OK, diag_write};
use crate::util::{cs, cstr_bytes};
use crate::vm::Vm;
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, Ordering::*};
use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

const OC_RO_META: u32 = 0x1;
const OC_RO_ROOT: u32 = 0x2;
const OC_RO_SWIFT_INIT: u32 = 0x40;
const OC_RO_FUTURE: u32 = 0x4000_0000;
const OC_RO_REALIZED: u32 = 0x8000_0000;
const OC_FAST_SWIFT: u64 = 0x3;
const OC_SWIFT_STABLE: u64 = 0x2;
const OC_SWIFT_RC: u32 = 0x2;
const OC_FAST_DATA: u64 = 0x0000_7fff_ffff_fff8;
const OC_METHOD_FLAGS: u32 = 0xffff_0003;
const OC_METHOD_RELATIVE: u32 = 0x8000_0000;
const OC_METHOD_DIRECT_SEL: u32 = 0x4000_0000;
const OC_METHOD_CACHE_TYPES: u32 = 0x2000_0000;
const OC_IMAGE_CLASS_PROPERTIES: u32 = 0x40;
const OC_RO_BYTES: u64 = 72;
const OC_PROTOCOL_BASE: u32 = 72;
const OC_ATTRS_MAX: usize = 32;
const OC_LISTS_MAX: usize = 64;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A function or datum of the host libobjc, looked up once.
struct OcSym {
    name: &'static CStr,
    addr: AtomicPtr<c_void>,
}

macro_rules! syms {
    ($($id:ident = $name:literal;)+) => {
        $(static $id: OcSym = OcSym { name: $name, addr: AtomicPtr::new(core::ptr::null_mut()) };)+
    };
}

syms! {
    OC_READ_PAIR = c"objc_readClassPair";
    OC_EMPTY_CACHE = c"_objc_empty_cache";
    OC_SEL_REGISTER = c"sel_registerName";
    OC_SEL_NAME = c"sel_getName";
    OC_OBJECT_GETCLASS = c"object_getClass";
    OC_CLASS_NAME = c"class_getName";
    OC_SUPERCLASS = c"class_getSuperclass";
    OC_LOOKUP_CLASS = c"objc_lookUpClass";
    OC_IS_META = c"class_isMetaClass";
    OC_REPLACE_METHOD = c"class_replaceMethod";
    OC_ADD_PROTOCOL = c"class_addProtocol";
    OC_ADD_PROPERTY = c"class_addProperty";
    OC_GET_PROTOCOL = c"objc_getProtocol";
    OC_ALLOCATE_PROTOCOL = c"objc_allocateProtocol";
    OC_REGISTER_PROTOCOL = c"objc_registerProtocol";
    OC_PROTOCOL_ADD_PROTOCOL = c"protocol_addProtocol";
    OC_PROTOCOL_ADD_METHOD = c"protocol_addMethodDescription";
    OC_PROTOCOL_ADD_PROPERTY = c"protocol_addProperty";
    OC_POOL_PUSH = c"objc_autoreleasePoolPush";
    OC_POOL_POP = c"objc_autoreleasePoolPop";
    OC_HOOK_IMAGENAME = c"objc_setHook_getImageName";
}

fn oc_stop(msg: core::fmt::Arguments<'_>) -> ! {
    diag!("ocerz: bridge: {msg}\n");
    // SAFETY: the process stops.
    unsafe {
        libc::fflush(core::ptr::null_mut());
        libc::exit(crate::vdylib::BRIDGE_UNIMPL_EXIT as i32)
    }
}

macro_rules! stop {
    ($($arg:tt)*) => {
        oc_stop(format_args!($($arg)*))
    };
}

fn oc_need(s: &OcSym) -> *mut c_void {
    let mut a = s.addr.load(Acquire);
    if a.is_null() {
        // SAFETY: C strings.
        a = unsafe { crate::bridge::bridge_host_symbol(OBJC_LIBOBJC.as_ptr(), s.name.as_ptr()) };
        if a.is_null() {
            stop!(
                "the host {} has no {}, which defining a guest class needs",
                OBJC_LIBOBJC.to_string_lossy(),
                s.name.to_string_lossy()
            );
        }
        s.addr.store(a, Release);
    }
    a
}

/// The host function behind `$sym`, as the type given.
macro_rules! host {
    ($sym:expr, fn($($t:ty),*) $(-> $r:ty)?) => {
        core::mem::transmute::<*mut c_void, unsafe extern "C" fn($($t),*) $(-> $r)?>(oc_need(&$sym))
    };
}

fn oc_logging() -> bool {
    env_set!(c"OCERZ_OBJCLOG")
}

macro_rules! objclog {
    ($($arg:tt)*) => {
        if oc_logging() {
            diag!("ocerz: OBJCLOG[{}] {}", std::process::id(), format_args!($($arg)*));
        }
    };
}

/// # Safety
///
/// `name` a C string.
unsafe fn oc_sel(name: *const c_char) -> *mut c_void {
    // SAFETY: per the contract.
    unsafe { host!(OC_SEL_REGISTER, fn(*const c_char) -> *mut c_void)(name) }
}

/// # Safety
///
/// `sel` a selector.
unsafe fn oc_sel_name(sel: *mut c_void) -> std::borrow::Cow<'static, str> {
    // SAFETY: per the contract.
    unsafe { cs(host!(OC_SEL_NAME, fn(*mut c_void) -> *const c_char)(sel)) }
}

/// # Safety
///
/// `obj` an object.
unsafe fn oc_object_getclass(obj: *mut c_void) -> *mut c_void {
    // SAFETY: per the contract.
    unsafe { host!(OC_OBJECT_GETCLASS, fn(*mut c_void) -> *mut c_void)(obj) }
}

/// # Safety
///
/// `cls` a class.
unsafe fn oc_class_name(cls: *mut c_void) -> std::borrow::Cow<'static, str> {
    // SAFETY: per the contract.
    unsafe { cs(host!(OC_CLASS_NAME, fn(*mut c_void) -> *const c_char)(cls)) }
}

/// # Safety
///
/// `cls` a class.
unsafe fn oc_superclass(cls: *mut c_void) -> *mut c_void {
    // SAFETY: per the contract.
    unsafe { host!(OC_SUPERCLASS, fn(*mut c_void) -> *mut c_void)(cls) }
}

/// # Safety
///
/// `cls` a class.
unsafe fn oc_is_meta(cls: *mut c_void) -> bool {
    // SAFETY: per the contract.
    unsafe { host!(OC_IS_META, fn(*mut c_void) -> bool)(cls) }
}

fn sign(meta: bool) -> char {
    if meta { '+' } else { '-' }
}

fn oc_word(addr: u64) -> u64 {
    ld(addr, 8)
}

fn oc_u32(addr: u64) -> u32 {
    ld(addr, 4) as u32
}

fn oc_rel(addr: u64) -> u64 {
    ld(addr, 4) as u32 as i32 as i64 as u64
}

fn oc_str(addr: u64) -> *const c_char {
    if addr == 0 { core::ptr::null() } else { g2h(addr).cast() }
}

fn oc_is_guest(addr: u64) -> bool {
    // SAFETY: only the address is examined.
    addr != 0 && unsafe { crate::mem::host_in_guest_reservation(g2h(addr)) } != 0
}

// ---- the metadata of an image ----

fn read_class(addr: u64) -> Result<ObjcClass, u32> {
    if addr == 0 {
        return Err(OBJC_NULL);
    }
    let bits = oc_word(addr + 32);
    let c = ObjcClass {
        isa: oc_word(addr),
        superclass: oc_word(addr + 8),
        cache: oc_word(addr + 16),
        vtable: oc_word(addr + 24),
        ro: bits & OC_FAST_DATA,
        swift: (bits & OC_FAST_SWIFT) as u32,
    };
    if c.ro == 0 { Err(OBJC_NULL) } else { Ok(c) }
}

fn read_ro(addr: u64) -> Result<ObjcRo, u32> {
    if addr == 0 {
        return Err(OBJC_NULL);
    }
    let flags = oc_u32(addr);
    Ok(ObjcRo {
        flags,
        instance_start: oc_u32(addr + 4),
        instance_size: oc_u32(addr + 8),
        reserved: oc_u32(addr + 12),
        ivar_layout: oc_word(addr + 16),
        name: oc_word(addr + 24),
        base_methods: oc_word(addr + 32),
        base_protocols: oc_word(addr + 40),
        ivars: oc_word(addr + 48),
        weak_ivar_layout: oc_word(addr + 56),
        base_properties: oc_word(addr + 64),
        swift_initializer: if flags & OC_RO_SWIFT_INIT != 0 {
            oc_word(addr + OC_RO_BYTES)
        } else {
            0
        },
    })
}

/// A list's header; the second value is `OBJC_BAD_LIST` when its entries cannot be read.
fn read_list(addr: u64, flagmask: u32, minsize: u32) -> (ObjcList, u32) {
    let mut l = ObjcList {
        addr,
        entsize: 0,
        count: 0,
        flags: 0,
    };
    if addr == 0 {
        return (l, OBJC_OK);
    }
    let word = oc_u32(addr);
    l.flags = word & flagmask;
    l.entsize = word & !flagmask;
    l.count = oc_u32(addr + 4);
    let rc = if l.count != 0 && l.entsize < minsize {
        OBJC_BAD_LIST
    } else {
        OBJC_OK
    };
    (l, rc)
}

fn method_list(addr: u64) -> (ObjcList, u32) {
    let (l, rc) = read_list(addr, OC_METHOD_FLAGS, 12);
    if rc != OBJC_OK || l.count == 0 {
        return (l, rc);
    }
    let fits = if l.flags & OC_METHOD_RELATIVE != 0 {
        l.entsize == 12
    } else {
        l.entsize >= 24
    };
    (l, if fits { OBJC_OK } else { OBJC_BAD_LIST })
}

fn entry(list: &ObjcList, index: u32) -> u64 {
    list.addr + 8 + u64::from(index) * u64::from(list.entsize)
}

fn method_at(list: &ObjcList, index: u32) -> ObjcMethod {
    let e = entry(list, index);
    if list.flags & OC_METHOD_RELATIVE == 0 {
        return ObjcMethod {
            name: oc_word(e),
            types: oc_word(e + 8),
            imp: oc_word(e + 16),
        };
    }
    let r = e.wrapping_add(oc_rel(e));
    let cache_base = crate::cacheguest::cacheguest_selector_base(e);
    let direct = list.flags & OC_METHOD_DIRECT_SEL != 0;
    let name = if cache_base != 0 && direct {
        cache_base.wrapping_add(oc_rel(e))
    } else if direct {
        r
    } else {
        oc_word(r)
    };
    let types = if cache_base != 0 && list.flags & OC_METHOD_CACHE_TYPES != 0 {
        cache_base.wrapping_add(oc_rel(e + 4))
    } else {
        (e + 4).wrapping_add(oc_rel(e + 4))
    };
    let imp = oc_rel(e + 8);
    ObjcMethod {
        name,
        types,
        imp: if imp != 0 { (e + 8).wrapping_add(imp) } else { 0 },
    }
}

fn property_at(list: &ObjcList, index: u32) -> ObjcProperty {
    let e = entry(list, index);
    ObjcProperty {
        name: oc_word(e),
        attributes: oc_word(e + 8),
    }
}

fn read_category(addr: u64, class_properties: bool) -> Result<ObjcCategory, u32> {
    if addr == 0 {
        return Err(OBJC_NULL);
    }
    Ok(ObjcCategory {
        name: oc_word(addr),
        cls: oc_word(addr + 8),
        instance_methods: oc_word(addr + 16),
        class_methods: oc_word(addr + 24),
        protocols: oc_word(addr + 32),
        instance_properties: oc_word(addr + 40),
        class_properties: if class_properties { oc_word(addr + 48) } else { 0 },
    })
}

fn read_protocol(addr: u64) -> (ObjcProtocol, u32) {
    let mut p = ObjcProtocol::default();
    if addr == 0 {
        return (p, OBJC_NULL);
    }
    p.name = oc_word(addr + 8);
    p.protocols = oc_word(addr + 16);
    p.instance_methods = oc_word(addr + 24);
    p.class_methods = oc_word(addr + 32);
    p.optional_instance_methods = oc_word(addr + 40);
    p.optional_class_methods = oc_word(addr + 48);
    p.instance_properties = oc_word(addr + 56);
    p.size = oc_u32(addr + 64);
    p.flags = oc_u32(addr + 68);
    if p.size >= OC_PROTOCOL_BASE + 8 {
        p.extended_types = oc_word(addr + 72);
    }
    if p.size >= OC_PROTOCOL_BASE + 16 {
        p.demangled_name = oc_word(addr + 80);
    }
    if p.size >= OC_PROTOCOL_BASE + 24 {
        p.class_properties = oc_word(addr + 88);
    }
    let rc = if p.name == 0 { OBJC_NULL } else { OBJC_OK };
    (p, rc)
}

/// Stores a result through `out`, zeroed on failure.
///
/// # Safety
///
/// `out` writable.
unsafe fn store<T: Default>(out: *mut T, r: Result<T, u32>) -> i32 {
    let (v, rc) = match r {
        Ok(v) => (v, OBJC_OK),
        Err(rc) => (T::default(), rc),
    };
    // SAFETY: per the contract.
    unsafe { out.write(v) };
    rc as i32
}

/// Port of C `ocerz_objc_read_class` (src/objcclass.c).
///
/// # Safety
///
/// `out` writable.
pub unsafe fn objc_read_class(addr: u64, out: *mut ObjcClass) -> i32 {
    // SAFETY: per the contract.
    unsafe { store(out, read_class(addr)) }
}

/// Port of C `ocerz_objc_read_ro` (src/objcclass.c).
///
/// # Safety
///
/// `out` writable.
pub unsafe fn objc_read_ro(addr: u64, out: *mut ObjcRo) -> i32 {
    // SAFETY: per the contract.
    unsafe { store(out, read_ro(addr)) }
}

/// Port of C `ocerz_objc_method_list` (src/objcclass.c).
///
/// # Safety
///
/// `out` writable.
pub unsafe fn objc_method_list(addr: u64, out: *mut ObjcList) -> i32 {
    let (l, rc) = method_list(addr);
    // SAFETY: per the contract.
    unsafe { out.write(l) };
    rc as i32
}

/// # Safety
///
/// `list` readable, `out` writable.
unsafe fn list_at<T: Default>(list: *const ObjcList, index: u32, out: *mut T, read: fn(&ObjcList, u32) -> T) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let list = &*list;
        if list.addr == 0 || index >= list.count {
            store(out, Err(OBJC_BAD_LIST))
        } else {
            store(out, Ok(read(list, index)))
        }
    }
}

/// Port of C `ocerz_objc_method_at` (src/objcclass.c).
///
/// # Safety
///
/// `list` readable, `out` writable.
pub unsafe fn objc_method_at(list: *const ObjcList, index: u32, out: *mut ObjcMethod) -> i32 {
    // SAFETY: per the contract.
    unsafe { list_at(list, index, out, method_at) }
}

/// Port of C `ocerz_objc_ivar_list` (src/objcclass.c).
///
/// # Safety
///
/// `out` writable.
pub unsafe fn objc_ivar_list(addr: u64, out: *mut ObjcList) -> i32 {
    let (l, rc) = read_list(addr, 0, 32);
    // SAFETY: per the contract.
    unsafe { out.write(l) };
    rc as i32
}

/// Port of C `ocerz_objc_ivar_at` (src/objcclass.c).
///
/// # Safety
///
/// `list` readable, `out` writable.
pub unsafe fn objc_ivar_at(list: *const ObjcList, index: u32, out: *mut ObjcIvar) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        list_at(list, index, out, |l, i| {
            let e = entry(l, i);
            ObjcIvar {
                offset: oc_word(e),
                name: oc_word(e + 8),
                type_: oc_word(e + 16),
                alignment: oc_u32(e + 24),
                size: oc_u32(e + 28),
            }
        })
    }
}

/// Port of C `ocerz_objc_property_list` (src/objcclass.c).
///
/// # Safety
///
/// `out` writable.
pub unsafe fn objc_property_list(addr: u64, out: *mut ObjcList) -> i32 {
    let (l, rc) = read_list(addr, 0, 16);
    // SAFETY: per the contract.
    unsafe { out.write(l) };
    rc as i32
}

/// Port of C `ocerz_objc_property_at` (src/objcclass.c).
///
/// # Safety
///
/// `list` readable, `out` writable.
pub unsafe fn objc_property_at(list: *const ObjcList, index: u32, out: *mut ObjcProperty) -> i32 {
    // SAFETY: per the contract.
    unsafe { list_at(list, index, out, property_at) }
}

/// Port of C `ocerz_objc_protocol_count` (src/objcclass.c).
pub fn objc_protocol_count(list: u64) -> u64 {
    if list != 0 { oc_word(list) } else { 0 }
}

/// Port of C `ocerz_objc_protocol_ref` (src/objcclass.c).
pub fn objc_protocol_ref(list: u64, index: u64) -> u64 {
    oc_word(list + 8 + 8 * index)
}

/// Port of C `ocerz_objc_read_category` (src/objcclass.c).
///
/// # Safety
///
/// `out` writable.
pub unsafe fn objc_read_category(addr: u64, class_properties: i32, out: *mut ObjcCategory) -> i32 {
    // SAFETY: per the contract.
    unsafe { store(out, read_category(addr, class_properties != 0)) }
}

/// Port of C `ocerz_objc_read_protocol` (src/objcclass.c).
///
/// # Safety
///
/// `out` writable.
pub unsafe fn objc_read_protocol(addr: u64, out: *mut ObjcProtocol) -> i32 {
    let (p, rc) = read_protocol(addr);
    // SAFETY: per the contract.
    unsafe { out.write(p) };
    rc as i32
}

/// Port of C `ocerz_objc_method_notation` (src/objcclass.c).
///
/// # Safety
///
/// `types` null or a C string, `out` writable for `outlen` bytes.
pub unsafe fn objc_method_notation(types: *const c_char, out: *mut c_char, outlen: usize) -> i32 {
    let mut nargs = 0;
    // SAFETY: per the contract.
    unsafe {
        let rc = crate::objcbridge::objc_notation(
            types,
            out,
            outlen,
            &raw mut nargs,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        );
        if rc != OBJC_OK as i32 {
            return rc;
        }
        let mut sig = AbiSig::default();
        if crate::abi::abi_parse(out, &raw mut sig) != OK {
            return OBJC_ENGINE as i32;
        }
        if sig.nargs < 2 || sig.arg[0] as u8 != b'p' || sig.arg[1] as u8 != b'p' {
            return OBJC_NOT_METHOD as i32;
        }
    }
    OBJC_OK as i32
}

/// Splits a property attribute string into `storage` as name and value strings: their offsets, `None` when there are
/// more than `max` or they do not fit.
fn property_attributes(attrs: &[u8], max: usize, storage: &mut Vec<u8>, room: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < attrs.len() {
        while attrs.get(i) == Some(&b',') {
            i += 1;
        }
        if i >= attrs.len() {
            break;
        }
        if out.len() >= max {
            return None;
        }
        let value = &attrs[i + 1..];
        let vlen = value.iter().position(|&c| c == b',').unwrap_or(value.len());
        if storage.len() + 2 + vlen + 1 > room {
            return None;
        }
        let name_at = storage.len();
        storage.extend_from_slice(&[attrs[i], 0]);
        let value_at = storage.len();
        storage.extend_from_slice(&value[..vlen]);
        storage.push(0);
        out.push((name_at, value_at));
        i += 1 + vlen;
    }
    Some(out)
}

/// Port of C `ocerz_objc_property_attributes` (src/objcclass.c).
///
/// # Safety
///
/// `attrs` null or a C string, `out` writable for `max` entries, `storage` for `storagelen` bytes.
pub unsafe fn objc_property_attributes(
    attrs: *const c_char,
    out: *mut ObjcAttribute,
    max: i32,
    storage: *mut c_char,
    storagelen: usize,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let text = if attrs.is_null() { &[][..] } else { cstr_bytes(attrs) };
        let mut made = Vec::new();
        let Some(found) = property_attributes(text, max.max(0) as usize, &mut made, storagelen) else {
            return -1;
        };
        core::ptr::copy_nonoverlapping(made.as_ptr().cast(), storage, made.len());
        for (k, &(name, value)) in found.iter().enumerate() {
            out.add(k).write(ObjcAttribute {
                name: storage.add(name),
                value: storage.add(value),
            });
        }
        found.len() as i32
    }
}

/// The order that defines every class after its superclass; `Err` is a class of a cycle.
fn class_order(classes: &[u64], supers: &[u64]) -> Result<Vec<usize>, usize> {
    let n = classes.len();
    let mut sorted: Vec<(u64, usize)> = classes.iter().copied().zip(0..).collect();
    sorted.sort_unstable();
    let find = |cls: u64| {
        let at = sorted.partition_point(|&(c, _)| c < cls);
        sorted.get(at).filter(|&&(c, _)| c == cls).map(|&(_, i)| i)
    };
    let mut state = vec![0u8; n];
    let mut stack = Vec::new();
    let mut order = Vec::with_capacity(n);
    for i in 0..n {
        if state[i] != 0 {
            continue;
        }
        let mut k = Some(i);
        while let Some(j) = k.filter(|&j| state[j] == 0) {
            state[j] = 1;
            stack.push(j);
            k = if supers[j] != 0 { find(supers[j]) } else { None };
        }
        if let Some(j) = k.filter(|&j| state[j] == 1) {
            return Err(j);
        }
        while let Some(j) = stack.pop() {
            state[j] = 2;
            order.push(j);
        }
    }
    Ok(order)
}

/// Port of C `ocerz_objc_class_order` (src/objcclass.c).
///
/// # Safety
///
/// `classes`, `supers` and `order` of `n` entries, `culprit` null or writable.
pub unsafe fn objc_class_order(
    classes: *const u64,
    supers: *const u64,
    n: i32,
    order: *mut i32,
    culprit: *mut i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if !culprit.is_null() {
            *culprit = -1;
        }
        if n <= 0 {
            return OBJC_OK as i32;
        }
        let classes = core::slice::from_raw_parts(classes, n as usize);
        let supers = core::slice::from_raw_parts(supers, n as usize);
        match class_order(classes, supers) {
            Ok(found) => {
                for (k, i) in found.into_iter().enumerate() {
                    *order.add(k) = i as i32;
                }
                OBJC_OK as i32
            }
            Err(k) => {
                if !culprit.is_null() {
                    *culprit = k as i32;
                }
                OBJC_CYCLE as i32
            }
        }
    }
}

// ---- what has been defined ----

struct OcDefined {
    load: u64,
    scheduled: bool,
}

struct OcLoad {
    cls: u64,
    imp: u64,
    image: u64,
    category: bool,
}

/// Why a method's native implementation is the dead one.
struct OcDead {
    cls: usize,
    sel: usize,
    types: usize,
    imp: u64,
    why: String,
}

#[derive(Default)]
struct OcState {
    images: HashSet<u64>,
    swift_only: HashSet<u64>,
    classes: HashMap<u64, OcDefined>,
    protocols: HashMap<u64, u64>,
    skipped: HashSet<u64>,
    deferred: HashSet<u64>,
    loads: Vec<OcLoad>,
    defining: u64,
}

static G_OC: LazyLock<Mutex<OcState>> = LazyLock::new(Default::default);
static G_OC_DEAD: Mutex<Vec<OcDead>> = Mutex::new(Vec::new());
/// Native class to the guest class of the same name.
static G_OC_TWINS: LazyLock<Mutex<HashMap<u64, u64>>> = LazyLock::new(Default::default);
static G_OC_TWIN_COUNT: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_objcbridge_is_defined` (src/objcclass.c).
pub fn objcbridge_is_defined(cls: u64) -> i32 {
    i32::from(lock(&G_OC).classes.contains_key(&cls))
}

/// The newest burial of `sel` in `cls` itself.
fn oc_dead_of(dead: &[OcDead], cls: *mut c_void, sel: *mut c_void) -> Option<&OcDead> {
    dead.iter()
        .rev()
        .find(|d| d.cls == cls as usize && d.sel == sel as usize)
}

unsafe extern "C" fn oc_dead_imp(this: *mut c_void, cmd: *mut c_void) {
    // SAFETY: the runtime calls it as a method of `this`.
    unsafe {
        let start = if this.is_null() { this } else { oc_object_getclass(this) };
        let mut c = start;
        while !c.is_null() {
            if let Some(d) = oc_dead_of(&lock(&G_OC_DEAD), c, cmd) {
                stop!(
                    "{}[{} {}] is guest code native code cannot call: its type encoding {} has {}",
                    sign(oc_is_meta(c)),
                    oc_class_name(c),
                    oc_sel_name(cmd),
                    if d.types == 0 {
                        "(none)".into()
                    } else {
                        cs(d.types as *const c_char)
                    },
                    d.why
                );
            }
            c = oc_superclass(c);
        }
        let on = if start.is_null() {
            String::new()
        } else {
            format!(" on a {}", oc_class_name(start))
        };
        stop!("a guest method native code cannot call was called{on}");
    }
}

fn oc_dead_address() -> *mut c_void {
    oc_dead_imp as *mut c_void
}

/// Port of C `ocerz_objcbridge_dead_imp` (src/objcclass.c).
///
/// # Safety
///
/// None beyond the call.
pub unsafe fn objcbridge_dead_imp() -> *mut c_void {
    oc_dead_address()
}

/// Port of C `ocerz_objcbridge_dead_guest_imp` (src/objcclass.c).
///
/// # Safety
///
/// `cls` null or a class.
pub unsafe fn objcbridge_dead_guest_imp(cls: *mut c_void, sel: *mut c_void) -> u64 {
    let mut c = cls;
    while !c.is_null() {
        if let Some(d) = oc_dead_of(&lock(&G_OC_DEAD), c, sel) {
            return d.imp;
        }
        // SAFETY: a class.
        c = unsafe { oc_superclass(c) };
    }
    0
}

/// A method being given an implementation.
struct OcMethodOf<'a> {
    cls: *mut c_void,
    clsname: &'a str,
    meta: bool,
    sel: *mut c_void,
    types: *const c_char,
}

/// # Safety
///
/// `m` names a selector.
unsafe fn oc_bury(m: &OcMethodOf, why: &str, imp: u64) -> *mut c_void {
    lock(&G_OC_DEAD).push(OcDead {
        cls: m.cls as usize,
        sel: m.sel as usize,
        types: m.types as usize,
        imp,
        why: why.into(),
    });
    // SAFETY: per the contract.
    unsafe {
        objclog!(
            "define {}[{} {}] {} has no crossing: {why}\n",
            sign(m.meta),
            m.clsname,
            oc_sel_name(m.sel),
            if m.types.is_null() {
                "(none)".into()
            } else {
                cs(m.types)
            }
        );
    }
    oc_dead_address()
}

/// The native implementation of a method whose guest implementation is `imp`.
///
/// # Safety
///
/// `m` names a selector, its types null or a C string.
unsafe fn oc_imp(m: &OcMethodOf, imp: u64) -> *mut c_void {
    if imp == 0 {
        return core::ptr::null_mut();
    }
    if crate::abi::abi_is_guest_code(imp) == 0 {
        return g2h(imp);
    }
    let mut notation = [0 as c_char; crate::objcbridge::OBJC_NOTATION_MAX as usize];
    // SAFETY: per the contract.
    unsafe {
        let rc = objc_method_notation(m.types, notation.as_mut_ptr(), notation.len());
        if rc != OBJC_OK as i32 {
            return oc_bury(m, &cs(crate::objcbridge::objc_refusal(rc)), imp);
        }
        let tramp = crate::abi::abi_callback_intern(imp, notation.as_ptr());
        if tramp.is_null() {
            return oc_bury(m, "no slot left in the callback bank", imp);
        }
        objclog!(
            "define {}[{} {}] {} at {imp:#x}\n",
            sign(m.meta),
            m.clsname,
            oc_sel_name(m.sel),
            cs(notation.as_ptr())
        );
        tramp
    }
}

/// `words` eight-byte words that live as long as the process, as the runtime keeps what it is given.
fn oc_alloc(words: usize, what: &str, clsname: &str) -> &'static mut [u64] {
    let mut v = Vec::new();
    if v.try_reserve_exact(words).is_err() {
        stop!("no memory for the {what} of guest class {clsname}");
    }
    v.resize(words, 0u64);
    v.leak()
}

/* A class of the x86_64 shared cache can have a list of lists where a list belongs: the cache's Objective-C optimizer
attaches categories to their classes ahead of time and marks the pointer with its low bit.  Each eight-byte entry of
that relative_list_list_t holds the header-info index of the image the list came from in its low 16 bits and, above
them, the list's offset from the entry, signed.  The lists of images mapped as guests are taken, in the entries'
order, categories before the class's own; a category from an image native mode answers natively, UIKitCore's on
Swift's _SwiftObject, belongs to a class that is not this one there and is passed over.  An ordinary pointer is the
one list. */
fn oc_sublists(tagged: u64) -> Vec<u64> {
    if tagged & 1 == 0 {
        return if tagged != 0 { vec![tagged] } else { Vec::new() };
    }
    let ll = tagged & !1;
    let (entsize, count) = (oc_u32(ll), oc_u32(ll + 4));
    if entsize != 8 {
        stop!("a list of lists at {ll:#x} has {entsize}-byte entries, which ocerz cannot read");
    }
    let mut lists = Vec::new();
    for i in 0..u64::from(count) {
        if lists.len() >= OC_LISTS_MAX {
            break;
        }
        let e = ll + 8 + i * 8;
        let v = oc_word(e);
        if crate::cacheguest::cacheguest_objc_header((v & 0xffff) as u32) != 0 {
            lists.push(e.wrapping_add(((v as i64) >> 16) as u64));
        }
    }
    lists
}

/// A copy of a class's method list with native selectors and implementations; 0 when it is empty.
///
/// # Safety
///
/// `cls` the class the list belongs to.
unsafe fn oc_methods(tagged: u64, cls: *mut c_void, clsname: &str, meta: bool, mut load: Option<&mut u64>) -> u64 {
    let kind = if meta { "class" } else { "instance" };
    let lists: Vec<ObjcList> = oc_sublists(tagged)
        .into_iter()
        .map(|addr| {
            let (l, rc) = method_list(addr);
            if rc != OBJC_OK {
                stop!(
                    "guest class {clsname} has a {kind} method list at {addr:#x} whose entries are {} bytes, which \
                     ocerz cannot read",
                    l.entsize
                );
            }
            l
        })
        .collect();
    let total: u32 = lists.iter().map(|l| l.count).fold(0, u32::wrapping_add);
    if total == 0 {
        return 0;
    }
    let copy = oc_alloc(1 + 3 * total as usize, "method list", clsname);
    copy[0] = 24 | u64::from(total) << 32;
    let mut at = 1;
    // SAFETY: the image's method names and encodings.
    unsafe {
        let load_sel = if load.is_some() {
            oc_sel(c"load".as_ptr())
        } else {
            core::ptr::null_mut()
        };
        for l in &lists {
            for i in 0..l.count {
                let m = method_at(l, i);
                let name = oc_str(m.name);
                if name.is_null() {
                    stop!("guest class {clsname} has a {kind} method with no selector");
                }
                let of = OcMethodOf {
                    cls,
                    clsname,
                    meta,
                    sel: oc_sel(name),
                    types: oc_str(m.types),
                };
                let imp = oc_imp(&of, m.imp);
                if let Some(load) = load.as_deref_mut()
                    && of.sel == load_sel
                    && m.imp != 0
                {
                    *load = m.imp;
                }
                copy[at..at + 3].copy_from_slice(&[of.sel as u64, of.types as u64, imp as u64]);
                at += 3;
            }
        }
    }
    copy.as_ptr() as u64
}

/// # Safety
///
/// `proto` a protocol under construction.
unsafe fn oc_protocol_methods(proto: *mut c_void, list: u64, required: bool, instance: bool, name: &str) {
    let (l, rc) = method_list(list);
    if rc != OBJC_OK {
        stop!(
            "guest protocol {name} has a method list at {list:#x} whose entries are {} bytes, which ocerz cannot read",
            l.entsize
        );
    }
    for i in 0..l.count {
        let m = method_at(&l, i);
        if m.name == 0 {
            continue;
        }
        // SAFETY: per the contract.
        unsafe {
            host!(
                OC_PROTOCOL_ADD_METHOD,
                fn(*mut c_void, *mut c_void, *const c_char, bool, bool)
            )(proto, oc_sel(oc_str(m.name)), oc_str(m.types), required, instance);
        }
    }
}

/// A property's attributes as the runtime takes them: the strings, and the pairs that point into them.
///
/// # Safety
///
/// The property's strings are the image's.
unsafe fn oc_attrs(p: &ObjcProperty, owner: &str) -> (Vec<u8>, Vec<ObjcAttribute>) {
    // SAFETY: per the contract.
    let text = if p.attributes == 0 {
        &[][..]
    } else {
        // SAFETY: a string of the image.
        unsafe { cstr_bytes(oc_str(p.attributes)) }
    };
    let mut storage = Vec::new();
    let Some(found) = property_attributes(text, OC_ATTRS_MAX, &mut storage, 1024) else {
        // SAFETY: the property's name.
        let prop = unsafe { cs(oc_str(p.name)) };
        stop!(
            "the property {prop} of {owner} has attributes \"{}\" longer than ocerz reads",
            String::from_utf8_lossy(&text[..text.len().min(200)])
        );
    };
    let pairs = found
        .iter()
        .map(|&(n, v)| ObjcAttribute {
            name: storage[n..].as_ptr().cast(),
            value: storage[v..].as_ptr().cast(),
        })
        .collect();
    (storage, pairs)
}

/// # Safety
///
/// `proto` a protocol under construction.
unsafe fn oc_protocol_properties(proto: *mut c_void, list: u64, instance: bool, name: &str) {
    let (l, rc) = read_list(list, 0, 16);
    if rc != OBJC_OK {
        stop!(
            "guest protocol {name} has a property list whose entries are {} bytes",
            l.entsize
        );
    }
    for i in 0..l.count {
        let p = property_at(&l, i);
        // SAFETY: per the contract.
        unsafe {
            let (_storage, attrs) = oc_attrs(&p, name);
            host!(
                OC_PROTOCOL_ADD_PROPERTY,
                fn(*mut c_void, *const c_char, *const ObjcAttribute, u32, bool, bool)
            )(
                proto,
                oc_str(p.name),
                attrs.as_ptr(),
                attrs.len() as u32,
                true,
                instance,
            );
        }
    }
}

/// # Safety
///
/// `proto` a protocol under construction.
unsafe fn oc_protocol_extended_types(proto: *mut c_void, gp: &ObjcProtocol, name: &str) {
    if gp.extended_types == 0 {
        return;
    }
    let lists = [
        gp.instance_methods,
        gp.class_methods,
        gp.optional_instance_methods,
        gp.optional_class_methods,
    ];
    let mut n = 0u64;
    for list in lists.into_iter().filter(|&l| l != 0) {
        let (l, rc) = method_list(list);
        if rc == OBJC_OK {
            n += u64::from(l.count);
        }
    }
    // SAFETY: the protocol holds its size before its extended types.
    unsafe {
        let size = proto
            .cast::<u8>()
            .add(OC_PROTOCOL_BASE as usize - 8)
            .cast::<u32>()
            .read_unaligned();
        if n == 0 || size < OC_PROTOCOL_BASE + 8 {
            return;
        }
        let types = oc_alloc(n as usize, "extended method types", name);
        for (i, t) in types.iter_mut().enumerate() {
            *t = oc_str(oc_word(gp.extended_types + 8 * i as u64)) as u64;
        }
        proto
            .cast::<u8>()
            .add(OC_PROTOCOL_BASE as usize)
            .cast::<u64>()
            .write_unaligned(types.as_ptr() as u64);
    }
}

/// The native protocol for the guest's at `r`, made and registered when the host has none of its name.
///
/// # Safety
///
/// `r` 0 or a protocol.
unsafe fn oc_protocol(st: &mut OcState, r: u64, depth: i32) -> *mut c_void {
    if r == 0 {
        return core::ptr::null_mut();
    }
    if !oc_is_guest(r) {
        return g2h(r);
    }
    if let Some(&known) = st.protocols.get(&r) {
        return known as *mut c_void;
    }

    let (gp, rc) = read_protocol(r);
    if rc != OBJC_OK {
        stop!("the guest protocol at {r:#x} has no name");
    }
    // SAFETY: per the contract.
    unsafe {
        let cname = oc_str(gp.name);
        let name = cs(cname);
        let native = host!(OC_GET_PROTOCOL, fn(*const c_char) -> *mut c_void)(cname);
        if !native.is_null() {
            st.protocols.insert(r, native as u64);
            return native;
        }
        if depth > 64 {
            stop!("guest protocol {name} adopts protocols more than 64 deep");
        }

        let made = host!(OC_ALLOCATE_PROTOCOL, fn(*const c_char) -> *mut c_void)(cname);
        if made.is_null() {
            stop!("the native runtime would not allocate guest protocol {name}");
        }
        st.protocols.insert(r, made as u64);
        for i in 0..objc_protocol_count(gp.protocols) {
            let adopted = oc_protocol(st, objc_protocol_ref(gp.protocols, i), depth + 1);
            if !adopted.is_null() {
                host!(OC_PROTOCOL_ADD_PROTOCOL, fn(*mut c_void, *mut c_void))(made, adopted);
            }
        }
        oc_protocol_methods(made, gp.instance_methods, true, true, &name);
        oc_protocol_methods(made, gp.class_methods, true, false, &name);
        oc_protocol_methods(made, gp.optional_instance_methods, false, true, &name);
        oc_protocol_methods(made, gp.optional_class_methods, false, false, &name);
        oc_protocol_properties(made, gp.instance_properties, true, &name);
        oc_protocol_properties(made, gp.class_properties, false, &name);
        oc_protocol_extended_types(made, &gp, &name);
        host!(OC_REGISTER_PROTOCOL, fn(*mut c_void))(made);
        objclog!("define protocol {name}\n");
        made
    }
}

/// # Safety
///
/// `tagged` a class's protocol list.
unsafe fn oc_protocol_list(st: &mut OcState, tagged: u64, owner: &str) -> u64 {
    let lists = oc_sublists(tagged);
    let n: u64 = lists.iter().map(|&l| objc_protocol_count(l)).fold(0, u64::wrapping_add);
    if n == 0 {
        return 0;
    }
    let copy = oc_alloc(n as usize + 1, "protocol list", owner);
    copy[0] = n;
    let mut at = 1;
    for list in lists {
        for i in 0..objc_protocol_count(list) {
            // SAFETY: per the contract.
            copy[at] = unsafe { oc_protocol(st, objc_protocol_ref(list, i), 0) } as u64;
            at += 1;
        }
    }
    copy.as_ptr() as u64
}

// ---- images ----

#[derive(Clone, Copy, Default)]
struct OcSect {
    addr: u64,
    size: u64,
}

#[derive(Clone, Copy, Default)]
struct OcImage {
    classlist: OcSect,
    nlclslist: OcSect,
    catlist: OcSect,
    catlist2: OcSect,
    nlcatlist: OcSect,
    protolist: OcSect,
    protorefs: OcSect,
    imageinfo: OcSect,
}

/// The Objective-C sections of the image at `mh`.
///
/// # Safety
///
/// `mh` null or a mapped Mach-O image slid by `slide`.
unsafe fn oc_scan(mh: *const u8, slide: i64) -> OcImage {
    const MH_MAGIC_64: u32 = 0xfeed_facf;
    const LC_SEGMENT_64: u32 = 0x19;
    const HEADER_BYTES: usize = 32;
    const SEGMENT_BYTES: usize = 72;
    const SECTION_BYTES: usize = 80;
    let mut im = OcImage::default();
    if mh.is_null() {
        return im;
    }
    // SAFETY: the image's own header and load commands.
    unsafe {
        let u32_at = |p: *const u8| p.cast::<u32>().read_unaligned();
        let u64_at = |p: *const u8| p.cast::<u64>().read_unaligned();
        let name_at = |p: *const u8| core::slice::from_raw_parts(p, 16);
        if u32_at(mh) != MH_MAGIC_64 {
            return im;
        }
        let mut lc = mh.add(HEADER_BYTES);
        for _ in 0..u32_at(mh.add(16)) {
            let (cmd, size) = (u32_at(lc), u32_at(lc.add(4)));
            if size < 8 {
                break;
            }
            if cmd == LC_SEGMENT_64 && name_at(lc.add(8)).starts_with(b"__DATA") {
                for s in 0..u32_at(lc.add(64)) as usize {
                    let sc = lc.add(SEGMENT_BYTES + s * SECTION_BYTES);
                    let sectname = name_at(sc);
                    let sectname = &sectname[..sectname.iter().position(|&c| c == 0).unwrap_or(16)];
                    let out = match sectname {
                        b"__objc_classlist" => &mut im.classlist,
                        b"__objc_nlclslist" => &mut im.nlclslist,
                        b"__objc_catlist" => &mut im.catlist,
                        b"__objc_catlist2" => &mut im.catlist2,
                        b"__objc_nlcatlist" => &mut im.nlcatlist,
                        b"__objc_protolist" => &mut im.protolist,
                        b"__objc_protorefs" => &mut im.protorefs,
                        b"__objc_imageinfo" => &mut im.imageinfo,
                        _ => continue,
                    };
                    if out.addr == 0 {
                        out.addr = u64_at(sc.add(32)).wrapping_add(slide as u64);
                        out.size = u64_at(sc.add(40));
                    }
                }
            }
            lc = lc.add(size as usize);
        }
    }
    im
}

/// The words of a list section.
fn oc_entries(s: OcSect) -> impl Iterator<Item = u64> {
    (0..s.size / 8).map(move |i| s.addr + 8 * i)
}

// ---- classes ----

fn oc_ro_name(ro: u64) -> std::borrow::Cow<'static, str> {
    let name = if ro != 0 {
        oc_str(oc_word(ro + 24))
    } else {
        core::ptr::null()
    };
    // SAFETY: a class's name.
    if name.is_null() {
        "(unnamed)".into()
    } else {
        // SAFETY: a name in the image, not null.
        unsafe { cs(name) }
    }
}

fn oc_class_label(cls: u64) -> std::borrow::Cow<'static, str> {
    if cls == 0 {
        return "(null)".into();
    }
    if !oc_is_guest(cls) {
        // SAFETY: a native class.
        return unsafe { oc_class_name(g2h(cls)) };
    }
    oc_ro_name(read_class(cls).map_or(0, |c| c.ro))
}

/// A class_ro_t of the host's own with the method and protocol lists given.
///
/// # Safety
///
/// `ro` a class_ro_t.
unsafe fn oc_ro_copy(ro: u64, methods: u64, protocols: u64, clsname: &str) -> u64 {
    let copy = oc_alloc((OC_RO_BYTES / 8) as usize, "class_ro_t", clsname);
    // SAFETY: per the contract.
    unsafe { core::ptr::copy_nonoverlapping(g2h(ro).cast::<u8>(), copy.as_mut_ptr().cast(), OC_RO_BYTES as usize) };
    copy[0] &= !u64::from(OC_RO_SWIFT_INIT);
    copy[4] = methods;
    copy[5] = protocols;
    if copy[8] & 1 != 0 {
        copy[8] = oc_sublists(copy[8]).last().copied().unwrap_or(0);
    }
    copy.as_ptr() as u64
}

/// A class, its metaclass and their class_ro_t.
struct OcPair {
    c: ObjcClass,
    ro: ObjcRo,
    mc: ObjcClass,
    mro: ObjcRo,
}

fn oc_read_pair(addr: u64) -> Option<OcPair> {
    let c = read_class(addr).ok()?;
    let ro = read_ro(c.ro).ok()?;
    if c.isa == 0 {
        return None;
    }
    let mc = read_class(c.isa).ok()?;
    let mro = read_ro(mc.ro).ok()?;
    (mro.flags & OC_RO_META != 0).then_some(OcPair { c, ro, mc, mro })
}

/// Gives a guest class and its metaclass what the native runtime reads: native lists and an empty cache.
///
/// # Safety
///
/// `p` read from `addr`.
unsafe fn oc_install_pair(st: &mut OcState, addr: u64, p: &OcPair, name: &str, load: &mut u64) {
    let (cls, meta) = (g2h(addr), g2h(p.c.isa));
    // SAFETY: per the contract.
    unsafe {
        let protos = oc_protocol_list(st, p.ro.base_protocols, name);
        let mprotos = if p.mro.base_protocols == p.ro.base_protocols {
            protos
        } else {
            oc_protocol_list(st, p.mro.base_protocols, name)
        };
        let im = oc_methods(p.ro.base_methods, cls, name, false, None);
        let cm = oc_methods(p.mro.base_methods, meta, name, true, Some(load));
        let rocopy = oc_ro_copy(p.c.ro, im, protos, name);
        let mrocopy = oc_ro_copy(p.mc.ro, cm, mprotos, name);

        let empty = h2g(oc_need(&OC_EMPTY_CACHE));
        ocerz_st(addr + 16, 8, empty);
        ocerz_st(addr + 24, 8, 0);
        ocerz_st(addr + 32, 8, h2g(rocopy as *const c_void) | u64::from(p.c.swift));
        ocerz_st(p.c.isa + 16, 8, empty);
        ocerz_st(p.c.isa + 24, 8, 0);
        ocerz_st(p.c.isa + 32, 8, h2g(mrocopy as *const c_void) | u64::from(p.mc.swift));
    }
}

fn oc_record(st: &mut OcState, addr: u64, load: u64) {
    st.classes.insert(addr, OcDefined { load, scheduled: false });
}

/// Records a native class of the same name, which the guest's own lookups of that name must not be answered with.
///
/// # Safety
///
/// `addr` a class the native runtime has read, `ro` its class_ro_t.
unsafe fn oc_note_twin(addr: u64, meta: u64, ro: u64) {
    let cname = if ro != 0 {
        oc_str(oc_word(ro + 24))
    } else {
        core::ptr::null()
    };
    // SAFETY: per the contract.
    unsafe {
        if cname.is_null() || *cname == 0 || crate::dyld::dyld_guest_root_containing(addr) == 0 {
            return;
        }
        let cls = g2h(addr);
        let named = host!(OC_LOOKUP_CLASS, fn(*const c_char) -> *mut c_void)(cname);
        let native = named as u64;
        if named.is_null() || named == cls || crate::mem::host_in_guest_reservation(named) != 0 {
            return;
        }
        let native_meta = oc_object_getclass(named);
        let first = {
            let mut twins = lock(&G_OC_TWINS);
            let first = !twins.contains_key(&native);
            if first {
                twins.insert(native, addr);
                if !native_meta.is_null() && meta != 0 {
                    twins.insert(native_meta as u64, meta);
                }
                G_OC_TWIN_COUNT.fetch_add(1, SeqCst);
            }
            first
        };
        if first {
            objclog!(
                "guest class {} at {addr:#x} has a native twin of the same name at {named:p}, and the guest's own \
                 lookups of that name answer the guest's class\n",
                cs(cname)
            );
        }
    }
}

/// Port of C `ocerz_objcbridge_unrealized_ro` (src/objcclass.c).
pub fn objcbridge_unrealized_ro(cls: u64) -> u64 {
    if cls == 0 || !oc_is_guest(cls) {
        return 0;
    }
    let Ok(c) = read_class(cls) else { return 0 };
    match read_ro(c.ro) {
        Ok(ro) if ro.flags & (OC_RO_FUTURE | OC_RO_REALIZED) == 0 => c.ro,
        _ => 0,
    }
}

/// Port of C `ocerz_objcbridge_note_twin` (src/objcclass.c).
pub fn objcbridge_note_twin(cls: u64, ro: u64) {
    if cls == 0 || ro == 0 {
        return;
    }
    if let Ok(c) = read_class(cls) {
        // SAFETY: the caller has registered the class.
        unsafe { oc_note_twin(cls, c.isa, ro) };
    }
}

/// Port of C `ocerz_objcbridge_guest_twin` (src/objcclass.c).
///
/// # Safety
///
/// None beyond the call.
pub unsafe fn objcbridge_guest_twin(native: *const c_void) -> u64 {
    if native.is_null() || G_OC_TWIN_COUNT.load(SeqCst) == 0 {
        return 0;
    }
    lock(&G_OC_TWINS).get(&(native as u64)).copied().unwrap_or(0)
}

/// Has the native runtime read the class at `addr`.
///
/// # Safety
///
/// The pair installed.
unsafe fn oc_read_natively(addr: u64, image_flags: u32) -> Result<(), *mut c_void> {
    let info = [0u32, image_flags];
    let cls = g2h(addr);
    // SAFETY: per the contract.
    let got = unsafe { host!(OC_READ_PAIR, fn(*mut c_void, *const u32) -> *mut c_void)(cls, info.as_ptr()) };
    if got == cls { Ok(()) } else { Err(got) }
}

/// # Safety
///
/// `addr` an entry of an image's class list.
unsafe fn oc_define_class(st: &mut OcState, addr: u64, image_flags: u32) {
    if st.classes.contains_key(&addr) {
        return;
    }
    let Ok(c) = read_class(addr) else {
        stop!("guest class at {addr:#x} has no class_ro_t")
    };
    let ro = read_ro(c.ro).unwrap_or_default();
    let name = oc_ro_name(c.ro);
    if ro.flags & OC_RO_SWIFT_INIT != 0 {
        crate::ocerz_log!(
            "objc: guest class {} at {:#x} is a Swift class its runtime initializes, and waits for it\n",
            name,
            addr
        );
        st.deferred.insert(addr);
        return;
    }
    if ro.flags & (OC_RO_FUTURE | OC_RO_REALIZED) != 0 {
        stop!(
            "guest class {name} carries class_ro_t flags {:#x} that only a running runtime sets",
            ro.flags
        );
    }
    let root = ro.flags & OC_RO_ROOT != 0;
    if !root && c.superclass == 0 {
        crate::ocerz_log!(
            "objc: guest class {} at {:#x} has a null superclass, as a class whose weak-linked superclass the host \
             lacks does, and is left out\n",
            name,
            addr
        );
        st.skipped.insert(addr);
        return;
    }
    if !root && oc_is_guest(c.superclass) && !st.classes.contains_key(&c.superclass) {
        if st.deferred.contains(&c.superclass) {
            crate::ocerz_log!(
                "objc: guest class {} at {:#x} has the superclass {}, which waits for the Swift runtime, and waits \
                 with it\n",
                name,
                addr,
                oc_class_label(c.superclass)
            );
            st.deferred.insert(addr);
            return;
        }
        if st.skipped.contains(&c.superclass) {
            crate::ocerz_log!(
                "objc: guest class {} at {:#x} has the superclass {} at {:#x}, which was left out, and is left out\n",
                name,
                addr,
                oc_class_label(c.superclass),
                c.superclass
            );
            st.skipped.insert(addr);
            return;
        }
        stop!(
            "guest class {name} has the superclass {} at {:#x}, which is not a class ocerz has defined",
            oc_class_label(c.superclass),
            c.superclass
        );
    }
    let pair = oc_is_guest(c.isa).then(|| oc_read_pair(addr)).flatten();
    let Some(p) = pair else {
        stop!("guest class {name} has no guest metaclass at {:#x}", c.isa)
    };

    let mut load = 0;
    // SAFETY: the pair just read.
    unsafe {
        oc_install_pair(st, addr, &p, &name, &mut load);
        if let Err(got) = oc_read_natively(addr, image_flags) {
            stop!(
                "the native runtime would not read guest class {name} at {addr:#x} (objc_readClassPair gave {got:p})"
            );
        }
        oc_record(st, addr, load);
        oc_note_twin(addr, c.isa, c.ro);
    }
    objclog!(
        "define {}class {name} at {addr:#x}, superclass {}, {} bytes\n",
        if c.swift != 0 {
            "Swift "
        } else if root {
            "root "
        } else {
            ""
        },
        if root {
            "(none)".into()
        } else {
            oc_class_label(c.superclass)
        },
        ro.instance_size
    );
}

/// Prepares a Swift-initialized class for the runtime to register; true when it was defined already.
///
/// # Safety
///
/// `addr` a class.
unsafe fn oc_prepare_locked(st: &mut OcState, addr: u64, depth: i32) -> bool {
    if st.classes.contains_key(&addr) {
        return true;
    }
    if depth > 64 {
        return false;
    }
    let Some(p) = oc_read_pair(addr) else { return false };
    if p.ro.flags & OC_RO_REALIZED != 0 {
        return false;
    }
    // SAFETY: per the contract.
    unsafe {
        if p.c.superclass != 0 && st.deferred.contains(&p.c.superclass) {
            oc_prepare_locked(st, p.c.superclass, depth + 1);
        }
        let name = oc_ro_name(p.c.ro);
        let mut load = 0;
        oc_install_pair(st, addr, &p, &name, &mut load);
        oc_record(st, addr, 0);
        // the set keeps the entry, as a class that once waited
        objclog!(
            "prepare Swift-initialized class {name} at {addr:#x}, superclass {}, {} bytes\n",
            oc_class_label(p.c.superclass),
            p.ro.instance_size
        );
    }
    false
}

/// Defines a class the image definition passed over, when it is first used.
///
/// # Safety
///
/// `addr` a class.
unsafe fn oc_late_define_locked(st: &mut OcState, addr: u64, depth: i32) {
    if depth > 64 || st.classes.contains_key(&addr) || st.deferred.contains(&addr) || st.skipped.contains(&addr) {
        return;
    }
    let Some(p) = oc_read_pair(addr) else { return };
    if p.ro.flags & (OC_RO_SWIFT_INIT | OC_RO_FUTURE | OC_RO_REALIZED) != 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        if p.c.superclass != 0 && oc_is_guest(p.c.superclass) && !st.classes.contains_key(&p.c.superclass) {
            oc_late_define_locked(st, p.c.superclass, depth + 1);
        }
        let name = oc_ro_name(p.c.ro);
        let mut load = 0;
        oc_install_pair(st, addr, &p, &name, &mut load);
        if let Err(got) = oc_read_natively(addr, 0) {
            stop!(
                "the native runtime would not read guest class {name} at {addr:#x} when it was first used \
                 (objc_readClassPair gave {got:p})"
            );
        }
        oc_record(st, addr, 0);
        oc_note_twin(addr, p.c.isa, p.c.ro);
        objclog!(
            "define {}class {name} at {addr:#x} when first used, superclass {}, {} bytes\n",
            if p.c.swift != 0 { "Swift " } else { "" },
            oc_class_label(p.c.superclass),
            p.ro.instance_size
        );
    }
}

/// Port of C `ocerz_objcbridge_ensure_object` (src/objcclass.c).
///
/// # Safety
///
/// `obj` null or an object.
pub unsafe fn objcbridge_ensure_object(obj: *mut c_void) {
    let o = obj as u64;
    if o == 0 || o & 1 != 0 || o >> 63 != 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let g = h2g(obj);
        let isa = oc_object_getclass(obj);
        let c = if isa.is_null() { 0 } else { h2g(isa) };
        if !oc_is_guest(c) {
            return;
        }
        let mut st = lock(&G_OC);
        if !(oc_is_guest(g) && st.classes.contains_key(&g)) && !st.classes.contains_key(&c) {
            let meta = read_class(c)
                .and_then(|cc| read_ro(cc.ro))
                .is_ok_and(|r| r.flags & OC_RO_META != 0);
            if meta && oc_is_guest(g) {
                oc_late_define_locked(&mut st, g, 0);
            } else if !meta {
                oc_late_define_locked(&mut st, c, 0);
            }
        }
    }
}

/// Port of C `ocerz_objcbridge_ensure_class` (src/objcclass.c).
///
/// # Safety
///
/// `cls` null or a class.
pub unsafe fn objcbridge_ensure_class(cls: *mut c_void) {
    if cls.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let c = h2g(cls);
        if oc_is_guest(c) {
            oc_late_define_locked(&mut lock(&G_OC), c, 0);
        }
    }
}

/// Port of C `ocerz_objcbridge_prepare_class` (src/objcclass.c).
pub fn objcbridge_prepare_class(addr: u64) -> i32 {
    if addr == 0 {
        return 0;
    }
    // SAFETY: a class the guest runtime is about to register.
    i32::from(unsafe { oc_prepare_locked(&mut lock(&G_OC), addr, 0) })
}

// ---- Swift objects native code frees ----

unsafe extern "C" {
    static mach_task_self_: u32;
    fn mach_vm_read_overwrite(task: u32, address: u64, size: u64, data: u64, outsize: *mut u64) -> i32;
}

/// Reads a word that may not be there.
fn oc_peek(haddr: u64) -> Option<u64> {
    let mut out = 0u64;
    let mut got = 0;
    // SAFETY: the kernel checks the source; the destination is a local.
    let kr = unsafe { mach_vm_read_overwrite(mach_task_self_, haddr, 8, (&raw mut out) as u64, &raw mut got) };
    (kr == 0 && got == 8).then_some(out)
}

/// Port of C `ocerz_objcbridge_guest_swift_object` (src/objcclass.c).
///
/// # Safety
///
/// `obj` null or an object.
pub unsafe fn objcbridge_guest_swift_object(obj: *const c_void) -> i32 {
    let o = obj as u64;
    if o == 0 || o >> 63 != 0 || o & 7 != 0 {
        return 0;
    }
    // SAFETY: an object's isa leads to its class.
    unsafe {
        let isa = *obj.cast::<u64>();
        if isa == 0 || isa & 7 != 0 {
            return 0;
        }
        let cls = g2h(isa).cast::<u8>();
        if *cls.add(32).cast::<u64>() & OC_SWIFT_STABLE == 0 || *cls.add(40).cast::<u32>() & OC_SWIFT_RC == 0 {
            return 0;
        }
        crate::mem::host_in_guest_reservation(g2h(*cls.sub(16).cast::<u64>()))
    }
}

/// Port of C `ocerz_objcbridge_swift_destroy_fault` (src/objcclass.c).  Called from the fault handler.
pub fn objcbridge_swift_destroy_fault(pc: u64, context: u64) -> i32 {
    // SAFETY: only the address is examined.
    if context == 0 || unsafe { crate::mem::host_in_guest_reservation(pc as *const c_void) } == 0 {
        return 0;
    }
    let Some(isa) = oc_peek(context) else { return 0 };
    if isa == 0 || isa & 7 != 0 {
        return 0;
    }
    let Some(destroy) = oc_peek(g2h(isa.wrapping_sub(16)) as u64) else {
        return 0;
    };
    i32::from(g2h(destroy) as u64 == pc)
}

/// Port of C `ocerz_objcbridge_swift_destroy` (src/objcclass.c): runs a guest Swift class's destroy function for the
/// native release that faulted calling it.
///
/// # Safety
///
/// Entered in place of the faulting call, `object` the object and `destroy` the address called.
pub unsafe extern "C" fn objcbridge_swift_destroy(object: *mut c_void, destroy: u64) {
    // SAFETY: per the contract.
    unsafe {
        let entered = *libc::__error();
        let mut cpu = crate::vm::vm_current_cpu();
        if cpu.is_null() {
            cpu = crate::vm::thread_attach(crate::vm::vm_process());
        }
        let destroy_guest = h2g(destroy as *const c_void);
        if cpu.is_null() || (*cpu).vm.is_null() {
            diag!(
                "ocerz: objc: native code released the last reference to guest Swift object {object:p} on a thread no \
                 guest personality could be attached to, so its destroy function {destroy_guest:#x} cannot run\n"
            );
            libc::_exit(crate::vdylib::BRIDGE_UNIMPL_EXIT as i32);
        }
        if (*(*cpu).vm).exited != 0 {
            return;
        }
        objclog!("native code destroys guest Swift object {object:p} through {destroy_guest:#x}\n");
        let stack_top = ((*cpu).gpr[RSP as usize] - 128) & !0xf;
        let mut saved = core::mem::MaybeUninit::<BridgeFrame>::zeroed();
        crate::bridge::bridge_guest_enter(saved.as_mut_ptr());
        let fpcr = crate::abi::abi_round_swap(crate::abi::abi_round_of_mxcsr((*cpu).mxcsr));
        crate::vm::vm_call_swift_context((*cpu).vm, destroy_guest, h2g(object), stack_top);
        crate::abi::abi_round_swap(fpcr & crate::abi::ABI_ROUND_MASK);
        crate::bridge::bridge_guest_leave(saved.as_ptr());
        *libc::__error() = entered;
    }
}

// ---- categories ----

/// # Safety
///
/// `cat` read from `addr`.
unsafe fn oc_category_class(st: &OcState, cat: &ObjcCategory, addr: u64) -> *mut c_void {
    let name = oc_str(cat.name);
    // SAFETY: per the contract.
    let catname = if name.is_null() {
        "(unnamed)".into()
    } else {
        // SAFETY: a name in the image, not null.
        unsafe { cs(name) }
    };
    if cat.cls == 0 {
        crate::ocerz_log!(
            "objc: category {} at {:#x} names no class, as a category on a missing weak class does, and is left out\n",
            catname,
            addr
        );
        return core::ptr::null_mut();
    }
    if oc_is_guest(cat.cls) && !st.classes.contains_key(&cat.cls) {
        stop!(
            "guest category {catname} is on the class {} at {:#x}, which is not a class ocerz has defined",
            oc_class_label(cat.cls),
            cat.cls
        );
    }
    g2h(cat.cls)
}

/// # Safety
///
/// `cls` a class.
unsafe fn oc_category_methods(cls: *mut c_void, list: u64, meta: bool, catname: &str) {
    // SAFETY: per the contract.
    unsafe {
        let clsname = oc_class_name(cls);
        let (l, rc) = method_list(list);
        if rc != OBJC_OK {
            stop!(
                "guest category {catname} on {clsname} has a method list whose entries are {} bytes, which ocerz \
                 cannot read",
                l.entsize
            );
        }
        for i in 0..l.count {
            let m = method_at(&l, i);
            let name = oc_str(m.name);
            if name.is_null() {
                continue;
            }
            let of = OcMethodOf {
                cls,
                clsname: &clsname,
                meta,
                sel: oc_sel(name),
                types: oc_str(m.types),
            };
            let imp = oc_imp(&of, m.imp);
            host!(
                OC_REPLACE_METHOD,
                fn(*mut c_void, *mut c_void, *mut c_void, *const c_char) -> *mut c_void
            )(cls, of.sel, imp, of.types);
        }
    }
}

/// # Safety
///
/// `cls` a class.
unsafe fn oc_category_properties(cls: *mut c_void, list: u64, catname: &str) {
    let (l, rc) = read_list(list, 0, 16);
    if rc != OBJC_OK {
        stop!(
            "guest category {catname} has a property list whose entries are {} bytes",
            l.entsize
        );
    }
    for i in 0..l.count {
        let p = property_at(&l, i);
        // SAFETY: per the contract.
        unsafe {
            let (_storage, attrs) = oc_attrs(&p, catname);
            host!(
                OC_ADD_PROPERTY,
                fn(*mut c_void, *const c_char, *const ObjcAttribute, u32) -> bool
            )(cls, oc_str(p.name), attrs.as_ptr(), attrs.len() as u32);
        }
    }
}

/// # Safety
///
/// `addr` an entry of an image's category list.
unsafe fn oc_define_category(st: &mut OcState, addr: u64, image_flags: u32) {
    let Ok(cat) = read_category(addr, image_flags & OC_IMAGE_CLASS_PROPERTIES != 0) else {
        return;
    };
    // SAFETY: per the contract.
    unsafe {
        let cls = oc_category_class(st, &cat, addr);
        if cls.is_null() {
            return;
        }
        let name = oc_str(cat.name);
        let catname = if name.is_null() { "(unnamed)".into() } else { cs(name) };
        let meta = oc_object_getclass(cls);
        oc_category_methods(cls, cat.instance_methods, false, &catname);
        oc_category_methods(meta, cat.class_methods, true, &catname);
        for i in 0..objc_protocol_count(cat.protocols) {
            let proto = oc_protocol(st, objc_protocol_ref(cat.protocols, i), 0);
            if !proto.is_null() {
                host!(OC_ADD_PROTOCOL, fn(*mut c_void, *mut c_void) -> bool)(cls, proto);
            }
        }
        oc_category_properties(cls, cat.instance_properties, &catname);
        oc_category_properties(meta, cat.class_properties, &catname);
        objclog!("define category {}({catname})\n", oc_class_name(cls));
    }
}

// ---- +load ----

fn oc_queue_load(st: &mut OcState, cls: u64, imp: u64, category: bool) {
    let image = st.defining;
    st.loads.push(OcLoad {
        cls,
        imp,
        image,
        category,
    });
}

fn oc_schedule_class(st: &mut OcState, cls: u64) {
    if st.classes.get(&cls).is_none_or(|d| d.scheduled) {
        return;
    }
    let superclass = read_class(cls).map_or(0, |c| c.superclass);
    if oc_is_guest(superclass) {
        oc_schedule_class(st, superclass);
    }
    let Some(d) = st.classes.get_mut(&cls) else { return };
    d.scheduled = true;
    let load = d.load;
    if load != 0 {
        oc_queue_load(st, cls, load, false);
    }
}

fn oc_schedule_category(st: &mut OcState, addr: u64, image_flags: u32) {
    let Ok(cat) = read_category(addr, image_flags & OC_IMAGE_CLASS_PROPERTIES != 0) else {
        return;
    };
    let (l, rc) = method_list(cat.class_methods);
    if cat.cls == 0 || rc != OBJC_OK {
        return;
    }
    for i in 0..l.count {
        let m = method_at(&l, i);
        let name = oc_str(m.name);
        // SAFETY: a method's name.
        if !name.is_null() && m.imp != 0 && unsafe { cstr_bytes(name) } == b"load" {
            oc_queue_load(st, cat.cls, m.imp, true);
            return;
        }
    }
}

/* Which image a class came from.  Foundation's +[NSBundle bundleForClass:] asks class_getImageName, and libobjc asks
the host's dyld, which never heard of a guest image: every guest class then answered the main bundle, and a
framework's resources were not found in it (Sparkle's nibs, in Sequel Pro).  A guest class lives in its image's own
memory, since objc_readClassPair realizes it in place, so the image whose segments hold it is the answer; any other
class goes to the hook before ours. */
static G_OC_PREV_IMAGE_NAME: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());

unsafe extern "C" fn oc_guest_image_name(cls: *mut c_void, out: *mut *const c_char) -> bool {
    // SAFETY: the runtime's arguments, and the hook it gave us.
    unsafe {
        if !cls.is_null() && crate::mem::host_in_guest_space(cls) != 0 {
            let name = crate::dyld::dyld_path_containing(h2g(cls));
            if !name.is_null() {
                *out = name;
                return true;
            }
        }
        let prev = G_OC_PREV_IMAGE_NAME.load(SeqCst);
        !prev.is_null()
            && core::mem::transmute::<*mut c_void, unsafe extern "C" fn(*mut c_void, *mut *const c_char) -> bool>(prev)(
                cls, out,
            )
    }
}

fn oc_hook_image_names() {
    static DONE: AtomicBool = AtomicBool::new(false);
    if DONE.load(Relaxed) || env_set!(c"OCERZ_NO_GUEST_IMAGE_NAME") {
        return;
    }
    DONE.store(true, Relaxed);
    // SAFETY: the hook has the runtime's type and the old one goes where it is read from.
    unsafe {
        host!(OC_HOOK_IMAGENAME, fn(*mut c_void, *mut *mut c_void))(
            oc_guest_image_name as *mut c_void,
            G_OC_PREV_IMAGE_NAME.as_ptr(),
        );
    }
}

/// Port of C `ocerz_objcbridge_define_images` (src/objcclass.c).
///
/// # Safety
///
/// `mhs` and `slides` of `n` entries describing mapped images.
pub unsafe fn objcbridge_define_images(mhs: *const *const u8, slides: *const i64, n: i32) -> i32 {
    if n <= 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let mhs = core::slice::from_raw_parts(mhs, n as usize);
        let slides = core::slice::from_raw_parts(slides, n as usize);
        let mut st = lock(&G_OC);
        // (header, sections, image info flags)
        let mut take = Vec::new();
        for (&mh, &slide) in mhs.iter().zip(slides) {
            let key = mh as u64;
            let im = oc_scan(mh, slide);
            let lists = [im.classlist, im.catlist, im.catlist2, im.protolist, im.protorefs];
            if lists.iter().all(|s| s.size == 0) || !st.images.insert(key) {
                continue;
            }
            let flags = if im.imageinfo.size >= 8 {
                oc_u32(im.imageinfo.addr + 4)
            } else {
                0
            };
            take.push((key, im, flags));
        }
        if take.is_empty() {
            return 0;
        }
        oc_hook_image_names();
        let mut defined = 0;

        for (_, im, _) in &take {
            for word in oc_entries(im.protolist) {
                oc_protocol(&mut st, oc_word(word), 0);
            }
            for word in oc_entries(im.protorefs) {
                let r = oc_word(word);
                let native = oc_protocol(&mut st, r, 0);
                if !native.is_null() && h2g(native) != r {
                    ocerz_st(word, 8, h2g(native));
                }
            }
        }

        let (mut classes, mut supers, mut cflags) = (Vec::new(), Vec::new(), Vec::new());
        for (key, im, flags) in &take {
            let swift_only = st.swift_only.contains(key);
            for word in oc_entries(im.classlist) {
                let cls = oc_word(word);
                let c = read_class(cls).unwrap_or_default();
                if swift_only && c.swift == 0 {
                    continue;
                }
                classes.push(cls);
                supers.push(c.superclass);
                cflags.push(*flags);
            }
        }
        let order = class_order(&classes, &supers).unwrap_or_else(|culprit| {
            stop!(
                "guest class {} is its own superclass, through a chain of superclasses",
                oc_class_label(classes[culprit])
            )
        });
        for k in order {
            oc_define_class(&mut st, classes[k], cflags[k]);
        }
        defined += classes.len();

        for (key, im, flags) in &take {
            if st.swift_only.contains(key) {
                continue;
            }
            for word in oc_entries(im.catlist).chain(oc_entries(im.catlist2)) {
                oc_define_category(&mut st, oc_word(word), *flags);
                defined += 1;
            }
        }

        for (key, im, flags) in &take {
            if st.swift_only.contains(key) {
                continue;
            }
            st.defining = *key;
            for word in oc_entries(im.nlclslist) {
                oc_schedule_class(&mut st, oc_word(word));
            }
            for word in oc_entries(im.nlcatlist) {
                oc_schedule_category(&mut st, oc_word(word), *flags);
            }
        }
        st.defining = 0;
        defined as i32
    }
}

/// Port of C `ocerz_objcbridge_swift_only` (src/objcclass.c).
///
/// # Safety
///
/// None beyond the call.
pub unsafe fn objcbridge_swift_only(mh: *const u8) {
    lock(&G_OC).swift_only.insert(mh as u64);
}

/// Port of C `ocerz_objcbridge_define_image` (src/objcclass.c).
///
/// # Safety
///
/// `mh` a mapped image slid by `slide`.
pub unsafe fn objcbridge_define_image(mh: *const u8, slide: i64) -> i32 {
    // SAFETY: per the contract.
    unsafe { objcbridge_define_images(&raw const mh, &raw const slide, 1) }
}

/// # Safety
///
/// `vm` this thread's, `stack_top` free guest stack.
unsafe fn oc_run_load_list(vm: *mut Vm, loads: &[OcLoad], stack_top: u64) -> i32 {
    let mut ran = 0;
    // SAFETY: per the contract.
    unsafe {
        let pool = host!(OC_POOL_PUSH, fn() -> *mut c_void)();
        let sel = h2g(oc_sel(c"load".as_ptr()));
        for load in loads {
            if (*vm).exited != 0 {
                break;
            }
            objclog!(
                "+[{} load]{} at {:#x}\n",
                oc_class_name(g2h(load.cls)),
                if load.category { " (category)" } else { "" },
                load.imp
            );
            let args = [load.cls, sel];
            crate::vm::vm_call(vm, load.imp, args.as_ptr(), 2, stack_top);
            ran += 1;
        }
        if (*vm).exited == 0 {
            host!(OC_POOL_POP, fn(*mut c_void))(pool);
        }
    }
    ran
}

/// # Safety
///
/// As [`oc_run_load_list`].
unsafe fn oc_connect_swift_bases(vm: *mut Vm, stack_top: u64) {
    static CONNECTED: AtomicBool = AtomicBool::new(false);
    // SAFETY: per the contract.
    unsafe {
        if CONNECTED.load(SeqCst) || (*vm).exited != 0 {
            return;
        }
        let f = crate::dyld::dyld_native_image_export(
            c"/usr/lib/swift/libswiftCore.dylib".as_ptr(),
            c"_swift_stdlib_connectNSBaseClasses".as_ptr(),
        );
        if f == 0 || crate::mem::host_in_guest_reservation(g2h(f)) == 0 || CONNECTED.swap(true, SeqCst) {
            return;
        }
        objclog!("swift_stdlib_connectNSBaseClasses at {f:#x} runs now\n");
        crate::vm::vm_call(vm, f, core::ptr::null(), 0, stack_top);
    }
}

/// Port of C `ocerz_objcbridge_run_loads` (src/objcclass.c).
///
/// # Safety
///
/// `vm` this thread's, `stack_top` free guest stack.
pub unsafe fn objcbridge_run_loads(vm: *mut Vm, stack_top: u64) -> i32 {
    let mut ran = 0;
    loop {
        let loads = core::mem::take(&mut lock(&G_OC).loads);
        // SAFETY: per the contract.
        unsafe {
            if loads.is_empty() {
                oc_connect_swift_bases(vm, stack_top);
                return ran;
            }
            ran += oc_run_load_list(vm, &loads, stack_top);
            if (*vm).exited != 0 {
                return ran;
            }
        }
    }
}

/// Port of C `ocerz_objcbridge_run_image_loads` (src/objcclass.c).
///
/// # Safety
///
/// As [`objcbridge_run_loads`].
pub unsafe fn objcbridge_run_image_loads(vm: *mut Vm, mh: *const u8, stack_top: u64) -> i32 {
    let key = mh as u64;
    let mine = {
        let mut st = lock(&G_OC);
        let (mine, kept): (Vec<_>, Vec<_>) = core::mem::take(&mut st.loads).into_iter().partition(|l| l.image == key);
        st.loads = kept;
        mine
    };
    // SAFETY: per the contract.
    unsafe {
        let ran = if mine.is_empty() {
            0
        } else {
            oc_run_load_list(vm, &mine, stack_top)
        };
        oc_connect_swift_bases(vm, stack_top);
        ran
    }
}
