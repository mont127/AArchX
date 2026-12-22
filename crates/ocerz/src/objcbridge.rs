//! Objective-C message sends and formatted output, crossed from an x86 guest into
//! the host's native arm64 runtime.
//!
//! ---- one runtime, the host's ----
//! In native mode no x86 libobjc exists.  A guest's classes are the host's own:
//! _OBJC_CLASS_$_NSString binds to the native class object, a constant string's
//! isa to the native constant-string class, and an object any native method hands
//! back is an address the guest can hold because native mode runs in the identity
//! map.  What the guest cannot do is send a message, because objc_msg_send is a
//! trampoline into whatever method implementation the selector finds, and the
//! arguments of that implementation are in x86 registers.  So every send is a
//! crossing whose signature is not known until the send arrives, and the runtime
//! that is about to run the method is asked for it.  A class the guest itself
//! defines is made the native runtime's own before any guest code runs
//! (src/objcclass.c), so a send to a guest object is the same crossing, and the
//! native objc_msg_send it ends in reaches the guest's method through a callback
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
//! implementation word stays bound to objc_msg_send_fixup, which is a stub record
//! and names itself when called, because no current compiler emits one.  Cache
//! mode is untouched: there the guest runs the translated x86 runtime, which
//! canonicalizes its own images.
//!
//! ---- a send ----
//! x86-64's objc_msg_send takes the receiver in rdi and the selector in rsi, the
//! method's own arguments after them in the usual System V places, so the method
//! signature is exactly the rest of the crossing's signature.  It comes from the
//! native runtime: object_getClass of the receiver, which understands tagged
//! pointers because it is the runtime that made them, then class_getInstanceMethod
//! of that class and the selector, and method_getTypeEncoding.  A class receiver's
//! class is its metaclass, whose instance methods are the class methods, so +alloc
//! and +stringWithFormat: are found the same way.  class_getInstanceMethod runs a
//! class's method resolver, so a method added lazily is found too.  The call
//! itself goes to the host's objc_msg_send under that signature with the receiver
//! and selector as its first two pointer arguments: native objc_msg_send leaves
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
//! objc_msg_send_stret, whose hidden result pointer comes first in rdi and pushes
//! the receiver to rsi and the selector to rdx.  Apple's arm64 has no _stret
//! variant: the same objc_msg_send returns a large structure through x8, and a
//! small aggregate of doubles such as a CGRect in d0 to d3.  The engine already
//! does both halves when a signature's result is a structure: it takes the
//! guest's pointer ahead of every integer argument, hands native code a buffer of
//! its own in x8, and copies the result through the guest's pointer.  So a
//! _stret send is an ordinary send under the same signature, and the only check
//! is that the two agree.  A _stret send of a method whose result System V
//! returns in registers, and a plain send of one it returns in memory, are sends
//! the guest's compiler could not have made for this method, and the guest's
//! registers do not hold what the signature says, so both stop by name.  x86-64
//! uses objc_msg_send_fpret only for a long double result and objc_msg_send_fp2ret
//! only for a long double complex one, and neither crosses.
//!
//! ---- super ----
//! objc_msg_send_super and objc_msg_send_super2 take a pointer to a struct objc_super,
//! the receiver and a class, where objc_msg_send takes the receiver; the first
//! looks the method up starting at that class and the second at its superclass.
//! The structure is guest memory the native runtime can read as it is, so the
//! pointer is passed through, the native super entry replaces it with the
//! receiver before the implementation runs, and the signature comes from the
//! class the native entry will search.  The _stret forms take the result pointer
//! first, as objc_msg_send_stret does.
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
//! methodSignatureForSelector:, called through native objc_msg_send, with its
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
//! into the guest from the send's own call site, as though objc_msg_send had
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
//! objc_set_uncaught_exception_handler interns its handler as a v(p) callback and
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
//! The runtime installs three hooks, objc_set_hook_get_class,
//! objc_set_hook_get_image_name and objc_set_hook_lazy_class_namer, each given the new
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
//! objc_read_class_pair and _objc_realizeClassFromSwift.  Both specials hand the
//! class to ocerz_objcbridge_prepare_class first, which gives it the method list
//! and class_ro_t copies an image's classes get (src/objcclass.c), and only then
//! make the native call.  _objc_realizeClassFromSwift also takes the address the
//! class was known at before, and that is passed on only when the class had
//! been defined already: one prepared just now was never known to the native
//! runtime at any address.  A class either special registers is checked for a
//! native twin of the same name afterwards, as an image's classes are.
//!
//! The guest's lookups of a class by name, objc_get_class, objc_look_up_class,
//! objc_get_required_class, objc_get_meta_class and Foundation's NSClassFromString,
//! go through one function, ob_class_by_name, which decides two things in
//! turn.  A class g_ob_hidden_classes names is not there for the guest: the
//! lookups answer nil for it, and objc_get_required_class, which libobjc ends the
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
//! objc_alloc_with_zone and every plain send make sure the receiver's class is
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
//! faults on them inside objc_msg_send.  Without the class the runtime takes the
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

use crate::abi::{AbiCall, AbiSig, AbiVaList};
use crate::bridge::{BridgeFrame, bridge_lower, bridge_raise};
use crate::cpu::{Cpu, R8, R9, R10, RAX, RCX, RDI, RDX, RSI, RSP};
use crate::interp::STEP_OK;
use crate::mem::{GUEST_PAGE_SIZE, g2h, h2g, ld, ocerz_st};
use crate::types::{OK, diag_write};
use crate::util::{cs, cstr_bytes, getenv};
use crate::vdylib::VdylibHostSym;
use crate::vm::Vm;
use crate::{diag, env_set};
use core::cell::{Cell, UnsafeCell};
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, AtomicU64, Ordering::*};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{LazyLock, Mutex, MutexGuard, Once, PoisonError};

const OB_SMALL_STRUCT: u16 = 16;
const OB_SEND_BUCKETS: usize = 4096;
const OB_UTF8: u32 = 0x0800_0100;
const OB_BLOCK: u32 = 1;
const OB_FNPTR: u32 = 2;
const OB_OBJECT: u32 = 3;
const NOTATION_MAX: usize = OBJC_NOTATION_MAX as usize;
const VARIADIC_MAX: usize = OBJC_VARIADIC_MAX as usize;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A host function or datum, looked up once.
struct ObSym {
    lib: &'static CStr,
    name: &'static CStr,
    addr: AtomicPtr<c_void>,
}

impl ObSym {
    const fn new(lib: &'static CStr, name: &'static CStr) -> ObSym {
        ObSym {
            lib,
            name,
            addr: AtomicPtr::new(core::ptr::null_mut()),
        }
    }
}

macro_rules! syms {
    ($($id:ident = $lib:expr, $name:literal;)+) => {
        $(static $id: ObSym = ObSym::new($lib, $name);)+
    };
}

use crate::bridge::{BRIDGE_COREFOUNDATION as CF, BRIDGE_LIBSYSTEM as LIBSYSTEM};

syms! {
    OB_MSGSEND = OBJC_LIBOBJC, c"objc_msgSend";
    OB_MSGSEND_SUPER = OBJC_LIBOBJC, c"objc_msgSendSuper";
    OB_MSGSEND_SUPER2 = OBJC_LIBOBJC, c"objc_msgSendSuper2";
    OB_SEL_REGISTER = OBJC_LIBOBJC, c"sel_registerName";
    OB_SEL_NAME = OBJC_LIBOBJC, c"sel_getName";
    OB_OBJECT_GETCLASS = OBJC_LIBOBJC, c"object_getClass";
    OB_GET_INSTANCE_METHOD = OBJC_LIBOBJC, c"class_getInstanceMethod";
    OB_METHOD_TYPES = OBJC_LIBOBJC, c"method_getTypeEncoding";
    OB_CLASS_NAME = OBJC_LIBOBJC, c"class_getName";
    OB_IS_META = OBJC_LIBOBJC, c"class_isMetaClass";
    OB_SUPERCLASS = OBJC_LIBOBJC, c"class_getSuperclass";
    OB_RESPONDS = OBJC_LIBOBJC, c"class_respondsToSelector";
    OB_SET_UNCAUGHT = OBJC_LIBOBJC, c"objc_setUncaughtExceptionHandler";
    OB_ADD_METHOD = OBJC_LIBOBJC, c"class_addMethod";
    OB_ALLOCATE_PAIR = OBJC_LIBOBJC, c"objc_allocateClassPair";
    OB_COPY_METHODS = OBJC_LIBOBJC, c"class_copyMethodList";
    OB_METHOD_NAME = OBJC_LIBOBJC, c"method_getName";
    OB_SET_IMP = OBJC_LIBOBJC, c"method_setImplementation";
    OB_GET_IMP = OBJC_LIBOBJC, c"method_getImplementation";
    OB_SET_PREPROCESSOR = OBJC_LIBOBJC, c"objc_setExceptionPreprocessor";
    OB_REPLACE_METHOD = OBJC_LIBOBJC, c"class_replaceMethod";
    OB_METHOD_IMP = OBJC_LIBOBJC, c"class_getMethodImplementation";
    OB_REALIZE_SWIFT = OBJC_LIBOBJC, c"_objc_realizeClassFromSwift";
    OB_READ_PAIR = OBJC_LIBOBJC, c"objc_readClassPair";
    OB_HOOK_GETCLASS = OBJC_LIBOBJC, c"objc_setHook_getClass";
    OB_HOOK_IMAGENAME = OBJC_LIBOBJC, c"objc_setHook_getImageName";
    OB_HOOK_NAMER = OBJC_LIBOBJC, c"objc_setHook_lazyClassNamer";
    OB_OPT_SELF = OBJC_LIBOBJC, c"objc_opt_self";
    OB_LOOKUP_CLASS = OBJC_LIBOBJC, c"objc_lookUpClass";
    OB_GET_CLASS = OBJC_LIBOBJC, c"objc_getClass";
    OB_REQUIRED_CLASS = OBJC_LIBOBJC, c"objc_getRequiredClass";
    OB_META_CLASS = OBJC_LIBOBJC, c"objc_getMetaClass";
    OB_SET_SUPERCLASS = OBJC_LIBOBJC, c"class_setSuperclass";
    OB_OPT_CLASS = OBJC_LIBOBJC, c"objc_opt_class";
    OB_ALLOC = OBJC_LIBOBJC, c"objc_alloc";
    OB_ALLOC_INIT = OBJC_LIBOBJC, c"objc_alloc_init";
    OB_ALLOC_WITH_ZONE = OBJC_LIBOBJC, c"objc_allocWithZone";
    OB_RELEASE = OBJC_LIBOBJC, c"objc_release";
    OB_RETAIN = OBJC_LIBOBJC, c"objc_retain";
    OB_EHTYPE_VTABLE = OBJC_LIBOBJC, c"objc_ehtype_vtable";
    OB_IMP_GET_BLOCK = OBJC_LIBOBJC, c"imp_getBlock";
    OB_IMP_REMOVE_BLOCK = OBJC_LIBOBJC, c"imp_removeBlock";
    OB_BLOCK_RELEASE = LIBSYSTEM, c"_Block_release";
    OB_CF_LENGTH = CF, c"CFStringGetLength";
    OB_CF_MAX_SIZE = CF, c"CFStringGetMaximumSizeForEncoding";
    OB_CF_GET_CSTRING = CF, c"CFStringGetCString";
    OB_CF_CREATE = CF, c"CFStringCreateWithCString";
    OB_CF_RELEASE = CF, c"CFRelease";
    OB_DICT_BINDINGS = OBJC_FOUNDATION, c"_NSDictionaryOfVariableBindings";
    OB_NS_UNCAUGHT = OBJC_FOUNDATION, c"NSGetUncaughtExceptionHandler";
    OB_NS_CLASS_FROM_STRING = OBJC_FOUNDATION, c"NSClassFromString";
}

fn ob_sym(s: &ObSym) -> *mut c_void {
    let mut a = s.addr.load(Acquire);
    if a.is_null() {
        // SAFETY: C strings.
        a = unsafe { crate::bridge::bridge_host_symbol(s.lib.as_ptr(), s.name.as_ptr()) };
        if !a.is_null() {
            s.addr.store(a, Release);
        }
    }
    a
}

fn ob_stop(msg: core::fmt::Arguments<'_>) -> ! {
    diag!("ocerz: bridge: {msg}\n");
    // SAFETY: the process stops.
    unsafe {
        libc::fflush(core::ptr::null_mut());
        libc::exit(crate::vdylib::BRIDGE_UNIMPL_EXIT as i32)
    }
}

macro_rules! stop {
    ($($arg:tt)*) => {
        ob_stop(format_args!($($arg)*))
    };
}

fn ob_need(s: &ObSym) -> *mut c_void {
    let a = ob_sym(s);
    if a.is_null() {
        stop!(
            "the host {} has no {}, which crossing this call needs",
            s.lib.to_string_lossy(),
            s.name.to_string_lossy()
        );
    }
    a
}

/// The host function behind `$sym`, as the type given.
macro_rules! host {
    ($sym:expr, fn($($t:ty),*) $(-> $r:ty)?) => {
        core::mem::transmute::<*mut c_void, unsafe extern "C" fn($($t),*) $(-> $r)?>(ob_need(&$sym))
    };
}

/// A function pointer to `$f` taken as the type given.
macro_rules! cast_fn {
    ($f:expr, fn($($t:ty),*) $(-> $r:ty)?) => {
        core::mem::transmute::<*mut c_void, unsafe extern "C" fn($($t),*) $(-> $r)?>($f)
    };
}

// Thin wrappers over the host runtime's queries.

unsafe fn ob_object_getclass(obj: *const c_void) -> *mut c_void {
    // SAFETY: the host runtime's function; the caller passes an object.
    unsafe { host!(OB_OBJECT_GETCLASS, fn(*const c_void) -> *mut c_void)(obj) }
}

unsafe fn ob_class_get_instance_method(cls: *mut c_void, sel: *mut c_void) -> *mut c_void {
    // SAFETY: as above.
    unsafe { host!(OB_GET_INSTANCE_METHOD, fn(*mut c_void, *mut c_void) -> *mut c_void)(cls, sel) }
}

unsafe fn ob_method_types(m: *mut c_void) -> *const c_char {
    // SAFETY: as above.
    unsafe { host!(OB_METHOD_TYPES, fn(*mut c_void) -> *const c_char)(m) }
}

unsafe fn ob_sel_name(sel: *mut c_void) -> *const c_char {
    // SAFETY: as above.
    unsafe { host!(OB_SEL_NAME, fn(*mut c_void) -> *const c_char)(sel) }
}

fn ob_sel_register(name: &CStr) -> *mut c_void {
    // SAFETY: a C string.
    unsafe { host!(OB_SEL_REGISTER, fn(*const c_char) -> *mut c_void)(name.as_ptr()) }
}

unsafe fn ob_class_name(cls: *mut c_void) -> *const c_char {
    // SAFETY: as above.
    unsafe { host!(OB_CLASS_NAME, fn(*mut c_void) -> *const c_char)(cls) }
}

unsafe fn ob_is_meta(cls: *mut c_void) -> bool {
    // SAFETY: as above.
    unsafe { host!(OB_IS_META, fn(*mut c_void) -> bool)(cls) }
}

unsafe fn ob_superclass(cls: *mut c_void) -> *mut c_void {
    // SAFETY: as above.
    unsafe { host!(OB_SUPERCLASS, fn(*mut c_void) -> *mut c_void)(cls) }
}

unsafe fn ob_responds(cls: *mut c_void, sel: *mut c_void) -> bool {
    // SAFETY: as above.
    unsafe { host!(OB_RESPONDS, fn(*mut c_void, *mut c_void) -> bool)(cls, sel) }
}

/// `+` or `-`, and the class's name, or `nil`.
unsafe fn ob_who(cls: *mut c_void) -> (char, std::borrow::Cow<'static, str>) {
    // SAFETY: `cls` null or a class.
    unsafe {
        let sign = if !cls.is_null() && ob_is_meta(cls) { '+' } else { '-' };
        (
            sign,
            if cls.is_null() {
                "nil".into()
            } else {
                cs(ob_class_name(cls))
            },
        )
    }
}

unsafe fn ob_refuse_args(cls: *mut c_void, sel: *mut c_void, msg: core::fmt::Arguments<'_>) -> ! {
    // SAFETY: per the callers.
    unsafe {
        let (sign, name) = ob_who(cls);
        let sel = if sel.is_null() {
            "(null selector)".into()
        } else {
            cs(ob_sel_name(sel))
        };
        stop!("{sign}[{name} {sel}] {msg}")
    }
}

macro_rules! refuse {
    ($cls:expr, $sel:expr, $($arg:tt)*) => {
        ob_refuse_args($cls, $sel, format_args!($($arg)*))
    };
}

use crate::bridge::bridge_settle as ob_settle;

/// # Safety
///
/// `cpu` at a call's entry.
unsafe fn ob_return(cpu: *mut Cpu, rax: u64) {
    // SAFETY: per the contract.
    unsafe {
        let rsp = (*cpu).gpr[RSP as usize];
        (*cpu).rip = ld(rsp, 8);
        (*cpu).gpr[RSP as usize] = rsp + 8;
        (*cpu).gpr[RAX as usize] = rax;
    }
}

/// # Safety
///
/// `cpu` valid.
unsafe fn reg(cpu: *const Cpu, r: u32) -> u64 {
    // SAFETY: per the contract.
    unsafe { (*cpu).gpr[r as usize] }
}

/// The host address of guest pointer `a`, null for null.
fn hptr<T>(a: u64) -> *mut T {
    if a == 0 { core::ptr::null_mut() } else { g2h(a).cast() }
}

/// The guest address of host pointer `p`, 0 for null.
fn gptr<T>(p: *const T) -> u64 {
    // SAFETY: only the address is translated.
    if p.is_null() { 0 } else { unsafe { h2g(p.cast()) } }
}

/// OCERZ_NO_OBJC_SEND_CACHE=1 decides every send in full, as before T_OB_FAST.
fn ob_fast_off() -> bool {
    env_set!(c"OCERZ_NO_OBJC_SEND_CACHE")
}

fn ob_logging() -> bool {
    env_set!(c"OCERZ_OBJCLOG")
}

// ---- type encodings ----

struct ObOut {
    buf: Vec<u8>,
    cap: usize,
    overflow: bool,
}

impl ObOut {
    fn put(&mut self, c: u8) {
        if self.buf.len() + 1 >= self.cap {
            self.overflow = true;
        } else {
            self.buf.push(c);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Where {
    Result,
    Arg,
    Member,
}

fn at(p: &[u8], i: usize) -> u8 {
    p.get(i).copied().unwrap_or(0)
}

fn ob_quals(p: &[u8]) -> &[u8] {
    let n = p.iter().take_while(|c| b"rnNoORVA".contains(c)).count();
    &p[n..]
}

fn ob_offset(p: &[u8]) -> &[u8] {
    let n = p.iter().take_while(|&&c| c == b'-' || c.is_ascii_digit()).count();
    &p[n..]
}

fn after_quote(p: &[u8]) -> Option<&[u8]> {
    let q = p[1..].iter().position(|&c| c == b'"')?;
    Some(&p[q + 2..])
}

fn ob_group_end(p: &[u8], open: u8, close: u8) -> Option<&[u8]> {
    let mut depth = 0i64;
    let mut i = 0;
    while i < p.len() {
        if p[i] == b'"' {
            i += 1 + p[i + 1..].iter().position(|&c| c == b'"')?;
        } else if p[i] == open {
            depth += 1;
        } else if p[i] == close {
            depth -= 1;
            if depth == 0 {
                return Some(&p[i + 1..]);
            }
        }
        i += 1;
    }
    None
}

fn ob_skip(p: &[u8]) -> Option<&[u8]> {
    let p = ob_quals(p);
    match at(p, 0) {
        0 => None,
        b'^' | b'j' => ob_skip(&p[1..]),
        b'@' => {
            let p = &p[1..];
            match at(p, 0) {
                b'?' if at(p, 1) == b'<' => ob_group_end(&p[1..], b'<', b'>'),
                b'?' => Some(&p[1..]),
                b'"' => after_quote(p),
                _ => Some(p),
            }
        }
        b'{' => ob_group_end(p, b'{', b'}'),
        b'(' => ob_group_end(p, b'(', b')'),
        b'[' => ob_group_end(p, b'[', b']'),
        b'b' => {
            let n = p[1..].iter().take_while(|c| c.is_ascii_digit()).count();
            Some(&p[1 + n..])
        }
        _ => Some(&p[1..]),
    }
}

/// The size and alignment of an encoding made of integers only.
fn ob_int_layout(p: &[u8]) -> Option<(&[u8], u64, u64)> {
    let mut p = ob_quals(p);
    match at(p, 0) {
        b'c' | b'C' | b'B' => Some((&p[1..], 1, 1)),
        b's' | b'S' => Some((&p[1..], 2, 2)),
        b'i' | b'I' | b'l' | b'L' => Some((&p[1..], 4, 4)),
        b'q' | b'Q' | b'*' | b'#' | b':' | b'%' => Some((&p[1..], 8, 8)),
        b'@' | b'^' => Some((ob_skip(p)?, 8, 8)),
        b'[' => {
            let mut n = 0u64;
            p = &p[1..];
            while at(p, 0).is_ascii_digit() && n <= 4096 {
                n = n * 10 + u64::from(p[0] - b'0');
                p = &p[1..];
            }
            let (p, es, a) = ob_int_layout(p)?;
            if at(p, 0) != b']' || n == 0 {
                return None;
            }
            Some((&p[1..], n.wrapping_mul(es), a))
        }
        open @ (b'{' | b'(') => {
            let close = if open == b'{' { b'}' } else { b')' };
            let is_union = open == b'(';
            while !matches!(at(p, 0), 0 | b'=') && at(p, 0) != close {
                p = &p[1..];
            }
            if at(p, 0) != b'=' {
                return None;
            }
            p = &p[1..];
            let (mut end, mut a) = (0u64, 1u64);
            while at(p, 0) != close {
                if at(p, 0) == b'"' {
                    p = after_quote(p)?;
                    continue;
                }
                if p.is_empty() {
                    return None;
                }
                let (rest, ms, ma) = ob_int_layout(p)?;
                p = rest;
                a = a.max(ma);
                end = if is_union {
                    end.max(ms)
                } else {
                    end.wrapping_add(ma - 1) / ma * ma + ms
                };
            }
            if end == 0 {
                return None;
            }
            Some((&p[1..], end.wrapping_add(a - 1) / a * a, a))
        }
        _ => None,
    }
}

static OB_BITFIELD_STRUCTS: [(&[u8], &[u8]); 1] = [(b"{?=b8b4b1b1b18[8S]}", b"{uHHHHHHHH}")];

fn ob_known_bitfield_struct(p: &[u8]) -> Option<(&[u8], &'static [u8])> {
    let rest = ob_group_end(p, b'{', b'}')?;
    let whole = &p[..p.len() - rest.len()];
    OB_BITFIELD_STRUCTS
        .iter()
        .find(|(e, _)| *e == whole)
        .map(|&(_, n)| (rest, n))
}

fn ob_conv<'a>(p: &'a [u8], o: &mut ObOut, place: Where, rc: &mut u32, special: Option<&mut u32>) -> Option<&'a [u8]> {
    let mut p = ob_quals(p);
    let simple = match at(p, 0) {
        b'c' | b'B' => Some(b'b'),
        b'C' => Some(b'B'),
        b's' => Some(b'h'),
        b'S' => Some(b'H'),
        b'i' | b'l' => Some(b'i'),
        b'I' | b'L' => Some(b'u'),
        b'q' => Some(b'l'),
        b'Q' => Some(b'L'),
        b'f' => Some(b'f'),
        b'd' => Some(b'd'),
        b'*' | b'#' | b':' | b'%' => Some(b'p'),
        _ => None,
    };
    if let Some(c) = simple {
        o.put(c);
        return Some(&p[1..]);
    }
    let mut fail = |code: u32| {
        *rc = code;
        None
    };
    match at(p, 0) {
        b'v' => {
            if place != Where::Result {
                return fail(OBJC_VOID_VALUE);
            }
            o.put(b'v');
            Some(&p[1..])
        }
        c @ (b'@' | b'^') => {
            let Some(q) = ob_skip(p) else {
                return fail(OBJC_MALFORMED);
            };
            if c == b'@' && at(p, 1) == b'?' && place != Where::Member {
                if let Some(s) = special {
                    *s = OB_BLOCK;
                }
                o.put(b'k');
                o.put(b'{');
                o.put(b'}');
                return Some(q);
            }
            if let Some(s) = special {
                if at(p, 1) == b'?' {
                    *s = if c == b'@' { OB_BLOCK } else { OB_FNPTR };
                } else if c == b'@' {
                    *s = OB_OBJECT;
                }
            }
            o.put(b'p');
            Some(q)
        }
        b'[' => {
            if place != Where::Member {
                let Some(q) = ob_group_end(p, b'[', b']') else {
                    return fail(OBJC_MALFORMED);
                };
                o.put(b'p');
                return Some(q);
            }
            p = &p[1..];
            let mut count = 0u64;
            while at(p, 0).is_ascii_digit() {
                count = count * 10 + u64::from(p[0] - b'0');
                if count > crate::abi::ABI_STRUCT_MEMBERS {
                    return fail(OBJC_ENGINE);
                }
                p = &p[1..];
            }
            if count == 0 {
                return fail(OBJC_ENGINE);
            }
            let mut after = p;
            for _ in 0..count {
                after = ob_conv(p, o, Where::Member, rc, None)?;
            }
            if at(after, 0) != b']' {
                *rc = OBJC_MALFORMED;
                return None;
            }
            Some(&after[1..])
        }
        b'{' => {
            if let Some((rest, known)) = ob_known_bitfield_struct(p) {
                for &c in known {
                    o.put(c);
                }
                return Some(rest);
            }
            p = &p[1..];
            while !matches!(at(p, 0), 0 | b'=' | b'}') {
                p = &p[1..];
            }
            match at(p, 0) {
                b'}' => return fail(OBJC_OPAQUE),
                b'=' => p = &p[1..],
                _ => return fail(OBJC_MALFORMED),
            }
            o.put(b'{');
            let mut members = 0;
            loop {
                if at(p, 0) == b'"' {
                    let Some(q) = after_quote(p) else {
                        *rc = OBJC_MALFORMED;
                        return None;
                    };
                    p = q;
                }
                if at(p, 0) == b'}' {
                    break;
                }
                if p.is_empty() {
                    *rc = OBJC_MALFORMED;
                    return None;
                }
                p = ob_conv(p, o, Where::Member, rc, None)?;
                members += 1;
            }
            if members == 0 {
                *rc = OBJC_OPAQUE;
                return None;
            }
            o.put(b'}');
            Some(&p[1..])
        }
        b'(' => {
            let Some((q, size, align)) = ob_int_layout(p) else {
                return fail(OBJC_UNION);
            };
            if size / align > crate::abi::ABI_STRUCT_MEMBERS {
                return fail(OBJC_ENGINE);
            }
            let unit = match align {
                1 => b'b',
                2 => b'h',
                4 => b'i',
                _ => b'l',
            };
            if place != Where::Member {
                o.put(b'{');
            }
            for _ in 0..size / align {
                o.put(unit);
            }
            if place != Where::Member {
                o.put(b'}');
            }
            Some(q)
        }
        b'b' => fail(OBJC_BITFIELD),
        b'D' => fail(OBJC_LONG_DOUBLE),
        b'j' => fail(OBJC_COMPLEX),
        b't' | b'T' => fail(OBJC_INT128),
        b'?' => fail(OBJC_UNKNOWN),
        _ => fail(OBJC_MALFORMED),
    }
}

/// A method type encoding as the ABI engine's notation.
struct Notation {
    rc: u32,
    text: Vec<u8>,
    nargs: i32,
    blocks: u32,
    fnptrs: u32,
    objects: u32,
}

fn ob_notation(encoding: Option<&[u8]>, cap: usize) -> Notation {
    let mut n = Notation {
        rc: OBJC_OK,
        text: Vec::new(),
        nargs: 0,
        blocks: 0,
        fnptrs: 0,
        objects: 0,
    };
    if cap == 0 {
        n.rc = OBJC_TOO_LONG;
        return n;
    }
    let mut o = ObOut {
        buf: Vec::new(),
        cap,
        overflow: false,
    };
    n.rc = ob_notation_into(encoding, &mut o, &mut n);
    n.text = o.buf;
    n
}

fn ob_notation_into(encoding: Option<&[u8]>, o: &mut ObOut, n: &mut Notation) -> u32 {
    let Some(encoding) = encoding.filter(|e| !e.is_empty()) else {
        return OBJC_MALFORMED;
    };
    let mut rc = OBJC_OK;
    let Some(p) = ob_conv(encoding, o, Where::Result, &mut rc, None) else {
        return rc;
    };
    let mut p = ob_offset(p);
    o.put(b'(');
    let mut count = 0u32;
    while !p.is_empty() {
        let mut special = 0;
        if u64::from(count) >= crate::abi::ABI_MAX_ARGS {
            return OBJC_TOO_MANY_ARGS;
        }
        let Some(rest) = ob_conv(p, o, Where::Arg, &mut rc, Some(&mut special)) else {
            return rc;
        };
        match special {
            OB_BLOCK => n.blocks |= 1 << count,
            OB_FNPTR => n.fnptrs |= 1 << count,
            OB_OBJECT => n.objects |= 1 << count,
            _ => {}
        }
        p = ob_offset(rest);
        count += 1;
        if o.overflow {
            return OBJC_TOO_LONG;
        }
    }
    o.put(b')');
    if o.overflow {
        return OBJC_TOO_LONG;
    }
    let Ok(text) = CString::new(o.buf.clone()) else {
        return OBJC_MALFORMED;
    };
    let mut sig = AbiSig::default();
    // SAFETY: a C string and a local.
    if unsafe { crate::abi::abi_parse(text.as_ptr(), &raw mut sig) } != OK {
        return OBJC_ENGINE;
    }
    n.nargs = count as i32;
    OBJC_OK
}

/// Writes `text` and its NUL into a buffer of `len` bytes.
///
/// # Safety
///
/// `out` writable for `len` bytes.
unsafe fn put_cstr(out: *mut c_char, len: usize, text: &[u8]) {
    if out.is_null() || len == 0 {
        return;
    }
    let n = text.len().min(len - 1);
    // SAFETY: per the contract.
    unsafe {
        core::ptr::copy_nonoverlapping(text.as_ptr(), out.cast(), n);
        *out.add(n) = 0;
    }
}

/// The bytes of a C string, `None` for null.
///
/// # Safety
///
/// `p` null or a C string.
unsafe fn opt_bytes<'a>(p: *const c_char) -> Option<&'a [u8]> {
    // SAFETY: per the contract.
    (!p.is_null()).then(|| unsafe { cstr_bytes(p) })
}

/// Port of C `ocerz_objc_notation` (src/objcbridge.c:848).
///
/// # Safety
///
/// `encoding` null or a C string, `out` null or writable for `outlen` bytes, the rest null or writable.
pub unsafe fn objc_notation(
    encoding: *const c_char,
    out: *mut c_char,
    outlen: usize,
    nargs: *mut i32,
    blocks: *mut u32,
    fnptrs: *mut u32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let cap = if out.is_null() { NOTATION_MAX } else { outlen };
        let n = ob_notation(opt_bytes(encoding), cap);
        put_cstr(out, outlen, &n.text);
        if n.rc == OBJC_OK {
            if !nargs.is_null() {
                *nargs = n.nargs;
            }
            if !blocks.is_null() {
                *blocks = n.blocks;
            }
            if !fnptrs.is_null() {
                *fnptrs = n.fnptrs;
            }
        }
        n.rc as i32
    }
}

fn refusal(code: u32) -> &'static CStr {
    match code {
        OBJC_OK => c"nothing refused",
        OBJC_UNION => c"a union passed by value",
        OBJC_BITFIELD => c"a bitfield",
        OBJC_LONG_DOUBLE => c"a long double",
        OBJC_COMPLEX => c"a complex number",
        OBJC_INT128 => c"a 128-bit integer",
        OBJC_UNKNOWN => c"a value of unknown type",
        OBJC_OPAQUE => c"a structure by value whose members the encoding does not give",
        OBJC_VOID_VALUE => c"void where a value belongs",
        OBJC_TOO_MANY_ARGS => c"more arguments than the ABI engine carries",
        OBJC_TOO_LONG => c"a notation longer than ocerz keeps",
        OBJC_ENGINE => c"a structure the ABI engine cannot lay out",
        OBJC_NOT_METHOD => c"no self and _cmd as its first two arguments",
        OBJC_NULL => c"a null address where a structure belongs",
        OBJC_BAD_LIST => c"a list whose entry size ocerz cannot read",
        OBJC_CYCLE => c"a class that is its own superclass",
        _ => c"an encoding ocerz cannot parse",
    }
}

/// Port of C `ocerz_objc_refusal` (src/objcbridge.c:854).
///
/// # Safety
///
/// None beyond the call.
pub unsafe fn objc_refusal(code: i32) -> *const c_char {
    refusal(code as u32).as_ptr()
}

// ---- formats ----

/// The number at the head of `p`, saturating.
fn atol(p: &[u8]) -> i64 {
    p.iter()
        .take_while(|c| c.is_ascii_digit())
        .fold(0i64, |n, &c| n.saturating_mul(10).saturating_add(i64::from(c - b'0')))
}

fn digits(p: &[u8]) -> usize {
    p.iter().take_while(|c| c.is_ascii_digit()).count()
}

/// The argument classes a format consumes, in the order they are gathered.
fn format_classes(fmt: Option<&[u8]>, dialect: u32, outlen: usize) -> Result<Vec<u8>, &'static CStr> {
    let mut out = Vec::new();
    let Some(fmt) = fmt else { return Ok(out) };
    let mut mode = 0; // 1: sequential arguments, 2: positional
    let mut quote = 0;
    let mut pos = [0u8; VARIADIC_MAX];
    let mut npos = 0;
    let emit = |out: &mut Vec<u8>, c: u8| {
        if out.len() + 1 >= outlen {
            return Err(c"more variadic arguments than ocerz gathers");
        }
        out.push(c);
        Ok(())
    };

    if dialect == OBJC_FMT_TYPES {
        let mut p = fmt;
        while !p.is_empty() {
            let q = ob_skip(p).ok_or(c"a type list ocerz cannot parse")?;
            emit(&mut out, b'p')?;
            p = ob_offset(q);
        }
        return Ok(out);
    }

    let mut i = 0;
    while i < fmt.len() {
        let c = fmt[i];
        i += 1;
        if dialect == OBJC_FMT_PREDICATE {
            if quote != 0 {
                if c == b'\\' && i < fmt.len() {
                    i += 1;
                } else if c == quote {
                    quote = 0;
                }
                continue;
            }
            if c == b'\'' || c == b'"' {
                quote = c;
                continue;
            }
        }
        if c != b'%' {
            continue;
        }
        if at(fmt, i) == b'%' {
            i += 1;
            continue;
        }
        if i >= fmt.len() {
            break;
        }

        // %n$: the argument a conversion takes is the nth, and every conversion then names one (positional
        // and sequential arguments do not mix, in C or in CoreFoundation's formats); the arguments are
        // gathered in position order, which is the order the native formatter reads their slots in
        let d = i + digits(&fmt[i..]);
        let mut position = 0;
        if d > i && at(fmt, d) == b'$' {
            position = atol(&fmt[i..]);
            if mode == 1 || position < 1 || position as usize >= outlen || position as usize > VARIADIC_MAX {
                return Err(if mode == 1 {
                    c"positional and sequential arguments mixed"
                } else {
                    c"a positional argument out of range"
                });
            }
            mode = 2;
            i = d + 1;
        } else if mode == 2 {
            return Err(c"positional and sequential arguments mixed");
        } else {
            mode = 1;
        }
        while at(fmt, i) != 0 && b"-+ #0'".contains(&at(fmt, i)) {
            i += 1;
        }
        for part in 0..2 {
            // the width, then the precision after its '.'
            if part == 1 {
                if at(fmt, i) != b'.' {
                    break;
                }
                i += 1;
            }
            if at(fmt, i) == b'*' {
                i += 1;
                let q = i + digits(&fmt[i..]);
                if mode == 2 {
                    let w = if q > i && at(fmt, q) == b'$' {
                        atol(&fmt[i..])
                    } else {
                        0
                    };
                    let bad = w < 1
                        || w as usize >= outlen
                        || w as usize > VARIADIC_MAX
                        || (pos[w as usize - 1] != 0 && pos[w as usize - 1] != b'i');
                    if bad {
                        return Err(c"a positional width or precision that is not an int of its own position");
                    }
                    pos[w as usize - 1] = b'i';
                    npos = npos.max(w as usize);
                    i = q + 1;
                } else {
                    if q > i {
                        return Err(c"a positional width or precision (*n$) among sequential arguments");
                    }
                    emit(&mut out, b'i')?;
                }
            } else {
                i += digits(fmt.get(i..).unwrap_or_default());
            }
        }

        let len = match (at(fmt, i), at(fmt, i + 1)) {
            (b'h', b'h') => (b'H', 2),
            (b'h', _) => (b'h', 1),
            (b'l', b'l') => (b'q', 2),
            (b'l', _) => (b'l', 1),
            (b'q' | b'j' | b'z' | b't', _) => (b'q', 1),
            (b'L', _) => (b'L', 1),
            _ => (0, 0),
        };
        i += len.1;
        let len = len.0;
        let wide = len == b'l' || len == b'q';

        let cls = match at(fmt, i) {
            b'd' | b'i' | b'o' | b'u' | b'x' | b'X' => {
                if wide {
                    b'l'
                } else {
                    b'i'
                }
            }
            b'D' | b'O' | b'U' => {
                if dialect == OBJC_FMT_C || wide {
                    b'l'
                } else {
                    b'i'
                }
            }
            b'c' | b'C' => b'i',
            b's' | b'S' => b'p',
            b'p' => b'L',
            // a long double is gathered as the host's, a double: what an Intel Mac prints for any value a double
            // holds, except that %La spells it in a double's hex digits rather than the x87 significand's
            b'e' | b'E' | b'f' | b'F' | b'g' | b'G' | b'a' | b'A' => {
                if len == b'L' {
                    b'D'
                } else {
                    b'd'
                }
            }
            // the guest's int, short, char or long, written where it is: the address is the host's
            b'n' => b'p',
            b'@' => {
                if dialect == OBJC_FMT_C {
                    return Err(c"%@, which a C format does not have");
                }
                b'p'
            }
            b'K' => {
                if dialect != OBJC_FMT_PREDICATE {
                    return Err(c"%K, which only a predicate format has");
                }
                b'p'
            }
            0 => break,
            _ => return Err(c"a conversion this format dialect does not have"),
        };
        i += 1;
        if mode == 2 {
            let k = position as usize - 1;
            if pos[k] != 0 && pos[k] != cls {
                return Err(c"one positional argument converted as two different types");
            }
            pos[k] = cls;
            npos = npos.max(position as usize);
        } else {
            emit(&mut out, cls)?;
        }
    }
    if mode == 2 {
        for &c in &pos[..npos] {
            if c == 0 {
                return Err(c"a positional argument that no conversion takes");
            }
            emit(&mut out, c)?;
        }
    }
    Ok(out)
}

/// Port of C `ocerz_objc_format_classes` (src/objcbridge.c:878).
///
/// # Safety
///
/// `fmt` null or a C string, `out` null or writable for `outlen` bytes, `why` null or writable.
pub unsafe fn objc_format_classes(
    fmt: *const c_char,
    dialect: i32,
    out: *mut c_char,
    outlen: usize,
    why: *mut *const c_char,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let mut unused = core::ptr::null();
        let why = if why.is_null() { &mut unused } else { &mut *why };
        *why = core::ptr::null();
        if out.is_null() || outlen == 0 {
            *why = c"no room for a single argument".as_ptr();
            return -1;
        }
        *out = 0;
        match format_classes(opt_bytes(fmt), dialect as u32, outlen) {
            Ok(v) => {
                put_cstr(out, outlen, &v);
                v.len() as i32
            }
            Err(e) => {
                *why = e.as_ptr();
                -1
            }
        }
    }
}

// ---- selectors with variadic or function arguments ----

// SAFETY: the selector names are static and nothing writes them.
unsafe impl Sync for ObjcVariadic {}

macro_rules! variadics {
    ($($sel:literal $kind:ident $arg:literal $dialect:expr, $attr:literal $va:literal;)+) => {
        [$(ObjcVariadic {
            sel: $sel.as_ptr(),
            kind: $kind as i32,
            arg: $arg,
            dialect: $dialect as i32,
            attributed: $attr,
            va: $va,
        }),+]
    };
}

const VA_F: u32 = OBJC_VA_FORMAT;
const VA_N: u32 = OBJC_VA_NIL_TERMINATED;
const VA_L: u32 = OBJC_VA_LIST;
const VA_OD: u32 = OBJC_VA_OBJECT_DOUBLE;
const D_CF: u32 = OBJC_FMT_CF;
const D_PR: u32 = OBJC_FMT_PREDICATE;
const D_TY: u32 = OBJC_FMT_TYPES;

static OB_VARIADIC: [ObjcVariadic; 34] = variadics! {
    c"stringWithFormat:" VA_F 2 D_CF, 0 0;
    c"localizedStringWithFormat:" VA_F 2 D_CF, 0 0;
    c"initWithFormat:" VA_F 2 D_CF, 0 0;
    c"initWithFormat:locale:" VA_F 2 D_CF, 0 0;
    c"appendFormat:" VA_F 2 D_CF, 0 0;
    c"stringByAppendingFormat:" VA_F 2 D_CF, 0 0;
    c"stringWithValidatedFormat:validFormatSpecifiers:error:" VA_F 3 D_CF, 0 0;
    c"localizedStringWithValidatedFormat:validFormatSpecifiers:error:" VA_F 3 D_CF, 0 0;
    c"initWithValidatedFormat:validFormatSpecifiers:error:" VA_F 3 D_CF, 0 0;
    c"initWithValidatedFormat:validFormatSpecifiers:locale:error:" VA_F 3 D_CF, 0 0;
    c"localizedAttributedStringWithFormat:" VA_F 2 D_CF, 1 0;
    c"appendLocalizedFormat:" VA_F 2 D_CF, 1 0;
    c"raise:format:" VA_F 3 D_CF, 0 0;
    c"handleFailureInMethod:object:file:lineNumber:description:" VA_F 6 D_CF, 0 0;
    c"handleFailureInFunction:file:lineNumber:description:" VA_F 5 D_CF, 0 0;
    c"predicateWithFormat:" VA_F 2 D_PR, 0 0;
    c"expressionWithFormat:" VA_F 2 D_PR, 0 0;
    c"encodeValuesOfObjCTypes:" VA_F 2 D_TY, 0 0;
    c"decodeValuesOfObjCTypes:" VA_F 2 D_TY, 0 0;
    c"arrayWithObjects:" VA_N 2 0, 0 0;
    c"initWithObjects:" VA_N 2 0, 0 0;
    c"setWithObjects:" VA_N 2 0, 0 0;
    c"orderedSetWithObjects:" VA_N 2 0, 0 0;
    c"dictionaryWithObjectsAndKeys:" VA_N 2 0, 0 0;
    c"initWithObjectsAndKeys:" VA_N 2 0, 0 0;
    c"initWithColorsAndLocations:" VA_OD 2 0, 0 0;
    c"initWithFormat:arguments:" VA_L 2 D_CF, 0 3;
    c"initWithFormat:locale:arguments:" VA_L 2 D_CF, 0 4;
    c"initWithValidatedFormat:validFormatSpecifiers:arguments:error:" VA_L 2 D_CF, 0 4;
    c"initWithValidatedFormat:validFormatSpecifiers:locale:arguments:error:" VA_L 2 D_CF, 0 5;
    c"initWithFormat:options:locale:arguments:" VA_L 2 D_CF, 1 5;
    c"raise:format:arguments:" VA_L 3 D_CF, 0 4;
    c"predicateWithFormat:arguments:" VA_L 2 D_PR, 0 3;
    c"expressionWithFormat:arguments:" VA_L 2 D_PR, 0 3;
};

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

static OB_FNARGS: [(&CStr, usize, &[u8]); 4] = [
    (c"sortSubviewsUsingFunction:context:", 2, b"l(ppp)"),
    (c"sortedArrayUsingFunction:context:", 2, b"l(ppp)"),
    (c"sortedArrayUsingFunction:context:hint:", 2, b"l(ppp)"),
    (c"sortUsingFunction:context:", 2, b"l(ppp)"),
];

/// Where argument `index` starts in a notation.
fn ob_arg_at(notation: &[u8], index: usize) -> Option<usize> {
    let mut p = notation.iter().position(|&c| c == b'(')? + 1;
    let mut k = 0;
    while !matches!(at(notation, p), 0 | b')') {
        if k == index {
            return Some(p);
        }
        if matches!(at(notation, p), b'c' | b'k') {
            p += 1;
        }
        if at(notation, p) == b'{' {
            let mut depth = 0i32;
            loop {
                match at(notation, p) {
                    b'{' => depth += 1,
                    b'}' => depth -= 1,
                    _ => {}
                }
                p += 1;
                if at(notation, p) == 0 || depth <= 0 {
                    break;
                }
            }
        } else {
            p += 1;
        }
        k += 1;
    }
    None
}

/// The notation with a function pointer argument whose signature the selector fixes spelled out as a callback.
fn ob_fnarg_notation(sel: &[u8], notation: &[u8], fnptrs: &mut u32) -> Option<Vec<u8>> {
    let &(_, arg, sig) = OB_FNARGS.iter().find(|(s, ..)| s.to_bytes() == sel)?;
    let p = ob_arg_at(notation, arg)?;
    if notation[p] != b'p' || *fnptrs & (1 << arg) == 0 {
        return None;
    }
    let out = [&notation[..p], b"c{", sig, b"}", &notation[p + 1..]].concat();
    if out.len() >= NOTATION_MAX {
        return None;
    }
    *fnptrs &= !(1 << arg);
    Some(out)
}

fn variadic_for(sel: &[u8]) -> Option<&'static ObjcVariadic> {
    // SAFETY: the table's selectors are C strings.
    OB_VARIADIC.iter().find(|v| unsafe { cstr_bytes(v.sel) } == sel)
}

/// Port of C `ocerz_objc_variadic` (src/objcbridge.c:1102).
///
/// # Safety
///
/// `sel` null or a C string.
pub unsafe fn objc_variadic(sel: *const c_char) -> *const ObjcVariadic {
    // SAFETY: per the contract.
    unsafe { opt_bytes(sel) }
        .and_then(variadic_for)
        .map_or(core::ptr::null(), |v| v)
}

// ---- what a send is ----

struct ObShape {
    sig: AbiSig,
    notation: CString,
}

#[derive(Clone, Copy)]
struct ObSend {
    next: *const ObSend,
    cls: *mut c_void,
    sel: *mut c_void,
    shape: &'static ObShape,
    variadic: Option<&'static ObjcVariadic>,
    blocks: u32,
    fnptrs: u32,
    objects: u32,
    generation: u64,
}

static OB_SHAPES: LazyLock<Mutex<HashMap<Vec<u8>, &'static ObShape>>> = LazyLock::new(Default::default);
static OB_SENDS: [AtomicPtr<ObSend>; OB_SEND_BUCKETS] =
    [const { AtomicPtr::new(core::ptr::null_mut()) }; OB_SEND_BUCKETS];
static G_OB_LOCK: Mutex<()> = Mutex::new(());
static G_OB_GENERATION: AtomicU64 = AtomicU64::new(0);

fn ob_bump_generation() {
    G_OB_GENERATION.fetch_add(1, SeqCst);
}

fn ob_send_hash(cls: *mut c_void, sel: *mut c_void) -> usize {
    let k = (cls as u64 >> 3) ^ (sel as u64 >> 3).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    ((k ^ (k >> 29)) & (OB_SEND_BUCKETS as u64 - 1)) as usize
}

/// What a plain send decides from its class, its selector and the implementation libobjc answers for the two:
/// whether that implementation is guest code to jump to, and, for a method with nothing to convert beyond the
/// registers its signature names, the signature and the selector's name.  `ob_send_via` decides once per thread per
/// (class, selector, implementation) and keeps the answer here, so a repeated send pays for
/// class_getMethodImplementation and the call alone.  `G_OB_GENERATION`, which every bridged change to a class's
/// methods bumps, retires an entry, and a different implementation for the pair (a guest class defined late, a host
/// swizzle) misses it.  A slot of the callback bank is never rebound, so the guest function behind an implementation
/// stays what it was.
#[derive(Clone, Copy)]
struct ObFast {
    cls: *mut c_void,
    sel: *mut c_void,
    nimp: *mut c_void,
    generation: u64,
    gimp: u64,
    send: Option<&'static ObSend>,
    selname: *const c_char,
    stret: i32,
    plain: bool,
}

const OB_FAST_SLOTS: usize = 256;
const OB_FAST_EMPTY: ObFast = ObFast {
    cls: core::ptr::null_mut(),
    sel: core::ptr::null_mut(),
    nimp: core::ptr::null_mut(),
    generation: 0,
    gimp: 0,
    send: None,
    selname: core::ptr::null(),
    stret: 0,
    plain: false,
};

thread_local! {
    static T_OB_FAST: UnsafeCell<[ObFast; OB_FAST_SLOTS]> = const { UnsafeCell::new([OB_FAST_EMPTY; OB_FAST_SLOTS]) };
}

/// This thread's fast entry for the pair; a send it runs may refill it.
fn ob_fast_slot(cls: *mut c_void, sel: *mut c_void) -> *mut ObFast {
    let at = ob_send_hash(cls, sel) & (OB_FAST_SLOTS - 1);
    // SAFETY: the index is within the thread's own table.
    T_OB_FAST.with(|t| unsafe { t.get().cast::<ObFast>().add(at) })
}

fn ob_shape(notation: &[u8]) -> Option<&'static ObShape> {
    if let Some(s) = lock(&OB_SHAPES).get(notation) {
        return Some(s);
    }
    let text = CString::new(notation).ok()?;
    let mut sig = AbiSig::default();
    // SAFETY: a C string and a local.
    if unsafe { crate::abi::abi_parse(text.as_ptr(), &raw mut sig) } != OK {
        return None;
    }
    Some(
        lock(&OB_SHAPES)
            .entry(notation.to_vec())
            .or_insert_with(|| Box::leak(Box::new(ObShape { sig, notation: text }))),
    )
}

/// The entries of a bucket.
fn ob_bucket(b: usize) -> impl Iterator<Item = &'static ObSend> {
    // SAFETY: entries are immortal and published with their fields written.
    let mut e = unsafe { OB_SENDS[b].load(Acquire).as_ref() };
    core::iter::from_fn(move || {
        let found = e?;
        // SAFETY: as above.
        e = unsafe { found.next.as_ref() };
        Some(found)
    })
}

fn ob_cached(cls: *mut c_void, sel: *mut c_void) -> Option<&'static ObSend> {
    let generation = G_OB_GENERATION.load(SeqCst);
    ob_bucket(ob_send_hash(cls, sel)).find(|e| e.cls == cls && e.sel == sel && e.generation == generation)
}

fn ob_remember(scratch: ObSend) -> &'static ObSend {
    let b = ob_send_hash(scratch.cls, scratch.sel);
    let _held = lock(&G_OB_LOCK);
    let found =
        ob_bucket(b).find(|e| e.cls == scratch.cls && e.sel == scratch.sel && e.generation == scratch.generation);
    found.unwrap_or_else(|| {
        let made = Box::leak(Box::new(ObSend {
            next: OB_SENDS[b].load(Relaxed),
            ..scratch
        }));
        OB_SENDS[b].store(made, Release);
        made
    })
}

/// # Safety
///
/// `cls` null or a class, `sel` a selector.
unsafe fn ob_describe(cls: *mut c_void, sel: *mut c_void, enc: Option<&[u8]>, source: &str) -> ObSend {
    let mut n = ob_notation(enc, NOTATION_MAX);
    let shown = || String::from_utf8_lossy(enc.unwrap_or(b"(none)")).into_owned();
    // SAFETY: per the contract.
    unsafe {
        if n.rc != OBJC_OK {
            refuse!(
                cls,
                sel,
                "cannot cross: its {source} type encoding {} has {}",
                shown(),
                refusal(n.rc).to_string_lossy()
            );
        }
        let selname = cstr_bytes(ob_sel_name(sel));
        let withfn = ob_fnarg_notation(selname, &n.text, &mut n.fnptrs);
        let used = withfn.as_deref().unwrap_or(&n.text);
        let Some(shape) = ob_shape(used) else {
            refuse!(
                cls,
                sel,
                "cannot cross: its {source} type encoding {} gives the notation {}, which the ABI engine refuses",
                shown(),
                String::from_utf8_lossy(used)
            );
        };
        let variadic = variadic_for(selname).filter(|v| {
            let sig = &shape.sig;
            let kind = v.kind as u32;
            let arg = if kind == VA_N || kind == VA_OD {
                sig.nargs - 1
            } else {
                v.arg
            };
            if arg < 2 || arg >= sig.nargs || sig.arg[arg as usize] as u8 != b'p' {
                return false;
            }
            kind != VA_L
                || (0..=v.va).all(|k| {
                    v.va <= 5
                        && v.va < sig.nargs
                        && !b"fd{D".contains(&(sig.arg[k as usize] as u8))
                        && (k != v.va || sig.arg[k as usize] as u8 == b'p')
                })
        });
        ObSend {
            next: core::ptr::null(),
            cls,
            sel,
            shape,
            variadic,
            blocks: n.blocks,
            fnptrs: n.fnptrs,
            objects: n.objects,
            generation: 0,
        }
    }
}

/// # Safety
///
/// `cls` a class, `sel` a selector.
unsafe fn ob_method(cls: *mut c_void, sel: *mut c_void) -> Option<&'static ObSend> {
    if let Some(e) = ob_cached(cls, sel) {
        return Some(e);
    }
    let generation = G_OB_GENERATION.load(SeqCst);
    // SAFETY: per the contract.
    unsafe {
        let m = ob_class_get_instance_method(cls, sel);
        if m.is_null() {
            return None;
        }
        let mut scratch = ob_describe(cls, sel, opt_bytes(ob_method_types(m)), "method");
        scratch.generation = generation;
        Some(ob_remember(scratch))
    }
}

/// Saves the thread's bridge frame and names this crossing in it; give the result to [`lower`].
///
/// # Safety
///
/// The strings outlive the frame.
unsafe fn raise(lib: &CStr, sym: *const c_char, sig: *const c_char, f: *const c_void) -> BridgeFrame {
    let mut outer = core::mem::MaybeUninit::<BridgeFrame>::zeroed();
    // SAFETY: per the contract.
    unsafe {
        bridge_raise(outer.as_mut_ptr(), lib.as_ptr(), sym, sig, f);
        outer.assume_init()
    }
}

/// # Safety
///
/// `outer` from this thread's [`raise`].
unsafe fn lower(outer: &BridgeFrame) {
    // SAFETY: per the contract.
    unsafe { bridge_lower(outer) };
}

/// Lowers the frame, returns `rax` to the guest and delivers what is pending.
///
/// # Safety
///
/// As a handler's.
unsafe fn ob_finish(vm: *mut Vm, cpu: *mut Cpu, outer: &BridgeFrame, rax: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        lower(outer);
        ob_return(cpu, rax);
        ob_settle(vm, cpu)
    }
}

/// # Safety
///
/// As a handler's.
unsafe fn ob_answer(vm: *mut Vm, cpu: *mut Cpu, rax: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        ob_return(cpu, rax);
        ob_settle(vm, cpu)
    }
}

// ---- changing a class's methods ----

/// Port of C `ocerz_objc_allocateClassPair` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_allocate_class_pair(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's arguments to the host function.
    unsafe {
        let f = ob_need(&OB_ALLOCATE_PAIR);
        let outer = raise(OBJC_LIBOBJC, c"_objc_allocateClassPair".as_ptr(), c"p(ppL)".as_ptr(), f);
        let cls = cast_fn!(f, fn(*mut c_void, *const c_char, usize) -> *mut c_void)(
            hptr(reg(cpu, RDI)),
            g2h(reg(cpu, RSI)).cast(),
            reg(cpu, RDX) as usize,
        );
        if !cls.is_null() {
            ob_bump_generation();
        }
        ob_finish(vm, cpu, &outer, gptr(cls))
    }
}

/// The notation of a method's type encoding, refusing one that does not cross.
///
/// # Safety
///
/// `types` null or a C string.
unsafe fn ob_method_notation(types: *const c_char, cls: *mut c_void, sel: *mut c_void, who: &str) -> Vec<c_char> {
    let mut notation = vec![0 as c_char; NOTATION_MAX];
    // SAFETY: a buffer of the length given.
    unsafe {
        let rc = crate::objcclass::objc_method_notation(types, notation.as_mut_ptr(), notation.len());
        if rc != OBJC_OK as i32 {
            refuse!(cls, sel, "{who} cannot cross: {}", refusal(rc as u32).to_string_lossy());
        }
    }
    notation
}

/// # Safety
///
/// `notation` a C string.
unsafe fn ob_imp_from_guest_or_bind(
    imp: u64,
    notation: *const c_char,
    cls: *mut c_void,
    sel: *mut c_void,
    who: &str,
) -> *mut c_void {
    // SAFETY: per the contract.
    unsafe {
        let back = objc_imp_from_guest(imp);
        if !back.is_null() {
            return back;
        }
        let mut native = 0;
        if crate::abi::abi_callback_convert(imp, notation, &raw mut native) != OK || native == 0 {
            refuse!(cls, sel, "{who} could not bind implementation {imp:#x}");
        }
        g2h(native)
    }
}

/// Port of C `ocerz_objc_class_addMethod` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_class_add_method(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's arguments to the host functions.
    unsafe {
        let cls: *mut c_void = hptr(reg(cpu, RDI));
        let sel: *mut c_void = hptr(reg(cpu, RSI));
        let imp = reg(cpu, RDX);
        let types: *const c_char = hptr(reg(cpu, RCX));
        let f = ob_need(&OB_ADD_METHOD);
        let outer = raise(OBJC_LIBOBJC, c"_class_addMethod".as_ptr(), core::ptr::null(), f);
        let mut added = false;
        if !cls.is_null() && !sel.is_null() && imp != 0 {
            let mut count = 0u32;
            let methods = host!(OB_COPY_METHODS, fn(*mut c_void, *mut u32) -> *mut *mut c_void)(cls, &raw mut count);
            let exists = (0..count as usize)
                .any(|i| host!(OB_METHOD_NAME, fn(*mut c_void) -> *mut c_void)(*methods.add(i)) == sel);
            libc::free(methods.cast());
            if exists {
                return ob_finish(vm, cpu, &outer, 0);
            }
            let notation = ob_method_notation(types, cls, sel, "class_addMethod");
            let native = ob_imp_from_guest_or_bind(imp, notation.as_ptr(), cls, sel, "class_addMethod");
            added =
                cast_fn!(f, fn(*mut c_void, *mut c_void, *mut c_void, *const c_char) -> bool)(cls, sel, native, types);
            if added {
                ob_bump_generation();
            }
        }
        ob_finish(vm, cpu, &outer, added.into())
    }
}

/// Port of C `ocerz_objc_methodSetImplementation` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_method_set_implementation(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's arguments to the host functions.
    unsafe {
        let m: *mut c_void = hptr(reg(cpu, RDI));
        let imp = reg(cpu, RSI);
        let f = ob_need(&OB_SET_IMP);
        let outer = raise(
            OBJC_LIBOBJC,
            c"_method_setImplementation".as_ptr(),
            core::ptr::null(),
            f,
        );
        let mut answer = 0;
        if !m.is_null() {
            let types = ob_method_types(m);
            let none = core::ptr::null_mut();
            let notation = ob_method_notation(types, none, none, "method_setImplementation");
            let native = if imp != 0 {
                ob_imp_from_guest_or_bind(imp, notation.as_ptr(), none, none, "method_setImplementation")
            } else {
                none
            };
            let old = cast_fn!(f, fn(*mut c_void, *mut c_void) -> *mut c_void)(m, native);
            ob_bump_generation();
            lower(&outer);
            answer = objc_imp_for_guest(old, types);
            return ob_answer(vm, cpu, answer);
        }
        ob_finish(vm, cpu, &outer, answer)
    }
}

/// Port of C `ocerz_objc_class_replaceMethod` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_class_replace_method(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's arguments to the host functions.
    unsafe {
        let cls: *mut c_void = hptr(reg(cpu, RDI));
        let sel: *mut c_void = hptr(reg(cpu, RSI));
        let imp = reg(cpu, RDX);
        let types: *const c_char = hptr(reg(cpu, RCX));
        let f = ob_need(&OB_REPLACE_METHOD);
        let outer = raise(OBJC_LIBOBJC, c"_class_replaceMethod".as_ptr(), core::ptr::null(), f);
        let mut answer = 0;
        if !cls.is_null() && !sel.is_null() && imp != 0 {
            let was = ob_class_get_instance_method(cls, sel);
            let was_types = if was.is_null() {
                core::ptr::null()
            } else {
                ob_method_types(was)
            };
            let notation = ob_method_notation(types, cls, sel, "class_replaceMethod");
            let native = ob_imp_from_guest_or_bind(imp, notation.as_ptr(), cls, sel, "class_replaceMethod");
            let old = cast_fn!(
                f,
                fn(*mut c_void, *mut c_void, *mut c_void, *const c_char) -> *mut c_void
            )(cls, sel, native, types);
            ob_bump_generation();
            answer = objc_imp_for_guest(old, was_types);
        }
        ob_finish(vm, cpu, &outer, answer)
    }
}

/// Port of C `ocerz_objc_method_getImplementation` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_method_get_implementation(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's arguments to the host functions.
    unsafe {
        let m: *mut c_void = hptr(reg(cpu, RDI));
        let f = ob_need(&OB_GET_IMP);
        let outer = raise(
            OBJC_LIBOBJC,
            c"_method_getImplementation".as_ptr(),
            core::ptr::null(),
            f,
        );
        let imp = if m.is_null() {
            core::ptr::null_mut()
        } else {
            cast_fn!(f, fn(*mut c_void) -> *mut c_void)(m)
        };
        let answer = objc_imp_for_guest(
            imp,
            if m.is_null() {
                core::ptr::null()
            } else {
                ob_method_types(m)
            },
        );
        ob_finish(vm, cpu, &outer, answer)
    }
}

/// Port of C `ocerz_objc_class_getMethodImplementation` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_class_get_method_implementation(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's arguments to the host functions.
    unsafe {
        let cls: *mut c_void = hptr(reg(cpu, RDI));
        let sel: *mut c_void = hptr(reg(cpu, RSI));
        let f = ob_need(&OB_METHOD_IMP);
        let outer = raise(
            OBJC_LIBOBJC,
            c"_class_getMethodImplementation".as_ptr(),
            core::ptr::null(),
            f,
        );
        let both = !cls.is_null() && !sel.is_null();
        let imp = if both {
            cast_fn!(f, fn(*mut c_void, *mut c_void) -> *mut c_void)(cls, sel)
        } else {
            core::ptr::null_mut()
        };
        let m = if both {
            ob_class_get_instance_method(cls, sel)
        } else {
            core::ptr::null_mut()
        };
        let answer = objc_imp_for_guest(
            imp,
            if m.is_null() {
                core::ptr::null()
            } else {
                ob_method_types(m)
            },
        );
        ob_finish(vm, cpu, &outer, answer)
    }
}

// ---- forwarding and arguments ----

/// The signature a selector with no method is forwarded under.
///
/// # Safety
///
/// `recv` an object of class `cls`, `sel` a selector.
unsafe fn ob_forwarded(recv: *mut c_void, cls: *mut c_void, sel: *mut c_void, depth: i32) -> ObSend {
    // SAFETY: per the contract; messages the runtime defines.
    unsafe {
        let send = ob_need(&OB_MSGSEND);
        let fts = ob_sel_register(c"forwardingTargetForSelector:");
        if depth < 8 && ob_responds(cls, fts) {
            let target = cast_fn!(send, fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void)(recv, fts, sel);
            if !target.is_null() && target != recv {
                let tcls = ob_object_getclass(target);
                return match ob_cached(tcls, sel) {
                    Some(e) => *e,
                    None => {
                        let m = ob_class_get_instance_method(tcls, sel);
                        if m.is_null() {
                            ob_forwarded(target, tcls, sel, depth + 1)
                        } else {
                            ob_describe(tcls, sel, opt_bytes(ob_method_types(m)), "forwarding target's")
                        }
                    }
                };
            }
        }

        let msfs = ob_sel_register(c"methodSignatureForSelector:");
        if !ob_responds(cls, msfs) {
            refuse!(
                cls,
                sel,
                "has no method, and the receiver does not answer methodSignatureForSelector:, so there is no \
                 signature to forward it under"
            );
        }
        let ms = cast_fn!(send, fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void)(recv, msfs, sel);
        if ms.is_null() {
            refuse!(
                cls,
                sel,
                "is not a selector the receiver recognizes: there is no method and methodSignatureForSelector: \
                 answers nil"
            );
        }
        let text = cast_fn!(send, fn(*mut c_void, *mut c_void) -> *const c_char);
        let rt = text(ms, ob_sel_register(c"methodReturnType"));
        let n = cast_fn!(send, fn(*mut c_void, *mut c_void) -> u64)(ms, ob_sel_register(c"numberOfArguments"));
        let at_sel = ob_sel_register(c"getArgumentTypeAtIndex:");
        let arg = cast_fn!(send, fn(*mut c_void, *mut c_void, u64) -> *const c_char);
        let mut enc = Vec::new();
        let mut append = |s: *const c_char| {
            let s = opt_bytes(s).unwrap_or_default();
            if enc.len() + s.len() + 1 > 1024 {
                refuse!(cls, sel, "has a forwarded method signature longer than ocerz reads");
            }
            enc.extend_from_slice(s);
        };
        append(rt);
        for i in 0..n {
            append(arg(ms, at_sel, i));
        }
        ob_describe(cls, sel, Some(&enc), "forwarded")
    }
}

/// Named argument `k` of a call with signature `sig`, read as class `kind`.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn ob_named(sig: &AbiSig, cpu: *const Cpu, k: i32, kind: u8) -> u64 {
    let mut head = *sig;
    head.nargs = k;
    let mut va = AbiVaList::default();
    let mut v = 0;
    // SAFETY: per the contract.
    unsafe {
        if crate::abi::abi_va_start(&head, cpu, &mut va) == OK {
            crate::abi::abi_va_arg(&mut va, cpu, kind as c_char, &mut v);
        }
    }
    v
}

/// The UTF-8 of a CFString, empty for null.
///
/// # Safety
///
/// `s` null or a CFString.
unsafe fn ob_text(s: *const c_void, what: &str) -> Vec<u8> {
    if s.is_null() {
        return Vec::new();
    }
    // SAFETY: CoreFoundation calls on the string, into a buffer of the size it asks for.
    unsafe {
        let len = host!(OB_CF_LENGTH, fn(*const c_void) -> i64)(s);
        let max = host!(OB_CF_MAX_SIZE, fn(i64, u32) -> i64)(len, OB_UTF8);
        if max < 0 {
            stop!("{what}: a format string of {len} characters is too long to read");
        }
        let mut buf = Vec::new();
        if buf.try_reserve_exact(max as usize + 1).is_err() {
            stop!("{what}: no memory to read a format string of {len} characters");
        }
        buf.resize(max as usize + 1, 0u8);
        let get = host!(OB_CF_GET_CSTRING, fn(*const c_void, *mut u8, i64, u32) -> bool);
        if !get(s, buf.as_mut_ptr(), max + 1, OB_UTF8) {
            stop!("{what}: its format string does not convert to UTF-8");
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        buf.truncate(n);
        buf
    }
}

/// A wide format as bytes; what is not ASCII cannot matter to its conversions.
///
/// # Safety
///
/// `wide` null or a NUL-terminated wide string.
unsafe fn ob_text_wide(wide: *const i32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut p = wide;
    // SAFETY: per the contract.
    unsafe {
        while !p.is_null() && *p != 0 {
            out.push(if *p > 0 && *p < 0x80 { *p as u8 } else { b'?' });
            p = p.add(1);
        }
    }
    out
}

/// The classes of a format's arguments, stopping the process for one that does not cross.
fn ob_classes(what: &str, text: &[u8], dialect: u32) -> Vec<u8> {
    format_classes(Some(text), dialect, VARIADIC_MAX + 1).unwrap_or_else(|why| {
        stop!(
            "{what} refuses the format \"{}\": it has {}",
            String::from_utf8_lossy(&text[..text.len().min(200)]),
            why.to_string_lossy()
        )
    })
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn ob_va_after(named: &AbiSig, cpu: *const Cpu, what: &str) -> AbiVaList {
    let mut va = AbiVaList::default();
    // SAFETY: per the contract.
    if unsafe { crate::abi::abi_va_start(named, cpu, &mut va) } != OK {
        stop!("{what}: the ABI engine cannot find where the variadic arguments begin");
    }
    va
}

/// Gathers the variadic arguments a format names; how many.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn ob_gather_format(
    what: &str,
    text: &[u8],
    dialect: u32,
    named: &AbiSig,
    cpu: *const Cpu,
    slots: &mut [u64; VARIADIC_MAX],
) -> i32 {
    let classes = ob_classes(what, text, dialect);
    // SAFETY: per the contract.
    unsafe {
        let mut va = ob_va_after(named, cpu, what);
        for (slot, &c) in slots.iter_mut().zip(&classes) {
            crate::abi::abi_va_arg(&mut va, cpu, c as c_char, slot);
        }
    }
    classes.len() as i32
}

unsafe extern "C" {
    safe fn ldexp(x: f64, e: i32) -> f64;
}

/// An x87 extended value as a double, for the long doubles a format moves (the host's long double is a double).
fn ob_f80_to_double(mant: u64, se: u16) -> f64 {
    let exp = i32::from(se & 0x7fff);
    let v = if exp == 0 && mant == 0 {
        0.0
    } else if exp == 0x7fff {
        if mant << 1 == 0 { f64::INFINITY } else { f64::NAN }
    } else {
        ldexp(mant as f64 / 9_223_372_036_854_775_808.0, exp - 16383)
    };
    if se & 0x8000 != 0 { -v } else { v }
}

fn ob_double_to_f80(v: f64) -> [u8; 10] {
    let b = v.to_bits();
    let mut se = ((b >> 48) & 0x8000) as u16;
    let e = ((b >> 52) & 0x7ff) as i32;
    let frac = b & ((1u64 << 52) - 1);
    let mant = if e == 0x7ff {
        se |= 0x7fff;
        0x8000_0000_0000_0000 | (frac << 11)
    } else if e == 0 && frac == 0 {
        0
    } else if e == 0 {
        // a double's subnormal is an extended normal
        let shift = frac.leading_zeros();
        se |= (15372 - shift) as u16;
        frac << shift
    } else {
        se |= (e - 1023 + 16383) as u16;
        0x8000_0000_0000_0000 | (frac << 11)
    };
    let mut out = [0; 10];
    out[..8].copy_from_slice(&mant.to_le_bytes());
    out[8..].copy_from_slice(&se.to_le_bytes());
    out
}

/// Gathers a format's arguments from a guest va_list at `address`; how many.
///
/// # Safety
///
/// `address` 0 or a guest va_list.
unsafe fn ob_gather_va_format(
    what: &str,
    text: &[u8],
    dialect: u32,
    address: u64,
    slots: &mut [u64; VARIADIC_MAX],
) -> i32 {
    let classes = ob_classes(what, text, dialect);
    if classes.is_empty() {
        return 0;
    }
    if address == 0 {
        stop!("{what}: null guest va_list");
    }
    let mut gp = ld(address, 4) as u32;
    let mut fp = ld(address + 4, 4) as u32;
    let mut overflow = ld(address + 8, 8);
    let saved = ld(address + 16, 8);
    if gp > 48 || gp & 7 != 0 || !(48..=176).contains(&fp) || (fp - 48) & 15 != 0 {
        stop!("{what}: invalid guest va_list offsets (gp={gp} fp={fp})");
    }
    let overflow_missing = || -> ! { stop!("{what}: null guest va_list overflow area") };
    let saved_missing = || -> ! { stop!("{what}: null guest va_list register save area") };
    for (slot, &c) in slots.iter_mut().zip(&classes) {
        if c == b'D' {
            if overflow == 0 {
                overflow_missing();
            }
            overflow = (overflow + 15) & !15;
            *slot = ob_f80_to_double(ld(overflow, 8), ld(overflow + 8, 2) as u16).to_bits();
            overflow += 16;
            continue;
        }
        let from = if c == b'd' && fp < 176 {
            if saved == 0 {
                saved_missing();
            }
            fp += 16;
            saved + u64::from(fp - 16)
        } else if c != b'd' && gp < 48 {
            if saved == 0 {
                saved_missing();
            }
            gp += 8;
            saved + u64::from(gp - 8)
        } else {
            if overflow == 0 {
                overflow_missing();
            }
            overflow += 8;
            overflow - 8
        };
        let raw = ld(from, 8);
        *slot = match c {
            b'p' => hptr::<u8>(raw) as u64,
            b'i' => raw as i32 as i64 as u64,
            b'u' => u64::from(raw as u32),
            _ => raw,
        };
    }
    classes.len() as i32
}

// ---- making the call ----

const OB_STACK_WORDS: usize = crate::abi::ABI_MAX_STACK as usize + VARIADIC_MAX;

/// # Safety
///
/// As [`ob_perform`].
#[inline(never)]
unsafe fn ob_perform_general(
    cpu: *mut Cpu,
    sig: &AbiSig,
    f: *const c_void,
    slots: *const u64,
    nslots: i32,
    as_va_list: bool,
    what: &str,
) -> i32 {
    let mut call = AbiCall::default();
    let mut stack = [0u64; OB_STACK_WORDS];
    // SAFETY: per the contract.
    unsafe {
        if crate::abi::abi_read_guest(sig, cpu, &mut call) != OK {
            stop!("{what}: the ABI engine cannot read the guest's arguments");
        }
        let mut words = call.nstack as usize;
        stack[..words].copy_from_slice(&call.stack[..words]);
        if as_va_list {
            if call.nx >= 8 {
                stop!("{what}: the va_list has no argument register left");
            }
            call.x[call.nx as usize] = slots as u64;
            call.nx += 1;
        } else if nslots > 0 {
            if words + nslots as usize > OB_STACK_WORDS {
                stop!("{what}: {nslots} variadic arguments do not fit the native stack ocerz builds");
            }
            core::ptr::copy_nonoverlapping(slots, stack.as_mut_ptr().add(words), nslots as usize);
            words += nslots as usize;
        }

        let fpcr = crate::abi::abi_round_swap(crate::abi::ABI_ROUND_NEAREST);
        crate::abicall::ocerz_abi_call_native(
            f,
            call.x.as_ptr(),
            call.v.as_ptr(),
            stack.as_ptr(),
            words as u64 * 8,
            call.x8,
            call.rx.as_mut_ptr(),
            call.rv.as_mut_ptr(),
        );
        let err = *libc::__error();
        crate::abi::abi_round_swap(fpcr & crate::abi::ABI_ROUND_MASK);

        call.borrowed = 1;
        crate::abi::abi_write_result(sig, cpu, &call);
        crate::abi::abi_release_owned(&mut call);
        *libc::__error() = err;
        err
    }
}

/// Calls `f` with the guest's arguments under `sig`; errno as it left it.
///
/// # Safety
///
/// `cpu` at the call, `f` of that signature, `slots` holding `nslots` words.
unsafe fn ob_perform(
    cpu: *mut Cpu,
    sig: &AbiSig,
    f: *const c_void,
    slots: *const u64,
    nslots: i32,
    as_va_list: bool,
    what: &str,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if nslots <= 0 && !as_va_list && crate::abi::abi_register_only(sig) != 0 {
            crate::abi::abi_perform_registers(sig, f, cpu);
            return *libc::__error();
        }
        ob_perform_general(cpu, sig, f, slots, nslots, as_va_list, what)
    }
}

/// A guest function pointer may cross only to a guest method: a class the guest defined (Wine's WineEventQueue takes
/// a C handler) runs its method through a callback slot, and that x86 code calls the pointer itself.  A native method
/// would jump to x86 code, so the send is refused.
///
/// # Safety
///
/// `cpu` at the send.
unsafe fn ob_check_callables(cls: *mut c_void, sel: *mut c_void, send: &ObSend, cpu: *const Cpu, imp: *mut c_void) {
    let sig = &send.shape.sig;
    // SAFETY: per the contract.
    unsafe {
        let imp = if imp.is_null() {
            host!(OB_METHOD_IMP, fn(*mut c_void, *mut c_void) -> *mut c_void)(cls, sel)
        } else {
            imp
        };
        if !crate::abi::abi_callback_sig(imp, core::ptr::null_mut()).is_null() {
            return;
        }
        for k in 0..sig.nargs.min(32) {
            if send.fnptrs & (1 << k) == 0 {
                continue;
            }
            let v = ob_named(sig, cpu, k, b'L');
            if v != 0 && crate::abi::abi_is_guest_code(v) != 0 {
                refuse!(
                    cls,
                    sel,
                    "cannot cross: argument {} is an x86 function pointer ({v:#x}), which native code cannot call \
                     and no encoding gives a signature for",
                    k - 2
                );
            }
        }
    }
}

/// A guest block passed as a plain object, when the method's signature says it is a block.
///
/// # Safety
///
/// `recv` an object of class `cls`, `cpu` at the send.
unsafe fn ob_object_blocks(
    recv: *mut c_void,
    cls: *mut c_void,
    sel: *mut c_void,
    send: ObSend,
    cpu: *const Cpu,
) -> (ObSend, bool) {
    let sig = &send.shape.sig;
    let mut found = 0u32;
    // SAFETY: per the contract.
    unsafe {
        for k in 2..sig.nargs.min(32) {
            if send.objects & (1 << k) == 0 || sig.arg[k as usize] as u8 != b'p' {
                continue;
            }
            let v = ob_named(sig, cpu, k, b'L');
            if v != 0 && v >> 63 == 0 && crate::blocks::block_is_guest_object(v) != 0 {
                found |= 1 << k;
            }
        }
        if found == 0 {
            return (send, false);
        }

        let msend = ob_need(&OB_MSGSEND);
        let msfs = ob_sel_register(c"methodSignatureForSelector:");
        if !ob_responds(cls, msfs) {
            return (send, false);
        }
        let ms = cast_fn!(msend, fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void)(recv, msfs, sel);
        if ms.is_null() {
            return (send, false);
        }
        let at_sel = ob_sel_register(c"getArgumentTypeAtIndex:");
        let n = cast_fn!(msend, fn(*mut c_void, *mut c_void) -> u64)(ms, ob_sel_register(c"numberOfArguments"));
        let arg = cast_fn!(msend, fn(*mut c_void, *mut c_void, u64) -> *const c_char);
        for k in 2..32u64 {
            if found & (1 << k) == 0 {
                continue;
            }
            let t = if k < n { opt_bytes(arg(ms, at_sel, k)) } else { None };
            if !t.is_some_and(|t| t.starts_with(b"@?")) {
                found &= !(1 << k);
            }
        }
        if found == 0 {
            return (send, false);
        }
    }

    let src = send.shape.notation.as_bytes();
    let marks: Vec<usize> = (2..32)
        .filter(|k| found & (1 << k) != 0)
        .filter_map(|k| ob_arg_at(src, k))
        .collect();
    let mut notation = Vec::new();
    for (i, &c) in src.iter().enumerate() {
        if notation.len() + 4 >= NOTATION_MAX {
            return (send, false);
        }
        if marks.contains(&i) {
            notation.extend_from_slice(b"k{}");
        } else {
            notation.push(c);
        }
    }
    match ob_shape(&notation) {
        Some(shape) => (ObSend { shape, ..send }, true),
        None => (send, false),
    }
}

// ---- thunks for native implementations ----

const OB_IMP_PER_PAGE: usize = 128;
const OB_IMP_PAGES: usize = 64;
const OB_IMP_MAX: usize = OB_IMP_PER_PAGE * OB_IMP_PAGES;
const OB_IMP_STRIDE: u64 = 16;
const OB_IMP_SLOT: usize = 0x800;

#[derive(Clone, Copy)]
struct ObImp {
    imp: usize,
    /// A leaked copy of the method's type encoding, null when none was given.
    types: *const c_char,
    stret: bool,
}

// SAFETY: the strings are leaked and never written again.
unsafe impl Send for ObImp {}

static OB_IMPS: Mutex<Vec<ObImp>> = Mutex::new(Vec::new());
static OB_IMP_PAGE: [AtomicU64; OB_IMP_PAGES] = [const { AtomicU64::new(0) }; OB_IMP_PAGES];
static OB_SEL_METHOD_FOR: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static OB_SEL_INSTANCE_METHOD_FOR: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());

fn ob_answers_imp(sel: *mut c_void) -> bool {
    let mut a = OB_SEL_METHOD_FOR.load(SeqCst);
    if a.is_null() {
        OB_SEL_INSTANCE_METHOD_FOR.store(ob_sel_register(c"instanceMethodForSelector:"), SeqCst);
        a = ob_sel_register(c"methodForSelector:");
        OB_SEL_METHOD_FOR.store(a, SeqCst);
    }
    sel == a || sel == OB_SEL_INSTANCE_METHOD_FOR.load(SeqCst)
}

/// # Safety
///
/// `types` null or a C string.
unsafe fn ob_types_stret(types: *const c_char) -> bool {
    // SAFETY: per the contract.
    let n = ob_notation(unsafe { opt_bytes(types) }, NOTATION_MAX);
    if types.is_null() || n.rc != OBJC_OK {
        return false;
    }
    ob_shape(&n.text).is_some_and(|s| s.sig.ret as u8 == b'{' && s.sig.ret_struct.size > OB_SMALL_STRUCT)
}

fn ob_imp_page(page: usize) -> u64 {
    let have = OB_IMP_PAGE[page].load(SeqCst);
    if have != 0 {
        return have;
    }
    let tramp = crate::vdylib::vdylib_trampoline(crate::vdylib::VDYLIB_TRAMP_NATIVE_IMP);
    let made = if tramp != 0 {
        crate::mem::ocerz_map_anywhere(GUEST_PAGE_SIZE, libc::PROT_READ | libc::PROT_WRITE)
    } else {
        0
    };
    if made == 0 {
        return 0;
    }
    // SAFETY: the page just mapped.
    let buf = unsafe { core::slice::from_raw_parts_mut(g2h(made).cast::<u8>(), GUEST_PAGE_SIZE as usize) };
    buf.fill(0xcc);
    for k in 0..OB_IMP_PER_PAGE {
        let t = &mut buf[k * OB_IMP_STRIDE as usize..][..12];
        let number = (page * OB_IMP_PER_PAGE + k) as u32;
        let rel = (OB_IMP_SLOT as i64 - (k as i64 * OB_IMP_STRIDE as i64 + 12)) as i32;
        // mov r10d, number; jmp [rip + rel]
        t[..2].copy_from_slice(&[0x41, 0xba]);
        t[2..6].copy_from_slice(&number.to_le_bytes());
        t[6..8].copy_from_slice(&[0xff, 0x25]);
        t[8..12].copy_from_slice(&rel.to_le_bytes());
    }
    buf[OB_IMP_SLOT..OB_IMP_SLOT + 8].copy_from_slice(&tramp.to_le_bytes());
    if crate::mem::protect(made, GUEST_PAGE_SIZE, libc::PROT_READ | libc::PROT_EXEC) != OK {
        crate::mem::unmap(made, GUEST_PAGE_SIZE);
        return 0;
    }
    OB_IMP_PAGE[page].store(made, SeqCst);
    made
}

/// Port of C `ocerz_objc_imp_for_guest` (src/objcbridge.c).
///
/// # Safety
///
/// `types` null or a C string.
pub unsafe fn objc_imp_for_guest(native_imp: *mut c_void, types: *const c_char) -> u64 {
    if native_imp.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let mut guest_fn = 0;
        if !crate::abi::abi_callback_sig(native_imp, &raw mut guest_fn).is_null() && guest_fn != 0 {
            return guest_fn;
        }
        let as_guest = h2g(native_imp);
        if crate::abi::abi_is_guest_code(as_guest) != 0 {
            return as_guest;
        }

        let mut answer = 0;
        {
            let keep = |t: *const c_char| -> *const c_char {
                if t.is_null() {
                    t
                } else {
                    CString::from(CStr::from_ptr(t)).into_raw()
                }
            };
            let mut imps = lock(&OB_IMPS);
            let mut k = imps
                .iter()
                .position(|e| e.imp == native_imp as usize)
                .unwrap_or(imps.len());
            if k == imps.len() && k < OB_IMP_MAX {
                imps.push(ObImp {
                    imp: native_imp as usize,
                    types: keep(types),
                    stret: ob_types_stret(types),
                });
            }
            k = k.min(OB_IMP_MAX);
            if k < OB_IMP_MAX {
                if imps[k].types.is_null() && !types.is_null() {
                    imps[k].types = keep(types);
                    imps[k].stret = ob_types_stret(types);
                }
                let page = ob_imp_page(k / OB_IMP_PER_PAGE);
                if page != 0 {
                    answer = page + (k % OB_IMP_PER_PAGE) as u64 * OB_IMP_STRIDE;
                }
            }
        }
        if answer == 0 {
            stop!(
                "no thunk is left for native implementation {native_imp:p}: all {OB_IMP_MAX} are bound, or no guest \
                 page could be made for them"
            );
        }
        answer
    }
}

/// Port of C `ocerz_objc_imp_from_guest` (src/objcbridge.c).
///
/// # Safety
///
/// None beyond the call.
pub unsafe fn objc_imp_from_guest(guest_imp: u64) -> *mut c_void {
    if guest_imp == 0 {
        return core::ptr::null_mut();
    }
    for (p, page) in OB_IMP_PAGE.iter().enumerate() {
        let page = page.load(SeqCst);
        if page == 0 {
            break;
        }
        let off = guest_imp.wrapping_sub(page);
        if off >= OB_IMP_PER_PAGE as u64 * OB_IMP_STRIDE || off % OB_IMP_STRIDE != 0 {
            continue;
        }
        let k = p * OB_IMP_PER_PAGE + (off / OB_IMP_STRIDE) as usize;
        return lock(&OB_IMPS)
            .get(k)
            .map_or(core::ptr::null_mut(), |e| e.imp as *mut c_void);
    }
    core::ptr::null_mut()
}

// ---- the send ----

struct ObGuarded {
    cpu: *mut Cpu,
    sig: *const AbiSig,
    f: *const c_void,
    slots: *const u64,
    nslots: i32,
    what: *const c_char,
}

unsafe extern "C-unwind" fn ob_guarded_body(ctx: *mut c_void) {
    // SAFETY: the record ob_call_guarded made.
    unsafe {
        let g = &*ctx.cast::<ObGuarded>();
        ob_perform(g.cpu, &*g.sig, g.f, g.slots, g.nslots, false, &cs(g.what));
    }
}

/// Makes the native call, guarded when a native exception could be handed to the guest; `Err` carries the guest
/// address of the object caught.
///
/// # Safety
///
/// As [`ob_perform`].
unsafe fn ob_call_guarded(mut g: ObGuarded) -> Result<(), u64> {
    // SAFETY: per the contract.
    unsafe {
        if ob_eh().is_none() {
            ob_perform(g.cpu, &*g.sig, g.f, g.slots, g.nslots, false, &cs(g.what));
            return Ok(());
        }
        let mut raised = core::ptr::null_mut();
        if crate::objcguard::ocerz_objc_guarded(ob_guarded_body, (&raw mut g).cast(), &raw mut raised) != 0 {
            return Err(gptr(raised));
        }
    }
    Ok(())
}

/* +[NSBundle bundleWithIdentifier:] knows only the bundles host dyld loaded, so for a framework ocerz's loader mapped
it answers nil: D3DMetal looks its own bundle up that way to find the shader library it ships.  When the host finds
nothing, each image ocerz loaded from inside a .framework is asked, through that framework's Info.plist, whether it
carries the identifier. */
unsafe fn ob_guest_bundle(bundle_class: *mut c_void, wanted: *mut c_void) -> *mut c_void {
    if bundle_class.is_null() || wanted.is_null() {
        return core::ptr::null_mut();
    }
    // SAFETY: messages NSBundle and NSString define.
    unsafe {
        let send = ob_need(&OB_MSGSEND);
        let create = host!(OB_CF_CREATE, fn(*const c_void, *const c_char, u32) -> *mut c_void);
        let release = host!(OB_CF_RELEASE, fn(*mut c_void));
        let with_path = ob_sel_register(c"bundleWithPath:");
        let identifier = ob_sel_register(c"bundleIdentifier");
        let equal = ob_sel_register(c"isEqualToString:");
        for k in 0..crate::dyld::dyld_image_count() {
            let mut name = 0;
            if crate::dyld::dyld_image_at(k, core::ptr::null_mut(), core::ptr::null_mut(), &raw mut name) == 0
                || name == 0
            {
                continue;
            }
            let path = cstr_bytes(g2h(name).cast());
            let Some(fw) = path.windows(11).position(|w| w == b".framework/") else {
                continue;
            };
            let len = fw + b".framework".len();
            if path.starts_with(b"/System/") || len >= libc::PATH_MAX as usize {
                continue;
            }
            let Ok(root) = CString::new(&path[..len]) else { continue };
            let s = create(core::ptr::null(), root.as_ptr(), OB_UTF8);
            if s.is_null() {
                continue;
            }
            let bundle =
                cast_fn!(send, fn(*mut c_void, *mut c_void, *mut c_void) -> *mut c_void)(bundle_class, with_path, s);
            release(s);
            let bid = if bundle.is_null() {
                bundle
            } else {
                cast_fn!(send, fn(*mut c_void, *mut c_void) -> *mut c_void)(bundle, identifier)
            };
            if !bid.is_null()
                && cast_fn!(send, fn(*mut c_void, *mut c_void, *mut c_void) -> i8)(bid, equal, wanted) != 0
            {
                return bundle;
            }
        }
    }
    core::ptr::null_mut()
}

#[derive(Clone, Copy, PartialEq)]
enum ObKind {
    Plain,
    Super,
    Super2,
}

static OB_EXPORT: [[&CStr; 2]; 3] = [
    [c"_objc_msgSend", c"_objc_msgSend_stret"],
    [c"_objc_msgSendSuper", c"_objc_msgSendSuper_stret"],
    [c"_objc_msgSendSuper2", c"_objc_msgSendSuper2_stret"],
];

unsafe fn ob_nil(vm: *mut Vm, cpu: *mut Cpu, stret: bool, size: u64) -> i32 {
    // SAFETY: `cpu` at the send; the result buffer is the guest's.
    unsafe {
        let result = reg(cpu, RDI);
        if stret && size != 0 && result != 0 {
            core::ptr::write_bytes(g2h(result).cast::<u8>(), 0, size as usize);
        }
        (*cpu).gpr[RDX as usize] = 0;
        for x in &mut (&mut (*cpu).xmm.0)[..2] {
            x.lo = 0;
            x.hi = 0;
        }
        ob_answer(vm, cpu, if stret { result } else { 0 })
    }
}

extern "C" fn ob_block_class_address() -> *const c_void {
    unsafe extern "C" {
        static _NSConcreteStackBlock: [*mut c_void; 32];
    }
    // SAFETY: only the address is taken.
    (&raw const _NSConcreteStackBlock).cast()
}

/// `objc_msgSend` and its relatives, and a call of a native implementation's thunk (`imp`).
///
/// # Safety
///
/// `vm`, `cpu` at the call, `imp_types` null or a C string.
unsafe fn ob_send_via(
    vm: *mut Vm,
    cpu: *mut Cpu,
    kind: ObKind,
    stret: bool,
    imp: *mut c_void,
    imp_types: *const c_char,
) -> i32 {
    // SAFETY: the guest's send, by the runtime's rules.
    unsafe {
        let export = if imp.is_null() {
            OB_EXPORT[kind as usize][usize::from(stret)]
        } else {
            c"_(native IMP)"
        };
        let shown = || export.to_string_lossy();
        let first = reg(cpu, if stret { RSI } else { RDI });
        let sel = reg(cpu, if stret { RDX } else { RSI }) as *mut c_void;
        let host = match kind {
            ObKind::Plain => &OB_MSGSEND,
            ObKind::Super => &OB_MSGSEND_SUPER,
            ObKind::Super2 => &OB_MSGSEND_SUPER2,
        };
        let f = if imp.is_null() { ob_need(host) } else { imp };
        let recv: *mut c_void;
        let cls: *mut c_void;

        let outer = raise(OBJC_LIBOBJC, export.as_ptr(), core::ptr::null(), f);
        if kind == ObKind::Plain {
            recv = hptr(first);
            if !recv.is_null() {
                crate::objcclass::objcbridge_ensure_object(recv);
            }
            cls = if recv.is_null() { recv } else { ob_object_getclass(recv) };
        } else {
            if first == 0 {
                stop!("{} was handed a null struct objc_super", shown());
            }
            recv = hptr(ld(first, 8));
            let mut c: *mut c_void = hptr(ld(first + 8, 8));
            if !c.is_null() {
                crate::objcclass::objcbridge_ensure_class(c);
            }
            if kind == ObKind::Super2 && !c.is_null() {
                c = ob_superclass(c);
            }
            cls = c;
        }

        if recv.is_null() {
            let mut size = 0;
            if stret && !cls.is_null() {
                if let Some(send) = ob_method(cls, sel) {
                    if send.shape.sig.ret as u8 == b'{' {
                        size = u64::from(send.shape.sig.ret_struct.size);
                    }
                }
            }
            lower(&outer);
            return ob_nil(vm, cpu, stret, size);
        }
        if cls.is_null() {
            stop!("{}: a super send names no class to start its lookup at", shown());
        }

        if kind == ObKind::Plain
            && cls.cast_const() == ob_block_class_address()
            && crate::blocks::block_is_guest(first) != 0
        {
            let name = cstr_bytes(ob_sel_name(sel));
            if name == b"copy" || name == b"copyWithZone:" {
                let copy = crate::blocks::block_copy_guest(first);
                return ob_finish(vm, cpu, &outer, copy);
            }
        }

        // A method the guest implemented itself needs no crossing.  Jump to its x86 implementation with every
        // register as the guest set it, the return address still on the stack, as native objc_msg_send jumps to an
        // IMP.  Arguments native code could not take, x86 function pointers above all (Unity's
        // PLCrashSignalHandler), then reach guest code unchanged, and so does a method whose types do not cross at
        // all, whose native implementation is the dead one.
        let mut fast: *mut ObFast = core::ptr::null_mut();
        if imp.is_null() {
            let nimp = host!(OB_METHOD_IMP, fn(*mut c_void, *mut c_void) -> *mut c_void)(cls, sel);
            let mut gimp = 0;
            let generation = G_OB_GENERATION.load(SeqCst);
            let mut hit = false;
            if kind == ObKind::Plain && !nimp.is_null() && !ob_fast_off() {
                fast = ob_fast_slot(cls, sel);
                if (*fast).cls == cls && (*fast).sel == sel && (*fast).nimp == nimp && (*fast).generation == generation
                {
                    gimp = (*fast).gimp;
                    hit = true;
                } else {
                    (*fast).cls = core::ptr::null_mut();
                }
            }
            if !hit {
                if !nimp.is_null() && nimp == crate::objcclass::objcbridge_dead_imp() {
                    gimp = crate::objcclass::objcbridge_dead_guest_imp(cls, sel);
                    fast = core::ptr::null_mut();
                } else if !nimp.is_null() && (crate::abi::abi_callback_sig(nimp, &raw mut gimp).is_null() || gimp == 0)
                {
                    let g = h2g(nimp);
                    gimp = if crate::abi::abi_is_guest_code(g) != 0 { g } else { 0 };
                }
                if !fast.is_null() {
                    *fast = ObFast {
                        cls,
                        sel,
                        nimp,
                        generation,
                        gimp,
                        stret: -1,
                        ..OB_FAST_EMPTY
                    };
                }
            }
            if gimp != 0 {
                if kind != ObKind::Plain {
                    (*cpu).gpr[if stret { RSI } else { RDI } as usize] = h2g(recv);
                }
                lower(&outer);
                (*cpu).rip = gimp;
                return ob_settle(vm, cpu);
            }
        }

        if !fast.is_null() && (*fast).stret == i32::from(stret) && !ob_logging() {
            if let Some(known) = (*fast).send {
                let selname = (*fast).selname;
                lower(&outer);
                let outer = raise(OBJC_LIBOBJC, selname, known.shape.notation.as_ptr(), f);
                let g = ObGuarded {
                    cpu,
                    sig: &known.shape.sig,
                    f,
                    slots: core::ptr::null(),
                    nslots: 0,
                    what: selname,
                };
                let called = ob_call_guarded(g);
                lower(&outer);
                return match called {
                    Ok(()) => ob_settle(vm, cpu),
                    Err(raised) => ob_eh_throw(vm, cpu, raised, true),
                };
            }
        }

        let looked = ob_method(cls, sel);
        let mut scratch = false;
        let mut send = match looked {
            Some(e) => *e,
            None => {
                scratch = true;
                if !imp.is_null() && !imp_types.is_null() {
                    ob_describe(cls, sel, opt_bytes(imp_types), "implementation")
                } else {
                    ob_forwarded(recv, cls, sel, 0)
                }
            }
        };
        let mut replaced = false;
        if send.objects != 0 {
            let (typed, changed) = ob_object_blocks(recv, cls, sel, send, cpu);
            if changed {
                send = typed;
                replaced = true;
                scratch = false;
            }
        }

        let sig = &send.shape.sig;
        let memory = sig.ret as u8 == b'{' && sig.ret_struct.size > OB_SMALL_STRUCT;
        let notation = || send.shape.notation.to_string_lossy();
        if stret && !memory {
            refuse!(
                cls,
                sel,
                "was sent with {}, but its result under {} is not one System V returns in memory",
                &shown()[1..],
                notation()
            );
        }
        if !stret && memory {
            refuse!(
                cls,
                sel,
                "returns a structure System V returns in memory ({}), and the guest sent it with {}, which passes no \
                 result pointer",
                notation(),
                &shown()[1..]
            );
        }
        if send.fnptrs != 0 {
            ob_check_callables(cls, sel, &send, cpu, imp);
        }

        let selname = ob_sel_name(sel);
        lower(&outer);
        let outer = raise(OBJC_LIBOBJC, selname, send.shape.notation.as_ptr(), f);

        if ob_logging() {
            let (sign, name) = ob_who(cls);
            diag!(
                "ocerz: OBJCLOG[{}] {sign}[{name} {}] {}{}{}\n",
                libc::getpid(),
                cs(selname),
                notation(),
                if send.variadic.is_some() { " variadic" } else { "" },
                if scratch { " forwarded" } else { "" }
            );
        }

        let mut slots = [0u64; VARIADIC_MAX];
        let mut nslots = 0usize;
        let variadic = send.variadic;
        match variadic.map(|v| (v, v.kind as u32)) {
            Some((_, kind @ (VA_N | VA_OD))) => {
                if ob_named(sig, cpu, sig.nargs - 1, b'p') != 0 {
                    let mut va = AbiVaList::default();
                    if crate::abi::abi_va_start(sig, cpu, &mut va) != OK {
                        refuse!(
                            cls,
                            sel,
                            "cannot cross: the ABI engine cannot find its variadic arguments"
                        );
                    }
                    let step = if kind == VA_OD { 2 } else { 1 };
                    loop {
                        if nslots + step > VARIADIC_MAX {
                            refuse!(
                                cls,
                                sel,
                                "cannot cross: no nil among its first {VARIADIC_MAX} variadic arguments"
                            );
                        }
                        if kind == VA_OD {
                            // the location of the color before it
                            crate::abi::abi_va_arg(&mut va, cpu, b'd' as c_char, &mut slots[nslots]);
                            nslots += 1;
                        }
                        crate::abi::abi_va_arg(&mut va, cpu, b'p' as c_char, &mut slots[nslots]);
                        nslots += 1;
                        if slots[nslots - 1] == 0 {
                            break;
                        }
                    }
                }
            }
            Some((v, kind)) => {
                let fmt = ob_named(sig, cpu, v.arg, b'p');
                let (sign, name) = ob_who(cls);
                let what = format!("{sign}[{name} {}]", cs(selname));
                let dialect = v.dialect as u32;
                let text = if kind != VA_L && dialect == OBJC_FMT_TYPES {
                    opt_bytes(fmt as *const c_char).unwrap_or_default().to_vec()
                } else {
                    let mut obj = fmt as *mut c_void;
                    if v.attributed != 0 && !obj.is_null() {
                        obj = host!(OB_MSGSEND, fn(*mut c_void, *mut c_void) -> *mut c_void)(
                            obj,
                            ob_sel_register(c"string"),
                        );
                    }
                    ob_text(obj, &what)
                };
                if kind == VA_L {
                    static REGS: [u32; 6] = [RDI, RSI, RDX, RCX, R8, R9];
                    let list = ob_named(sig, cpu, v.va, b'p') as *const u8;
                    ob_gather_va_format(&what, &text, dialect, gptr(list), &mut slots);
                    (*cpu).gpr[REGS[v.va as usize] as usize] = h2g(slots.as_ptr().cast());
                } else {
                    nslots = ob_gather_format(&what, &text, dialect, sig, cpu, &mut slots) as usize;
                }
            }
            None => {}
        }

        let answers_imp = sig.ret as u8 == b'p' && sig.nargs == 3 && ob_answers_imp(sel);
        let name = cstr_bytes(selname);
        let bundle_lookup = kind == ObKind::Plain
            && sig.ret as u8 == b'p'
            && sig.nargs == 3
            && ob_is_meta(cls)
            && name == b"bundleWithIdentifier:";
        let bundle_id = if bundle_lookup {
            ob_named(sig, cpu, 2, b'p') as *const u8
        } else {
            core::ptr::null()
        };
        let asked = if answers_imp {
            ob_named(sig, cpu, 2, b'p') as *mut c_void
        } else {
            core::ptr::null_mut()
        };
        if let Some(entry) = looked {
            if !fast.is_null()
                && !(*fast).cls.is_null()
                && !replaced
                && variadic.is_none()
                && send.fnptrs == 0
                && !answers_imp
                && !bundle_lookup
                && !ob_logging()
            {
                (*fast).send = Some(entry);
                (*fast).selname = selname;
                (*fast).stret = stret.into();
                (*fast).plain = !stret && nslots == 0 && crate::abi::abi_register_only(sig) != 0;
            }
        }
        let g = ObGuarded {
            cpu,
            sig,
            f,
            slots: slots.as_ptr(),
            nslots: nslots as i32,
            what: selname,
        };
        if let Err(raised) = ob_call_guarded(g) {
            lower(&outer);
            return ob_eh_throw(vm, cpu, raised, true);
        }
        let rax = RAX as usize;
        if bundle_lookup && (*cpu).gpr[rax] == 0 && !bundle_id.is_null() {
            (*cpu).gpr[rax] = gptr(ob_guest_bundle(recv, g2h(bundle_id as u64)));
        }
        if answers_imp && (*cpu).gpr[rax] != 0 {
            let of = if sel == OB_SEL_INSTANCE_METHOD_FOR.load(SeqCst) {
                recv
            } else {
                cls
            };
            let m = if !asked.is_null() && !of.is_null() {
                ob_class_get_instance_method(of, asked)
            } else {
                core::ptr::null_mut()
            };
            let types = if m.is_null() {
                core::ptr::null()
            } else {
                ob_method_types(m)
            };
            (*cpu).gpr[rax] = objc_imp_for_guest(g2h((*cpu).gpr[rax]), types);
        }
        lower(&outer);
        ob_settle(vm, cpu)
    }
}

/// Under OCERZ_FPS, native mode also counts -[NSOpenGLContext flushBuffer].  The context is a native object there, so
/// its swap never reaches the guest's CGLFlushDrawable stub that the JIT watches.
fn ob_fps_note(sel: *mut c_void) {
    static FLUSH: LazyLock<usize> = LazyLock::new(|| {
        if getenv(c"OCERZ_FPS").is_some() {
            ob_sel_register(c"flushBuffer") as usize
        } else {
            0
        }
    });
    if *FLUSH != 0 && sel as usize == *FLUSH {
        crate::jit::G_FPS_FRAMES.fetch_add(1, Relaxed);
    }
}

/// # Safety
///
/// As a handler's.
unsafe fn ob_send(vm: *mut Vm, cpu: *mut Cpu, kind: ObKind, stret: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if !stret {
            ob_fps_note(reg(cpu, RSI) as *mut c_void);
        }
        ob_send_via(vm, cpu, kind, stret, core::ptr::null_mut(), core::ptr::null())
    }
}

/// The legacy fixup-message ABI (pre-10.7 SDKs; Akane's Unity build) passes a pointer to its __objc_msgrefs pair
/// { imp, sel } where the selector belongs.  fix_selrefs already made the pair's sel native, so a fixup send is the
/// plain send with the selector loaded from the pair.
///
/// # Safety
///
/// As a handler's.
unsafe fn ob_send_msgref(vm: *mut Vm, cpu: *mut Cpu, kind: ObKind, stret: bool) -> i32 {
    let r = if stret { RDX } else { RSI } as usize;
    // SAFETY: per the contract.
    unsafe {
        (*cpu).gpr[r] = ld((*cpu).gpr[r] + 8, 8);
        ob_send(vm, cpu, kind, stret)
    }
}

macro_rules! sends {
    ($($(#[$doc:meta])* $name:ident = $how:ident($kind:ident, $stret:literal);)+) => {$(
        $(#[$doc])*
        ///
        /// # Safety
        ///
        /// `vm`, `cpu` at the call.
        pub unsafe fn $name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            // SAFETY: per the contract.
            unsafe { $how(vm, cpu, ObKind::$kind, $stret) }
        }
    )+};
}

sends! {
    /// Port of C `ocerz_objc_msgSend`.
    objc_msg_send = ob_send(Plain, false);
    /// Port of C `ocerz_objc_msgSendSuper`.
    objc_msg_send_super = ob_send(Super, false);
    /// Port of C `ocerz_objc_msgSendSuper2`.
    objc_msg_send_super2 = ob_send(Super2, false);
    /// Port of C `ocerz_objc_msgSend_stret`.
    objc_msg_send_stret = ob_send(Plain, true);
    /// Port of C `ocerz_objc_msgSendSuper_stret`.
    objc_msg_send_super_stret = ob_send(Super, true);
    /// Port of C `ocerz_objc_msgSendSuper2_stret`.
    objc_msg_send_super2_stret = ob_send(Super2, true);
    /// Port of C `ocerz_objc_msgSend_fixup`.
    objc_msg_send_fixup = ob_send_msgref(Plain, false);
    /// Port of C `ocerz_objc_msgSend_stret_fixup`.
    objc_msg_send_stret_fixup = ob_send_msgref(Plain, true);
    /// Port of C `ocerz_objc_msgSendSuper2_fixup`.
    objc_msg_send_super2_fixup = ob_send_msgref(Super2, false);
    /// Port of C `ocerz_objc_msgSendSuper2_stret_fixup`.
    objc_msg_send_super2_stret_fixup = ob_send_msgref(Super2, true);
}

static G_OB_GUEST_PREPROCESSOR: AtomicU64 = AtomicU64::new(0);

/// Port of C `ocerz_objc_setExceptionPreprocessor` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_set_exception_preprocessor(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's arguments to the host function.
    unsafe {
        let wanted = reg(cpu, RDI);
        let f = ob_need(&OB_SET_PREPROCESSOR);
        let outer = raise(
            OBJC_LIBOBJC,
            c"_objc_setExceptionPreprocessor".as_ptr(),
            c"p(c{p(p)})".as_ptr(),
            f,
        );
        let mut native = 0;
        if wanted != 0
            && (crate::abi::abi_callback_convert(wanted, c"p(p)".as_ptr(), &raw mut native) != OK || native == 0)
        {
            stop!("objc_setExceptionPreprocessor could not bind preprocessor {wanted:#x}");
        }
        cast_fn!(f, fn(*mut c_void) -> *mut c_void)(hptr(native));
        let before = G_OB_GUEST_PREPROCESSOR.swap(wanted, SeqCst);
        ob_finish(vm, cpu, &outer, before)
    }
}

/// Port of C `ocerz_objc_imp_trap` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_imp_trap(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let k = reg(cpu, R10) as u32;
        let Some(e) = lock(&OB_IMPS).get(k as usize).copied() else {
            stop!("a thunk numbered {k} for a native implementation was called, and ocerz made no such thunk");
        };
        ob_send_via(vm, cpu, ObKind::Plain, e.stret, e.imp as *mut c_void, e.types)
    }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn ob_long_double_send(cpu: *mut Cpu, export: &str, what: &str) -> ! {
    // SAFETY: per the contract.
    unsafe {
        let recv: *mut c_void = hptr(reg(cpu, RDI));
        let sel = reg(cpu, RSI) as *mut c_void;
        let cls = if recv.is_null() { recv } else { ob_object_getclass(recv) };
        refuse!(
            cls,
            sel,
            "was sent with {export}, which x86-64 uses only for a {what} result, and that does not cross"
        )
    }
}

/// Port of C `ocerz_objc_msgSend_fpret` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_msg_send_fpret(_vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { ob_long_double_send(cpu, "objc_msgSend_fpret", "long double") }
}

/// Port of C `ocerz_objc_msgSend_fp2ret` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_msg_send_fp2ret(_vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { ob_long_double_send(cpu, "objc_msgSend_fp2ret", "long double _Complex") }
}

// ---- the printf and scanf families ----

/// A variadic C function crossed through its va_list form.
struct ObVeneer {
    sym: &'static CStr,
    vform: ObSym,
    named: &'static CStr,
    sig: &'static CStr,
    fmt: i32,
    dialect: u32,
}

macro_rules! veneers {
    ($($id:ident = $sym:literal, $lib:ident $vname:literal, $named:literal, $sig:literal, $fmt:literal, $dialect:ident;)+) => {
        $(static $id: ObVeneer = ObVeneer {
            sym: $sym,
            vform: ObSym::new($lib, $vname),
            named: $named,
            sig: $sig,
            fmt: $fmt,
            dialect: $dialect,
        };)+
    };
}

const D_C: u32 = OBJC_FMT_C;
const D_W: u32 = OBJC_FMT_WIDE;

veneers! {
    V_PRINTF = c"_printf", LIBSYSTEM c"vprintf", c"i(p)", c"i(pp)", 0, D_C;
    V_FPRINTF = c"_fprintf", LIBSYSTEM c"vfprintf", c"i(pp)", c"i(ppp)", 1, D_C;
    V_SPRINTF = c"_sprintf", LIBSYSTEM c"vsprintf", c"i(pp)", c"i(ppp)", 1, D_C;
    V_SNPRINTF = c"_snprintf", LIBSYSTEM c"vsnprintf", c"i(pLp)", c"i(pLpp)", 2, D_C;
    V_SNPRINTF_L = c"_snprintf_l", LIBSYSTEM c"vsnprintf_l", c"i(pLpp)", c"i(pLppp)", 3, D_C;
    V_ASPRINTF = c"_asprintf", LIBSYSTEM c"vasprintf", c"i(pp)", c"i(ppp)", 1, D_C;
    V_DPRINTF = c"_dprintf", LIBSYSTEM c"vdprintf", c"i(ip)", c"i(ipp)", 1, D_C;
    V_SYSLOG = c"_syslog", LIBSYSTEM c"vsyslog", c"v(ip)", c"v(ipp)", 1, D_C;
    V_ASL_LOG = c"_asl_log", LIBSYSTEM c"asl_vlog", c"i(ppip)", c"i(ppipp)", 3, D_C;
    V_WARN = c"_warn", LIBSYSTEM c"vwarn", c"v(p)", c"v(pp)", 0, D_C;
    V_WARNX = c"_warnx", LIBSYSTEM c"vwarnx", c"v(p)", c"v(pp)", 0, D_C;
    V_WARNC = c"_warnc", LIBSYSTEM c"vwarnc", c"v(ip)", c"v(ipp)", 1, D_C;
    V_ERR = c"_err", LIBSYSTEM c"verr", c"v(ip)", c"v(ipp)", 1, D_C;
    V_ERRX = c"_errx", LIBSYSTEM c"verrx", c"v(ip)", c"v(ipp)", 1, D_C;
    V_ERRC = c"_errc", LIBSYSTEM c"verrc", c"v(iip)", c"v(iipp)", 2, D_C;
    V_SWPRINTF = c"_swprintf", LIBSYSTEM c"vswprintf", c"i(pLp)", c"i(pLpp)", 2, D_W;
    V_WPRINTF = c"_wprintf", LIBSYSTEM c"vwprintf", c"i(p)", c"i(pp)", 0, D_W;
    V_FWPRINTF = c"_fwprintf", LIBSYSTEM c"vfwprintf", c"i(pp)", c"i(ppp)", 1, D_W;
    V_SPRINTF_CHK = c"___sprintf_chk", LIBSYSTEM c"__vsprintf_chk", c"i(piLp)", c"i(piLpp)", 3, D_C;
    V_SNPRINTF_CHK = c"___snprintf_chk", LIBSYSTEM c"__vsnprintf_chk", c"i(pLiLp)", c"i(pLiLpp)", 4, D_C;
    V_SSCANF = c"_sscanf", LIBSYSTEM c"vsscanf", c"i(pp)", c"i(ppp)", 1, D_C;
    V_SSCANF_L = c"_sscanf_l", LIBSYSTEM c"vsscanf_l", c"i(ppp)", c"i(pppp)", 2, D_C;
    V_ASPRINTF_L = c"_asprintf_l", LIBSYSTEM c"vasprintf_l", c"i(ppp)", c"i(pppp)", 2, D_C;
    V_SCANF = c"_scanf", LIBSYSTEM c"vscanf", c"i(p)", c"i(pp)", 0, D_C;
    V_FSCANF = c"_fscanf", LIBSYSTEM c"vfscanf", c"i(pp)", c"i(ppp)", 1, D_C;
    V_NSLOG = c"_NSLog", OBJC_FOUNDATION c"NSLogv", c"v(p)", c"v(pp)", 0, D_CF;
    V_CFSTRING_CREATE = c"_CFStringCreateWithFormat", CF c"CFStringCreateWithFormatAndArguments", c"p(ppp)",
        c"p(pppp)", 2, D_CF;
    V_CFSTRING_APPEND = c"_CFStringAppendFormat", CF c"CFStringAppendFormatAndArguments", c"v(ppp)", c"v(pppp)", 2,
        D_CF;
}

/// The veneer's parsed signature and host function.
fn ob_veneer_parts(vn: &ObVeneer, sym: &str) -> (AbiSig, *mut c_void) {
    let mut named = AbiSig::default();
    // SAFETY: a C string and a local.
    if unsafe { crate::abi::abi_parse(vn.named.as_ptr(), &raw mut named) } != OK {
        stop!(
            "{sym} is declared {}, which the ABI engine refuses",
            vn.named.to_string_lossy()
        );
    }
    (named, ob_need(&vn.vform))
}

/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn ob_veneer_call(vm: *mut Vm, cpu: *mut Cpu, vn: &ObVeneer, guest_va: bool, sym: &'static CStr) -> i32 {
    let shown = sym.to_string_lossy();
    let (named, vfn) = ob_veneer_parts(vn, &shown);
    // SAFETY: the guest's call, its format deciding what is gathered.
    unsafe {
        let outer = raise(vn.vform.lib, sym.as_ptr(), vn.sig.as_ptr(), vfn);
        let fmt = ob_named(&named, cpu, vn.fmt, b'p');
        let mut dialect = vn.dialect;
        let text = if dialect == OBJC_FMT_C {
            opt_bytes(fmt as *const c_char).unwrap_or_default().to_vec()
        } else if dialect == OBJC_FMT_WIDE {
            dialect = OBJC_FMT_C;
            ob_text_wide(fmt as *const i32)
        } else {
            ob_text(fmt as *const c_void, &shown)
        };

        let mut slots = [0u64; VARIADIC_MAX];
        let n = if guest_va {
            let address = ob_named(&named, cpu, named.nargs, b'p') as *const u8;
            ob_gather_va_format(&shown, &text, dialect, gptr(address), &mut slots)
        } else {
            ob_gather_format(&shown, &text, dialect, &named, cpu, &mut slots)
        };

        let err = ob_perform(cpu, &named, vfn, slots.as_ptr(), n, true, &shown);
        lower(&outer);
        *libc::__error() = err;
        ob_settle(vm, cpu)
    }
}

/// The pointers a scanf format stores through, and which of them are long doubles (`wide[k]`); with %n$ the pointers
/// are the arguments up to the highest position, which the host's scanf walks to by position as the guest's does.
fn ob_scan_count(what: &str, text: &[u8], wide: &mut [bool; VARIADIC_MAX]) -> usize {
    let mut n = 0usize;
    let mut top = 0usize;
    let mut mode = 0; // 1: sequential, 2: positional
    let refuse = |why: &str| -> ! {
        stop!(
            "{what} refuses the format \"{}\": {why}",
            String::from_utf8_lossy(&text[..text.len().min(200)])
        )
    };
    let mixed = "it mixes positional and sequential arguments";
    let mut i = 0;
    while i < text.len() {
        if text[i] != b'%' {
            i += 1;
            continue;
        }
        i += 1;
        if at(text, i) == b'%' {
            i += 1;
            continue;
        }
        if at(text, i) == 0 {
            refuse("it ends in a lone percent");
        }
        let mut position = 0usize;
        let d = i + digits(&text[i..]);
        if d > i && at(text, d) == b'$' {
            let v = atol(&text[i..]);
            if mode == 1 || v < 1 || v as u64 > OBJC_VARIADIC_MAX {
                refuse(if mode == 1 { mixed } else { "a position is out of range" });
            }
            position = v as usize;
            i = d + 1;
        }
        let mut suppress = false;
        if at(text, i) == b'*' {
            suppress = true;
            i += 1;
        }
        i += digits(text.get(i..).unwrap_or_default());
        let mut is_long = false;
        match (at(text, i), at(text, i + 1)) {
            (b'h', b'h') | (b'l', b'l') => i += 2,
            (b'h' | b'l' | b'j' | b'z' | b't', _) => i += 1,
            (b'L', _) => {
                is_long = true;
                i += 1;
            }
            _ => {}
        }
        let c = at(text, i);
        if c == 0 {
            refuse("it ends inside a conversion");
        }
        if c == b'[' {
            i += 1;
            if at(text, i) == b'^' {
                i += 1;
            }
            if at(text, i) == b']' {
                i += 1;
            }
            while at(text, i) != 0 && at(text, i) != b']' {
                i += 1;
            }
            if at(text, i) != b']' {
                refuse("it ends inside a scanset");
            }
            if !suppress && position == 0 && mode == 2 {
                refuse(mixed);
            }
            if !suppress && position != 0 {
                mode = 2;
                top = top.max(position);
            } else if !suppress {
                mode = 1;
                n += 1;
            }
            i += 1;
            continue;
        }
        if !b"diouxXfeEgGaAcspn".contains(&c) {
            refuse("it has an unsupported conversion");
        }
        if !suppress && position == 0 && mode == 2 {
            refuse(mixed);
        }
        if !suppress {
            let k = if position != 0 { position - 1 } else { n };
            if k < VARIADIC_MAX {
                wide[k] = is_long && b"fFeEgGaA".contains(&c);
            }
            if position != 0 {
                mode = 2;
                top = top.max(position);
            } else {
                mode = 1;
                n += 1;
            }
        }
        i += 1;
    }
    if mode == 2 {
        n = top;
    }
    if n > VARIADIC_MAX {
        refuse("it takes more arguments than cross");
    }
    n
}

/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn ob_scan_veneer_call(vm: *mut Vm, cpu: *mut Cpu, vn: &ObVeneer, guest_va: bool, sym: &'static CStr) -> i32 {
    let shown = sym.to_string_lossy();
    let (named, vfn) = ob_veneer_parts(vn, &shown);
    // SAFETY: the guest's call, its format deciding what is stored through.
    unsafe {
        let outer = raise(vn.vform.lib, sym.as_ptr(), vn.sig.as_ptr(), vfn);
        let fmt = ob_named(&named, cpu, vn.fmt, b'p');
        let text = opt_bytes(fmt as *const c_char).unwrap_or_default().to_vec();
        let mut wide = [false; VARIADIC_MAX];
        let n = ob_scan_count(&shown, &text, &mut wide);

        let mut slots = [0u64; VARIADIC_MAX];
        if guest_va {
            let address = ob_named(&named, cpu, named.nargs, b'p') as *const u8;
            if n > 0 {
                if address.is_null() {
                    stop!("{shown}: null guest va_list");
                }
                let address = address as u64;
                let mut gp = ld(address, 4) as u32;
                let mut overflow = ld(address + 8, 8);
                let saved = ld(address + 16, 8);
                if gp > 48 || gp & 7 != 0 {
                    stop!("{shown}: invalid guest va_list offsets (gp={gp})");
                }
                for slot in &mut slots[..n] {
                    let from = if gp < 48 {
                        if saved == 0 {
                            stop!("{shown}: null guest va_list register save area");
                        }
                        gp += 8;
                        saved + u64::from(gp - 8)
                    } else {
                        if overflow == 0 {
                            stop!("{shown}: null guest va_list overflow area");
                        }
                        overflow += 8;
                        overflow - 8
                    };
                    *slot = hptr::<u8>(ld(from, 8)) as u64;
                }
            }
        } else {
            let mut va = ob_va_after(&named, cpu, &shown);
            for slot in &mut slots[..n] {
                crate::abi::abi_va_arg(&mut va, cpu, b'p' as c_char, slot);
            }
        }

        // a long double the host stores is a double: it goes to a double of ours, marked with a signalling NaN no
        // conversion produces, and is widened into the guest's 80 bits if the host stored one
        const UNSET: u64 = 0x7ff0_dead_beef_0001;
        let mut temps = [UNSET; VARIADIC_MAX];
        let mut dest = [0u64; VARIADIC_MAX];
        for k in 0..n {
            if wide[k] {
                dest[k] = slots[k];
                slots[k] = (&raw mut temps[k]) as u64;
            }
        }
        let err = ob_perform(cpu, &named, vfn, slots.as_ptr(), n as i32, true, &shown);
        for k in 0..n {
            let stored = core::ptr::read_volatile(&temps[k]);
            if wide[k] && stored != UNSET && dest[k] != 0 {
                let bytes = ob_double_to_f80(f64::from_bits(stored));
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), dest[k] as *mut u8, bytes.len());
            }
        }
        lower(&outer);
        *libc::__error() = err;
        ob_settle(vm, cpu)
    }
}

macro_rules! formats {
    ($how:ident, $va:literal: $($name:ident = $vn:ident $(as $sym:literal)?;)+) => {$(
        /// The handler of one of the printf or scanf family.
        ///
        /// # Safety
        ///
        /// `vm`, `cpu` at the call.
        pub unsafe fn $name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            let sym = $vn.sym;
            $(let sym = $sym;)?
            // SAFETY: per the contract.
            unsafe { $how(vm, cpu, &$vn, $va, sym) }
        }
    )+};
}

formats! { ob_veneer_call, false:
    fmt_printf = V_PRINTF; fmt_fprintf = V_FPRINTF; fmt_sprintf = V_SPRINTF; fmt_snprintf = V_SNPRINTF;
    fmt_snprintf_l = V_SNPRINTF_L; fmt_asprintf = V_ASPRINTF; fmt_asprintf_l = V_ASPRINTF_L; fmt_dprintf = V_DPRINTF;
    fmt_syslog = V_SYSLOG; fmt_asl_log = V_ASL_LOG; fmt_warn = V_WARN; fmt_warnx = V_WARNX; fmt_warnc = V_WARNC;
    fmt_err = V_ERR; fmt_errx = V_ERRX; fmt_errc = V_ERRC; fmt_swprintf = V_SWPRINTF; fmt_wprintf = V_WPRINTF;
    fmt_fwprintf = V_FWPRINTF; fmt_sprintf_chk = V_SPRINTF_CHK; fmt_snprintf_chk = V_SNPRINTF_CHK;
    fmt_nslog = V_NSLOG; fmt_cfstring_create_with_format = V_CFSTRING_CREATE;
    fmt_cfstring_append_format = V_CFSTRING_APPEND;
}

formats! { ob_veneer_call, true:
    fmt_vprintf = V_PRINTF as c"_vprintf"; fmt_vfprintf = V_FPRINTF as c"_vfprintf";
    fmt_vsprintf = V_SPRINTF as c"_vsprintf"; fmt_vsnprintf = V_SNPRINTF as c"_vsnprintf";
    fmt_vsnprintf_l = V_SNPRINTF_L as c"_vsnprintf_l"; fmt_vasprintf = V_ASPRINTF as c"_vasprintf";
    fmt_vasprintf_l = V_ASPRINTF_L as c"_vasprintf_l"; fmt_vdprintf = V_DPRINTF as c"_vdprintf";
    fmt_vsyslog = V_SYSLOG as c"_vsyslog"; fmt_asl_vlog = V_ASL_LOG as c"_asl_vlog"; fmt_vwarn = V_WARN as c"_vwarn";
    fmt_vwarnx = V_WARNX as c"_vwarnx"; fmt_vwarnc = V_WARNC as c"_vwarnc"; fmt_verr = V_ERR as c"_verr";
    fmt_verrx = V_ERRX as c"_verrx"; fmt_verrc = V_ERRC as c"_verrc"; fmt_vswprintf = V_SWPRINTF as c"_vswprintf";
    fmt_vwprintf = V_WPRINTF as c"_vwprintf"; fmt_vfwprintf = V_FWPRINTF as c"_vfwprintf";
    fmt_nslogv = V_NSLOG as c"_NSLogv"; fmt_vsprintf_chk = V_SPRINTF_CHK as c"___vsprintf_chk";
    fmt_vsnprintf_chk = V_SNPRINTF_CHK as c"___vsnprintf_chk";
    fmt_cfstring_create_with_format_and_arguments = V_CFSTRING_CREATE as c"_CFStringCreateWithFormatAndArguments";
    fmt_cfstring_append_format_and_arguments = V_CFSTRING_APPEND as c"_CFStringAppendFormatAndArguments";
}

formats! { ob_scan_veneer_call, false:
    fmt_sscanf = V_SSCANF; fmt_sscanf_l = V_SSCANF_L; fmt_scanf = V_SCANF; fmt_fscanf = V_FSCANF;
}

formats! { ob_scan_veneer_call, true:
    fmt_vsscanf = V_SSCANF as c"_vsscanf"; fmt_vsscanf_l = V_SSCANF_L as c"_vsscanf_l";
    fmt_vscanf = V_SCANF as c"_vscanf"; fmt_vfscanf = V_FSCANF as c"_vfscanf";
}

// ---- uncaught exceptions ----

static G_OB_NATIVE_PREV: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static G_OB_GUEST_HANDLER: AtomicU64 = AtomicU64::new(0);
static G_OB_GUEST_HANDLER_NATIVE: AtomicPtr<c_void> = AtomicPtr::new(core::ptr::null_mut());
static G_OB_UNCAUGHT_ONCE: Once = Once::new();

/// What `exc` answers to `selname`, as text of fewer than `len` bytes.
///
/// # Safety
///
/// `exc` an object.
unsafe fn ob_exception_text(exc: *mut c_void, selname: &CStr, len: usize) -> String {
    // SAFETY: messages the object answers.
    unsafe {
        let sel = ob_sel_register(selname);
        let cls = ob_object_getclass(exc);
        let mut text = if !ob_responds(cls, sel) {
            format!("(a {})", cs(ob_class_name(cls))).into_bytes()
        } else {
            let s = host!(OB_MSGSEND, fn(*mut c_void, *mut c_void) -> *mut c_void)(exc, sel);
            if s.is_null() {
                b"(nil)".to_vec()
            } else {
                ob_text(s, "the uncaught exception handler")
            }
        };
        text.truncate(len - 1);
        String::from_utf8_lossy(&text).into_owned()
    }
}

unsafe extern "C" fn ob_uncaught(exc: *mut c_void) {
    // SAFETY: the runtime hands the handler the exception object.
    unsafe {
        let f = crate::bridge::bridge_in_flight().as_ref();
        let (name, reason) = if exc.is_null() {
            ("(nil)".to_string(), "(nil)".to_string())
        } else {
            (
                ob_exception_text(exc, c"name", 256),
                ob_exception_text(exc, c"reason", 1024),
            )
        };
        let during = f
            .filter(|f| !f.sym.is_null())
            .map_or("(no bridged call)".into(), |f| cs(f.sym));
        diag!("ocerz: bridge: uncaught Objective-C exception {name}: {reason} during {during}\n");
        libc::fflush(core::ptr::null_mut());

        let prev = G_OB_NATIVE_PREV.load(SeqCst);
        if !prev.is_null() {
            cast_fn!(prev, fn(*mut c_void))(exc);
        }
    }
}

/// Port of C `ocerz_objcbridge_install_uncaught` (src/objcbridge.c).
pub fn objcbridge_install_uncaught() {
    G_OB_UNCAUGHT_ONCE.call_once(|| {
        let set = ob_sym(&OB_SET_UNCAUGHT);
        if set.is_null() {
            crate::ocerz_log!("objc: the host libobjc has no objc_set_uncaught_exception_handler\n");
            return;
        }
        let ours = ob_uncaught as *mut c_void;
        // SAFETY: the runtime's function, taking a handler and answering the one it displaced.
        let prev = unsafe { cast_fn!(set, fn(*mut c_void) -> *mut c_void)(ours) };
        if prev != ours {
            G_OB_NATIVE_PREV.store(prev, SeqCst);
        }
    });
}

/// Port of C `ocerz_objc_setUncaughtExceptionHandler` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_set_uncaught_exception_handler(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's arguments to the host function.
    unsafe {
        let guest = reg(cpu, RDI);
        let set = ob_need(&OB_SET_UNCAUGHT);
        let mut native = 0;

        objcbridge_install_uncaught();
        if guest != 0
            && (crate::abi::abi_callback_convert(guest, c"v(p)".as_ptr(), &raw mut native) != OK || native == 0)
        {
            stop!("objc_setUncaughtExceptionHandler could not bind guest handler {guest:#x} to a callback");
        }

        let outer = raise(
            OBJC_LIBOBJC,
            c"_objc_setUncaughtExceptionHandler".as_ptr(),
            c"p(c{v(p)})".as_ptr(),
            set,
        );
        let handler = if guest != 0 {
            g2h(native)
        } else {
            ob_uncaught as *mut c_void
        };
        cast_fn!(set, fn(*mut c_void) -> *mut c_void)(handler);
        lower(&outer);

        G_OB_GUEST_HANDLER_NATIVE.store(hptr(if guest != 0 { native } else { 0 }), SeqCst);
        ob_answer(vm, cpu, G_OB_GUEST_HANDLER.swap(guest, SeqCst))
    }
}

// ---- exceptions thrown into the guest ----

const OB_GUEST_CXXABI: &CStr = c"/usr/lib/libc++abi.dylib";
const OB_EH_VTABLE_WORDS: usize = 10;
const OB_EH_OBJECT_BYTES: u64 = 32;
const OB_EH_NO_CLASS: u64 = 1;

/// The guest C++ runtime's entry points.
#[derive(Clone, Copy)]
struct ObEh {
    alloc: u64,
    throw_fn: u64,
    rethrow: u64,
    begin_catch: u64,
    end_catch: u64,
    terminate: u64,
    set_terminate: u64,
    personality: u64,
    current_type: u64,
}

static G_OB_EH: std::sync::OnceLock<ObEh> = std::sync::OnceLock::new();
static G_OB_EH_MISSED_AT: AtomicU32 = AtomicU32::new(!0);
static G_OB_EH_LOCK: Mutex<()> = Mutex::new(());
static G_OB_EH_VTABLE_PAGE: AtomicU64 = AtomicU64::new(0);
static G_OB_EH_PREV_TERMINATE: AtomicU64 = AtomicU64::new(0);
static G_OB_EH_TERMINATE_SET: AtomicBool = AtomicBool::new(false);

fn ob_eh() -> Option<ObEh> {
    if let Some(e) = G_OB_EH.get() {
        return Some(*e);
    }
    let generation = crate::dyld::dyld_generation();
    if G_OB_EH_MISSED_AT.load(SeqCst) == generation {
        return None;
    }
    const WANT: [&CStr; 9] = [
        c"___cxa_allocate_exception",
        c"___cxa_throw",
        c"___cxa_rethrow",
        c"___cxa_begin_catch",
        c"___cxa_end_catch",
        c"__ZSt9terminatev",
        c"__ZSt13set_terminatePFvvE",
        c"___gxx_personality_v0",
        c"___cxa_current_exception_type",
    ];
    let _held = lock(&G_OB_EH_LOCK);
    if G_OB_EH.get().is_none() {
        let mut a = [0u64; 9];
        let ok = WANT.iter().zip(&mut a).all(|(sym, a)| {
            let mut found = 0;
            // SAFETY: C strings and a local.
            *a = unsafe { crate::dyld::dyld_guest_export(OB_GUEST_CXXABI.as_ptr(), sym.as_ptr(), &raw mut found) };
            found != 0 && *a != 0
        });
        if ok {
            let [
                alloc,
                throw_fn,
                rethrow,
                begin_catch,
                end_catch,
                terminate,
                set_terminate,
                personality,
                current_type,
            ] = a;
            let _ = G_OB_EH.set(ObEh {
                alloc,
                throw_fn,
                rethrow,
                begin_catch,
                end_catch,
                terminate,
                set_terminate,
                personality,
                current_type,
            });
        } else {
            G_OB_EH_MISSED_AT.store(generation, SeqCst);
        }
    }
    G_OB_EH.get().copied()
}

/// # Safety
///
/// `slot` writable for `size` bytes.
unsafe fn ob_eh_vtable_words(slot: *mut u8, size: u32) {
    use crate::vdylib::{VDYLIB_TRAMP_OBJC_EH_DO_CATCH, VDYLIB_TRAMP_OBJC_EH_FALSE, vdylib_trampoline};
    let no = vdylib_trampoline(VDYLIB_TRAMP_OBJC_EH_FALSE);
    let do_catch = vdylib_trampoline(VDYLIB_TRAMP_OBJC_EH_DO_CATCH);
    let words: [u64; OB_EH_VTABLE_WORDS] = [0, 0, no, no, no, no, do_catch, no, no, no];
    // SAFETY: per the contract.
    unsafe {
        core::ptr::write_bytes(slot, 0, size as usize);
        let n = (size as usize).min(core::mem::size_of_val(&words));
        core::ptr::copy_nonoverlapping(words.as_ptr().cast::<u8>(), slot, n);
    }
}

fn ob_eh_vtable() -> u64 {
    let mut page = G_OB_EH_VTABLE_PAGE.load(SeqCst);
    if page != 0 {
        return page;
    }
    {
        let _held = lock(&G_OB_EH_LOCK);
        page = G_OB_EH_VTABLE_PAGE.load(SeqCst);
        if page == 0 {
            let made = crate::mem::ocerz_map_anywhere(GUEST_PAGE_SIZE, libc::PROT_READ | libc::PROT_WRITE);
            if made != 0 {
                // SAFETY: the page just mapped.
                unsafe { ob_eh_vtable_words(g2h(made).cast(), (OB_EH_VTABLE_WORDS * 8) as u32) };
                if crate::mem::protect(made, GUEST_PAGE_SIZE, libc::PROT_READ) == OK {
                    page = made;
                } else {
                    crate::mem::unmap(made, GUEST_PAGE_SIZE);
                }
            }
            G_OB_EH_VTABLE_PAGE.store(page, SeqCst);
        }
    }
    if page == 0 {
        stop!("no guest page could be set up for the Objective-C exception type table");
    }
    page
}

/// Port of C `ocerz_objc_fill_ehtype_vtable` (src/objcbridge.c).
///
/// # Safety
///
/// `slot` the guest address of `size` writable bytes.
pub unsafe fn objc_fill_ehtype_vtable(
    slot: u64,
    size: u32,
    _install_name: *const c_char,
    _export_name: *const c_char,
    _host_sym: VdylibHostSym,
) {
    // SAFETY: per the contract.
    unsafe { ob_eh_vtable_words(g2h(slot).cast(), size) };
}

/// Port of C `ocerz_objc_fill_ehtype` (src/objcbridge.c).
///
/// # Safety
///
/// `slot` the guest address of `size` writable bytes, the names C strings that stay.
pub unsafe fn objc_fill_ehtype(
    slot: u64,
    size: u32,
    install_name: *const c_char,
    export_name: *const c_char,
    host_sym: VdylibHostSym,
) {
    let mut words = [ob_eh_vtable() + 16, 0, 0];
    // SAFETY: per the contract.
    unsafe {
        if cstr_bytes(export_name) == b"_OBJC_EHTYPE_id" {
            words[1] = h2g(c"id".as_ptr().cast());
        } else {
            let host: *const *const c_void = host_sym.map_or(core::ptr::null(), |h| {
                h(install_name, export_name.add(1)).cast_const().cast()
            });
            if !host.is_null() && !(*host.add(2)).is_null() {
                words[1] = gptr(*host.add(1));
                words[2] = h2g(*host.add(2));
            } else {
                crate::ocerz_log!(
                    "objc: {} has no {} on this host, so a @catch naming it catches nothing\n",
                    cs(install_name),
                    cs(export_name)
                );
                words[1] = h2g(export_name.add(b"_OBJC_EHTYPE_$_".len()).cast());
                words[2] = OB_EH_NO_CLASS;
            }
        }
        let n = (size as usize).min(core::mem::size_of_val(&words));
        core::ptr::copy_nonoverlapping(words.as_ptr().cast::<u8>(), g2h(slot).cast::<u8>(), n);
    }
}

fn ob_eh_absent(sym: &str) -> ! {
    stop!(
        "{} {sym} not implemented: Objective-C exceptions in native mode need the guest C++ runtime, which the guest \
         root does not hold (run make guest-cxx)",
        OBJC_LIBOBJC.to_string_lossy()
    )
}

/// # Safety
///
/// `vm` this thread's, `stack_top` free guest stack.
unsafe fn ob_eh_call(vm: *mut Vm, func: u64, args: &[u64], stack_top: u64) -> u64 {
    // SAFETY: per the contract.
    unsafe { crate::vm::vm_call(vm, func, args.as_ptr(), args.len() as i32, stack_top) }
}

/// # Safety
///
/// `cpu` at a call's entry.
unsafe fn ob_stack_top(cpu: *const Cpu) -> u64 {
    // SAFETY: per the contract.
    unsafe { (reg(cpu, RSP) - 256) & !0xf }
}

/// Throws the guest object `gobj` as the guest's C++ runtime would.
///
/// # Safety
///
/// `vm`, `cpu` at a call's entry.
unsafe fn ob_eh_throw(vm: *mut Vm, cpu: *mut Cpu, mut gobj: u64, owned: bool) -> i32 {
    use crate::vdylib::{VDYLIB_TRAMP_OBJC_EH_DESTROY, VDYLIB_TRAMP_OBJC_EH_TERMINATE, vdylib_trampoline};
    let Some(eh) = ob_eh() else {
        ob_eh_absent("_objc_exception_throw")
    };
    // SAFETY: per the contract.
    unsafe {
        let stack_top = ob_stack_top(cpu);
        if !G_OB_EH_TERMINATE_SET.swap(true, SeqCst) {
            let args = [vdylib_trampoline(VDYLIB_TRAMP_OBJC_EH_TERMINATE)];
            G_OB_EH_PREV_TERMINATE.store(ob_eh_call(vm, eh.set_terminate, &args, stack_top), SeqCst);
        }
        let pre = G_OB_GUEST_PREPROCESSOR.load(SeqCst);
        if pre != 0 && !owned {
            gobj = ob_eh_call(vm, pre, &[gobj], stack_top);
        }
        let obj: *mut c_void = hptr(gobj);
        if !obj.is_null() && !owned {
            host!(OB_RETAIN, fn(*mut c_void) -> *mut c_void)(obj);
        }
        let exc = ob_eh_call(vm, eh.alloc, &[OB_EH_OBJECT_BYTES], stack_top);
        let cls = if obj.is_null() { obj } else { ob_object_getclass(obj) };
        ocerz_st(exc, 8, gobj);
        ocerz_st(exc + 8, 8, ob_eh_vtable() + 16);
        ocerz_st(
            exc + 16,
            8,
            h2g(if cls.is_null() {
                c"nil".as_ptr()
            } else {
                ob_class_name(cls)
            }
            .cast()),
        );
        ocerz_st(exc + 24, 8, gptr(cls));
        (*cpu).gpr[RDI as usize] = exc;
        (*cpu).gpr[RSI as usize] = exc + 8;
        (*cpu).gpr[RDX as usize] = vdylib_trampoline(VDYLIB_TRAMP_OBJC_EH_DESTROY);
        (*cpu).rip = eh.throw_fn;
        ob_settle(vm, cpu)
    }
}

/// Port of C `ocerz_objc_exception_throw` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_exception_throw(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { ob_eh_throw(vm, cpu, reg(cpu, RDI), false) }
}

macro_rules! eh_jumps {
    ($($name:ident = $field:ident, $sym:literal;)+) => {$(
        /// A call the guest's C++ runtime answers in the caller's frame.
        ///
        /// # Safety
        ///
        /// `vm`, `cpu` at the call.
        pub unsafe fn $name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            let Some(eh) = ob_eh() else { ob_eh_absent($sym) };
            // SAFETY: per the contract.
            unsafe {
                (*cpu).rip = eh.$field;
                ob_settle(vm, cpu)
            }
        }
    )+};
}

eh_jumps! {
    objc_exception_rethrow = rethrow, "_objc_exception_rethrow";
    objc_begin_catch = begin_catch, "_objc_begin_catch";
    objc_end_catch = end_catch, "_objc_end_catch";
    objc_terminate = terminate, "_objc_terminate";
    objc_personality_v0 = personality, "___objc_personality_v0";
}

/// Port of C `ocerz_objc_eh_false` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_eh_false(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { ob_answer(vm, cpu, 0) }
}

/// Port of C `ocerz_objc_eh_do_catch` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_eh_do_catch(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the personality routine's type objects.
    unsafe {
        let (catch_ti, throw_ti, objp) = (reg(cpu, RDI), reg(cpu, RSI), reg(cpu, RDX));
        let mut caught = false;
        if throw_ti != 0 && objp != 0 && ld(throw_ti, 8) == ob_eh_vtable() + 16 {
            let thrown = ld(objp, 8);
            let gobj = if thrown != 0 { ld(thrown, 8) } else { 0 };
            let want = if catch_ti != 0 { ld(catch_ti + 16, 8) } else { 0 };
            if want == 0 {
                caught = true;
            } else if want != OB_EH_NO_CLASS && gobj != 0 {
                let wanted: *mut c_void = g2h(want);
                let mut c = ob_object_getclass(g2h(gobj));
                while !c.is_null() && !caught {
                    caught = c == wanted;
                    c = ob_superclass(c);
                }
            }
            if caught {
                ocerz_st(objp, 8, gobj);
            }
        }
        ob_answer(vm, cpu, caught.into())
    }
}

/// Port of C `ocerz_objc_eh_destroy` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_eh_destroy(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the exception object the throw built.
    unsafe {
        let thrown = reg(cpu, RDI);
        let gobj = if thrown != 0 { ld(thrown, 8) } else { 0 };
        if gobj != 0 {
            host!(OB_RELEASE, fn(*mut c_void))(g2h(gobj));
        }
        ob_answer(vm, cpu, 0)
    }
}

/// Port of C `ocerz_objc_eh_terminate` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_eh_terminate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest runtime's terminate handler.
    unsafe {
        let stack_top = ob_stack_top(cpu);
        let ti = ob_eh().map_or(0, |eh| ob_eh_call(vm, eh.current_type, &[], stack_top));
        if ti != 0 && ld(ti, 8) == ob_eh_vtable() + 16 {
            let obj: *mut c_void = hptr(ld(ti - 8, 8));
            let handler = G_OB_GUEST_HANDLER_NATIVE.load(SeqCst);
            if handler.is_null() {
                ob_uncaught(obj);
            } else {
                cast_fn!(handler, fn(*mut c_void))(obj);
            }
            let kind = if obj.is_null() {
                "nil".into()
            } else {
                cs(ob_class_name(ob_object_getclass(obj)))
            };
            diag!("libc++abi: terminating due to uncaught exception of type {kind}\n");
            libc::fflush(core::ptr::null_mut());
            libc::abort();
        }
        let prev = G_OB_EH_PREV_TERMINATE.load(SeqCst);
        if prev == 0 {
            libc::abort();
        }
        (*cpu).rip = prev;
        ob_settle(vm, cpu)
    }
}

// ---- the exception guard (src/asm/objcguard.s) ----

thread_local! {
    static G_OB_GUARD_PASSING: Cell<*mut c_void> = const { Cell::new(core::ptr::null_mut()) };
}

const URC_HANDLER_FOUND: i32 = 6;
const URC_INSTALL_CONTEXT: i32 = 7;
const URC_CONTINUE_UNWIND: i32 = 8;
const UA_SEARCH_PHASE: i32 = 1;
const UA_HANDLER_FRAME: i32 = 4;
const UA_FORCE_UNWIND: i32 = 8;

unsafe extern "C" {
    fn _Unwind_SetGR(context: *mut c_void, index: i32, value: usize);
    fn _Unwind_SetIP(context: *mut c_void, value: usize);
}

/// The personality of `ocerz_objc_guarded`'s frame.
///
/// # Safety
///
/// Called by the unwinder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn ocerz_objc_guard_personality(
    version: i32,
    actions: i32,
    _exception_class: u64,
    ue: *mut c_void,
    context: *mut c_void,
) -> i32 {
    if version != 1 || actions & UA_FORCE_UNWIND != 0 || ue == G_OB_GUARD_PASSING.get() {
        return URC_CONTINUE_UNWIND;
    }
    if actions & UA_SEARCH_PHASE != 0 {
        return URC_HANDLER_FOUND;
    }
    if actions & UA_HANDLER_FRAME == 0 {
        return URC_CONTINUE_UNWIND;
    }
    // SAFETY: the unwinder's context for the guard's frame.
    unsafe {
        _Unwind_SetGR(context, 0, ue as usize);
        _Unwind_SetIP(context, crate::objcguard::ocerz_objc_guard_pad);
    }
    URC_INSTALL_CONTEXT
}

fn ob_cxxabi(name: &CStr) -> *mut c_void {
    // SAFETY: a C string.
    let a = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    if a.is_null() {
        stop!(
            "the native C++ runtime has no {}, which catching a native exception needs",
            name.to_string_lossy()
        );
    }
    a
}

/// The guard's landing pad: takes an Objective-C exception's object, rethrows any other.
///
/// # Safety
///
/// Called by `ocerz_objc_guarded` with the unwinder's exception.
#[unsafe(no_mangle)]
pub unsafe extern "C-unwind" fn ocerz_objc_guard_landed(ue: *mut c_void, caught: *mut *mut c_void) -> i32 {
    /// sizeof(struct _Unwind_Exception); the thrown object follows it.
    const UNWIND_EXCEPTION_BYTES: usize = 32;
    // SAFETY: the C++ runtime's catch calls, as a catch clause makes them.
    unsafe {
        let begin: unsafe extern "C" fn(*mut c_void) -> *mut c_void =
            core::mem::transmute(ob_cxxabi(c"__cxa_begin_catch"));
        let end: unsafe extern "C" fn() = core::mem::transmute(ob_cxxabi(c"__cxa_end_catch"));
        let type_of: unsafe extern "C" fn() -> *const *const c_void =
            core::mem::transmute(ob_cxxabi(c"__cxa_current_exception_type"));
        let rethrow: unsafe extern "C-unwind" fn() = core::mem::transmute(ob_cxxabi(c"__cxa_rethrow"));
        let vtable = ob_need(&OB_EHTYPE_VTABLE).cast::<*const c_void>();
        begin(ue);
        let kind = type_of();
        if !kind.is_null() && *kind == vtable.add(2).cast() {
            let obj = *ue.cast::<u8>().add(UNWIND_EXCEPTION_BYTES).cast::<*mut c_void>();
            if !obj.is_null() {
                host!(OB_RETAIN, fn(*mut c_void) -> *mut c_void)(obj);
            }
            end();
            *caught = obj;
            return 1;
        }
        G_OB_GUARD_PASSING.set(ue);
        rethrow();
        libc::abort();
    }
}

// ---- NSDictionaryOfVariableBindings ----

struct ObVarBindings {
    f: *const c_void,
    call: *mut AbiCall,
    slots: *const u64,
    nslots: usize,
}

unsafe extern "C-unwind" fn ob_var_bindings_body(ctx: *mut c_void) {
    // SAFETY: the record the handler below made.
    unsafe {
        let b = &*ctx.cast::<ObVarBindings>();
        let call = &mut *b.call;
        crate::abicall::ocerz_abi_call_native(
            b.f,
            call.x.as_ptr(),
            call.v.as_ptr(),
            b.slots,
            8 * b.nslots as u64,
            core::ptr::null_mut(),
            call.rx.as_mut_ptr(),
            call.rv.as_mut_ptr(),
        );
    }
}

/// _NSDictionaryOfVariableBindings(keys, first, ...), which the NSDictionaryOfVariableBindings macro calls with one
/// value per comma-separated key and a nil after them.  Its variadic values go to the host on arm64's stack, one per
/// key after the first, up to and including the first nil, which is as far as the host reads: it raises when a key's
/// value is nil, and that exception is thrown on into the guest.
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_dictionary_of_variable_bindings(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's call.
    unsafe {
        let f = ob_need(&OB_DICT_BINDINGS);
        let mut named = AbiSig::default();
        let mut call = AbiCall::default();
        let mut va = AbiVaList::default();
        if crate::abi::abi_parse(c"p(pp)".as_ptr(), &raw mut named) != OK
            || crate::abi::abi_read_guest(&named, cpu, &mut call) != OK
            || crate::abi::abi_va_start(&named, cpu, &mut va) != OK
        {
            stop!("_NSDictionaryOfVariableBindings could not read its arguments");
        }
        let keys = ob_text(call.x[0] as *const c_void, "_NSDictionaryOfVariableBindings");
        let nkeys = 1 + keys.iter().filter(|&&c| c == b',').count();
        let mut slots = [0u64; VARIADIC_MAX];
        let mut n = 0;
        let mut ended = call.x[1] == 0;
        while !ended && n + 1 < nkeys {
            if n == VARIADIC_MAX - 1 {
                stop!(
                    "_NSDictionaryOfVariableBindings names more than {} keys",
                    VARIADIC_MAX - 1
                );
            }
            let mut w = 0;
            crate::abi::abi_va_arg(&mut va, cpu, b'p' as c_char, &mut w);
            slots[n] = hptr::<u8>(w) as u64;
            n += 1;
            ended = w == 0;
        }
        slots[n] = 0;
        n += 1;
        let outer = raise(
            OBJC_FOUNDATION,
            c"__NSDictionaryOfVariableBindings".as_ptr(),
            c"p(pp)".as_ptr(),
            f,
        );
        let mut b = ObVarBindings {
            f,
            call: &raw mut call,
            slots: slots.as_ptr(),
            nslots: n,
        };
        let ctx = (&raw mut b).cast::<c_void>();
        if ob_eh().is_some() {
            let mut raised = core::ptr::null_mut();
            if crate::objcguard::ocerz_objc_guarded(ob_var_bindings_body, ctx, &raw mut raised) != 0 {
                lower(&outer);
                return ob_eh_throw(vm, cpu, gptr(raised), true);
            }
        } else {
            ob_var_bindings_body(ctx);
        }
        lower(&outer);
        crate::abi::abi_write_result(&named, cpu, &call);
        ob_settle(vm, cpu)
    }
}

// ---- implementations made from blocks ----
//
// imp_implementationWithBlock's implementation is guest code, as libobjc's own trampolines are: a stub that moves self
// over _cmd, puts the block in front of it and jumps to the block's invoke, or for a block that returns a structure in
// memory does the same one register further on.  Being guest code, the stub crosses class_addMethod and every other
// call that takes an implementation like any function the guest wrote.  The block is copied first, guest-side for a
// guest block.  A stub is never rewritten once written, since a translation of it may exist, so imp_removeBlock
// releases the block and leaves the bytes.

const OB_BLOCK_IMP_BYTES: usize = 32;
const OB_BLOCK_IMPS: usize = 4096;

struct ObBlockImps {
    page: u64,
    used: u64,
    /// (implementation, block)
    made: Vec<(u64, u64)>,
}

static OB_BLOCK_IMP: Mutex<ObBlockImps> = Mutex::new(ObBlockImps {
    page: 0,
    used: 0,
    made: Vec::new(),
});

/// Port of C `ocerz_objc_imp_implementationWithBlock` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_imp_implementation_with_block(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract; the stub goes on a page made here.
    unsafe {
        let given = reg(cpu, RDI);
        if given == 0 {
            stop!("imp_implementationWithBlock was given no block");
        }
        let block = crate::blocks::block_copy_guest(given);
        let invoke = ld(block + 16, 8);
        if crate::abi::abi_is_guest_code(invoke) == 0 {
            stop!(
                "imp_implementationWithBlock was given a native block ({given:#x}), whose invoke an x86 \
                 implementation cannot call"
            );
        }
        let stret = ld(block + 8, 4) & (1 << 29) != 0;
        let mut code = [0xccu8; OB_BLOCK_IMP_BYTES];
        // mov rsi/rdx, rdi/rsi; movabs rdi/rsi, block; jmp [that + 0x10]
        code[..5].copy_from_slice(if stret {
            &[0x48, 0x89, 0xf2, 0x48, 0xbe]
        } else {
            &[0x48, 0x89, 0xfe, 0x48, 0xbf]
        });
        code[5..13].copy_from_slice(&block.to_le_bytes());
        code[13..16].copy_from_slice(if stret {
            &[0xff, 0x66, 0x10]
        } else {
            &[0xff, 0x67, 0x10]
        });
        let imp;
        {
            let mut imps = lock(&OB_BLOCK_IMP);
            if imps.made.len() == OB_BLOCK_IMPS {
                stop!("imp_implementationWithBlock has made {OB_BLOCK_IMPS} implementations, as many as ocerz keeps");
            }
            if imps.page == 0 || imps.used + OB_BLOCK_IMP_BYTES as u64 > GUEST_PAGE_SIZE {
                imps.page = crate::mem::ocerz_map_anywhere(GUEST_PAGE_SIZE, libc::PROT_READ | libc::PROT_WRITE);
                if imps.page == 0 {
                    stop!("no guest page could be set up for an implementation made from a block");
                }
                core::ptr::write_bytes(g2h(imps.page).cast::<u8>(), 0xcc, GUEST_PAGE_SIZE as usize);
                imps.used = 0;
            } else if crate::mem::protect(imps.page, GUEST_PAGE_SIZE, libc::PROT_READ | libc::PROT_WRITE) != OK {
                stop!("the page of implementations made from blocks could not be made writable");
            }
            imp = imps.page + imps.used;
            core::ptr::copy_nonoverlapping(code.as_ptr(), g2h(imp).cast::<u8>(), code.len());
            imps.used += OB_BLOCK_IMP_BYTES as u64;
            if crate::mem::protect(imps.page, GUEST_PAGE_SIZE, libc::PROT_READ | libc::PROT_EXEC) != OK {
                stop!("the page of implementations made from blocks could not be made executable");
            }
            imps.made.push((imp, block));
        }
        ob_answer(vm, cpu, imp)
    }
}

/// Port of C `ocerz_objc_imp_getBlock` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_imp_get_block(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let imp = reg(cpu, RDI);
        let found = lock(&OB_BLOCK_IMP)
            .made
            .iter()
            .find(|m| imp != 0 && m.0 == imp)
            .map(|m| m.1);
        let mut block = found.unwrap_or(0);
        if found.is_none() && imp != 0 && crate::abi::abi_is_guest_code(imp) == 0 {
            block = gptr(host!(OB_IMP_GET_BLOCK, fn(*mut c_void) -> *mut c_void)(g2h(imp)));
        }
        ob_answer(vm, cpu, block)
    }
}

/// Port of C `ocerz_objc_imp_removeBlock` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_imp_remove_block(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let imp = reg(cpu, RDI);
        let found = lock(&OB_BLOCK_IMP)
            .made
            .iter_mut()
            .find(|m| imp != 0 && m.0 == imp)
            .map(|m| core::mem::replace(&mut m.1, 0));
        let mut removed = false;
        if let Some(block) = found {
            if block != 0 {
                host!(OB_BLOCK_RELEASE, fn(*mut c_void))(g2h(block));
            }
            removed = block != 0;
        } else if imp != 0 && crate::abi::abi_is_guest_code(imp) == 0 {
            removed = host!(OB_IMP_REMOVE_BLOCK, fn(*mut c_void) -> bool)(g2h(imp));
        }
        ob_answer(vm, cpu, removed.into())
    }
}

// ---- the runtime's lookups and hooks ----

/// NSGetUncaughtExceptionHandler answers the function NSSetUncaughtExceptionHandler installed: the guest's own when
/// the native one is ocerz's callback onto it, and otherwise a thunk the guest can call.
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_nsget_uncaught_exception_handler(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the host function takes nothing.
    unsafe {
        let handler = host!(OB_NS_UNCAUGHT, fn() -> *mut c_void)();
        let mut guest = 0;
        if !handler.is_null() && (crate::abi::abi_callback_sig(handler, &raw mut guest).is_null() || guest == 0) {
            guest =
                crate::bridge::bridge_native_thunk(handler, c"(uncaught exception handler)".as_ptr(), c"v(p)".as_ptr());
        }
        ob_answer(vm, cpu, guest)
    }
}

/// objc_read_class_pair and _objc_realizeClassFromSwift: the class is prepared first, then registered natively.
///
/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn ob_register_class(vm: *mut Vm, cpu: *mut Cpu, sym: &ObSym, export: &CStr, realize: bool) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (cls, second) = (reg(cpu, RDI), reg(cpu, RSI));
        let f = ob_need(sym);
        let known = cls == 0 || crate::objcclass::objcbridge_prepare_class(cls) != 0;
        let ro = if known {
            0
        } else {
            crate::objcclass::objcbridge_unrealized_ro(cls)
        };
        let outer = raise(OBJC_LIBOBJC, export.as_ptr(), c"p(pp)".as_ptr(), f);
        // the address the class was known at before is passed on only when it had been defined already
        let second = if realize && !known { 0 } else { second };
        let got = cast_fn!(f, fn(*mut c_void, *mut c_void) -> *mut c_void)(hptr(cls), hptr(second));
        ob_bump_generation();
        lower(&outer);
        if !got.is_null() && ro != 0 {
            crate::objcclass::objcbridge_note_twin(cls, ro);
        }
        ob_answer(vm, cpu, gptr(got))
    }
}

/// Port of C `ocerz_objc_realizeClassFromSwift` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_realize_class_from_swift(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { ob_register_class(vm, cpu, &OB_REALIZE_SWIFT, c"__objc_realizeClassFromSwift", true) }
}

/// Port of C `ocerz_objc_readClassPair` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_read_class_pair(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe { ob_register_class(vm, cpu, &OB_READ_PAIR, c"_objc_readClassPair", false) }
}

fn ob_class_is_hidden(name: &[u8]) -> bool {
    name == b"NSIndirectTaggedPointerString"
}

#[derive(Clone, Copy, PartialEq)]
enum ByName {
    Name,
    Required,
    NsString,
}

/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn ob_class_by_name(vm: *mut Vm, cpu: *mut Cpu, s: &ObSym, export: &CStr, kind: ByName) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let arg = reg(cpu, RDI);
        if kind != ByName::NsString && arg != 0 {
            let name = cstr_bytes(g2h(arg).cast());
            if ob_class_is_hidden(name) {
                if kind == ByName::Required {
                    stop!(
                        "{}(\"{}\"): the class is hidden from the guest, so it is missing, and a missing required \
                         class stops the process as libobjc stops it",
                        &export.to_string_lossy()[1..],
                        String::from_utf8_lossy(name)
                    );
                }
                return ob_answer(vm, cpu, 0);
            }
        }
        let f = ob_need(s);
        let outer = raise(s.lib, export.as_ptr(), c"p(p)".as_ptr(), f);
        let mut cls = cast_fn!(f, fn(*mut c_void) -> *mut c_void)(hptr(arg));
        lower(&outer);
        if !cls.is_null() && kind == ByName::NsString && ob_class_is_hidden(cstr_bytes(ob_class_name(cls))) {
            cls = core::ptr::null_mut();
        }
        let twin = if cls.is_null() {
            0
        } else {
            crate::objcclass::objcbridge_guest_twin(cls)
        };
        ob_answer(vm, cpu, if twin != 0 { twin } else { gptr(cls) })
    }
}

macro_rules! lookups {
    ($($name:ident = $sym:ident, $export:literal, $kind:ident;)+) => {$(
        /// A lookup of a class by name.
        ///
        /// # Safety
        ///
        /// `vm`, `cpu` at the call.
        pub unsafe fn $name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            // SAFETY: per the contract.
            unsafe { ob_class_by_name(vm, cpu, &$sym, $export, ByName::$kind) }
        }
    )+};
}

lookups! {
    objc_get_class = OB_GET_CLASS, c"_objc_getClass", Name;
    objc_look_up_class = OB_LOOKUP_CLASS, c"_objc_lookUpClass", Name;
    objc_get_required_class = OB_REQUIRED_CLASS, c"_objc_getRequiredClass", Required;
    objc_get_meta_class = OB_META_CLASS, c"_objc_getMetaClass", Name;
    objc_nsclass_from_string = OB_NS_CLASS_FROM_STRING, c"_NSClassFromString", NsString;
}

/// Port of C `ocerz_objc_class_setSuperclass` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_class_set_superclass(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's arguments to the host function.
    unsafe {
        let (cls, sup) = (reg(cpu, RDI), reg(cpu, RSI));
        let set = ob_need(&OB_SET_SUPERCLASS);
        let outer = raise(OBJC_LIBOBJC, c"_class_setSuperclass".as_ptr(), c"p(pp)".as_ptr(), set);
        let old = cast_fn!(set, fn(*mut c_void, *mut c_void) -> *mut c_void)(hptr(cls), hptr(sup));
        ob_bump_generation();
        lower(&outer);
        if ob_logging() {
            diag!(
                "ocerz: OBJCLOG[{}] class_setSuperclass {} -> {}\n",
                libc::getpid(),
                ob_who(hptr(cls)).1,
                ob_who(hptr(sup)).1
            );
        }
        ob_answer(vm, cpu, gptr(old))
    }
}

static G_OB_NO: LazyLock<u64> = LazyLock::new(|| {
    let page = crate::mem::ocerz_map_anywhere(GUEST_PAGE_SIZE, libc::PROT_READ | libc::PROT_WRITE);
    if page == 0 {
        return 0;
    }
    // SAFETY: the page just mapped.
    let buf = unsafe { core::slice::from_raw_parts_mut(g2h(page).cast::<u8>(), GUEST_PAGE_SIZE as usize) };
    buf.fill(0xcc);
    buf[..3].copy_from_slice(&[0x31, 0xc0, 0xc3]); // xor eax, eax; ret
    if crate::mem::protect(page, GUEST_PAGE_SIZE, libc::PROT_READ | libc::PROT_EXEC) == OK {
        page
    } else {
        0
    }
});

/// One of the runtime's hooks: a native wrapper stands in for whatever the guest sets.
struct ObHook {
    setter: &'static ObSym,
    export: &'static CStr,
    notation: &'static CStr,
    guest: AtomicPtr<c_void>,
    guest_fn: AtomicU64,
    prev: AtomicPtr<c_void>,
    installed: AtomicBool,
}

impl ObHook {
    const fn new(setter: &'static ObSym, export: &'static CStr, notation: &'static CStr) -> ObHook {
        ObHook {
            setter,
            export,
            notation,
            guest: AtomicPtr::new(core::ptr::null_mut()),
            guest_fn: AtomicU64::new(0),
            prev: AtomicPtr::new(core::ptr::null_mut()),
            installed: AtomicBool::new(false),
        }
    }
}

static G_OB_HOOK_LOCK: Mutex<()> = Mutex::new(());
static G_OB_GETCLASS: ObHook = ObHook::new(&OB_HOOK_GETCLASS, c"_objc_setHook_getClass", c"b(pp)");
static G_OB_IMAGENAME: ObHook = ObHook::new(&OB_HOOK_IMAGENAME, c"_objc_setHook_getImageName", c"b(pp)");
static G_OB_NAMER: ObHook = ObHook::new(&OB_HOOK_NAMER, c"_objc_setHook_lazyClassNamer", c"p(p)");

/// # Safety
///
/// `a` and `b` as the runtime hands them to the hook.
unsafe fn ob_hook2(h: &ObHook, a: *const c_void, b: *mut c_void) -> bool {
    // SAFETY: both functions have the hook's type.
    unsafe {
        let guest = h.guest.load(SeqCst);
        if !guest.is_null() && cast_fn!(guest, fn(*const c_void, *mut c_void) -> bool)(a, b) {
            return true;
        }
        let prev = h.prev.load(SeqCst);
        !prev.is_null() && cast_fn!(prev, fn(*const c_void, *mut c_void) -> bool)(a, b)
    }
}

unsafe extern "C" fn ob_getclass_hook(name: *const c_void, out: *mut c_void) -> bool {
    // SAFETY: the runtime's arguments.
    unsafe { ob_hook2(&G_OB_GETCLASS, name, out) }
}

unsafe extern "C" fn ob_imagename_hook(cls: *const c_void, out: *mut c_void) -> bool {
    // SAFETY: the runtime's arguments.
    unsafe { ob_hook2(&G_OB_IMAGENAME, cls, out) }
}

unsafe extern "C" fn ob_namer_hook(cls: *mut c_void) -> *const c_char {
    // SAFETY: both functions have the hook's type.
    unsafe {
        let guest = G_OB_NAMER.guest.load(SeqCst);
        let mut name = core::ptr::null();
        if !guest.is_null() {
            name = cast_fn!(guest, fn(*mut c_void) -> *const c_char)(cls);
        }
        let prev = G_OB_NAMER.prev.load(SeqCst);
        if name.is_null() && !prev.is_null() {
            name = cast_fn!(prev, fn(*mut c_void) -> *const c_char)(cls);
        }
        name
    }
}

/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn ob_set_hook(vm: *mut Vm, cpu: *mut Cpu, h: &ObHook, native_hook: *mut c_void) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let (guest, out_old) = (reg(cpu, RDI), reg(cpu, RSI));
        let set = ob_need(h.setter);
        let mut slot = 0;
        if guest != 0
            && (crate::abi::abi_callback_convert(guest, h.notation.as_ptr(), &raw mut slot) != OK || slot == 0)
        {
            stop!(
                "{} could not bind guest hook {guest:#x} to a callback",
                h.export.to_string_lossy()
            );
        }
        let chain;
        {
            let _held = lock(&G_OB_HOOK_LOCK);
            let before = h.guest_fn.load(Relaxed);
            chain = if before != 0 { before } else { *G_OB_NO };
            if !h.installed.load(Relaxed) {
                let outer = raise(OBJC_LIBOBJC, h.export.as_ptr(), core::ptr::null(), set);
                cast_fn!(set, fn(*mut c_void, *mut *mut c_void))(native_hook, h.prev.as_ptr());
                lower(&outer);
                h.installed.store(true, Relaxed);
            }
            h.guest.store(hptr(slot), SeqCst);
            h.guest_fn.store(guest, Relaxed);
        }
        if out_old != 0 {
            ocerz_st(out_old, 8, chain);
        }
        ob_answer(vm, cpu, 0)
    }
}

macro_rules! hooks {
    ($($name:ident = $hook:ident, $native:ident;)+) => {$(
        /// Sets one of the runtime's hooks.
        ///
        /// # Safety
        ///
        /// `vm`, `cpu` at the call.
        pub unsafe fn $name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            // SAFETY: per the contract.
            unsafe { ob_set_hook(vm, cpu, &$hook, $native as *mut c_void) }
        }
    )+};
}

hooks! {
    objc_set_hook_get_class = G_OB_GETCLASS, ob_getclass_hook;
    objc_set_hook_get_image_name = G_OB_IMAGENAME, ob_imagename_hook;
    objc_set_hook_lazy_class_namer = G_OB_NAMER, ob_namer_hook;
}

/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn ob_object_call(vm: *mut Vm, cpu: *mut Cpu, s: &ObSym, export: &CStr) -> i32 {
    // SAFETY: the guest's object to a runtime function of one argument.
    unsafe {
        let a = reg(cpu, RDI);
        let f = ob_need(s);
        if a != 0 {
            crate::objcclass::objcbridge_ensure_object(g2h(a));
        }
        let outer = raise(OBJC_LIBOBJC, export.as_ptr(), c"p(p)".as_ptr(), f);
        let r = cast_fn!(f, fn(*mut c_void) -> *mut c_void)(hptr(a));
        ob_finish(vm, cpu, &outer, gptr(r))
    }
}

macro_rules! object_calls {
    ($($name:ident = $sym:ident, $export:literal;)+) => {$(
        /// A runtime function that takes one object.
        ///
        /// # Safety
        ///
        /// `vm`, `cpu` at the call.
        pub unsafe fn $name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
            // SAFETY: per the contract.
            unsafe { ob_object_call(vm, cpu, &$sym, $export) }
        }
    )+};
}

object_calls! {
    objc_opt_self = OB_OPT_SELF, c"_objc_opt_self";
    objc_opt_class = OB_OPT_CLASS, c"_objc_opt_class";
    objc_alloc = OB_ALLOC, c"_objc_alloc";
    objc_alloc_init = OB_ALLOC_INIT, c"_objc_alloc_init";
    objc_alloc_with_zone = OB_ALLOC_WITH_ZONE, c"_objc_allocWithZone";
}

fn ob_guest_swift_release() -> u64 {
    static AT: AtomicU64 = AtomicU64::new(0);
    let mut a = AT.load(Acquire);
    if a == 0 {
        // SAFETY: C strings.
        a = unsafe {
            crate::dyld::dyld_native_image_export(
                c"/usr/lib/swift/libswiftCore.dylib".as_ptr(),
                c"_swift_release".as_ptr(),
            )
        };
        if a != 0 && crate::abi::abi_is_guest_code(a) != 0 {
            AT.store(a, Release);
        } else {
            a = 0;
        }
    }
    a
}

/// Port of C `ocerz_objc_release` (src/objcbridge.c).
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe fn objc_release(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's object to the runtime.
    unsafe {
        let a = reg(cpu, RDI);
        if a != 0 && crate::objcclass::objcbridge_guest_swift_object(g2h(a)) != 0 {
            let to = ob_guest_swift_release();
            if to != 0 {
                (*cpu).rip = to;
                return STEP_OK as i32;
            }
        }
        let f = ob_need(&OB_RELEASE);
        let outer = raise(OBJC_LIBOBJC, c"_objc_release".as_ptr(), c"v(p)".as_ptr(), f);
        cast_fn!(f, fn(*mut c_void))(hptr(a));
        ob_finish(vm, cpu, &outer, 0)
    }
}

/// Port of C `ocerz_objcbridge_fix_selrefs` (src/objcbridge.c).
///
/// # Safety
///
/// `mh` null or a mapped Mach-O image slid by `slide`.
pub unsafe fn objcbridge_fix_selrefs(mh: *const u8, slide: i64) -> i32 {
    const MH_MAGIC_64: u32 = 0xfeed_facf;
    const LC_SEGMENT_64: u32 = 0x19;
    const HEADER_BYTES: usize = 32;
    const SEGMENT_BYTES: usize = 72;
    const SECTION_BYTES: usize = 80;
    if mh.is_null() {
        return 0;
    }
    // SAFETY: the image's own header and load commands.
    unsafe {
        let u32_at = |p: *const u8| p.cast::<u32>().read_unaligned();
        let u64_at = |p: *const u8| p.cast::<u64>().read_unaligned();
        let name_at = |p: *const u8| core::slice::from_raw_parts(p, 16);
        let is = |field: &[u8], name: &[u8]| field.starts_with(name) && field.get(name.len()).is_none_or(|&c| c == 0);
        if u32_at(mh) != MH_MAGIC_64 {
            return 0;
        }

        let mut rewritten = 0;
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
                    let (stride, within) = if is(sectname, b"__objc_selrefs") {
                        (8, 0)
                    } else if is(sectname, b"__objc_msgrefs") {
                        (16, 8)
                    } else {
                        continue;
                    };
                    let base = u64_at(sc.add(32)).wrapping_add(slide as u64);
                    let bytes = u64_at(sc.add(40));
                    let mut off = 0;
                    while off + stride <= bytes {
                        let word = base + off + within;
                        off += stride;
                        let name = ld(word, 8);
                        if name == 0 {
                            continue;
                        }
                        let register = ob_sym(&OB_SEL_REGISTER);
                        if register.is_null() {
                            crate::ocerz_log!(
                                "objc: the host libobjc has no sel_registerName, so the selectors of the image at {:p} \
                                 stay the image's own\n",
                                mh
                            );
                            return -1;
                        }
                        let sel = cast_fn!(register, fn(*const c_char) -> *mut c_void)(g2h(name).cast());
                        let canon = h2g(sel);
                        if canon != name {
                            ocerz_st(word, 8, canon);
                            rewritten += 1;
                        }
                    }
                }
            }
            lc = lc.add(size as usize);
        }
        rewritten
    }
}

// ---- the send from translated code ----

const OB_FPCR_AH: u64 = 0x2;

struct ObFastCall {
    cpu: *mut Cpu,
    sig: *const AbiSig,
    imp: *const c_void,
}

unsafe extern "C-unwind" fn ob_fastcall_body(ctx: *mut c_void) {
    // SAFETY: the record objc_fastcall made.
    unsafe {
        let c = &*ctx.cast::<ObFastCall>();
        crate::abi::abi_perform_registers(c.sig, c.imp, c.cpu);
    }
}

/// objc_msg_send called from inside a translated block, the short way.  It repeats only a send `ob_send_via` already
/// decided on this thread: its fast entry names the receiver's class, the selector and the implementation libobjc
/// still answers for the two, no bridged change to any class's methods came since, and the method either is guest code
/// or passes everything in registers.  The receiver's class was made known to the host by that first send, so the guest
/// implementation is jumped to and the native one called straight, in the exception guard and under a bridge frame
/// naming the send as `ob_send_via`'s.  Anything else, a nil receiver among them, goes through `vdylib_fastcall`, whose
/// answer this gives.
///
/// # Safety
///
/// `vm`, `cpu` at the call.
pub unsafe extern "C" fn objc_fastcall(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let first = reg(cpu, RDI);
        let sel = reg(cpu, RSI) as *mut c_void;
        if first == 0 || (*cpu).bridge_depth.is_null() || ob_fast_off() {
            return crate::vdylib::vdylib_fastcall(vm, cpu);
        }
        let recv: *mut c_void = g2h(first);
        let cls = ob_object_getclass(recv);
        let fast = ob_fast_slot(cls, sel);
        if cls.is_null()
            || (*fast).cls != cls
            || (*fast).sel != sel
            || (*fast).generation != G_OB_GENERATION.load(SeqCst)
            || !((*fast).gimp != 0 || ((*fast).plain && (*fast).send.is_some()))
        {
            return crate::vdylib::vdylib_fastcall(vm, cpu);
        }
        let imp = host!(OB_METHOD_IMP, fn(*mut c_void, *mut c_void) -> *mut c_void)(cls, sel);
        if imp != (*fast).nimp {
            return crate::vdylib::vdylib_fastcall(vm, cpu);
        }

        let epoch = crate::jit::jit_retire_epoch();
        let rsp0 = reg(cpu, RSP);
        if (*cpu).cc_op != crate::flags::CC_NONE {
            crate::flags::ocerz_flags_materialize(cpu);
        }
        ob_fps_note(sel);
        if (*fast).gimp != 0 {
            (*cpu).rip = (*fast).gimp;
            ob_settle(vm, cpu);
            return STEP_OK as i32 + 1;
        }
        let Some(send) = (*fast).send else {
            return crate::vdylib::vdylib_fastcall(vm, cpu);
        };

        (*cpu).rip = crate::dyldapi::DYLDAPI_LO + crate::dyldapi::BRIDGE_OFF;
        let frame = (*cpu)
            .bridge_depth
            .cast::<u8>()
            .sub(core::mem::offset_of!(BridgeFrame, depth))
            .cast_mut()
            .cast::<BridgeFrame>();
        let outer = *frame;
        (*frame).lib = OBJC_LIBOBJC.as_ptr();
        (*frame).sym = (*fast).selname;
        (*frame).sig = send.shape.notation.as_ptr();
        (*frame).host_fn = imp;
        (*frame).depth = outer.depth + 1;
        if crate::cpu::AFP_CROSSING.load(Relaxed) != 0 {
            let fpcr: u64;
            core::arch::asm!("mrs {}, fpcr", out(reg) fpcr, options(nomem, nostack));
            if fpcr & OB_FPCR_AH != 0 {
                crate::cpu::afp_native_clear();
            }
        }
        let host_errno = libc::__error();
        let gs = (*cpu).gs_base;
        if gs != 0 {
            *host_errno = ld(gs + crate::dyld::ERRNO_SLOT, 4) as i32;
        }

        let mut call = ObFastCall {
            cpu,
            sig: &send.shape.sig,
            imp,
        };
        let ctx = (&raw mut call).cast::<c_void>();
        let mut raised = core::ptr::null_mut();
        let threw = if ob_eh().is_some() {
            crate::objcguard::ocerz_objc_guarded(ob_fastcall_body, ctx, &raw mut raised) != 0
        } else {
            ob_fastcall_body(ctx);
            false
        };

        if (*cpu).gs_base != 0 {
            ocerz_st(
                (*cpu).gs_base + crate::dyld::ERRNO_SLOT,
                4,
                u64::from(*host_errno as u32),
            );
        }
        *frame = outer;
        let rc = if threw {
            ob_eh_throw(vm, cpu, gptr(raised), true)
        } else {
            ob_settle(vm, cpu)
        };
        crate::vdylib::vdylib_fastcall_answer(vm, cpu, rc, rsp0, epoch)
    }
}
