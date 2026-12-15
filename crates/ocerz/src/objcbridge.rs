//! Objective-C message sends and formatted output, crossed from an x86 guest into
//! the host's native arm64 runtime.
//!
//! ---- one runtime, the host's ----
//! In native mode no x86 libobjc exists.  A guest's classes are the host's own:
//! _OBJC_CLASS_$_NSString binds to the native class object, a constant string's
//! isa to the native constant-string class, and an object any native method hands
//! back is an address the guest can hold because native mode runs in the identity
//! map.  What the guest cannot do is send a message, because objc_msgSend is a
//! trampoline into whatever method implementation the selector finds, and the
//! arguments of that implementation are in x86 registers.  So every send is a
//! crossing whose signature is not known until the send arrives, and the runtime
//! that is about to run the method is asked for it.  A class the guest itself
//! defines is made the native runtime's own before any guest code runs
//! (src/objcclass.c), so a send to a guest object is the same crossing, and the
//! native objc_msgSend it ends in reaches the guest's method through a callback
//! slot.
//!
//! ---- selectors ----
//! A selector is compared by address.  The guest's @selector(length) is a word in
//! its __objc_selrefs pointing at the string "length" inside its own image, and
//! the native runtime's SEL for the same name is a different address, so a guest
//! that compared _cmd against its own selref, or handed its selref to native code
//! that keys a table by SEL, would see two selectors.  ocerz_objcbridge_fix_selrefs
//! rewrites every selref of an image to sel_registerName of its string after the
//! image's fixups and before any guest code runs, which makes every selector the
//! guest holds the native one.  A sel_registerName copies the name, so nothing
//! native points into guest memory afterwards.  The legacy fixup-message ABI's
//! __objc_msgrefs pairs get the same rewrite of their selector word; their
//! implementation word stays bound to objc_msgSend_fixup, which is a stub record
//! and names itself when called, because no current compiler emits one.  Cache
//! mode is untouched: there the guest runs the translated x86 runtime, which
//! canonicalizes its own images.
//!
//! ---- a send ----
//! x86-64's objc_msgSend takes the receiver in rdi and the selector in rsi, the
//! method's own arguments after them in the usual System V places, so the method
//! signature is exactly the rest of the crossing's signature.  It comes from the
//! native runtime: object_getClass of the receiver, which understands tagged
//! pointers because it is the runtime that made them, then class_getInstanceMethod
//! of that class and the selector, and method_getTypeEncoding.  A class receiver's
//! class is its metaclass, whose instance methods are the class methods, so +alloc
//! and +stringWithFormat: are found the same way.  class_getInstanceMethod runs a
//! class's method resolver, so a method added lazily is found too.  The call
//! itself goes to the host's objc_msgSend under that signature with the receiver
//! and selector as its first two pointer arguments: native objc_msgSend leaves
//! every argument register and the stack untouched and jumps to the
//! implementation, which is what makes one engine crossing correct for every
//! method.
//!
//! The encoding is turned into the ABI notation once per class and selector and
//! parsed once per distinct notation.  Both tables are append-only hash tables
//! whose buckets are atomic list heads: a lookup reads without a lock, an insert
//! takes the one mutex and checks its bucket again before linking a complete
//! entry, and nothing is ever freed, so a notation or an entry, once a thread has
//! seen it, stays valid for the life of the process and a bridge frame may point
//! at it.  Methods share notations heavily - most of NSString is p(pp), L(pp) or p(ppp) -
//! so the parsed signatures, about 1.4 kilobytes each, are shared too.
//!
//! ---- encodings ----
//! The encoding read is arm64's, since it is the native runtime's, and it
//! converts class by class: c b, C B, s h, S H, i i, I u, q l, Q L, f f, d d, v
//! as a result only, and * @ # : and any pointer p.  l and L are 32-bit in an
//! encoding and become i and u.  B is BOOL on arm64, where BOOL is bool, while an
//! x86 guest's BOOL is a signed char, and it becomes b, as the API database writes
//! it: the two agree on every canonical value, and a guest that passes a BOOL
//! other than 0 or 1 hands a native bool a value its callee does not expect, which
//! is written down rather than normalized.  A structure {name=members} becomes
//! the engine's braces, nested structures nested, an array member flattened into
//! that many members, field names in quotes skipped.  Type qualifiers r n N o O R
//! V and A and the frame offsets between types are skipped.  A pointer is p
//! whatever it points at, and an array argument is a pointer.  A union whose
//! members are all integers and pointers, nested structures, unions and arrays
//! of them included, is bytes on both sides: x86_64 classes every eightbyte of
//! it INTEGER and arm64 sees a composite with no floating-point member, so it
//! becomes as many integers of its own alignment as fill its size, inside
//! braces where it is an argument or a result and among the enclosing
//! structure's members where it is one.  Chromium's -[WebMenuRunner
//! selectedMenuItemIndex] answers a std::optional<int>, {optional<int>=(?=ci)B},
//! which became {ib}, and an Electron app stopped as a <select> opened.  A union
//! with a float or a double in it, a
//! bitfield, a long double, a complex number, a 128-bit integer, an unknown type,
//! a structure whose members the encoding omits, void where a value belongs, more
//! than sixteen arguments, and anything the ABI engine refuses to lay out, such as
//! a structure of more than sixteen members, stop the send with the class, the
//! selector, the encoding and the reason, and OCERZ_BRIDGE_UNIMPL_EXIT.
//!
//! A bitfield's width is all an encoding gives, not the type it is declared
//! with, so in general its storage cannot be laid out from it.  The exception is
//! a structure g_ob_bitfield_structs names, whose header fixes the layout on both
//! architectures: NSDecimal, {?=b8b4b1b1b18[8S]}, is five unsigned int bitfields
//! that fill exactly one 32-bit word followed by eight unsigned shorts, twenty
//! bytes aligned to four on x86_64 and arm64 alike, so it becomes {uHHHHHHHH}.
//! Swift's Decimal is NSDecimal, and its overlay makes and reads NSDecimalNumber
//! through -initWithDecimal: and -decimalValue.
//!
//! A block, @? as an argument or a result, becomes class k with empty braces,
//! k{}, because an encoding says nothing about a block's own arguments and the
//! block carries its signature itself; the ABI engine hands native code a
//! wrapper of a guest block and guest code a view of a native one
//! (ocerz/blocks.h), and the same notation is what a guest method's
//! implementation is bound under, so a native caller's block reaches a guest
//! method as a block the guest can call.  A @? inside a structure stays a
//! pointer.  A block result of a send is borrowed, as a getter's is.  A function
//! pointer, ^?, crosses as a pointer when it is null or native; a guest one is
//! x86 code with no signature an encoding could give it, so it stops the send by
//! name, since native code calling it would jump into x86 bytes.  The exception
//! is a selector whose documentation fixes the function's type, the comparator
//! of sortSubviewsUsingFunction:context: and the sorted-array methods, which
//! g_ob_fnargs lists: there the argument is written as a callback with that
//! signature, and the guest function crosses as a trampoline.  A guest stack
//! block sent -copy, which manual reference counting does, is copied the way
//! _Block_copy copies one, guest-side, since the native method would run its
//! x86 copy helper.
//!
//! ---- results the two ABIs return differently ----
//! System V returns a structure of more than sixteen bytes in memory the caller
//! provides, and an x86 compiler therefore sends such a message with
//! objc_msgSend_stret, whose hidden result pointer comes first in rdi and pushes
//! the receiver to rsi and the selector to rdx.  Apple's arm64 has no _stret
//! variant: the same objc_msgSend returns a large structure through x8, and a
//! small aggregate of doubles such as a CGRect in d0 to d3.  The engine already
//! does both halves when a signature's result is a structure: it takes the
//! guest's pointer ahead of every integer argument, hands native code a buffer of
//! its own in x8, and copies the result through the guest's pointer.  So a
//! _stret send is an ordinary send under the same signature, and the only check
//! is that the two agree.  A _stret send of a method whose result System V
//! returns in registers, and a plain send of one it returns in memory, are sends
//! the guest's compiler could not have made for this method, and the guest's
//! registers do not hold what the signature says, so both stop by name.  x86-64
//! uses objc_msgSend_fpret only for a long double result and objc_msgSend_fp2ret
//! only for a long double complex one, and neither crosses.
//!
//! ---- super ----
//! objc_msgSendSuper and objc_msgSendSuper2 take a pointer to a struct objc_super,
//! the receiver and a class, where objc_msgSend takes the receiver; the first
//! looks the method up starting at that class and the second at its superclass.
//! The structure is guest memory the native runtime can read as it is, so the
//! pointer is passed through, the native super entry replaces it with the
//! receiver before the implementation runs, and the signature comes from the
//! class the native entry will search.  The _stret forms take the result pointer
//! first, as objc_msgSend_stret does.
//!
//! ---- nil ----
//! A message to nil does nothing and answers zero.  rax, rdx, xmm0 and xmm1 are
//! zeroed, which covers every place System V returns a scalar or a small
//! structure.  A _stret send to nil sets rax to the result pointer as the ABI
//! requires, and zeroes the structure only when its size can be known: a super
//! send names a class to look the method up in, while a plain send to nil has no
//! class and therefore no signature, and its result memory is left as the guest
//! had it.
//!
//! ---- forwarding ----
//! A selector with no method is forwarded natively, and forwarding still needs
//! the arguments where the signature puts them.  The runtime first asks the
//! receiver forwardingTargetForSelector:, and so does the send: a target that is
//! neither nil nor the receiver itself is where the runtime will resend the
//! message with the same arguments, so the signature is the target's method's,
//! and a target with no method of that name is asked the same two questions in
//! turn, up to eight targets deep.  The receiver therefore answers
//! forwardingTargetForSelector: twice, once to the send and once to the
//! runtime.  With no target, the signature is the receiver's own answer to
//! methodSignatureForSelector:, called through native objc_msgSend, with its
//! methodReturnType and each getArgumentTypeAtIndex: concatenated into an
//! encoding.  Either answer can depend on the instance, as a proxy's does, so
//! both are asked on every forwarded send and never cached.  A nil answer is an
//! unrecognized selector, which natively raises an exception that nothing in
//! the guest can catch, so it stops the send naming the class and the selector.
//!
//! ---- variadic methods ----
//! No encoding says a method is variadic, and Apple's arm64 puts every variadic
//! argument in an eight-byte stack slot where a fixed argument would go in a
//! register, so the Foundation methods declared with an ellipsis are listed here
//! by selector, each checked against the SDK's own declaration:
//! NS_FORMAT_FUNCTION or NS_REQUIRES_NIL_TERMINATION, or a trailing ellipsis where
//! the header gives no attribute.  A format method's variadic arguments are what
//! the format argument's conversions say, read natively out of the NSString; for
//! the validated-format methods that is the validFormatSpecifiers argument, which
//! is the one their attribute names, for the attributed-string ones the format's
//! string, and for predicateWithFormat: and expressionWithFormat: the predicate
//! dialect, where %K is an object and a quoted %@ is text.  encodeValuesOfObjCTypes:
//! and decodeValuesOfObjCTypes: take one pointer per type in their type list.  A
//! nil-terminated method's are pointers up to and including the first nil, and
//! none at all when the last named argument is already nil.  NSGradient's
//! initWithColorsAndLocations: takes pairs, a color and then a CGFloat location,
//! the first color being its last named argument, up to a nil color; a double
//! comes from where System V put a double, in the XMM save area or on the stack.
//! The engine gathers
//! them from wherever System V put them, continuing after the named arguments
//! through ocerz_abi_va_start and ocerz_abi_va_arg, and they go on the native
//! stack after the named arguments' own, one slot each.  A selector in the list
//! whose method does not have the listed argument as an object is some other
//! class's fixed method of the same name, and is sent as one.
//!
//! ---- formatted output ----
//! printf, fprintf, sprintf, snprintf, asprintf, dprintf, __sprintf_chk,
//! __snprintf_chk, warn, err and their kin, NSLog, CFStringCreateWithFormat and
//! CFStringAppendFormat are veneers over their v forms, which every one of them
//! has, and the v forms themselves, NSLogv and the CoreFoundation ...AndArguments
//! calls included, take the guest's va_list the same way.  The named arguments
//! cross as an ordinary signature; the format string, read straight from guest
//! memory for C and natively for a CFString or NSString, says what follows; the
//! variadic arguments are gathered into eight-byte slots; and the address of the
//! slots is the v form's va_list, because an Apple arm64 va_list is nothing but a
//! pointer to such slots.  The v form's result is the veneer's result, and errno
//! is left as the native call left it.
//!
//! A conversion takes one slot and a * width or precision one slot before it.  An
//! integer conversion is an int, sign-extended from its low half, unless its
//! length says long, long long, quad, intmax_t, size_t or ptrdiff_t, when it is
//! the whole word; hh and h are an int, since that is what a variadic char or
//! short is promoted to, and L on an integer conversion is an int, which is what
//! both Apple's printf and CoreFoundation read for it.  D, O and U are long in C
//! and a 32-bit int in a CoreFoundation format, which is what each reads on this
//! host.  %c and %C are an int, %s and %S a pointer followed, %p a word printed
//! and never converted, %@ an object, the floating conversions a double.  A
//! positional conversion, %1$@, takes the argument its position names, so the
//! arguments are gathered in position order, as many as the highest position,
//! and a format that leaves a position unused or mixes positional and
//! sequential conversions is refused.  A
//! long double conversion, %n, and a conversion the
//! dialect does not have are refused with the export and the format, because a
//! guess at any of them reads the wrong slot for every argument after it.  The
//! crossing's rounding mode is the default one, as for every crossing, so a
//! double prints as it would in a native process whatever MXCSR the guest set.
//!
//! ---- exceptions ----
//! The frames between an Objective-C throw and its @catch are the guest's, x86
//! frames on the guest's stack, which only an x86 unwinder can walk, so the
//! guest's exceptions are the guest's C++ runtime's: runtime/guest's libc++abi
//! and libunwind, which binding any of libobjc's exception calls loads
//! (src/dyld.c).  Apple's open-source libobjc builds its exceptions on the C++
//! runtime in the same way, and these follow it.  objc_exception_throw retains
//! the object, allocates a 32-byte exception, the object and then a type_info
//! naming its class, with __cxa_allocate_exception, and enters __cxa_throw with a
//! destructor that releases the object; objc_exception_rethrow,
//! objc_begin_catch, objc_end_catch, objc_terminate and __objc_personality_v0
//! enter __cxa_rethrow, __cxa_begin_catch, __cxa_end_catch, std::terminate and
//! __gxx_personality_v0 with the guest's registers as they are.  Each jumps
//! rather than calls, so no host frame is left under the guest's unwinding.
//!
//! The C++ runtime matches a @catch clause by calling the can_catch entry of the
//! clause's type_info vtable.  Every type the guest can name has a vtable of
//! guest memory: objc_ehtype_vtable, which the compiler points the types it emits
//! for a guest's own classes at, and _OBJC_EHTYPE_id and the _OBJC_EHTYPE_$_
//! exports of CoreFoundation and CloudKit, which are variables of the
//! synthesized images built around one shared vtable page, since the host's are
//! arm64 objects with arm64 entries (src/vdylib.c).  Their entries lead to
//! ocerz's trampolines: can_catch answers whether the thrown object's class is
//! the clause's or a subclass of it, a class of zero meaning id, and the rest
//! answer false.  A thrown type is recognized by that vtable, so a C++
//! exception never matches an Objective-C clause.  Guest classes keep their
//! addresses in the native runtime, so a clause naming one compares directly.
//!
//! An exception native code raises unwinds the host stack, where above the
//! native frames lie the send handler and ocerz's own frames.  Each send runs
//! its native call inside ocerz_objc_guarded (src/objcguard.s) whenever the
//! guest's C++ runtime is loaded, a frame whose personality claims any
//! exception, so the native frames' cleanups run on the way to it, and
//! ocerz_objc_guard_landed takes an Objective-C one's object with the host
//! C++ runtime's catch calls and retains it.  The send then throws that object
//! into the guest from the send's own call site, as though objc_msgSend had
//! thrown it.  Any other exception is rethrown past the guard.  An exception
//! that reaches the edge of a callback native code made into the guest, or the
//! end of the guest's frames, is uncaught: the guest's terminate handler, which
//! the first throw installs, hands an Objective-C one to the uncaught-exception
//! handler the guest set, or to ocerz's, and aborts, as the native runtime does.
//! Without runtime/guest the exception calls name themselves, as before.
//!
//! The native runtime's own uncaught-exception path is still there for a native
//! exception raised where nothing guards it.  ocerz_objcbridge_install_uncaught puts ocerz's handler there,
//! once, when a guest that links libobjc is loaded: it prints the exception's name
//! and reason and the innermost crossing, which for a send is the selector, as
//! "ocerz: bridge: uncaught Objective-C exception <name>: <reason> during <sym>",
//! then calls the handler it displaced, CoreFoundation's, which prints the usual
//! termination message and the NSSetUncaughtExceptionHandler handler, and returns
//! to the runtime, which aborts as it would natively.  A guest's own
//! objc_setUncaughtExceptionHandler interns its handler as a v(p) callback and
//! installs that natively in ocerz's place, and a null one puts ocerz's back; the
//! guest is answered with the handler it set before, or null, never with a native
//! function it could not call.
//!
//! ---- the Swift runtime ----
//! A Swift guest brings its own runtime: runtime/guest supplies the x86
//! libswiftCore of the swift.org toolchain in place of the host's, so every
//! Swift call stays guest code and only that runtime's Objective-C calls cross.
//! Most are ordinary crossings.  Five kinds are handled here.
//!
//! The runtime installs three hooks, objc_setHook_getClass,
//! objc_setHook_getImageName and objc_setHook_lazyClassNamer, each given the new
//! hook and an address that receives the old one so the new hook can chain to
//! it.  A guest hook is x86 code and the hook it displaces is native, and
//! neither side can call the other's.  So the first time the guest sets one,
//! ocerz installs a native wrapper of its own instead, which calls the guest's
//! hook through a callback slot and falls back to the native hook it displaced;
//! each later set only changes which guest function the wrapper calls.  The
//! guest's old-hook word receives the guest hook set before, or, the first time,
//! a three-byte guest function answering zero (xor eax, eax; ret), which a
//! getClass or getImageName hook reads as no and the namer as no name.  The
//! chain runs through the guest's hooks, newest first, then the native ones.
//!
//! Classes the runtime builds while running, generic instantiations and classes
//! whose metadata initializer has to run first, reach libobjc through
//! objc_readClassPair and _objc_realizeClassFromSwift.  Both specials hand the
//! class to ocerz_objcbridge_prepare_class first, which gives it the method list
//! and class_ro_t copies an image's classes get (src/objcclass.c), and only then
//! make the native call.  _objc_realizeClassFromSwift also takes the address the
//! class was known at before, and that is passed on only when the class had
//! been defined already: one prepared just now was never known to the native
//! runtime at any address.  A class either special registers is checked for a
//! native twin of the same name afterwards, as an image's classes are.
//!
//! The guest's lookups of a class by name, objc_getClass, objc_lookUpClass,
//! objc_getRequiredClass, objc_getMetaClass and Foundation's NSClassFromString,
//! go through one function, ob_class_by_name, which decides two things in
//! turn.  A class g_ob_hidden_classes names is not there for the guest: the
//! lookups answer nil for it, and objc_getRequiredClass, which libobjc ends the
//! process in when the class is missing, stops it by name.  NSClassFromString
//! takes an NSString, so its answer is checked by the class's name after the
//! call instead of its argument before.  Any other answer is the native one,
//! except that a native class is swapped for the guest class of the same name
//! when src/objcclass.c has recorded one, because the native runtime keeps the
//! native Swift runtime's class for every name the two runtimes share.
//! class_setSuperclass, with which the guest runtime moves its
//! __SwiftNativeNS*Base classes under Foundation's, retires every cached send
//! signature, since a method a class inherited may now come from elsewhere.
//!
//! objc_opt_self, objc_opt_class, objc_alloc, objc_alloc_init,
//! objc_allocWithZone and every plain send make sure the receiver's class is
//! defined before the native runtime sees it (ocerz_objcbridge_ensure_object),
//! for the reason src/objcclass.c gives under Swift classes.
//!
//! objc_release is a special too.  On Darwin the Swift runtime frees an
//! AnyObject value with a plain objc_release, and every element of an array of
//! class instances is stored as one; libobjc hands a Swift object on to
//! swift_release.  In native mode that is the native swift_release, which at a
//! count of zero calls the class's destroy function, x86 code.  src/objcclass.c
//! makes that call work through a fault, at a few microseconds each, so a
//! guest's own objc_release of an object ocerz_objcbridge_guest_swift_object
//! recognizes jumps to the guest libswiftCore's swift_release instead, with the
//! guest's return address left where it is, and every other object takes the
//! native call.  A million objects freed through arrays took 5.5 s through the
//! fault and take 130 ms through the jump, against 52 ms under Rosetta.
//! Retains are not routed: both runtimes keep a Swift object's count in the
//! same 64-bit header word, so a native retain, or a release that does not
//! reach zero, is already the right one.
//!
//! The one hidden class is NSIndirectTaggedPointerString.  The Swift runtime
//! bridges a string literal to an NSString by asking
//! NSIndirectTaggedPointerString, found by name, for
//! +newIndirectTaggedNSStringWithConstantNullTerminatedASCIIBytes_:length_:,
//! and the native class makes an arm64 tagged pointer even with
//! OBJC_DISABLE_TAGGED_POINTERS set: tag in bit 63 and a payload scrambled per
//! process.  x86_64 Swift takes bit 0 for the tag, so it read through about
//! half of those strings as objects, a wild pointer with bit 63 set, and
//! handed the rest to native code, which with tagged pointers switched off
//! faults on them inside objc_msgSend.  Without the class the runtime takes the
//! path it takes on a system that lacks one and makes a string object of its
//! own.
//!
//! ---- what every crossing here shares ----
//! A send raises a bridge frame before it touches the receiver, naming the export,
//! and once the method is known names the selector and the notation, so a fault
//! inside a native method is reported against the message that ran it.  The frame
//! is lowered after the call returns and before pending guest signals are
//! delivered, which every crossing does last.  A refusal is a line on stderr and
//! OCERZ_BRIDGE_UNIMPL_EXIT, never a call made under a guessed signature.
//! OCERZ_OBJCLOG prints each send's class, selector and notation as it crosses.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::abi::AbiCall;
use crate::abi::AbiSig;
use crate::cpu::Cpu;
use crate::vdylib::VdylibHostSym;
use crate::vm::Vm;

/// C `OCERZ_OBJC_OK`.
pub const OBJC_OK: u32 = 0;

/// C `OCERZ_OBJC_UNION`.
pub const OBJC_UNION: u32 = 1;

/// C `OCERZ_OBJC_BITFIELD`.
pub const OBJC_BITFIELD: u32 = 2;

/// C `OCERZ_OBJC_LONG_DOUBLE`.
pub const OBJC_LONG_DOUBLE: u32 = 3;

/// C `OCERZ_OBJC_COMPLEX`.
pub const OBJC_COMPLEX: u32 = 4;

/// C `OCERZ_OBJC_INT128`.
pub const OBJC_INT128: u32 = 5;

/// C `OCERZ_OBJC_UNKNOWN`.
pub const OBJC_UNKNOWN: u32 = 6;

/// C `OCERZ_OBJC_OPAQUE`.
pub const OBJC_OPAQUE: u32 = 7;

/// C `OCERZ_OBJC_VOID_VALUE`.
pub const OBJC_VOID_VALUE: u32 = 8;

/// C `OCERZ_OBJC_TOO_MANY_ARGS`.
pub const OBJC_TOO_MANY_ARGS: u32 = 9;

/// C `OCERZ_OBJC_TOO_LONG`.
pub const OBJC_TOO_LONG: u32 = 10;

/// C `OCERZ_OBJC_ENGINE`.
pub const OBJC_ENGINE: u32 = 11;

/// C `OCERZ_OBJC_MALFORMED`.
pub const OBJC_MALFORMED: u32 = 12;

/// C `OCERZ_OBJC_NOT_METHOD`.
pub const OBJC_NOT_METHOD: u32 = 13;

/// C `OCERZ_OBJC_NULL`.
pub const OBJC_NULL: u32 = 14;

/// C `OCERZ_OBJC_BAD_LIST`.
pub const OBJC_BAD_LIST: u32 = 15;

/// C `OCERZ_OBJC_CYCLE`.
pub const OBJC_CYCLE: u32 = 16;

/// C `OCERZ_OBJC_FMT_C`.
pub const OBJC_FMT_C: u32 = 1;

/// C `OCERZ_OBJC_FMT_CF`.
pub const OBJC_FMT_CF: u32 = 2;

/// C `OCERZ_OBJC_FMT_PREDICATE`.
pub const OBJC_FMT_PREDICATE: u32 = 3;

/// C `OCERZ_OBJC_FMT_TYPES`.
pub const OBJC_FMT_TYPES: u32 = 4;

/// C `OCERZ_OBJC_FMT_WIDE`.
pub const OBJC_FMT_WIDE: u32 = 5;

/// C `OCERZ_OBJC_VA_FORMAT`.
pub const OBJC_VA_FORMAT: u32 = 1;

/// C `OCERZ_OBJC_VA_NIL_TERMINATED`.
pub const OBJC_VA_NIL_TERMINATED: u32 = 2;

/// C `OCERZ_OBJC_VA_LIST`.
pub const OBJC_VA_LIST: u32 = 3;

/// C `OCERZ_OBJC_VA_OBJECT_DOUBLE`.
pub const OBJC_VA_OBJECT_DOUBLE: u32 = 4;

/// C `OCERZ_OBJC_LIBOBJC`.
pub const OBJC_LIBOBJC: &core::ffi::CStr = c"/usr/lib/libobjc.A.dylib";

/// C `OCERZ_OBJC_FOUNDATION`.
pub const OBJC_FOUNDATION: &core::ffi::CStr = c"/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation";

/// C `OCERZ_OBJC_NOTATION_MAX`.
pub const OBJC_NOTATION_MAX: u64 = 256u64;

/// C `OCERZ_OBJC_VARIADIC_MAX`.
pub const OBJC_VARIADIC_MAX: u64 = 256u64;

/// C `OcerzObjcVariadic` (objcbridge.h:204).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObjcVariadic {
    pub sel: *const c_char,
    pub kind: i32,
    pub arg: i32,
    pub dialect: i32,
    pub attributed: i32,
    pub va: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(ObjcVariadic, sel) == 0);
    assert!(core::mem::offset_of!(ObjcVariadic, kind) == 8);
    assert!(core::mem::offset_of!(ObjcVariadic, arg) == 12);
    assert!(core::mem::offset_of!(ObjcVariadic, dialect) == 16);
    assert!(core::mem::offset_of!(ObjcVariadic, attributed) == 20);
    assert!(core::mem::offset_of!(ObjcVariadic, va) == 24);
    assert!(core::mem::size_of::<ObjcVariadic>() == 32);
    assert!(core::mem::align_of::<ObjcVariadic>() == 8);
};

impl Default for ObjcVariadic {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzObjcClass` (objcbridge.h:213).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObjcClass {
    pub isa: u64,
    pub superclass: u64,
    pub cache: u64,
    pub vtable: u64,
    pub ro: u64,
    pub swift: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(ObjcClass, isa) == 0);
    assert!(core::mem::offset_of!(ObjcClass, superclass) == 8);
    assert!(core::mem::offset_of!(ObjcClass, cache) == 16);
    assert!(core::mem::offset_of!(ObjcClass, vtable) == 24);
    assert!(core::mem::offset_of!(ObjcClass, ro) == 32);
    assert!(core::mem::offset_of!(ObjcClass, swift) == 40);
    assert!(core::mem::size_of::<ObjcClass>() == 48);
    assert!(core::mem::align_of::<ObjcClass>() == 8);
};

impl Default for ObjcClass {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzObjcRo` (objcbridge.h:222).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObjcRo {
    pub flags: u32,
    pub instance_start: u32,
    pub instance_size: u32,
    pub reserved: u32,
    pub ivar_layout: u64,
    pub name: u64,
    pub base_methods: u64,
    pub base_protocols: u64,
    pub ivars: u64,
    pub weak_ivar_layout: u64,
    pub base_properties: u64,
    pub swift_initializer: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(ObjcRo, flags) == 0);
    assert!(core::mem::offset_of!(ObjcRo, instance_start) == 4);
    assert!(core::mem::offset_of!(ObjcRo, instance_size) == 8);
    assert!(core::mem::offset_of!(ObjcRo, reserved) == 12);
    assert!(core::mem::offset_of!(ObjcRo, ivar_layout) == 16);
    assert!(core::mem::offset_of!(ObjcRo, name) == 24);
    assert!(core::mem::offset_of!(ObjcRo, base_methods) == 32);
    assert!(core::mem::offset_of!(ObjcRo, base_protocols) == 40);
    assert!(core::mem::offset_of!(ObjcRo, ivars) == 48);
    assert!(core::mem::offset_of!(ObjcRo, weak_ivar_layout) == 56);
    assert!(core::mem::offset_of!(ObjcRo, base_properties) == 64);
    assert!(core::mem::offset_of!(ObjcRo, swift_initializer) == 72);
    assert!(core::mem::size_of::<ObjcRo>() == 80);
    assert!(core::mem::align_of::<ObjcRo>() == 8);
};

impl Default for ObjcRo {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzObjcList` (objcbridge.h:237).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObjcList {
    pub addr: u64,
    pub entsize: u32,
    pub count: u32,
    pub flags: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(ObjcList, addr) == 0);
    assert!(core::mem::offset_of!(ObjcList, entsize) == 8);
    assert!(core::mem::offset_of!(ObjcList, count) == 12);
    assert!(core::mem::offset_of!(ObjcList, flags) == 16);
    assert!(core::mem::size_of::<ObjcList>() == 24);
    assert!(core::mem::align_of::<ObjcList>() == 8);
};

impl Default for ObjcList {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzObjcMethod` (objcbridge.h:244).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObjcMethod {
    pub name: u64,
    pub types: u64,
    pub imp: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(ObjcMethod, name) == 0);
    assert!(core::mem::offset_of!(ObjcMethod, types) == 8);
    assert!(core::mem::offset_of!(ObjcMethod, imp) == 16);
    assert!(core::mem::size_of::<ObjcMethod>() == 24);
    assert!(core::mem::align_of::<ObjcMethod>() == 8);
};

impl Default for ObjcMethod {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzObjcIvar` (objcbridge.h:250).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObjcIvar {
    pub offset: u64,
    pub name: u64,
    pub type_: u64,
    pub alignment: u32,
    pub size: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(ObjcIvar, offset) == 0);
    assert!(core::mem::offset_of!(ObjcIvar, name) == 8);
    assert!(core::mem::offset_of!(ObjcIvar, type_) == 16);
    assert!(core::mem::offset_of!(ObjcIvar, alignment) == 24);
    assert!(core::mem::offset_of!(ObjcIvar, size) == 28);
    assert!(core::mem::size_of::<ObjcIvar>() == 32);
    assert!(core::mem::align_of::<ObjcIvar>() == 8);
};

impl Default for ObjcIvar {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzObjcProperty` (objcbridge.h:258).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObjcProperty {
    pub name: u64,
    pub attributes: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(ObjcProperty, name) == 0);
    assert!(core::mem::offset_of!(ObjcProperty, attributes) == 8);
    assert!(core::mem::size_of::<ObjcProperty>() == 16);
    assert!(core::mem::align_of::<ObjcProperty>() == 8);
};

impl Default for ObjcProperty {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzObjcCategory` (objcbridge.h:263).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObjcCategory {
    pub name: u64,
    pub cls: u64,
    pub instance_methods: u64,
    pub class_methods: u64,
    pub protocols: u64,
    pub instance_properties: u64,
    pub class_properties: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(ObjcCategory, name) == 0);
    assert!(core::mem::offset_of!(ObjcCategory, cls) == 8);
    assert!(core::mem::offset_of!(ObjcCategory, instance_methods) == 16);
    assert!(core::mem::offset_of!(ObjcCategory, class_methods) == 24);
    assert!(core::mem::offset_of!(ObjcCategory, protocols) == 32);
    assert!(core::mem::offset_of!(ObjcCategory, instance_properties) == 40);
    assert!(core::mem::offset_of!(ObjcCategory, class_properties) == 48);
    assert!(core::mem::size_of::<ObjcCategory>() == 56);
    assert!(core::mem::align_of::<ObjcCategory>() == 8);
};

impl Default for ObjcCategory {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzObjcProtocol` (objcbridge.h:273).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObjcProtocol {
    pub name: u64,
    pub protocols: u64,
    pub instance_methods: u64,
    pub class_methods: u64,
    pub optional_instance_methods: u64,
    pub optional_class_methods: u64,
    pub instance_properties: u64,
    pub size: u32,
    pub flags: u32,
    pub extended_types: u64,
    pub demangled_name: u64,
    pub class_properties: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(ObjcProtocol, name) == 0);
    assert!(core::mem::offset_of!(ObjcProtocol, protocols) == 8);
    assert!(core::mem::offset_of!(ObjcProtocol, instance_methods) == 16);
    assert!(core::mem::offset_of!(ObjcProtocol, class_methods) == 24);
    assert!(core::mem::offset_of!(ObjcProtocol, optional_instance_methods) == 32);
    assert!(core::mem::offset_of!(ObjcProtocol, optional_class_methods) == 40);
    assert!(core::mem::offset_of!(ObjcProtocol, instance_properties) == 48);
    assert!(core::mem::offset_of!(ObjcProtocol, size) == 56);
    assert!(core::mem::offset_of!(ObjcProtocol, flags) == 60);
    assert!(core::mem::offset_of!(ObjcProtocol, extended_types) == 64);
    assert!(core::mem::offset_of!(ObjcProtocol, demangled_name) == 72);
    assert!(core::mem::offset_of!(ObjcProtocol, class_properties) == 80);
    assert!(core::mem::size_of::<ObjcProtocol>() == 88);
    assert!(core::mem::align_of::<ObjcProtocol>() == 8);
};

impl Default for ObjcProtocol {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzObjcAttribute` (objcbridge.h:288).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObjcAttribute {
    pub name: *const c_char,
    pub value: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(ObjcAttribute, name) == 0);
    assert!(core::mem::offset_of!(ObjcAttribute, value) == 8);
    assert!(core::mem::size_of::<ObjcAttribute>() == 16);
    assert!(core::mem::align_of::<ObjcAttribute>() == 8);
};

impl Default for ObjcAttribute {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OB_SMALL_STRUCT` (src/objcbridge.c:401).
const OB_SMALL_STRUCT: u64 = 16u64;

/// C `OB_SHAPE_BUCKETS` (src/objcbridge.c:402).
const OB_SHAPE_BUCKETS: u64 = 512u64;

/// C `OB_SEND_BUCKETS` (src/objcbridge.c:403).
const OB_SEND_BUCKETS: u64 = 4096u64;

/// C `OB_UTF8` (src/objcbridge.c:404).
const OB_UTF8: u64 = 0x08000100u64;

/// C `OB_BLOCK` (src/objcbridge.c:405).
const OB_BLOCK: u64 = 1u64;

/// C `OB_FNPTR` (src/objcbridge.c:406).
const OB_FNPTR: u64 = 2u64;

/// C `OB_OBJECT` (src/objcbridge.c:407).
const OB_OBJECT: u64 = 3u64;

/// C `ObSym` (objcbridge.c:409).
#[repr(C)]
#[derive(Debug)]
pub struct ObSym {
    pub lib: *const c_char,
    pub name: *const c_char,
    pub addr: AtomicU64,
}

const _: () = {
    assert!(core::mem::offset_of!(ObSym, lib) == 0);
    assert!(core::mem::offset_of!(ObSym, name) == 8);
    assert!(core::mem::offset_of!(ObSym, addr) == 16);
    assert!(core::mem::size_of::<ObSym>() == 24);
    assert!(core::mem::align_of::<ObSym>() == 8);
};

impl Default for ObSym {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): C function-like macro `OB_SYM` at src/objcbridge.c:415

// TODO(port): initializer at src/objcbridge.c:417
/// C `static ObSym g_ob_msgSend` (src/objcbridge.c:417).
static G_OB_MSGSEND: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:418
/// C `static ObSym g_ob_msgSendSuper` (src/objcbridge.c:418).
static G_OB_MSGSENDSUPER: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:419
/// C `static ObSym g_ob_msgSendSuper2` (src/objcbridge.c:419).
static G_OB_MSGSENDSUPER2: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:420
/// C `static ObSym g_ob_sel_registerName` (src/objcbridge.c:420).
static G_OB_SEL_REGISTERNAME: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:421
/// C `static ObSym g_ob_sel_getName` (src/objcbridge.c:421).
static G_OB_SEL_GETNAME: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:422
/// C `static ObSym g_ob_object_getClass` (src/objcbridge.c:422).
static G_OB_OBJECT_GETCLASS: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:423
/// C `static ObSym g_ob_class_getInstanceMethod` (src/objcbridge.c:423).
static G_OB_CLASS_GETINSTANCEMETHOD: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:424
/// C `static ObSym g_ob_method_getTypeEncoding` (src/objcbridge.c:424).
static G_OB_METHOD_GETTYPEENCODING: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:425
/// C `static ObSym g_ob_class_getName` (src/objcbridge.c:425).
static G_OB_CLASS_GETNAME: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:426
/// C `static ObSym g_ob_class_isMetaClass` (src/objcbridge.c:426).
static G_OB_CLASS_ISMETACLASS: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:427
/// C `static ObSym g_ob_class_getSuperclass` (src/objcbridge.c:427).
static G_OB_CLASS_GETSUPERCLASS: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:428
/// C `static ObSym g_ob_class_respondsToSelector` (src/objcbridge.c:428).
static G_OB_CLASS_RESPONDSTOSELECTOR: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:429
/// C `static ObSym g_ob_setUncaught` (src/objcbridge.c:429).
static G_OB_SETUNCAUGHT: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:430
/// C `static ObSym g_ob_class_addMethod` (src/objcbridge.c:430).
static G_OB_CLASS_ADDMETHOD: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:431
/// C `static ObSym g_ob_allocateClassPair` (src/objcbridge.c:431).
static G_OB_ALLOCATECLASSPAIR: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:432
/// C `static ObSym g_ob_class_copyMethodList` (src/objcbridge.c:432).
static G_OB_CLASS_COPYMETHODLIST: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:433
/// C `static ObSym g_ob_method_getName` (src/objcbridge.c:433).
static G_OB_METHOD_GETNAME: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:434
/// C `static ObSym g_ob_method_setImplementation` (src/objcbridge.c:434).
static G_OB_METHOD_SETIMPLEMENTATION: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:435
/// C `static ObSym g_ob_method_getImplementation` (src/objcbridge.c:435).
static G_OB_METHOD_GETIMPLEMENTATION: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:436
/// C `static ObSym g_ob_setExceptionPreprocessor` (src/objcbridge.c:436).
static G_OB_SETEXCEPTIONPREPROCESSOR: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:437
/// C `static ObSym g_ob_class_replaceMethod` (src/objcbridge.c:437).
static G_OB_CLASS_REPLACEMETHOD: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:438
/// C `static ObSym g_ob_class_getMethodImplementation` (src/objcbridge.c:438).
static G_OB_CLASS_GETMETHODIMPLEMENTATION: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:439
/// C `static ObSym g_ob_realizeClassFromSwift` (src/objcbridge.c:439).
static G_OB_REALIZECLASSFROMSWIFT: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:440
/// C `static ObSym g_ob_readClassPair` (src/objcbridge.c:440).
static G_OB_READCLASSPAIR: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:441
/// C `static ObSym g_ob_setHook_getClass` (src/objcbridge.c:441).
static G_OB_SETHOOK_GETCLASS: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:442
/// C `static ObSym g_ob_setHook_getImageName` (src/objcbridge.c:442).
static G_OB_SETHOOK_GETIMAGENAME: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:443
/// C `static ObSym g_ob_setHook_lazyClassNamer` (src/objcbridge.c:443).
static G_OB_SETHOOK_LAZYCLASSNAMER: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:444
/// C `static ObSym g_ob_opt_self` (src/objcbridge.c:444).
static G_OB_OPT_SELF: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:445
/// C `static ObSym g_ob_lookUpClass` (src/objcbridge.c:445).
static G_OB_LOOKUPCLASS: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:446
/// C `static ObSym g_ob_getClass` (src/objcbridge.c:446).
static G_OB_GETCLASS: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:447
/// C `static ObSym g_ob_opt_class` (src/objcbridge.c:447).
static G_OB_OPT_CLASS: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:448
/// C `static ObSym g_ob_alloc` (src/objcbridge.c:448).
static G_OB_ALLOC: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:449
/// C `static ObSym g_ob_alloc_init` (src/objcbridge.c:449).
static G_OB_ALLOC_INIT: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:450
/// C `static ObSym g_ob_allocWithZone` (src/objcbridge.c:450).
static G_OB_ALLOCWITHZONE: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:451
/// C `static ObSym g_ob_release` (src/objcbridge.c:451).
static G_OB_RELEASE: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:452
/// C `static ObSym g_ob_retain` (src/objcbridge.c:452).
static G_OB_RETAIN: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:453
/// C `static ObSym g_ob_ehtype_vtable` (src/objcbridge.c:453).
static G_OB_EHTYPE_VTABLE: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:454
/// C `static ObSym g_ob_CFStringGetLength` (src/objcbridge.c:454).
static G_OB_CFSTRINGGETLENGTH: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:455
/// C `static ObSym g_ob_CFStringGetMaximumSizeForEncoding` (src/objcbridge.c:455).
static G_OB_CFSTRINGGETMAXIMUMSIZEFORENCODING: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:457
/// C `static ObSym g_ob_CFStringGetCString` (src/objcbridge.c:457).
static G_OB_CFSTRINGGETCSTRING: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:458
/// C `static ObSym g_ob_CFStringCreateWithCString` (src/objcbridge.c:458).
static G_OB_CFSTRINGCREATEWITHCSTRING: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:459
/// C `static ObSym g_ob_CFRelease` (src/objcbridge.c:459).
static G_OB_CFRELEASE: crate::util::RacyCell<ObSym> =
    // SAFETY: all-zero bytes are a valid `ObSym`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ob_sym` (src/objcbridge.c:461).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_sym(s: *mut ObSym) -> *mut c_void {
    todo!("port ob_sym")
}

/// Port of C `ob_stop` (src/objcbridge.c:474).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_stop(fmt: *const c_char) {
    todo!("port ob_stop")
}

/// Port of C `ob_need` (src/objcbridge.c:486).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_need(s: *mut ObSym) -> *mut c_void {
    todo!("port ob_need")
}

/// Port of C `ob_object_getClass` (src/objcbridge.c:494).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_object_get_class(obj: *mut c_void) -> *mut c_void {
    todo!("port ob_object_getClass")
}

/// Port of C `ob_class_getInstanceMethod` (src/objcbridge.c:499).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_class_get_instance_method(cls: *mut c_void, sel: *mut c_void) -> *mut c_void {
    todo!("port ob_class_getInstanceMethod")
}

/// Port of C `ob_method_getTypeEncoding` (src/objcbridge.c:504).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_method_get_type_encoding(m: *mut c_void) -> *const c_char {
    todo!("port ob_method_getTypeEncoding")
}

/// Port of C `ob_sel_getName` (src/objcbridge.c:509).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_sel_get_name(sel: *mut c_void) -> *const c_char {
    todo!("port ob_sel_getName")
}

/// Port of C `ob_sel_registerName` (src/objcbridge.c:514).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_sel_register_name(name: *const c_char) -> *mut c_void {
    todo!("port ob_sel_registerName")
}

/// Port of C `ob_class_getName` (src/objcbridge.c:519).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_class_get_name(cls: *mut c_void) -> *const c_char {
    todo!("port ob_class_getName")
}

/// Port of C `ob_class_isMetaClass` (src/objcbridge.c:524).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_class_is_meta_class(cls: *mut c_void) -> i32 {
    todo!("port ob_class_isMetaClass")
}

/// Port of C `ob_class_getSuperclass` (src/objcbridge.c:529).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_class_get_superclass(cls: *mut c_void) -> *mut c_void {
    todo!("port ob_class_getSuperclass")
}

/// Port of C `ob_class_respondsToSelector` (src/objcbridge.c:534).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_class_responds_to_selector(cls: *mut c_void, sel: *mut c_void) -> i32 {
    todo!("port ob_class_respondsToSelector")
}

/// Port of C `ob_refuse` (src/objcbridge.c:542).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_refuse(cls: *mut c_void, sel: *mut c_void, fmt: *const c_char) {
    todo!("port ob_refuse")
}

/// Port of C `ob_settle` (src/objcbridge.c:555).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_settle(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ob_settle")
}

/// Port of C `ob_return` (src/objcbridge.c:562).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_return(cpu: *mut Cpu, rax: u64) {
    todo!("port ob_return")
}

/// Port of C `ob_fast_off` (src/objcbridge.c:571).
fn ob_fast_off() -> i32 {
    todo!("port ob_fast_off")
}

/// Port of C `ob_logging` (src/objcbridge.c:579).
fn ob_logging() -> i32 {
    todo!("port ob_logging")
}

/// C `ObOut` (objcbridge.c:587).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObOut {
    pub buf: *mut c_char,
    pub cap: usize,
    pub len: usize,
    pub overflow: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(ObOut, buf) == 0);
    assert!(core::mem::offset_of!(ObOut, cap) == 8);
    assert!(core::mem::offset_of!(ObOut, len) == 16);
    assert!(core::mem::offset_of!(ObOut, overflow) == 24);
    assert!(core::mem::size_of::<ObOut>() == 32);
    assert!(core::mem::align_of::<ObOut>() == 8);
};

impl Default for ObOut {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ob_put` (src/objcbridge.c:594).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_put(o: *mut ObOut, c: c_char) {
    todo!("port ob_put")
}

/// C `OB_RESULT` (src/objcbridge.c).
const OB_RESULT: i64 = 0;

/// C `OB_ARG` (src/objcbridge.c).
const OB_ARG: i64 = 1;

/// C `OB_MEMBER` (src/objcbridge.c).
const OB_MEMBER: i64 = 2;

/// Port of C `ob_quals` (src/objcbridge.c:606).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_quals(p: *const c_char) -> *const c_char {
    todo!("port ob_quals")
}

/// Port of C `ob_offset` (src/objcbridge.c:613).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_offset(p: *const c_char) -> *const c_char {
    todo!("port ob_offset")
}

/// Port of C `ob_group_end` (src/objcbridge.c:620).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_group_end(p: *const c_char, open: c_char, close: c_char) -> *const c_char {
    todo!("port ob_group_end")
}

/// Port of C `ob_skip` (src/objcbridge.c:638).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_skip(p: *const c_char) -> *const c_char {
    todo!("port ob_skip")
}

/// Port of C `ob_int_layout` (src/objcbridge.c:672).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_int_layout(p: *const c_char, size: *mut u64, align: *mut u64) -> *const c_char {
    todo!("port ob_int_layout")
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/objcbridge.c:741:14)` (objcbridge.c:741).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GObBitfieldStructsT {
    pub encoding: *const c_char,
    pub notation: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(GObBitfieldStructsT, encoding) == 0);
    assert!(core::mem::offset_of!(GObBitfieldStructsT, notation) == 8);
    assert!(core::mem::size_of::<GObBitfieldStructsT>() == 16);
    assert!(core::mem::align_of::<GObBitfieldStructsT>() == 8);
};

impl Default for GObBitfieldStructsT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/objcbridge.c:744
/// C `static const struct (unnamed struct at /Users/maitr/AArchX/src/objcbridge.c:741:14)[1] g_ob_bitfield_structs` (src/objcbridge.c:744).
static G_OB_BITFIELD_STRUCTS: crate::util::RacyCell<[GObBitfieldStructsT; 1]> =
    // SAFETY: all-zero bytes are a valid `[GObBitfieldStructsT; 1]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ob_known_bitfield_struct` (src/objcbridge.c:748).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_known_bitfield_struct(p: *const c_char, after: *mut *const c_char) -> *const c_char {
    todo!("port ob_known_bitfield_struct")
}

/// Port of C `ob_conv` (src/objcbridge.c:763).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_conv(p: *const c_char, o: *mut ObOut, where_: i32, rc: *mut i32, special: *mut i32) -> *const c_char {
    todo!("port ob_conv")
}

/// Port of C `ob_notation` (src/objcbridge.c:941).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_notation(
    encoding: *const c_char,
    out: *mut c_char,
    outlen: usize,
    nargs: *mut i32,
    blocks: *mut u32,
    fnptrs: *mut u32,
    objects: *mut u32,
) -> i32 {
    todo!("port ob_notation")
}

/// Port of C `ocerz_objc_notation` (src/objcbridge.c:996).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_notation(
    encoding: *const c_char,
    out: *mut c_char,
    outlen: usize,
    nargs: *mut i32,
    blocks: *mut u32,
    fnptrs: *mut u32,
) -> i32 {
    todo!("port ocerz_objc_notation")
}

/// Port of C `ocerz_objc_refusal` (src/objcbridge.c:1002).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_refusal(code: i32) -> *const c_char {
    todo!("port ocerz_objc_refusal")
}

/// Port of C `ocerz_objc_format_classes` (src/objcbridge.c:1025).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_format_classes(
    fmt: *const c_char,
    dialect: i32,
    out: *mut c_char,
    outlen: usize,
    why: *mut *const c_char,
) -> i32 {
    todo!("port ocerz_objc_format_classes")
}

// TODO(port): C macro OB_EMIT = ( c ) do { if ( n + 1 >= outlen ) { * why = "more variadic arguments than ocerz gathers" ; return - 1 ; } out [ n ++ ] = ( c ) ; out [ n ] = '\0' ; } while ( 0 ) (src/objcbridge.c:1046)

// TODO(port): initializer at src/objcbridge.c:1255
/// C `static const OcerzObjcVariadic[34] g_ob_variadic` (src/objcbridge.c:1255).
static G_OB_VARIADIC: crate::util::RacyCell<[ObjcVariadic; 34]> =
    // SAFETY: all-zero bytes are a valid `[ObjcVariadic; 34]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `struct (unnamed at /Users/maitr/AArchX/src/objcbridge.c:1302:14)` (objcbridge.c:1302).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GObFnargsT {
    pub sel: *const c_char,
    pub arg: i32,
    pub notation: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(GObFnargsT, sel) == 0);
    assert!(core::mem::offset_of!(GObFnargsT, arg) == 8);
    assert!(core::mem::offset_of!(GObFnargsT, notation) == 16);
    assert!(core::mem::size_of::<GObFnargsT>() == 24);
    assert!(core::mem::align_of::<GObFnargsT>() == 8);
};

impl Default for GObFnargsT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/objcbridge.c:1306
/// C `static const struct (unnamed struct at /Users/maitr/AArchX/src/objcbridge.c:1302:14)[4] g_ob_fnargs` (src/objcbridge.c:1306).
static G_OB_FNARGS: crate::util::RacyCell<[GObFnargsT; 4]> =
    // SAFETY: all-zero bytes are a valid `[GObFnargsT; 4]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ob_fnarg_notation` (src/objcbridge.c:1313).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_fnarg_notation(
    sel: *const c_char,
    notation: *const c_char,
    fnptrs: *mut u32,
    out: *mut c_char,
    outlen: usize,
) -> i32 {
    todo!("port ob_fnarg_notation")
}

/// Port of C `ocerz_objc_variadic` (src/objcbridge.c:1331).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_variadic(sel: *const c_char) -> *const ObjcVariadic {
    todo!("port ocerz_objc_variadic")
}

/// C `ObShape` (objcbridge.c:1341).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObShape {
    pub next: *mut ObShape,
    pub sig: AbiSig,
    pub notation: [c_char; 0],
}

const _: () = {
    assert!(core::mem::offset_of!(ObShape, next) == 0);
    assert!(core::mem::offset_of!(ObShape, sig) == 8);
    assert!(core::mem::offset_of!(ObShape, notation) == 1460);
    assert!(core::mem::size_of::<ObShape>() == 1464);
    assert!(core::mem::align_of::<ObShape>() == 8);
};

impl Default for ObShape {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `ObSend` (objcbridge.c:1347).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObSend {
    pub next: *mut ObSend,
    pub cls: *mut c_void,
    pub sel: *mut c_void,
    pub shape: *const ObShape,
    pub variadic: *const ObjcVariadic,
    pub blocks: u32,
    pub fnptrs: u32,
    pub objects: u32,
    pub generation: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(ObSend, next) == 0);
    assert!(core::mem::offset_of!(ObSend, cls) == 8);
    assert!(core::mem::offset_of!(ObSend, sel) == 16);
    assert!(core::mem::offset_of!(ObSend, shape) == 24);
    assert!(core::mem::offset_of!(ObSend, variadic) == 32);
    assert!(core::mem::offset_of!(ObSend, blocks) == 40);
    assert!(core::mem::offset_of!(ObSend, fnptrs) == 44);
    assert!(core::mem::offset_of!(ObSend, objects) == 48);
    assert!(core::mem::offset_of!(ObSend, generation) == 56);
    assert!(core::mem::size_of::<ObSend>() == 64);
    assert!(core::mem::align_of::<ObSend>() == 8);
};

impl Default for ObSend {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static _Atomic(ObShape *)[512] g_ob_shapes` (src/objcbridge.c:1359).
static G_OB_SHAPES: crate::util::RacyCell<[/* _Atomic ObShape * */ AtomicU64; 512]> =
    // SAFETY: all-zero bytes are a valid `[/* _Atomic ObShape * */ AtomicU64; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(ObSend *)[4096] g_ob_sends` (src/objcbridge.c:1360).
static G_OB_SENDS: crate::util::RacyCell<[/* _Atomic ObSend * */ AtomicU64; 4096]> =
    // SAFETY: all-zero bytes are a valid `[/* _Atomic ObSend * */ AtomicU64; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:1361
/// C `static pthread_mutex_t g_ob_lock` (src/objcbridge.c:1361).
static G_OB_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(uint64_t) g_ob_generation` (src/objcbridge.c:1362).
static G_OB_GENERATION: crate::util::RacyCell<AtomicU64> =
    // SAFETY: all-zero bytes are a valid `AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ob_str_hash` (src/objcbridge.c:1364).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_str_hash(s: *const c_char) -> u32 {
    todo!("port ob_str_hash")
}

/// Port of C `ob_send_hash` (src/objcbridge.c:1372).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_send_hash(cls: *mut c_void, sel: *mut c_void) -> u32 {
    todo!("port ob_send_hash")
}

/// C `OB_FAST_SLOTS` (src/objcbridge.c:1385).
const OB_FAST_SLOTS: u64 = 256u64;

/// C `ObFast` (objcbridge.c:1386).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObFast {
    pub cls: *mut c_void,
    pub sel: *mut c_void,
    pub nimp: *mut c_void,
    pub generation: u64,
    pub gimp: u64,
    pub send: *const ObSend,
    pub selname: *const c_char,
    pub stret: i32,
    pub plain: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(ObFast, cls) == 0);
    assert!(core::mem::offset_of!(ObFast, sel) == 8);
    assert!(core::mem::offset_of!(ObFast, nimp) == 16);
    assert!(core::mem::offset_of!(ObFast, generation) == 24);
    assert!(core::mem::offset_of!(ObFast, gimp) == 32);
    assert!(core::mem::offset_of!(ObFast, send) == 40);
    assert!(core::mem::offset_of!(ObFast, selname) == 48);
    assert!(core::mem::offset_of!(ObFast, stret) == 56);
    assert!(core::mem::offset_of!(ObFast, plain) == 60);
    assert!(core::mem::size_of::<ObFast>() == 64);
    assert!(core::mem::align_of::<ObFast>() == 8);
};

impl Default for ObFast {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

thread_local! {
    /// C `static __thread ObFast[256] t_ob_fast` (src/objcbridge.c:1395).
    static T_OB_FAST: core::cell::RefCell<[ObFast; 256]> = const { core::cell::RefCell::new(unsafe { core::mem::zeroed() }) };
}

/// Port of C `ob_shape` (src/objcbridge.c:1397).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_shape(notation: *const c_char) -> *const ObShape {
    todo!("port ob_shape")
}

/// Port of C `ob_cached` (src/objcbridge.c:1430).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_cached(cls: *mut c_void, sel: *mut c_void) -> *const ObSend {
    todo!("port ob_cached")
}

/// Port of C `ob_remember` (src/objcbridge.c:1439).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_remember(scratch: *const ObSend) -> *const ObSend {
    todo!("port ob_remember")
}

/// Port of C `ob_describe` (src/objcbridge.c:1464).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_describe(cls: *mut c_void, sel: *mut c_void, enc: *const c_char, source: *const c_char, out: *mut ObSend) {
    todo!("port ob_describe")
}

/// Port of C `ob_method` (src/objcbridge.c:1504).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_method(cls: *mut c_void, sel: *mut c_void, scratch: *mut ObSend) -> *const ObSend {
    todo!("port ob_method")
}

/// Port of C `ocerz_objc_allocateClassPair` (src/objcbridge.c:1518).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_allocate_class_pair(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_allocateClassPair")
}

/// Port of C `ob_imp_from_guest_or_bind` (src/objcbridge.c:1533).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_imp_from_guest_or_bind(
    imp: u64,
    notation: *const c_char,
    cls: *mut c_void,
    sel: *mut c_void,
    who: *const c_char,
) -> *mut c_void {
    todo!("port ob_imp_from_guest_or_bind")
}

/// Port of C `ocerz_objc_class_addMethod` (src/objcbridge.c:1545).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_class_add_method(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_class_addMethod")
}

/// Port of C `ocerz_objc_methodSetImplementation` (src/objcbridge.c:1581).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_method_set_implementation(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_methodSetImplementation")
}

/// Port of C `ocerz_objc_class_replaceMethod` (src/objcbridge.c:1608).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_class_replace_method(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_class_replaceMethod")
}

/// Port of C `ocerz_objc_method_getImplementation` (src/objcbridge.c:1635).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_method_get_implementation(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_method_getImplementation")
}

/// Port of C `ocerz_objc_class_getMethodImplementation` (src/objcbridge.c:1648).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_class_get_method_implementation(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_class_getMethodImplementation")
}

/// Port of C `ob_append` (src/objcbridge.c:1663).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_append(buf: *mut c_char, cap: usize, s: *const c_char, cls: *mut c_void, sel: *mut c_void) {
    todo!("port ob_append")
}

/// Port of C `ob_forwarded` (src/objcbridge.c:1671).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_forwarded(
    recv: *mut c_void,
    cls: *mut c_void,
    sel: *mut c_void,
    scratch: *mut ObSend,
    depth: i32,
) -> *const ObSend {
    todo!("port ob_forwarded")
}

/// Port of C `ob_named` (src/objcbridge.c:1715).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_named(sig: *const AbiSig, cpu: *const Cpu, k: i32, cls: c_char) -> u64 {
    todo!("port ob_named")
}

/// C `ObText` (objcbridge.c:1726).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObText {
    pub s: *const c_char,
    pub heap: *mut c_char,
    pub local: [c_char; 512],
}

const _: () = {
    assert!(core::mem::offset_of!(ObText, s) == 0);
    assert!(core::mem::offset_of!(ObText, heap) == 8);
    assert!(core::mem::offset_of!(ObText, local) == 16);
    assert!(core::mem::size_of::<ObText>() == 528);
    assert!(core::mem::align_of::<ObText>() == 8);
};

impl Default for ObText {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ob_text` (src/objcbridge.c:1732).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_text(str: *mut c_void, t: *mut ObText, what: *const c_char) {
    todo!("port ob_text")
}

/// Port of C `ob_text_wide` (src/objcbridge.c:1755).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_text_wide(wide: *const i32, t: *mut ObText, what: *const c_char) {
    todo!("port ob_text_wide")
}

/// Port of C `ob_text_free` (src/objcbridge.c:1773).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_text_free(t: *mut ObText) {
    todo!("port ob_text_free")
}

/// Port of C `ob_gather_format` (src/objcbridge.c:1779).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_gather_format(
    what: *const c_char,
    text: *const c_char,
    dialect: i32,
    named: *const AbiSig,
    cpu: *const Cpu,
    slots: *mut u64,
) -> i32 {
    todo!("port ob_gather_format")
}

/// Port of C `ob_f80_to_double` (src/objcbridge.c:1797).
fn ob_f80_to_double(mant: u64, se: u16) -> f64 {
    todo!("port ob_f80_to_double")
}

/// Port of C `ob_double_to_f80` (src/objcbridge.c:1806).
fn ob_double_to_f80(v: f64, out: [u8; 10]) {
    todo!("port ob_double_to_f80")
}

/// Port of C `ob_gather_va_format` (src/objcbridge.c:1830).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_gather_va_format(
    what: *const c_char,
    text: *const c_char,
    dialect: i32,
    address: u64,
    slots: *mut u64,
) -> i32 {
    todo!("port ob_gather_va_format")
}

/// Port of C `ob_perform_general` (src/objcbridge.c:1887).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_perform_general(
    cpu: *mut Cpu,
    sig: *const AbiSig,
    fn_: *const c_void,
    slots: *const u64,
    nslots: i32,
    as_va_list: i32,
    what: *const c_char,
) -> i32 {
    todo!("port ob_perform_general")
}

/// Port of C `ob_perform` (src/objcbridge.c:1922).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_perform(
    cpu: *mut Cpu,
    sig: *const AbiSig,
    fn_: *const c_void,
    slots: *const u64,
    nslots: i32,
    as_va_list: i32,
    what: *const c_char,
) -> i32 {
    todo!("port ob_perform")
}

/// C `OB_PLAIN` (src/objcbridge.c).
const OB_PLAIN: i64 = 0;

/// C `OB_SUPER` (src/objcbridge.c).
const OB_SUPER: i64 = 1;

/// C `OB_SUPER2` (src/objcbridge.c).
const OB_SUPER2: i64 = 2;

// TODO(port): initializer at src/objcbridge.c:1934
/// C `static const char *const[3][2] g_ob_export` (src/objcbridge.c:1934).
static G_OB_EXPORT: crate::util::RacyCell<[[*const c_char; 2]; 3]> =
    // SAFETY: all-zero bytes are a valid `[[*const c_char; 2]; 3]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ob_nil` (src/objcbridge.c:1940).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_nil(vm: *mut Vm, cpu: *mut Cpu, stret: i32, size: u64) -> i32 {
    todo!("port ob_nil")
}

/// Port of C `ob_check_callables` (src/objcbridge.c:1958).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_check_callables(
    cls: *mut c_void,
    sel: *mut c_void,
    send: *const ObSend,
    cpu: *const Cpu,
    imp: *mut c_void,
) {
    todo!("port ob_check_callables")
}

/// Port of C `ob_arg_at` (src/objcbridge.c:1976).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_arg_at(notation: *const c_char, index: i32) -> *const c_char {
    todo!("port ob_arg_at")
}

/// Port of C `ob_object_blocks` (src/objcbridge.c:2003).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_object_blocks(
    recv: *mut c_void,
    cls: *mut c_void,
    sel: *mut c_void,
    send: *const ObSend,
    cpu: *const Cpu,
    scratch: *mut ObSend,
) -> *const ObSend {
    todo!("port ob_object_blocks")
}

/// C `OB_IMP_PER_PAGE` (src/objcbridge.c:2067).
const OB_IMP_PER_PAGE: u64 = 128u64;

/// C `OB_IMP_PAGES` (src/objcbridge.c:2068).
const OB_IMP_PAGES: u64 = 64u64;

/// C `OB_IMP_MAX` (src/objcbridge.c:2069).
const OB_IMP_MAX: u64 = OB_IMP_PER_PAGE * OB_IMP_PAGES;

/// C `OB_IMP_STRIDE` (src/objcbridge.c:2070).
const OB_IMP_STRIDE: u64 = 16u64;

/// C `OB_IMP_SLOT` (src/objcbridge.c:2071).
const OB_IMP_SLOT: u64 = 0x800u64;

/// C `ObImp` (objcbridge.c:2073).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObImp {
    pub imp: *mut c_void,
    pub types: *mut c_char,
    pub stret: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(ObImp, imp) == 0);
    assert!(core::mem::offset_of!(ObImp, types) == 8);
    assert!(core::mem::offset_of!(ObImp, stret) == 16);
    assert!(core::mem::size_of::<ObImp>() == 24);
    assert!(core::mem::align_of::<ObImp>() == 8);
};

impl Default for ObImp {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static ObImp[8192] g_ob_imps` (src/objcbridge.c:2079).
static G_OB_IMPS: crate::util::RacyCell<[ObImp; 8192]> =
    // SAFETY: all-zero bytes are a valid `[ObImp; 8192]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(unsigned int) g_ob_imps_n` (src/objcbridge.c:2080).
static G_OB_IMPS_N: crate::util::RacyCell<AtomicU32> =
    // SAFETY: all-zero bytes are a valid `AtomicU32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(uint64_t)[64] g_ob_imp_pages` (src/objcbridge.c:2081).
static G_OB_IMP_PAGES: crate::util::RacyCell<[AtomicU64; 64]> =
    // SAFETY: all-zero bytes are a valid `[AtomicU64; 64]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2082
/// C `static pthread_mutex_t g_ob_imp_lock` (src/objcbridge.c:2082).
static G_OB_IMP_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(void *) g_ob_sel_methodFor` (src/objcbridge.c:2084).
static G_OB_SEL_METHODFOR: crate::util::RacyCell</* _Atomic void * */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic void * */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(void *) g_ob_sel_instanceMethodFor` (src/objcbridge.c:2085).
static G_OB_SEL_INSTANCEMETHODFOR: crate::util::RacyCell</* _Atomic void * */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic void * */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ob_answers_imp` (src/objcbridge.c:2087).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_answers_imp(sel: *mut c_void) -> i32 {
    todo!("port ob_answers_imp")
}

/// Port of C `ob_types_stret` (src/objcbridge.c:2098).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_types_stret(types: *const c_char) -> i32 {
    todo!("port ob_types_stret")
}

/// Port of C `ob_imp_page` (src/objcbridge.c:2111).
fn ob_imp_page(page: u32) -> u64 {
    todo!("port ob_imp_page")
}

/// Port of C `ocerz_objc_imp_for_guest` (src/objcbridge.c:2142).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_imp_for_guest(native_imp: *mut c_void, types: *const c_char) -> u64 {
    todo!("port ocerz_objc_imp_for_guest")
}

/// Port of C `ocerz_objc_imp_from_guest` (src/objcbridge.c:2181).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_imp_from_guest(guest_imp: u64) -> *mut c_void {
    todo!("port ocerz_objc_imp_from_guest")
}

/// C `ObGuarded` (objcbridge.c:2203).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObGuarded {
    pub cpu: *mut Cpu,
    pub sig: *const AbiSig,
    pub fn_: *const c_void,
    pub slots: *const u64,
    pub nslots: i32,
    pub what: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(ObGuarded, cpu) == 0);
    assert!(core::mem::offset_of!(ObGuarded, sig) == 8);
    assert!(core::mem::offset_of!(ObGuarded, fn_) == 16);
    assert!(core::mem::offset_of!(ObGuarded, slots) == 24);
    assert!(core::mem::offset_of!(ObGuarded, nslots) == 32);
    assert!(core::mem::offset_of!(ObGuarded, what) == 40);
    assert!(core::mem::size_of::<ObGuarded>() == 48);
    assert!(core::mem::align_of::<ObGuarded>() == 8);
};

impl Default for ObGuarded {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ob_guarded_body` (src/objcbridge.c:2212).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_guarded_body(ctx: *mut c_void) {
    todo!("port ob_guarded_body")
}

/// Port of C `ob_guest_bundle` (src/objcbridge.c:2223).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_guest_bundle(bundle_class: *mut c_void, wanted: *mut c_void) -> *mut c_void {
    todo!("port ob_guest_bundle")
}

/// Port of C `ob_send_via` (src/objcbridge.c:2260).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_send_via(
    vm: *mut Vm,
    cpu: *mut Cpu,
    kind: /* ObKind */ u64,
    stret: i32,
    imp: *mut c_void,
    imp_types: *const c_char,
) -> i32 {
    todo!("port ob_send_via")
}

/// Port of C `ob_fps_note` (src/objcbridge.c:2511).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_fps_note(sel: *mut c_void) {
    todo!("port ob_fps_note")
}

/// Port of C `ob_send` (src/objcbridge.c:2524).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_send(vm: *mut Vm, cpu: *mut Cpu, kind: /* ObKind */ u64, stret: i32) -> i32 {
    todo!("port ob_send")
}

/// C `static _Atomic(uint64_t) g_ob_guest_preprocessor` (src/objcbridge.c:2531).
static G_OB_GUEST_PREPROCESSOR: crate::util::RacyCell<AtomicU64> =
    // SAFETY: all-zero bytes are a valid `AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_objc_setExceptionPreprocessor` (src/objcbridge.c:2533).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_set_exception_preprocessor(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_setExceptionPreprocessor")
}

/// Port of C `ocerz_objc_imp_trap` (src/objcbridge.c:2550).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_imp_trap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_imp_trap")
}

/// Port of C `ocerz_objc_msgSend` (src/objcbridge.c:2559).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSend")
}

/// Port of C `ocerz_objc_msgSendSuper` (src/objcbridge.c:2564).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send_super(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSendSuper")
}

/// Port of C `ocerz_objc_msgSendSuper2` (src/objcbridge.c:2569).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send_super2(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSendSuper2")
}

/// Port of C `ocerz_objc_msgSend_stret` (src/objcbridge.c:2574).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send_stret(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSend_stret")
}

/// Port of C `ocerz_objc_msgSendSuper_stret` (src/objcbridge.c:2579).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send_super_stret(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSendSuper_stret")
}

/// Port of C `ocerz_objc_msgSendSuper2_stret` (src/objcbridge.c:2584).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send_super2_stret(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSendSuper2_stret")
}

/// Port of C `ob_send_msgref` (src/objcbridge.c:2595).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_send_msgref(vm: *mut Vm, cpu: *mut Cpu, kind: i32, stret: i32) -> i32 {
    todo!("port ob_send_msgref")
}

/// Port of C `ocerz_objc_msgSend_fixup` (src/objcbridge.c:2602).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send_fixup(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSend_fixup")
}

/// Port of C `ocerz_objc_msgSend_stret_fixup` (src/objcbridge.c:2607).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send_stret_fixup(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSend_stret_fixup")
}

/// Port of C `ocerz_objc_msgSendSuper2_fixup` (src/objcbridge.c:2612).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send_super2_fixup(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSendSuper2_fixup")
}

/// Port of C `ocerz_objc_msgSendSuper2_stret_fixup` (src/objcbridge.c:2617).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send_super2_stret_fixup(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSendSuper2_stret_fixup")
}

/// Port of C `ob_long_double_send` (src/objcbridge.c:2622).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_long_double_send(cpu: *mut Cpu, export: *const c_char, what: *const c_char) {
    todo!("port ob_long_double_send")
}

/// Port of C `ocerz_objc_msgSend_fpret` (src/objcbridge.c:2632).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send_fpret(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSend_fpret")
}

/// Port of C `ocerz_objc_msgSend_fp2ret` (src/objcbridge.c:2637).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_msg_send_fp2ret(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_msgSend_fp2ret")
}

/// C `ObVeneer` (objcbridge.c:2642).
#[repr(C)]
#[derive(Debug)]
pub struct ObVeneer {
    pub sym: *const c_char,
    pub vform: ObSym,
    pub named: *const c_char,
    pub sig: *const c_char,
    pub fmt: i32,
    pub dialect: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(ObVeneer, sym) == 0);
    assert!(core::mem::offset_of!(ObVeneer, vform) == 8);
    assert!(core::mem::offset_of!(ObVeneer, named) == 32);
    assert!(core::mem::offset_of!(ObVeneer, sig) == 40);
    assert!(core::mem::offset_of!(ObVeneer, fmt) == 48);
    assert!(core::mem::offset_of!(ObVeneer, dialect) == 52);
    assert!(core::mem::size_of::<ObVeneer>() == 56);
    assert!(core::mem::align_of::<ObVeneer>() == 8);
};

impl Default for ObVeneer {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/objcbridge.c:2651
/// C `static ObVeneer g_ob_printf` (src/objcbridge.c:2651).
static G_OB_PRINTF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2654
/// C `static ObVeneer g_ob_fprintf` (src/objcbridge.c:2654).
static G_OB_FPRINTF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2657
/// C `static ObVeneer g_ob_sprintf` (src/objcbridge.c:2657).
static G_OB_SPRINTF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2660
/// C `static ObVeneer g_ob_snprintf` (src/objcbridge.c:2660).
static G_OB_SNPRINTF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2663
/// C `static ObVeneer g_ob_snprintf_l` (src/objcbridge.c:2663).
static G_OB_SNPRINTF_L: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2666
/// C `static ObVeneer g_ob_asprintf` (src/objcbridge.c:2666).
static G_OB_ASPRINTF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2669
/// C `static ObVeneer g_ob_dprintf` (src/objcbridge.c:2669).
static G_OB_DPRINTF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2672
/// C `static ObVeneer g_ob_syslog` (src/objcbridge.c:2672).
static G_OB_SYSLOG: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2675
/// C `static ObVeneer g_ob_asl_log` (src/objcbridge.c:2675).
static G_OB_ASL_LOG: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2678
/// C `static ObVeneer g_ob_warn` (src/objcbridge.c:2678).
static G_OB_WARN: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2681
/// C `static ObVeneer g_ob_warnx` (src/objcbridge.c:2681).
static G_OB_WARNX: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2684
/// C `static ObVeneer g_ob_warnc` (src/objcbridge.c:2684).
static G_OB_WARNC: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2687
/// C `static ObVeneer g_ob_err` (src/objcbridge.c:2687).
static G_OB_ERR: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2690
/// C `static ObVeneer g_ob_errx` (src/objcbridge.c:2690).
static G_OB_ERRX: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2693
/// C `static ObVeneer g_ob_errc` (src/objcbridge.c:2693).
static G_OB_ERRC: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2696
/// C `static ObVeneer g_ob_swprintf` (src/objcbridge.c:2696).
static G_OB_SWPRINTF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2699
/// C `static ObVeneer g_ob_wprintf` (src/objcbridge.c:2699).
static G_OB_WPRINTF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2702
/// C `static ObVeneer g_ob_fwprintf` (src/objcbridge.c:2702).
static G_OB_FWPRINTF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2705
/// C `static ObVeneer g_ob_sprintf_chk` (src/objcbridge.c:2705).
static G_OB_SPRINTF_CHK: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2709
/// C `static ObVeneer g_ob_snprintf_chk` (src/objcbridge.c:2709).
static G_OB_SNPRINTF_CHK: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2713
/// C `static ObVeneer g_ob_sscanf` (src/objcbridge.c:2713).
static G_OB_SSCANF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2716
/// C `static ObVeneer g_ob_sscanf_l` (src/objcbridge.c:2716).
static G_OB_SSCANF_L: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2719
/// C `static ObVeneer g_ob_asprintf_l` (src/objcbridge.c:2719).
static G_OB_ASPRINTF_L: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2722
/// C `static ObVeneer g_ob_scanf` (src/objcbridge.c:2722).
static G_OB_SCANF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2725
/// C `static ObVeneer g_ob_fscanf` (src/objcbridge.c:2725).
static G_OB_FSCANF: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2728
/// C `static ObVeneer g_ob_NSLog` (src/objcbridge.c:2728).
static G_OB_NSLOG: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2731
/// C `static ObVeneer g_ob_CFStringCreateWithFormat` (src/objcbridge.c:2731).
static G_OB_CFSTRINGCREATEWITHFORMAT: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:2735
/// C `static ObVeneer g_ob_CFStringAppendFormat` (src/objcbridge.c:2735).
static G_OB_CFSTRINGAPPENDFORMAT: crate::util::RacyCell<ObVeneer> =
    // SAFETY: all-zero bytes are a valid `ObVeneer`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ob_veneer_call` (src/objcbridge.c:2740).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_veneer_call(vm: *mut Vm, cpu: *mut Cpu, vn: *mut ObVeneer, guest_va: i32, sym: *const c_char) -> i32 {
    todo!("port ob_veneer_call")
}

/// Port of C `ob_scan_count` (src/objcbridge.c:2782).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_scan_count(what: *const c_char, text: *const c_char, wide: *mut c_char) -> i32 {
    todo!("port ob_scan_count")
}

/// Port of C `ob_scan_veneer_call` (src/objcbridge.c:2897).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_scan_veneer_call(vm: *mut Vm, cpu: *mut Cpu, vn: *mut ObVeneer, guest_va: i32, sym: *const c_char) -> i32 {
    todo!("port ob_scan_veneer_call")
}

/// Port of C `ob_scan_veneer` (src/objcbridge.c:2971).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_scan_veneer(vm: *mut Vm, cpu: *mut Cpu, vn: *mut ObVeneer, sym: *const c_char) -> i32 {
    todo!("port ob_scan_veneer")
}

/// Port of C `ob_scan_va_veneer` (src/objcbridge.c:2976).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_scan_va_veneer(vm: *mut Vm, cpu: *mut Cpu, vn: *mut ObVeneer, sym: *const c_char) -> i32 {
    todo!("port ob_scan_va_veneer")
}

/// Port of C `ob_veneer` (src/objcbridge.c:2981).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_veneer(vm: *mut Vm, cpu: *mut Cpu, vn: *mut ObVeneer) -> i32 {
    todo!("port ob_veneer")
}

/// Port of C `ob_va_veneer` (src/objcbridge.c:2986).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_va_veneer(vm: *mut Vm, cpu: *mut Cpu, base: *mut ObVeneer, sym: *const c_char) -> i32 {
    todo!("port ob_va_veneer")
}

/// Port of C `ocerz_fmt_printf` (src/objcbridge.c:2991).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_printf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_printf")
}

/// Port of C `ocerz_fmt_fprintf` (src/objcbridge.c:2992).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_fprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_fprintf")
}

/// Port of C `ocerz_fmt_sprintf` (src/objcbridge.c:2993).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_sprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_sprintf")
}

/// Port of C `ocerz_fmt_snprintf` (src/objcbridge.c:2994).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_snprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_snprintf")
}

/// Port of C `ocerz_fmt_snprintf_l` (src/objcbridge.c:2995).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_snprintf_l(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_snprintf_l")
}

/// Port of C `ocerz_fmt_asprintf` (src/objcbridge.c:2996).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_asprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_asprintf")
}

/// Port of C `ocerz_fmt_asprintf_l` (src/objcbridge.c:2997).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_asprintf_l(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_asprintf_l")
}

/// Port of C `ocerz_fmt_dprintf` (src/objcbridge.c:2998).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_dprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_dprintf")
}

/// Port of C `ocerz_fmt_syslog` (src/objcbridge.c:2999).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_syslog(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_syslog")
}

/// Port of C `ocerz_fmt_asl_log` (src/objcbridge.c:3000).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_asl_log(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_asl_log")
}

/// Port of C `ocerz_fmt_warn` (src/objcbridge.c:3001).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_warn(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_warn")
}

/// Port of C `ocerz_fmt_warnx` (src/objcbridge.c:3002).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_warnx(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_warnx")
}

/// Port of C `ocerz_fmt_warnc` (src/objcbridge.c:3003).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_warnc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_warnc")
}

/// Port of C `ocerz_fmt_err` (src/objcbridge.c:3004).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_err(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_err")
}

/// Port of C `ocerz_fmt_errx` (src/objcbridge.c:3005).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_errx(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_errx")
}

/// Port of C `ocerz_fmt_errc` (src/objcbridge.c:3006).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_errc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_errc")
}

/// Port of C `ocerz_fmt_swprintf` (src/objcbridge.c:3007).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_swprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_swprintf")
}

/// Port of C `ocerz_fmt_wprintf` (src/objcbridge.c:3008).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_wprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_wprintf")
}

/// Port of C `ocerz_fmt_fwprintf` (src/objcbridge.c:3009).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_fwprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_fwprintf")
}

/// Port of C `ocerz_fmt_vswprintf` (src/objcbridge.c:3010).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vswprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vswprintf")
}

/// Port of C `ocerz_fmt_vwprintf` (src/objcbridge.c:3011).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vwprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vwprintf")
}

/// Port of C `ocerz_fmt_vfwprintf` (src/objcbridge.c:3012).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vfwprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vfwprintf")
}

/// Port of C `ocerz_fmt_sprintf_chk` (src/objcbridge.c:3013).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_sprintf_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_sprintf_chk")
}

/// Port of C `ocerz_fmt_snprintf_chk` (src/objcbridge.c:3014).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_snprintf_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_snprintf_chk")
}

/// Port of C `ocerz_fmt_NSLog` (src/objcbridge.c:3015).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_nslog(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_NSLog")
}

/// Port of C `ocerz_fmt_vprintf` (src/objcbridge.c:3017).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vprintf")
}

/// Port of C `ocerz_fmt_vfprintf` (src/objcbridge.c:3018).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vfprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vfprintf")
}

/// Port of C `ocerz_fmt_vsprintf` (src/objcbridge.c:3019).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vsprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vsprintf")
}

/// Port of C `ocerz_fmt_vsnprintf` (src/objcbridge.c:3020).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vsnprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vsnprintf")
}

/// Port of C `ocerz_fmt_vsnprintf_l` (src/objcbridge.c:3021).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vsnprintf_l(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vsnprintf_l")
}

/// Port of C `ocerz_fmt_vasprintf` (src/objcbridge.c:3022).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vasprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vasprintf")
}

/// Port of C `ocerz_fmt_vasprintf_l` (src/objcbridge.c:3023).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vasprintf_l(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vasprintf_l")
}

/// Port of C `ocerz_fmt_vdprintf` (src/objcbridge.c:3024).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vdprintf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vdprintf")
}

/// Port of C `ocerz_fmt_vsyslog` (src/objcbridge.c:3025).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vsyslog(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vsyslog")
}

/// Port of C `ocerz_fmt_asl_vlog` (src/objcbridge.c:3026).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_asl_vlog(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_asl_vlog")
}

/// Port of C `ocerz_fmt_vwarn` (src/objcbridge.c:3027).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vwarn(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vwarn")
}

/// Port of C `ocerz_fmt_vwarnx` (src/objcbridge.c:3028).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vwarnx(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vwarnx")
}

/// Port of C `ocerz_fmt_vwarnc` (src/objcbridge.c:3029).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vwarnc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vwarnc")
}

/// Port of C `ocerz_fmt_verr` (src/objcbridge.c:3030).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_verr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_verr")
}

/// Port of C `ocerz_fmt_verrx` (src/objcbridge.c:3031).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_verrx(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_verrx")
}

/// Port of C `ocerz_fmt_verrc` (src/objcbridge.c:3032).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_verrc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_verrc")
}

/// Port of C `ocerz_fmt_NSLogv` (src/objcbridge.c:3033).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_nslogv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_NSLogv")
}

/// Port of C `ocerz_fmt_vsprintf_chk` (src/objcbridge.c:3034).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vsprintf_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vsprintf_chk")
}

/// Port of C `ocerz_fmt_vsnprintf_chk` (src/objcbridge.c:3035).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vsnprintf_chk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vsnprintf_chk")
}

/// Port of C `ocerz_fmt_sscanf` (src/objcbridge.c:3036).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_sscanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_sscanf")
}

/// Port of C `ocerz_fmt_sscanf_l` (src/objcbridge.c:3037).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_sscanf_l(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_sscanf_l")
}

/// Port of C `ocerz_fmt_scanf` (src/objcbridge.c:3038).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_scanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_scanf")
}

/// Port of C `ocerz_fmt_fscanf` (src/objcbridge.c:3039).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_fscanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_fscanf")
}

/// Port of C `ocerz_fmt_vsscanf` (src/objcbridge.c:3040).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vsscanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vsscanf")
}

/// Port of C `ocerz_fmt_vsscanf_l` (src/objcbridge.c:3041).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vsscanf_l(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vsscanf_l")
}

/// Port of C `ocerz_fmt_vscanf` (src/objcbridge.c:3042).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vscanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vscanf")
}

/// Port of C `ocerz_fmt_vfscanf` (src/objcbridge.c:3043).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_vfscanf(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_vfscanf")
}

/// Port of C `ocerz_fmt_CFStringCreateWithFormat` (src/objcbridge.c:3045).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_cfstring_create_with_format(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_CFStringCreateWithFormat")
}

/// Port of C `ocerz_fmt_CFStringAppendFormat` (src/objcbridge.c:3050).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_cfstring_append_format(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_CFStringAppendFormat")
}

/// Port of C `ocerz_fmt_CFStringCreateWithFormatAndArguments` (src/objcbridge.c:3055).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_cfstring_create_with_format_and_arguments(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_CFStringCreateWithFormatAndArguments")
}

/// Port of C `ocerz_fmt_CFStringAppendFormatAndArguments` (src/objcbridge.c:3060).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn fmt_cfstring_append_format_and_arguments(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_fmt_CFStringAppendFormatAndArguments")
}

/// C `static _Atomic(void *) g_ob_native_prev` (src/objcbridge.c:3065).
static G_OB_NATIVE_PREV: crate::util::RacyCell</* _Atomic void * */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic void * */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(uint64_t) g_ob_guest_handler` (src/objcbridge.c:3066).
static G_OB_GUEST_HANDLER: crate::util::RacyCell<AtomicU64> =
    // SAFETY: all-zero bytes are a valid `AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(void *) g_ob_guest_handler_native` (src/objcbridge.c:3067).
static G_OB_GUEST_HANDLER_NATIVE: crate::util::RacyCell</* _Atomic void * */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic void * */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:3068
/// C `static pthread_once_t g_ob_uncaught_once` (src/objcbridge.c:3068).
static G_OB_UNCAUGHT_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ob_exception_text` (src/objcbridge.c:3070).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_exception_text(exc: *mut c_void, selname: *const c_char, buf: *mut c_char, len: usize) {
    todo!("port ob_exception_text")
}

/// Port of C `ob_uncaught` (src/objcbridge.c:3090).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_uncaught(exc: *mut c_void) {
    todo!("port ob_uncaught")
}

/// Port of C `ob_install_once` (src/objcbridge.c:3111).
fn ob_install_once() {
    todo!("port ob_install_once")
}

/// Port of C `ocerz_objcbridge_install_uncaught` (src/objcbridge.c:3123).
pub fn objcbridge_install_uncaught() {
    todo!("port ocerz_objcbridge_install_uncaught")
}

/// Port of C `ocerz_objc_setUncaughtExceptionHandler` (src/objcbridge.c:3128).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_set_uncaught_exception_handler(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_setUncaughtExceptionHandler")
}

/// C `OB_GUEST_CXXABI` (src/objcbridge.c:3149).
const OB_GUEST_CXXABI: &core::ffi::CStr = c"/usr/lib/libc++abi.dylib";

/// C `OB_EH_VTABLE_WORDS` (src/objcbridge.c:3150).
const OB_EH_VTABLE_WORDS: u64 = 10u64;

/// C `OB_EH_OBJECT_BYTES` (src/objcbridge.c:3151).
const OB_EH_OBJECT_BYTES: u64 = 32u64;

/// C `OB_EH_NO_CLASS` (src/objcbridge.c:3152).
const OB_EH_NO_CLASS: u64 = 1u64;

/// C `ObEh` (objcbridge.c:3154).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObEh {
    pub alloc: u64,
    pub throw_fn: u64,
    pub rethrow: u64,
    pub begin_catch: u64,
    pub end_catch: u64,
    pub terminate: u64,
    pub set_terminate: u64,
    pub personality: u64,
    pub current_type: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(ObEh, alloc) == 0);
    assert!(core::mem::offset_of!(ObEh, throw_fn) == 8);
    assert!(core::mem::offset_of!(ObEh, rethrow) == 16);
    assert!(core::mem::offset_of!(ObEh, begin_catch) == 24);
    assert!(core::mem::offset_of!(ObEh, end_catch) == 32);
    assert!(core::mem::offset_of!(ObEh, terminate) == 40);
    assert!(core::mem::offset_of!(ObEh, set_terminate) == 48);
    assert!(core::mem::offset_of!(ObEh, personality) == 56);
    assert!(core::mem::offset_of!(ObEh, current_type) == 64);
    assert!(core::mem::size_of::<ObEh>() == 72);
    assert!(core::mem::align_of::<ObEh>() == 8);
};

impl Default for ObEh {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static ObEh g_ob_eh` (src/objcbridge.c:3159).
static G_OB_EH: crate::util::RacyCell<ObEh> =
    // SAFETY: all-zero bytes are a valid `ObEh`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(int) g_ob_eh_ready` (src/objcbridge.c:3160).
static G_OB_EH_READY: crate::util::RacyCell<AtomicI32> =
    // SAFETY: all-zero bytes are a valid `AtomicI32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:3161
/// C `static _Atomic(unsigned int) g_ob_eh_missed_at` (src/objcbridge.c:3161).
static G_OB_EH_MISSED_AT: crate::util::RacyCell<AtomicU32> =
    // SAFETY: all-zero bytes are a valid `AtomicU32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:3162
/// C `static pthread_mutex_t g_ob_eh_lock` (src/objcbridge.c:3162).
static G_OB_EH_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(uint64_t) g_ob_eh_vtable_page` (src/objcbridge.c:3163).
static G_OB_EH_VTABLE_PAGE: crate::util::RacyCell<AtomicU64> =
    // SAFETY: all-zero bytes are a valid `AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(uint64_t) g_ob_eh_prev_terminate` (src/objcbridge.c:3164).
static G_OB_EH_PREV_TERMINATE: crate::util::RacyCell<AtomicU64> =
    // SAFETY: all-zero bytes are a valid `AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(int) g_ob_eh_terminate_set` (src/objcbridge.c:3165).
static G_OB_EH_TERMINATE_SET: crate::util::RacyCell<AtomicI32> =
    // SAFETY: all-zero bytes are a valid `AtomicI32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ob_eh` (src/objcbridge.c:3167).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_eh() -> *const ObEh {
    todo!("port ob_eh")
}

/// Port of C `ob_eh_vtable_words` (src/objcbridge.c:3209).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_eh_vtable_words(slot: *mut u8, size: u32) {
    todo!("port ob_eh_vtable_words")
}

/// Port of C `ob_eh_vtable` (src/objcbridge.c:3219).
fn ob_eh_vtable() -> u64 {
    todo!("port ob_eh_vtable")
}

/// Port of C `ocerz_objc_fill_ehtype_vtable` (src/objcbridge.c:3243).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_fill_ehtype_vtable(
    slot: u64,
    size: u32,
    install_name: *const c_char,
    export_name: *const c_char,
    host_sym: VdylibHostSym,
) {
    todo!("port ocerz_objc_fill_ehtype_vtable")
}

/// Port of C `ocerz_objc_fill_ehtype` (src/objcbridge.c:3252).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_fill_ehtype(
    slot: u64,
    size: u32,
    install_name: *const c_char,
    export_name: *const c_char,
    host_sym: VdylibHostSym,
) {
    todo!("port ocerz_objc_fill_ehtype")
}

/// Port of C `ob_eh_absent` (src/objcbridge.c:3273).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_eh_absent(sym: *const c_char) {
    todo!("port ob_eh_absent")
}

/// Port of C `ob_eh_install_terminate` (src/objcbridge.c:3282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_eh_install_terminate(vm: *mut Vm, eh: *const ObEh, stack_top: u64) {
    todo!("port ob_eh_install_terminate")
}

/// Port of C `ob_eh_throw` (src/objcbridge.c:3291).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_eh_throw(vm: *mut Vm, cpu: *mut Cpu, gobj: u64, owned: i32) -> i32 {
    todo!("port ob_eh_throw")
}

/// Port of C `ocerz_objc_exception_throw` (src/objcbridge.c:3320).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_exception_throw(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_exception_throw")
}

/// Port of C `ob_eh_jump` (src/objcbridge.c:3325).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_eh_jump(vm: *mut Vm, cpu: *mut Cpu, at: usize, sym: *const c_char) -> i32 {
    todo!("port ob_eh_jump")
}

/// Port of C `ocerz_objc_exception_rethrow` (src/objcbridge.c:3336).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_exception_rethrow(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_exception_rethrow")
}

/// Port of C `ocerz_objc_begin_catch` (src/objcbridge.c:3341).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_begin_catch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_begin_catch")
}

/// Port of C `ocerz_objc_end_catch` (src/objcbridge.c:3346).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_end_catch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_end_catch")
}

/// Port of C `ocerz_objc_terminate` (src/objcbridge.c:3351).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_terminate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_terminate")
}

/// Port of C `ocerz_objc_personality_v0` (src/objcbridge.c:3356).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_personality_v0(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_personality_v0")
}

/// Port of C `ocerz_objc_eh_false` (src/objcbridge.c:3361).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_eh_false(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_eh_false")
}

/// Port of C `ocerz_objc_eh_do_catch` (src/objcbridge.c:3367).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_eh_do_catch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_eh_do_catch")
}

/// Port of C `ocerz_objc_eh_destroy` (src/objcbridge.c:3389).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_eh_destroy(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_eh_destroy")
}

/// Port of C `ocerz_objc_eh_terminate` (src/objcbridge.c:3399).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_eh_terminate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_eh_terminate")
}

thread_local! {
    /// C `static __thread struct _Unwind_Exception * g_ob_guard_passing` (src/objcbridge.c:3429).
    static G_OB_GUARD_PASSING: core::cell::Cell<*mut c_void> = const { core::cell::Cell::new(core::ptr::null_mut()) };
}

/// Port of C `ocerz_objc_guard_personality` (src/objcbridge.c:3431).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_objc_guard_personality(
    version: i32,
    actions: i32,
    exception_class: u64,
    ue: *mut c_void,
    context: *mut c_void,
) -> i32 {
    todo!("port ocerz_objc_guard_personality")
}

/// Port of C `ob_cxxabi` (src/objcbridge.c:3446).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_cxxabi(name: *const c_char) -> *mut c_void {
    todo!("port ob_cxxabi")
}

/// Port of C `ocerz_objc_guard_landed` (src/objcbridge.c:3454).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_objc_guard_landed(ue: *mut c_void, caught: *mut *mut c_void) -> i32 {
    todo!("port ocerz_objc_guard_landed")
}

/// C `ObVarBindings` (objcbridge.c:3476).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObVarBindings {
    pub fn_: *const c_void,
    pub call: *mut AbiCall,
    pub slots: *const u64,
    pub nslots: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(ObVarBindings, fn_) == 0);
    assert!(core::mem::offset_of!(ObVarBindings, call) == 8);
    assert!(core::mem::offset_of!(ObVarBindings, slots) == 16);
    assert!(core::mem::offset_of!(ObVarBindings, nslots) == 24);
    assert!(core::mem::size_of::<ObVarBindings>() == 32);
    assert!(core::mem::align_of::<ObVarBindings>() == 8);
};

impl Default for ObVarBindings {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ob_var_bindings_body` (src/objcbridge.c:3483).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_var_bindings_body(ctx: *mut c_void) {
    todo!("port ob_var_bindings_body")
}

/// Port of C `ocerz_objc_dictionary_of_variable_bindings` (src/objcbridge.c:3496).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_dictionary_of_variable_bindings(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_dictionary_of_variable_bindings")
}

/// C `OB_BLOCK_IMP_BYTES` (src/objcbridge.c:3550).
const OB_BLOCK_IMP_BYTES: u64 = 32u64;

/// C `OB_BLOCK_IMPS` (src/objcbridge.c:3551).
const OB_BLOCK_IMPS: u64 = 4096u64;

// TODO(port): initializer at src/objcbridge.c:3553
/// C `static pthread_mutex_t g_ob_block_imp_lock` (src/objcbridge.c:3553).
static G_OB_BLOCK_IMP_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t g_ob_block_imp_page` (src/objcbridge.c:3554).
static G_OB_BLOCK_IMP_PAGE: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t g_ob_block_imp_used` (src/objcbridge.c:3554).
static G_OB_BLOCK_IMP_USED: AtomicU64 = AtomicU64::new(0);

/// C `static uint64_t[4096] g_ob_block_imp_at` (src/objcbridge.c:3555).
static G_OB_BLOCK_IMP_AT: crate::util::RacyCell<[u64; 4096]> =
    // SAFETY: all-zero bytes are a valid `[u64; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t[4096] g_ob_block_imp_block` (src/objcbridge.c:3555).
static G_OB_BLOCK_IMP_BLOCK: crate::util::RacyCell<[u64; 4096]> =
    // SAFETY: all-zero bytes are a valid `[u64; 4096]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_ob_block_imps` (src/objcbridge.c:3556).
static G_OB_BLOCK_IMPS: AtomicI32 = AtomicI32::new(0);

/// Port of C `ob_block_imp_find_locked` (src/objcbridge.c:3558).
fn ob_block_imp_find_locked(imp: u64) -> i32 {
    todo!("port ob_block_imp_find_locked")
}

/// Port of C `ocerz_objc_imp_implementationWithBlock` (src/objcbridge.c:3566).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_imp_implementation_with_block(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_imp_implementationWithBlock")
}

/// Port of C `ocerz_objc_imp_getBlock` (src/objcbridge.c:3608).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_imp_get_block(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_imp_getBlock")
}

/// Port of C `ocerz_objc_imp_removeBlock` (src/objcbridge.c:3624).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_imp_remove_block(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_imp_removeBlock")
}

/// Port of C `ocerz_objc_NSGetUncaughtExceptionHandler` (src/objcbridge.c:3650).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_nsget_uncaught_exception_handler(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_NSGetUncaughtExceptionHandler")
}

/// Port of C `ocerz_objc_realizeClassFromSwift` (src/objcbridge.c:3661).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_realize_class_from_swift(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_realizeClassFromSwift")
}

/// Port of C `ocerz_objc_readClassPair` (src/objcbridge.c:3679).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_read_class_pair(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_readClassPair")
}

// TODO(port): initializer at src/objcbridge.c:3696
/// C `static const char *const[1] g_ob_hidden_classes` (src/objcbridge.c:3696).
static G_OB_HIDDEN_CLASSES: crate::util::RacyCell<[*const c_char; 1]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 1]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ob_class_is_hidden` (src/objcbridge.c:3700).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_class_is_hidden(name: *const c_char) -> i32 {
    todo!("port ob_class_is_hidden")
}

/// C `OB_BY_NAME` (src/objcbridge.c).
const OB_BY_NAME: i64 = 0;

/// C `OB_BY_NAME_REQUIRED` (src/objcbridge.c).
const OB_BY_NAME_REQUIRED: i64 = 1;

/// C `OB_BY_NSSTRING` (src/objcbridge.c).
const OB_BY_NSSTRING: i64 = 2;

/// Port of C `ob_class_by_name` (src/objcbridge.c:3710).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_class_by_name(
    vm: *mut Vm,
    cpu: *mut Cpu,
    s: *mut ObSym,
    lib: *const c_char,
    export: *const c_char,
    kind: i32,
) -> i32 {
    todo!("port ob_class_by_name")
}

/// Port of C `ocerz_objc_getClass` (src/objcbridge.c:3733).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_get_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_getClass")
}

/// Port of C `ocerz_objc_lookUpClass` (src/objcbridge.c:3738).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_look_up_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_lookUpClass")
}

/// Port of C `ocerz_objc_getRequiredClass` (src/objcbridge.c:3743).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_get_required_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_getRequiredClass")
}

/// Port of C `ocerz_objc_getMetaClass` (src/objcbridge.c:3749).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_get_meta_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_getMetaClass")
}

/// Port of C `ocerz_objc_NSClassFromString` (src/objcbridge.c:3755).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_nsclass_from_string(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_NSClassFromString")
}

/// Port of C `ocerz_objc_class_setSuperclass` (src/objcbridge.c:3761).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_class_set_superclass(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_class_setSuperclass")
}

// TODO(port): initializer at src/objcbridge.c:3778
/// C `static pthread_once_t g_ob_no_once` (src/objcbridge.c:3778).
static G_OB_NO_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t g_ob_no` (src/objcbridge.c:3779).
static G_OB_NO: AtomicU64 = AtomicU64::new(0);

/// Port of C `ob_make_no` (src/objcbridge.c:3781).
fn ob_make_no() {
    todo!("port ob_make_no")
}

/// Port of C `ob_guest_no` (src/objcbridge.c:3794).
fn ob_guest_no() -> u64 {
    todo!("port ob_guest_no")
}

/// C `ObHook` (objcbridge.c:3800).
#[repr(C)]
#[derive(Debug)]
pub struct ObHook {
    pub setter: *mut ObSym,
    pub export: *const c_char,
    pub notation: *const c_char,
    pub guest: AtomicU64,
    pub guest_fn: u64,
    pub prev: *mut c_void,
    pub installed: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(ObHook, setter) == 0);
    assert!(core::mem::offset_of!(ObHook, export) == 8);
    assert!(core::mem::offset_of!(ObHook, notation) == 16);
    assert!(core::mem::offset_of!(ObHook, guest) == 24);
    assert!(core::mem::offset_of!(ObHook, guest_fn) == 32);
    assert!(core::mem::offset_of!(ObHook, prev) == 40);
    assert!(core::mem::offset_of!(ObHook, installed) == 48);
    assert!(core::mem::size_of::<ObHook>() == 56);
    assert!(core::mem::align_of::<ObHook>() == 8);
};

impl Default for ObHook {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/objcbridge.c:3810
/// C `static pthread_mutex_t g_ob_hook_lock` (src/objcbridge.c:3810).
static G_OB_HOOK_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:3811
/// C `static ObHook g_ob_getclass` (src/objcbridge.c:3811).
static G_OB_GETCLASS_VAR: crate::util::RacyCell<ObHook> =
    // SAFETY: all-zero bytes are a valid `ObHook`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:3812
/// C `static ObHook g_ob_imagename` (src/objcbridge.c:3812).
static G_OB_IMAGENAME: crate::util::RacyCell<ObHook> =
    // SAFETY: all-zero bytes are a valid `ObHook`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/objcbridge.c:3814
/// C `static ObHook g_ob_namer` (src/objcbridge.c:3814).
static G_OB_NAMER: crate::util::RacyCell<ObHook> =
    // SAFETY: all-zero bytes are a valid `ObHook`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ob_hook2` (src/objcbridge.c:3817).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_hook2(h: *mut ObHook, a: *const c_void, b: *mut c_void) -> bool {
    todo!("port ob_hook2")
}

/// Port of C `ob_getclass_hook` (src/objcbridge.c:3825).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_getclass_hook(name: *const c_void, out: *mut c_void) -> bool {
    todo!("port ob_getclass_hook")
}

/// Port of C `ob_imagename_hook` (src/objcbridge.c:3830).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_imagename_hook(cls: *const c_void, out: *mut c_void) -> bool {
    todo!("port ob_imagename_hook")
}

/// Port of C `ob_namer_hook` (src/objcbridge.c:3835).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_namer_hook(cls: *mut c_void) -> *const c_char {
    todo!("port ob_namer_hook")
}

/// Port of C `ob_set_hook` (src/objcbridge.c:3844).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_set_hook(vm: *mut Vm, cpu: *mut Cpu, h: *mut ObHook, native_hook: *mut c_void) -> i32 {
    todo!("port ob_set_hook")
}

/// Port of C `ocerz_objc_setHook_getClass` (src/objcbridge.c:3869).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_set_hook_get_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_setHook_getClass")
}

/// Port of C `ocerz_objc_setHook_getImageName` (src/objcbridge.c:3874).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_set_hook_get_image_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_setHook_getImageName")
}

/// Port of C `ocerz_objc_setHook_lazyClassNamer` (src/objcbridge.c:3879).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_set_hook_lazy_class_namer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_setHook_lazyClassNamer")
}

/// Port of C `ob_object_call` (src/objcbridge.c:3884).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_object_call(vm: *mut Vm, cpu: *mut Cpu, s: *mut ObSym, export: *const c_char) -> i32 {
    todo!("port ob_object_call")
}

/// Port of C `ocerz_objc_opt_self` (src/objcbridge.c:3898).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_opt_self(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_opt_self")
}

/// Port of C `ocerz_objc_opt_class` (src/objcbridge.c:3903).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_opt_class(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_opt_class")
}

/// Port of C `ocerz_objc_alloc` (src/objcbridge.c:3908).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_alloc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_alloc")
}

/// Port of C `ocerz_objc_alloc_init` (src/objcbridge.c:3913).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_alloc_init(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_alloc_init")
}

/// Port of C `ocerz_objc_allocWithZone` (src/objcbridge.c:3918).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_alloc_with_zone(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_allocWithZone")
}

/// Port of C `ob_guest_swift_release` (src/objcbridge.c:3923).
fn ob_guest_swift_release() -> u64 {
    todo!("port ob_guest_swift_release")
}

/// Port of C `ocerz_objc_release` (src/objcbridge.c:3937).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_release(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_release")
}

/// Port of C `ocerz_objcbridge_fix_selrefs` (src/objcbridge.c:3956).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objcbridge_fix_selrefs(mh: *const u8, slide: i64) -> i32 {
    todo!("port ocerz_objcbridge_fix_selrefs")
}

/// C `OB_FPCR_AH` (src/objcbridge.c:4014).
const OB_FPCR_AH: u64 = 0x2u64;

/// C `ObFastCall` (objcbridge.c:4016).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ObFastCall {
    pub cpu: *mut Cpu,
    pub sig: *const AbiSig,
    pub imp: *const c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(ObFastCall, cpu) == 0);
    assert!(core::mem::offset_of!(ObFastCall, sig) == 8);
    assert!(core::mem::offset_of!(ObFastCall, imp) == 16);
    assert!(core::mem::size_of::<ObFastCall>() == 24);
    assert!(core::mem::align_of::<ObFastCall>() == 8);
};

impl Default for ObFastCall {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ob_fastcall_body` (src/objcbridge.c:4022).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ob_fastcall_body(ctx: *mut c_void) {
    todo!("port ob_fastcall_body")
}

/// Port of C `ocerz_objc_fastcall` (src/objcbridge.c:4043).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn objc_fastcall(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port ocerz_objc_fastcall")
}
