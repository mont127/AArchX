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

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::objcbridge::ObjcAttribute;
use crate::objcbridge::ObjcCategory;
use crate::objcbridge::ObjcClass;
use crate::objcbridge::ObjcIvar;
use crate::objcbridge::ObjcList;
use crate::objcbridge::ObjcMethod;
use crate::objcbridge::ObjcProperty;
use crate::objcbridge::ObjcProtocol;
use crate::objcbridge::ObjcRo;
use crate::vm::Vm;

/// C `OC_RO_META` (src/objcclass.c:310).
const OC_RO_META: u64 = 0x1u64;

/// C `OC_RO_ROOT` (src/objcclass.c:311).
const OC_RO_ROOT: u64 = 0x2u64;

/// C `OC_RO_SWIFT_INIT` (src/objcclass.c:312).
const OC_RO_SWIFT_INIT: u64 = 0x40u64;

/// C `OC_RO_FUTURE` (src/objcclass.c:313).
const OC_RO_FUTURE: u64 = 0x40000000u64;

/// C `OC_RO_REALIZED` (src/objcclass.c:314).
const OC_RO_REALIZED: u64 = 0x80000000u64;

/// C `OC_FAST_SWIFT` (src/objcclass.c:315).
const OC_FAST_SWIFT: u64 = 0x3u64;

/// C `OC_SWIFT_STABLE` (src/objcclass.c:316).
const OC_SWIFT_STABLE: u64 = 0x2u64;

/// C `OC_SWIFT_RC` (src/objcclass.c:317).
const OC_SWIFT_RC: u64 = 0x2u64;

// TODO(port): C macro OC_FAST_DATA = 0x00007ffffffffff8ull (src/objcclass.c:318)

// TODO(port): C macro OC_METHOD_FLAGS = 0xffff0003u (src/objcclass.c:319)

/// C `OC_METHOD_RELATIVE` (src/objcclass.c:320).
const OC_METHOD_RELATIVE: u64 = 0x80000000u64;

/// C `OC_METHOD_DIRECT_SEL` (src/objcclass.c:321).
const OC_METHOD_DIRECT_SEL: u64 = 0x40000000u64;

/// C `OC_METHOD_CACHE_TYPES` (src/objcclass.c:322).
const OC_METHOD_CACHE_TYPES: u64 = 0x20000000u64;

/// C `OC_IMAGE_CLASS_PROPERTIES` (src/objcclass.c:323).
const OC_IMAGE_CLASS_PROPERTIES: u64 = 0x40u64;

/// C `OC_RO_BYTES` (src/objcclass.c:324).
const OC_RO_BYTES: u64 = 72u64;

/// C `OC_PROTOCOL_BASE` (src/objcclass.c:325).
const OC_PROTOCOL_BASE: u64 = 72u64;

/// C `OC_ATTRS_MAX` (src/objcclass.c:326).
const OC_ATTRS_MAX: u64 = 32u64;

/// C `OcSym` (objcclass.c:328).
#[repr(C)]
#[derive(Debug)]
pub struct OcSym {
    pub name: *const c_char,
    pub addr: AtomicU64,
}

const _: () = {
    assert!(core::mem::offset_of!(OcSym, name) == 0);
    assert!(core::mem::offset_of!(OcSym, addr) == 8);
    assert!(core::mem::size_of::<OcSym>() == 16);
    assert!(core::mem::align_of::<OcSym>() == 8);
};

impl Default for OcSym {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): C function-like macro `OC_SYM` at src/objcclass.c:333

// TODO(port): initializer at src/objcclass.c:335
/// C `static OcSym g_oc_readClassPair` (src/objcclass.c:335).
static G_OC_READCLASSPAIR: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:336
/// C `static OcSym g_oc_empty_cache` (src/objcclass.c:336).
static G_OC_EMPTY_CACHE: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:337
/// C `static OcSym g_oc_sel_registerName` (src/objcclass.c:337).
static G_OC_SEL_REGISTERNAME: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:338
/// C `static OcSym g_oc_sel_getName` (src/objcclass.c:338).
static G_OC_SEL_GETNAME: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:339
/// C `static OcSym g_oc_object_getClass` (src/objcclass.c:339).
static G_OC_OBJECT_GETCLASS: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:340
/// C `static OcSym g_oc_class_getName` (src/objcclass.c:340).
static G_OC_CLASS_GETNAME: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:341
/// C `static OcSym g_oc_class_getSuperclass` (src/objcclass.c:341).
static G_OC_CLASS_GETSUPERCLASS: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:342
/// C `static OcSym g_oc_objc_lookUpClass` (src/objcclass.c:342).
static G_OC_OBJC_LOOKUPCLASS: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:343
/// C `static OcSym g_oc_class_isMetaClass` (src/objcclass.c:343).
static G_OC_CLASS_ISMETACLASS: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:344
/// C `static OcSym g_oc_class_replaceMethod` (src/objcclass.c:344).
static G_OC_CLASS_REPLACEMETHOD: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:345
/// C `static OcSym g_oc_class_addProtocol` (src/objcclass.c:345).
static G_OC_CLASS_ADDPROTOCOL: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:346
/// C `static OcSym g_oc_class_addProperty` (src/objcclass.c:346).
static G_OC_CLASS_ADDPROPERTY: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:347
/// C `static OcSym g_oc_objc_getProtocol` (src/objcclass.c:347).
static G_OC_OBJC_GETPROTOCOL: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:348
/// C `static OcSym g_oc_objc_allocateProtocol` (src/objcclass.c:348).
static G_OC_OBJC_ALLOCATEPROTOCOL: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:349
/// C `static OcSym g_oc_objc_registerProtocol` (src/objcclass.c:349).
static G_OC_OBJC_REGISTERPROTOCOL: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:350
/// C `static OcSym g_oc_protocol_addProtocol` (src/objcclass.c:350).
static G_OC_PROTOCOL_ADDPROTOCOL: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:351
/// C `static OcSym g_oc_protocol_addMethodDescription` (src/objcclass.c:351).
static G_OC_PROTOCOL_ADDMETHODDESCRIPTION: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:352
/// C `static OcSym g_oc_protocol_addProperty` (src/objcclass.c:352).
static G_OC_PROTOCOL_ADDPROPERTY: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:353
/// C `static OcSym g_oc_pool_push` (src/objcclass.c:353).
static G_OC_POOL_PUSH: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:354
/// C `static OcSym g_oc_pool_pop` (src/objcclass.c:354).
static G_OC_POOL_POP: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:355
/// C `static OcSym g_oc_setHook_getImageName` (src/objcclass.c:355).
static G_OC_SETHOOK_GETIMAGENAME: crate::util::RacyCell<OcSym> =
    // SAFETY: all-zero bytes are a valid `OcSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `oc_sym` (src/objcclass.c:357).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_sym(s: *mut OcSym) -> *mut c_void {
    todo!("port oc_sym")
}

/// Port of C `oc_stop` (src/objcclass.c:370).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_stop(fmt: *const c_char) {
    todo!("port oc_stop")
}

/// Port of C `oc_need` (src/objcclass.c:382).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_need(s: *mut OcSym) -> *mut c_void {
    todo!("port oc_need")
}

/// Port of C `oc_logging` (src/objcclass.c:390).
fn oc_logging() -> i32 {
    todo!("port oc_logging")
}

/// Port of C `oc_sel` (src/objcclass.c:398).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_sel(name: *const c_char) -> *mut c_void {
    todo!("port oc_sel")
}

/// Port of C `oc_sel_name` (src/objcclass.c:403).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_sel_name(sel: *mut c_void) -> *const c_char {
    todo!("port oc_sel_name")
}

/// Port of C `oc_object_getClass` (src/objcclass.c:408).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_object_get_class(obj: *mut c_void) -> *mut c_void {
    todo!("port oc_object_getClass")
}

/// Port of C `oc_class_name` (src/objcclass.c:413).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_class_name(cls: *mut c_void) -> *const c_char {
    todo!("port oc_class_name")
}

/// Port of C `oc_superclass` (src/objcclass.c:418).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_superclass(cls: *mut c_void) -> *mut c_void {
    todo!("port oc_superclass")
}

/// Port of C `oc_is_meta` (src/objcclass.c:423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_is_meta(cls: *mut c_void) -> i32 {
    todo!("port oc_is_meta")
}

/// Port of C `oc_word` (src/objcclass.c:428).
fn oc_word(addr: u64) -> u64 {
    todo!("port oc_word")
}

/// Port of C `oc_u32` (src/objcclass.c:433).
fn oc_u32(addr: u64) -> u32 {
    todo!("port oc_u32")
}

/// Port of C `oc_rel` (src/objcclass.c:438).
fn oc_rel(addr: u64) -> i32 {
    todo!("port oc_rel")
}

/// Port of C `oc_str` (src/objcclass.c:443).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_str(addr: u64) -> *const c_char {
    todo!("port oc_str")
}

/// Port of C `oc_is_guest` (src/objcclass.c:448).
fn oc_is_guest(addr: u64) -> i32 {
    todo!("port oc_is_guest")
}

/// Port of C `ocerz_objc_read_class` (src/objcclass.c:453).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_read_class(addr: u64, out: *mut ObjcClass) -> i32 {
    todo!("port ocerz_objc_read_class")
}

/// Port of C `ocerz_objc_read_ro` (src/objcclass.c:470).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_read_ro(addr: u64, out: *mut ObjcRo) -> i32 {
    todo!("port ocerz_objc_read_ro")
}

/// Port of C `oc_list` (src/objcclass.c:491).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_list(addr: u64, flagmask: u32, minsize: u32, out: *mut ObjcList) -> i32 {
    todo!("port oc_list")
}

/// Port of C `ocerz_objc_method_list` (src/objcclass.c:506).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_method_list(addr: u64, out: *mut ObjcList) -> i32 {
    todo!("port ocerz_objc_method_list")
}

/// Port of C `ocerz_objc_method_at` (src/objcclass.c:516).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_method_at(list: *const ObjcList, index: u32, out: *mut ObjcMethod) -> i32 {
    todo!("port ocerz_objc_method_at")
}

/// Port of C `ocerz_objc_ivar_list` (src/objcclass.c:543).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_ivar_list(addr: u64, out: *mut ObjcList) -> i32 {
    todo!("port ocerz_objc_ivar_list")
}

/// Port of C `ocerz_objc_ivar_at` (src/objcclass.c:548).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_ivar_at(list: *const ObjcList, index: u32, out: *mut ObjcIvar) -> i32 {
    todo!("port ocerz_objc_ivar_at")
}

/// Port of C `ocerz_objc_property_list` (src/objcclass.c:562).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_property_list(addr: u64, out: *mut ObjcList) -> i32 {
    todo!("port ocerz_objc_property_list")
}

/// Port of C `ocerz_objc_property_at` (src/objcclass.c:567).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_property_at(list: *const ObjcList, index: u32, out: *mut ObjcProperty) -> i32 {
    todo!("port ocerz_objc_property_at")
}

/// Port of C `ocerz_objc_protocol_count` (src/objcclass.c:578).
pub fn objc_protocol_count(list: u64) -> u64 {
    todo!("port ocerz_objc_protocol_count")
}

/// Port of C `ocerz_objc_protocol_ref` (src/objcclass.c:583).
pub fn objc_protocol_ref(list: u64, index: u64) -> u64 {
    todo!("port ocerz_objc_protocol_ref")
}

/// Port of C `ocerz_objc_read_category` (src/objcclass.c:588).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_read_category(addr: u64, class_properties: i32, out: *mut ObjcCategory) -> i32 {
    todo!("port ocerz_objc_read_category")
}

/// Port of C `ocerz_objc_read_protocol` (src/objcclass.c:603).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_read_protocol(addr: u64, out: *mut ObjcProtocol) -> i32 {
    todo!("port ocerz_objc_read_protocol")
}

/// Port of C `ocerz_objc_method_notation` (src/objcclass.c:628).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_method_notation(types: *const c_char, out: *mut c_char, outlen: usize) -> i32 {
    todo!("port ocerz_objc_method_notation")
}

/// Port of C `ocerz_objc_property_attributes` (src/objcclass.c:642).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_property_attributes(
    attrs: *const c_char,
    out: *mut ObjcAttribute,
    max: i32,
    storage: *mut c_char,
    storagelen: usize,
) -> i32 {
    todo!("port ocerz_objc_property_attributes")
}

/// C `OcOrder` (objcclass.c:672).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcOrder {
    pub cls: u64,
    pub index: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(OcOrder, cls) == 0);
    assert!(core::mem::offset_of!(OcOrder, index) == 8);
    assert!(core::mem::size_of::<OcOrder>() == 16);
    assert!(core::mem::align_of::<OcOrder>() == 8);
};

impl Default for OcOrder {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `oc_order_cmp` (src/objcclass.c:677).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_order_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port oc_order_cmp")
}

/// Port of C `oc_order_find` (src/objcclass.c:683).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_order_find(sorted: *const OcOrder, n: i32, cls: u64) -> i32 {
    todo!("port oc_order_find")
}

/// Port of C `ocerz_objc_class_order` (src/objcclass.c:696).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_class_order(
    classes: *const u64,
    supers: *const u64,
    n: i32,
    order: *mut i32,
    culprit: *mut i32,
) -> i32 {
    todo!("port ocerz_objc_class_order")
}

/// C `OcMap` (objcclass.c:746).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcMap {
    pub keys: *mut u64,
    pub vals: *mut u64,
    pub cap: usize,
    pub n: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(OcMap, keys) == 0);
    assert!(core::mem::offset_of!(OcMap, vals) == 8);
    assert!(core::mem::offset_of!(OcMap, cap) == 16);
    assert!(core::mem::offset_of!(OcMap, n) == 24);
    assert!(core::mem::size_of::<OcMap>() == 32);
    assert!(core::mem::align_of::<OcMap>() == 8);
};

impl Default for OcMap {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `oc_hash` (src/objcclass.c:753).
fn oc_hash(k: u64, cap: usize) -> usize {
    todo!("port oc_hash")
}

/// Port of C `oc_map_find` (src/objcclass.c:759).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_map_find(m: *const OcMap, key: u64) -> *mut u64 {
    todo!("port oc_map_find")
}

/// Port of C `oc_map_put` (src/objcclass.c:771).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_map_put(m: *mut OcMap, key: u64, val: u64) -> *mut u64 {
    todo!("port oc_map_put")
}

/// C `OcDefined` (objcclass.c:804).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcDefined {
    pub meta: u64,
    pub load: u64,
    pub scheduled: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(OcDefined, meta) == 0);
    assert!(core::mem::offset_of!(OcDefined, load) == 8);
    assert!(core::mem::offset_of!(OcDefined, scheduled) == 16);
    assert!(core::mem::size_of::<OcDefined>() == 24);
    assert!(core::mem::align_of::<OcDefined>() == 8);
};

impl Default for OcDefined {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcLoad` (objcclass.c:810).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcLoad {
    pub cls: u64,
    pub imp: u64,
    pub image: u64,
    pub category: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(OcLoad, cls) == 0);
    assert!(core::mem::offset_of!(OcLoad, imp) == 8);
    assert!(core::mem::offset_of!(OcLoad, image) == 16);
    assert!(core::mem::offset_of!(OcLoad, category) == 24);
    assert!(core::mem::size_of::<OcLoad>() == 32);
    assert!(core::mem::align_of::<OcLoad>() == 8);
};

impl Default for OcLoad {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcDead` (objcclass.c:817).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcDead {
    pub next: *mut OcDead,
    pub cls: *mut c_void,
    pub sel: *mut c_void,
    pub types: *const c_char,
    pub imp: u64,
    pub why: [c_char; 0],
}

const _: () = {
    assert!(core::mem::offset_of!(OcDead, next) == 0);
    assert!(core::mem::offset_of!(OcDead, cls) == 8);
    assert!(core::mem::offset_of!(OcDead, sel) == 16);
    assert!(core::mem::offset_of!(OcDead, types) == 24);
    assert!(core::mem::offset_of!(OcDead, imp) == 32);
    assert!(core::mem::offset_of!(OcDead, why) == 40);
    assert!(core::mem::size_of::<OcDead>() == 40);
    assert!(core::mem::align_of::<OcDead>() == 8);
};

impl Default for OcDead {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/objcclass.c:826
/// C `static pthread_mutex_t g_oc_lock` (src/objcclass.c:826).
static G_OC_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static OcMap g_oc_images` (src/objcclass.c:827).
static G_OC_IMAGES: crate::util::RacyCell<OcMap> =
    // SAFETY: all-zero bytes are a valid `OcMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static OcMap g_oc_swift_only` (src/objcclass.c:828).
static G_OC_SWIFT_ONLY: crate::util::RacyCell<OcMap> =
    // SAFETY: all-zero bytes are a valid `OcMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static OcMap g_oc_classes` (src/objcclass.c:829).
static G_OC_CLASSES: crate::util::RacyCell<OcMap> =
    // SAFETY: all-zero bytes are a valid `OcMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static OcMap g_oc_protocols` (src/objcclass.c:830).
static G_OC_PROTOCOLS: crate::util::RacyCell<OcMap> =
    // SAFETY: all-zero bytes are a valid `OcMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static OcMap g_oc_skipped` (src/objcclass.c:831).
static G_OC_SKIPPED: crate::util::RacyCell<OcMap> =
    // SAFETY: all-zero bytes are a valid `OcMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static OcMap g_oc_deferred` (src/objcclass.c:832).
static G_OC_DEFERRED: crate::util::RacyCell<OcMap> =
    // SAFETY: all-zero bytes are a valid `OcMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static OcMap g_oc_twins` (src/objcclass.c:833).
static G_OC_TWINS: crate::util::RacyCell<OcMap> =
    // SAFETY: all-zero bytes are a valid `OcMap`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcclass.c:834
/// C `static pthread_mutex_t g_oc_twin_lock` (src/objcclass.c:834).
static G_OC_TWIN_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(int) g_oc_twin_count` (src/objcclass.c:835).
static G_OC_TWIN_COUNT: crate::util::RacyCell<AtomicI32> =
    // SAFETY: all-zero bytes are a valid `AtomicI32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static OcLoad * g_oc_loads` (src/objcclass.c:836).
static G_OC_LOADS: core::sync::atomic::AtomicPtr<OcLoad> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_oc_loads_n` (src/objcclass.c:837).
static G_OC_LOADS_N: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_oc_loads_cap` (src/objcclass.c:837).
static G_OC_LOADS_CAP: AtomicUsize = AtomicUsize::new(0);

/// C `static uint64_t g_oc_defining` (src/objcclass.c:838).
static G_OC_DEFINING: AtomicU64 = AtomicU64::new(0);

/// C `static _Atomic(OcDead *) g_oc_dead` (src/objcclass.c:839).
static G_OC_DEAD: crate::util::RacyCell</* _Atomic OcDead * */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic OcDead * */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `oc_defined` (src/objcclass.c:841).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_defined(cls: u64) -> *mut OcDefined {
    todo!("port oc_defined")
}

/// Port of C `ocerz_objcbridge_is_defined` (src/objcclass.c:847).
pub fn objcbridge_is_defined(cls: u64) -> i32 {
    todo!("port ocerz_objcbridge_is_defined")
}

/// Port of C `oc_dead_imp` (src/objcclass.c:855).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_dead_imp(self_: *mut c_void, cmd: *mut c_void) {
    todo!("port oc_dead_imp")
}

/// Port of C `ocerz_objcbridge_dead_imp` (src/objcclass.c:870).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_dead_imp() -> *mut c_void {
    todo!("port ocerz_objcbridge_dead_imp")
}

/// Port of C `ocerz_objcbridge_dead_guest_imp` (src/objcclass.c:875).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_dead_guest_imp(cls: *mut c_void, sel: *mut c_void) -> u64 {
    todo!("port ocerz_objcbridge_dead_guest_imp")
}

/// Port of C `oc_bury` (src/objcclass.c:884).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_bury(
    cls: *mut c_void,
    clsname: *const c_char,
    meta: i32,
    sel: *mut c_void,
    types: *const c_char,
    why: *const c_char,
    imp: u64,
) -> *mut c_void {
    todo!("port oc_bury")
}

/// Port of C `oc_imp` (src/objcclass.c:904).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_imp(
    cls: *mut c_void,
    clsname: *const c_char,
    meta: i32,
    sel: *mut c_void,
    types: *const c_char,
    imp: u64,
) -> *mut c_void {
    todo!("port oc_imp")
}

/// Port of C `oc_alloc` (src/objcclass.c:923).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_alloc(bytes: usize, what: *const c_char, clsname: *const c_char) -> *mut c_void {
    todo!("port oc_alloc")
}

/// C `OC_LISTS_MAX` (src/objcclass.c:943).
const OC_LISTS_MAX: u64 = 64u64;

/// Port of C `oc_sublists` (src/objcclass.c:945).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_sublists(tagged: u64, lists: *mut u64) -> i32 {
    todo!("port oc_sublists")
}

/// Port of C `oc_methods` (src/objcclass.c:965).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_methods(tagged: u64, cls: *mut c_void, clsname: *const c_char, meta: i32, load: *mut u64) -> *mut c_void {
    todo!("port oc_methods")
}

/// Port of C `oc_protocol_methods` (src/objcclass.c:1006).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_protocol_methods(proto: *mut c_void, list: u64, required: i32, instance: i32, name: *const c_char) {
    todo!("port oc_protocol_methods")
}

/// Port of C `oc_attrs` (src/objcclass.c:1022).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_attrs(
    attrs: u64,
    out: *mut ObjcAttribute,
    storage: *mut c_char,
    len: usize,
    owner: *const c_char,
    prop: *const c_char,
) -> i32 {
    todo!("port oc_attrs")
}

/// Port of C `oc_protocol_properties` (src/objcclass.c:1032).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_protocol_properties(proto: *mut c_void, list: u64, instance: i32, name: *const c_char) {
    todo!("port oc_protocol_properties")
}

/// Port of C `oc_protocol_extended_types` (src/objcclass.c:1048).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_protocol_extended_types(proto: *mut c_void, gp: *const ObjcProtocol, name: *const c_char) {
    todo!("port oc_protocol_extended_types")
}

/// Port of C `oc_protocol` (src/objcclass.c:1071).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_protocol(ref_: u64, depth: i32) -> *mut c_void {
    todo!("port oc_protocol")
}

/// Port of C `oc_protocol_list` (src/objcclass.c:1115).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_protocol_list(tagged: u64, owner: *const c_char) -> *mut c_void {
    todo!("port oc_protocol_list")
}

/// C `OcSect` (objcclass.c:1133).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcSect {
    pub addr: u64,
    pub size: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(OcSect, addr) == 0);
    assert!(core::mem::offset_of!(OcSect, size) == 8);
    assert!(core::mem::size_of::<OcSect>() == 16);
    assert!(core::mem::align_of::<OcSect>() == 8);
};

impl Default for OcSect {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcImage` (objcclass.c:1138).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct OcImage {
    pub classlist: OcSect,
    pub nlclslist: OcSect,
    pub catlist: OcSect,
    pub catlist2: OcSect,
    pub nlcatlist: OcSect,
    pub protolist: OcSect,
    pub protorefs: OcSect,
    pub imageinfo: OcSect,
}

const _: () = {
    assert!(core::mem::offset_of!(OcImage, classlist) == 0);
    assert!(core::mem::offset_of!(OcImage, nlclslist) == 16);
    assert!(core::mem::offset_of!(OcImage, catlist) == 32);
    assert!(core::mem::offset_of!(OcImage, catlist2) == 48);
    assert!(core::mem::offset_of!(OcImage, nlcatlist) == 64);
    assert!(core::mem::offset_of!(OcImage, protolist) == 80);
    assert!(core::mem::offset_of!(OcImage, protorefs) == 96);
    assert!(core::mem::offset_of!(OcImage, imageinfo) == 112);
    assert!(core::mem::size_of::<OcImage>() == 128);
    assert!(core::mem::align_of::<OcImage>() == 8);
};

impl Default for OcImage {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `oc_scan` (src/objcclass.c:1149).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_scan(mh: *const u8, slide: i64, im: *mut OcImage) {
    todo!("port oc_scan")
}

/// Port of C `oc_ro_name` (src/objcclass.c:1198).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_ro_name(ro: u64) -> *const c_char {
    todo!("port oc_ro_name")
}

/// Port of C `oc_class_label` (src/objcclass.c:1204).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_class_label(cls: u64) -> *const c_char {
    todo!("port oc_class_label")
}

/// Port of C `oc_ro_copy` (src/objcclass.c:1215).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_ro_copy(ro: u64, methods: *mut c_void, protocols: *mut c_void, clsname: *const c_char) -> *mut u8 {
    todo!("port oc_ro_copy")
}

/// Port of C `oc_install_pair` (src/objcclass.c:1237).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_install_pair(
    addr: u64,
    c: *const ObjcClass,
    ro: *const ObjcRo,
    mc: *const ObjcClass,
    mro: *const ObjcRo,
    name: *const c_char,
    load: *mut u64,
) {
    todo!("port oc_install_pair")
}

/// Port of C `oc_record` (src/objcclass.c:1258).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_record(addr: u64, meta: u64, load: u64, name: *const c_char) {
    todo!("port oc_record")
}

/// Port of C `oc_note_twin` (src/objcclass.c:1266).
fn oc_note_twin(addr: u64, meta: u64, ro: u64) {
    todo!("port oc_note_twin")
}

/// Port of C `ocerz_objcbridge_unrealized_ro` (src/objcclass.c:1292).
pub fn objcbridge_unrealized_ro(cls: u64) -> u64 {
    todo!("port ocerz_objcbridge_unrealized_ro")
}

/// Port of C `ocerz_objcbridge_note_twin` (src/objcclass.c:1302).
pub fn objcbridge_note_twin(cls: u64, ro: u64) {
    todo!("port ocerz_objcbridge_note_twin")
}

/// Port of C `ocerz_objcbridge_guest_twin` (src/objcclass.c:1309).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_guest_twin(native: *const c_void) -> u64 {
    todo!("port ocerz_objcbridge_guest_twin")
}

/// Port of C `oc_read_pair` (src/objcclass.c:1320).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_read_pair(addr: u64, c: *mut ObjcClass, ro: *mut ObjcRo, mc: *mut ObjcClass, mro: *mut ObjcRo) -> i32 {
    todo!("port oc_read_pair")
}

/// Port of C `oc_define_class` (src/objcclass.c:1327).
fn oc_define_class(addr: u64, image_flags: u32) {
    todo!("port oc_define_class")
}

/// Port of C `oc_prepare_locked` (src/objcclass.c:1394).
fn oc_prepare_locked(addr: u64, depth: i32) -> i32 {
    todo!("port oc_prepare_locked")
}

/// Port of C `oc_late_define_locked` (src/objcclass.c:1417).
fn oc_late_define_locked(addr: u64, depth: i32) {
    todo!("port oc_late_define_locked")
}

/// Port of C `ocerz_objcbridge_ensure_object` (src/objcclass.c:1446).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_ensure_object(obj: *mut c_void) {
    todo!("port ocerz_objcbridge_ensure_object")
}

/// Port of C `ocerz_objcbridge_ensure_class` (src/objcclass.c:1470).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_ensure_class(cls: *mut c_void) {
    todo!("port ocerz_objcbridge_ensure_class")
}

/// Port of C `ocerz_objcbridge_prepare_class` (src/objcclass.c:1480).
pub fn objcbridge_prepare_class(addr: u64) -> i32 {
    todo!("port ocerz_objcbridge_prepare_class")
}

/// Port of C `oc_peek` (src/objcclass.c:1490).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_peek(haddr: u64, out: *mut u64) -> i32 {
    todo!("port oc_peek")
}

/// Port of C `ocerz_objcbridge_guest_swift_object` (src/objcclass.c:1497).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_guest_swift_object(obj: *const c_void) -> i32 {
    todo!("port ocerz_objcbridge_guest_swift_object")
}

/// Port of C `ocerz_objcbridge_swift_destroy_fault` (src/objcclass.c:1511).
pub fn objcbridge_swift_destroy_fault(pc: u64, context: u64) -> i32 {
    todo!("port ocerz_objcbridge_swift_destroy_fault")
}

/// Port of C `ocerz_objcbridge_swift_destroy` (src/objcclass.c:1520).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_swift_destroy(object: *mut c_void, destroy: u64) {
    todo!("port ocerz_objcbridge_swift_destroy")
}

/// Port of C `oc_category_class` (src/objcclass.c:1547).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_category_class(cat: *const ObjcCategory, addr: u64) -> *mut c_void {
    todo!("port oc_category_class")
}

/// Port of C `oc_category_methods` (src/objcclass.c:1561).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_category_methods(cls: *mut c_void, list: u64, meta: i32, catname: *const c_char) {
    todo!("port oc_category_methods")
}

/// Port of C `oc_category_properties` (src/objcclass.c:1582).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_category_properties(cls: *mut c_void, list: u64, catname: *const c_char) {
    todo!("port oc_category_properties")
}

/// Port of C `oc_define_category` (src/objcclass.c:1598).
fn oc_define_category(addr: u64, image_flags: u32) {
    todo!("port oc_define_category")
}

/// Port of C `oc_queue_load` (src/objcclass.c:1622).
fn oc_queue_load(cls: u64, imp: u64, category: i32) {
    todo!("port oc_queue_load")
}

/// Port of C `oc_schedule_class` (src/objcclass.c:1639).
fn oc_schedule_class(cls: u64) {
    todo!("port oc_schedule_class")
}

/// Port of C `oc_schedule_category` (src/objcclass.c:1653).
fn oc_schedule_category(addr: u64, image_flags: u32) {
    todo!("port oc_schedule_category")
}

/// C `static _Bool (*)(void *, const char **) g_oc_prev_image_name` (src/objcclass.c:1678).
static G_OC_PREV_IMAGE_NAME: crate::util::RacyCell<
    Option<unsafe extern "C" fn(*mut c_void, *mut *const c_char) -> bool>,
> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*mut c_void, *mut *const c_char) -> bool>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `oc_guest_image_name` (src/objcclass.c:1680).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_guest_image_name(cls: *mut c_void, out: *mut *const c_char) -> bool {
    todo!("port oc_guest_image_name")
}

/// Port of C `oc_hook_image_names` (src/objcclass.c:1692).
fn oc_hook_image_names() {
    todo!("port oc_hook_image_names")
}

/// Port of C `ocerz_objcbridge_define_images` (src/objcclass.c:1702).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_define_images(mhs: *const *const u8, slides: *const i64, n: i32) -> i32 {
    todo!("port ocerz_objcbridge_define_images")
}

/// Port of C `ocerz_objcbridge_swift_only` (src/objcclass.c:1815).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_swift_only(mh: *const u8) {
    todo!("port ocerz_objcbridge_swift_only")
}

/// Port of C `ocerz_objcbridge_define_image` (src/objcclass.c:1822).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_define_image(mh: *const u8, slide: i64) -> i32 {
    todo!("port ocerz_objcbridge_define_image")
}

/// Port of C `oc_run_load_list` (src/objcclass.c:1827).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_run_load_list(vm: *mut Vm, loads: *const OcLoad, n: usize, stack_top: u64) -> i32 {
    todo!("port oc_run_load_list")
}

/// C `static _Atomic(int) g_oc_swift_bases_connected` (src/objcclass.c:1846).
static G_OC_SWIFT_BASES_CONNECTED: crate::util::RacyCell<AtomicI32> =
    // SAFETY: all-zero bytes are a valid `AtomicI32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `oc_connect_swift_bases` (src/objcclass.c:1848).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn oc_connect_swift_bases(vm: *mut Vm, stack_top: u64) {
    todo!("port oc_connect_swift_bases")
}

/// Port of C `ocerz_objcbridge_run_loads` (src/objcclass.c:1862).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_run_loads(vm: *mut Vm, stack_top: u64) -> i32 {
    todo!("port ocerz_objcbridge_run_loads")
}

/// Port of C `ocerz_objcbridge_run_image_loads` (src/objcclass.c:1884).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_run_image_loads(vm: *mut Vm, mh: *const u8, stack_top: u64) -> i32 {
    todo!("port ocerz_objcbridge_run_image_loads")
}
