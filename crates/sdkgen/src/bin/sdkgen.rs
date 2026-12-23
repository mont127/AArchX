//! sdkgen: writing a native-mode API database out of the macOS SDK.
//!
//! include/ocerz/apidb.h describes the file this writes and why it exists.  This
//! is the program that decides, for every export of one library, which of its
//! records the export gets, and it is written to be wrong only in the safe
//! direction: an export that cannot be shown to cross correctly becomes a stub
//! that names itself, or is left out, and every such decision is counted under
//! a reason so the counts can be watched as the rules and the SDK change.
//!
//! ---- the denominator ----
//! What the library exports comes from its .tbd, never from the headers.  Every
//! symbol, weak symbol and thread-local symbol listed for x86_64-macos counts,
//! together with those of each re-exported library a guest reaches through this
//! one; $ld$ pseudo-symbols are linker instructions, not exports, and are
//! skipped and counted.  Which re-exported libraries those are is the linker's
//! rule.  ld links a re-exported library directly, with a load command of its
//! own in the program, when its install name is in a public location: directly
//! in /usr/lib, or the binary of a top-level framework in
//! /System/Library/Frameworks.  Every other re-exported library's symbols are
//! bound by the umbrella's ordinal, and the loader resolves an import in the
//! library its ordinal names and nowhere else.  So a re-exported library is
//! folded in when it names a parent umbrella, as the parts of libSystem under
//! /usr/lib/system do, or when its install name is not public, as AppKit's
//! UIFoundation and CollectionViewCore in /System/Library/PrivateFrameworks are:
//! an x86_64 program that uses NSFontAttributeName or NSParagraphStyle imports
//! it from AppKit.  CoreFoundation, libobjc, Foundation and ApplicationServices
//! are public, so each keeps its exports in its own file.  The Objective-C
//! classes, exception types and ivars a .tbd lists apart from its symbols are
//! exports as well, under the names the linker gives them: _OBJC_CLASS_$_<class>
//! and _OBJC_METACLASS_$_<class> for a class, _OBJC_EHTYPE_$_<class> for an
//! exception type and _OBJC_IVAR_$_<class>.<ivar> for an ivar.  So the total in
//! the coverage report is the size of the real x86_64 library's export list, and
//! an export no header describes is still in it.
//!
//! ---- finding the declaration ----
//! Each pass in tools/sdkgen/libraries is an umbrella header parsed twice by
//! libclang, once for x86_64-apple-macos<version> and once for arm64, with the
//! SDK as sysroot and any defines the pass names, as C or, for a library the
//! configuration marks objective-c, as Objective-C, and an export takes its
//! declaration from the first pass that has one.  An export is matched by the
//! x86_64 parse's mangled name, which is the linker's name for it after every
//! asm label, so _opendir$INODE64 finds opendir and plain _opendir, the old
//! 32-bit-inode entry point, finds nothing.  The same declaration in the arm64
//! parse of that pass is the one with the same USR, and its mangled name
//! without the leading underscore is the host symbol, which is how an x86_64
//! $INODE64 export crosses to the arm64 function that has only ever had 64-bit
//! inodes; a function declared for x86_64 alone is stub no-arm64-declaration.
//! Every host symbol is looked up with dlsym in the real library on the machine
//! running the generator, and one that is missing is counted but still
//! written, since a database describes the SDK, the SDK can be newer than the
//! machine, and ocerz refuses a missing host symbol itself.  Cursor and type
//! kind numbers are read from libclang by spelling at startup, never compiled
//! in.
//!
//! ---- what becomes a fn ----
//! A function crosses when its result and every parameter map to a class of
//! the notation in include/ocerz/abi.h, the x86_64 and arm64 declarations give
//! the same notation, and no pointer in the signature leads somewhere the two
//! architectures disagree about.  Integers take their class from the canonical
//! type's size and signedness, an enum from its underlying integer, and any
//! data pointer is p, as are an Objective-C object pointer, id, Class and SEL.
//! So is IMP, found by its typedef: a method implementation is a function
//! pointer, but one a program passes around, stores and compares, and making it
//! a callback would hand native code a trampoline in place of the address the
//! runtime knows.  dispatch_time_t is found by its typedef too and becomes T,
//! whose value the bridge converts between the guest's nanoseconds and the
//! host's ticks (include/ocerz/abi.h).  A pointer to any other function becomes c with the pointee's
//! own notation, which may not itself contain a callback and must fit the 47
//! characters the engine keeps for one.  A union declared transparent_union is
//! passed as its first member by both ABIs, so dispatch_object_t is p, and every
//! member is walked as a pointer below.
//!
//! A block pointer becomes k with the notation of the block's function type in
//! braces, the block itself, which every block function takes first, left
//! implicit: dispatch_block_t is k{v()} and dispatch_apply's block k{v(L)}.
//! That notation follows a callback's rules - at most 47 characters and no
//! function pointer in it - but may name blocks of its own, and a structure
//! holding a block is still refused, as block, since a block cannot be carried
//! inside braces.  A block result hands the guest a reference it has to know it
//! owns, so a function returning one crosses only when its declaration says the
//! reference is the caller's with ns_returns_retained, which is what libdispatch's
//! DISPATCH_RETURNS_RETAINED_BLOCK expands to, and is block-result otherwise.
//!
//! A structure passed or returned by value becomes braces around its members'
//! classes, flattened: a nested structure is braces inside braces, and an array
//! is its elements one after another, scalars or structures alike.  The engine
//! computes the layout of such a notation itself, the natural C one abi.h
//! describes, so the notation is only written when that layout is the real
//! one.  At every level of nesting the offset of each field, and the size and
//! alignment of the structure, are computed the way the engine will and compared
//! with clang's, and any difference is struct-layout, which is what a packed
//! structure or an explicitly aligned field becomes.  The one difference let
//! through is a structure over sixteen bytes whose every offset and whose size
//! are the natural ones and whose alignment alone is smaller, as CoreMedia's
//! CMTime is under pack(4): System V passes it in memory in whole eightbytes and
//! Apple's arm64 by a pointer to a copy, so neither reads its alignment.  A
//! smaller one, such as Carbon's EventHotKeyID under pack(2), goes through too
//! when every argument of the call fits arm64's registers, eight general and
//! eight floating-point, counted the way the engine assigns them: in registers
//! neither side reads its alignment, and only a structure Apple's arm64 places
//! on the stack is placed at that alignment.  One whose natural alignment is
//! over eight, which arm64 starts at an even register, never does.  The
//! two architectures then
//! have to agree as they do for any notation.  A structure that cannot be
//! written at all is refused under the first reason met while walking it:
//! union-value for a union, by value or as a member; struct-bitfield;
//! struct-flexible-array for an incomplete, variable-length or zero-length
//! array; struct-too-many-members past sixteen flattened members;
//! struct-too-deep past eight levels; struct-empty; struct-incomplete for a
//! record clang cannot size; struct-callback for a function pointer member,
//! since a callback cannot be carried inside braces; and a member's own reason,
//! such as long-double or block, for a member no class describes.  A structure
//! inside a callback's notation follows the same rules and counts toward its
//! length.
//!
//! The other refusals, each a stub reason: variadic; long-double, which is 80
//! bits on one side and 64 on the other, for a long double inside a structure,
//! a callback or a block, where no conversion can reach it (an argument or
//! result of the function itself is D, which the bridge converts); va-list, spotted as a pointer to
//! x86_64's __va_list_tag; block-too-long; block-result; too-many-args past
//! sixteen; nested-callback; callback-too-long; callback-result for a function
//! pointer a callback hands back, which the engine does not carry inside a
//! callback's notation (a function's own function-pointer result is class c,
//! which the bridge hands the guest as its own function when native code
//! answers one of ocerz's callbacks onto it, and as a thunk otherwise);
//! callback-pointer for a pointer to a function pointer; no-prototype; complex, vector, int128, float-width, atomic
//! and unexposed-type for the rarer kinds; and arch-mismatch when the two
//! declarations of one function give different notations.  Two notations that
//! differ only between i and u, or l and L, are not a mismatch: boolean_t is
//! unsigned int on x86_64 and int on arm64, and at 32 and 64 bits neither
//! callee reads more than the value's own width.  Nor is b on x86_64 where
//! arm64 has B, which is Objective-C's BOOL, a signed char on x86_64 and a bool
//! on arm64: its values are 0 and 1, which extend alike either way.  In both
//! cases the x86_64 notation is written and the difference is printed as a
//! note.
//!
//! Pointers are then walked on both architectures in step.  A pointer whose
//! target has a different layout on the two - size, any field's offset, size or
//! bit width, compared through embedded records, arrays and the targets of
//! pointer fields - is layout; a record's own alignment is not compared, since
//! through a pointer only its bytes are read and its size already fixes an
//! array's stride, so GSS's records under x86's pack(2), which keep arm64's
//! offsets, cross unless a field moved; an incomplete record is opaque and
//! fine, and two scalars of different kinds but one size and alignment, such as
//! unsigned long and unsigned long long, are the same bytes.  A pointer to a
//! record holding a function pointer or a block in its own storage is
//! callback-struct, because native code would call guest code through it, unless
//! the overrides give that argument a struct record.  The same checks run on a
//! pointer result, on the parameters of a callback or a block, on every pointer member of a
//! structure passed or returned by value, and on a parameter declared as an
//! array, which is a pointer to its first element however the header spells
//! it.  The walk through pointer fields can meet a cycle, so a record found
//! again while its own comparison is under way is assumed equal for that moment,
//! and a record whose answer depended on such an assumption about a record
//! further up is not remembered: "different" never rests on an assumption,
//! "equal" is cached only once its whole cycle is settled.
//!
//! ---- variables and the undeclared ----
//! A variable becomes data when its type has the same layout on both
//! architectures, and is omitted under layout, thread-local or
//! no-arm64-declaration otherwise.  A writable variable that holds a function
//! pointer still becomes data, and is printed as a note, because a guest that
//! stores its own function there hands native code x86 to call.  An export with
//! no declaration is looked up on the host: a symbol inside a section marked as
//! holding instructions is a function nobody declared and becomes stub
//! no-declaration, one in any other section becomes data bound to the native
//! variable of the same name, and one the host lacks is omitted as
//! no-declaration-missing.  Binding a variable's name to a stub would hand the
//! guest code where it expects data; binding it to the native variable hands it
//! the variable itself, which is what the compiler-emitted references need:
//! __kCFBooleanTrue behind @YES, __NSArray0__struct behind an empty @[] literal,
//! and the calendar identifiers.  No header describes its layout, so nothing
//! checks that the two architectures agree on it; every such variable seen in
//! practice is an object or a pointer.  Swift's mangled symbols are the
//! exception and are omitted as swift: they are type metadata and witness tables
//! for the frameworks' Swift overlays, and an Intel Swift program bound to arm64
//! metadata would fail somewhere deep inside instead of refusing to load.  An Objective-C class, metaclass or exception type becomes data
//! bound to the same name in the host library, checked with dlsym like any other
//! host symbol, so a guest's class references and superclass pointers reach the
//! native classes.  An ivar is omitted as objc-ivar: its export is the offset a
//! guest subclass compiles its field accesses against, which belongs with the
//! guest classes a later milestone builds.
//!
//! ---- overrides ----
//! tools/sdkgen/overrides holds records in the database's own syntax that
//! replace what the rules produce: special, var, data, stub and fn for an
//! export, shape and struct for callback structures.  Two more kinds exist only
//! there.  omit leaves an export out of the file, so a guest importing it fails
//! to bind by name.  opaque names a record the guest never builds itself, which
//! callback-struct then ignores as a pointer target while layout still applies,
//! so a record the guest reads through inline macros must still agree field by
//! field.  A stub override names an export exactly, and then also covers its
//! $-suffixed variants, or with a fnmatch pattern, which only reaches exports
//! the rules made fn or stub; a var override may take a pattern too, which
//! only reaches variables.  An exact name wins over a variant and a variant
//! over a pattern.  An override scoped to a library that matches nothing there
//! is an error, as is an opaque record no pointer ever reaches, a struct record
//! whose export does not come out fn, a struct record whose argument is not a
//! pointer to the named structure, and a shape whose words disagree with the
//! structure the header declares: for version 0 the structure of the shape's
//! name, for version N the one named with N appended, CoreFoundation's
//! CFRunLoopSourceContext1, or the shape's own name where no such structure
//! exists, as for CoreText's CTRunDelegateCallbacks, whose only layout is
//! version 1.
//!
//! ---- output ----
//! The database goes to <out>/macos/<version>/<leaf>.api, records sorted by
//! export name, then shapes, then struct records, then the omitted exports as
//! comments, with nothing in it that varies between runs.  The coverage counts
//! go to <build>/<leaf>.coverage and to standard output, and every record type
//! whose layout was measured goes to <build>/<leaf>.layouts, with the header,
//! defines and language it was parsed with, for tools/sdkgen/layout_check.sh to
//! hold against clang's own record dumps.

use std::process::exit;

use sdkgen::cl::{
    self, CXIndex, clang_createIndex, clang_disposeIndex, clang_disposeTranslationUnit, clang_getClangVersion, cx,
};
use sdkgen::classify::{Kind, OverrideIndex, Rec, classify};
use sdkgen::config::{Config, load_config, load_overrides, verify_shapes};
use sdkgen::exports::{Exports, collect};
use sdkgen::notation::GUEST32;
use sdkgen::overrides::ovr;
use sdkgen::{die, host, output};

fn usage() -> ! {
    eprint!(
        "usage: sdkgen --sdk <sdk> --version <v> --tooldir <tools/sdkgen> --library <name>\n\
         \x20             --out <root> --build <dir>\n"
    );
    exit(2);
}

struct Options {
    cfg: Config,
    out: String,
    build: String,
}

fn options() -> Options {
    let (mut sdk, mut version, mut tooldir, mut library, mut out, mut build) = (None, None, None, None, None, None);
    let mut guest = "x86_64";
    let mut args = std::env::args().skip(1);
    while let Some(flag) = args.next() {
        let Some(value) = args.next() else { usage() };
        match (flag.as_str(), value.as_str()) {
            ("--sdk", _) => sdk = Some(value),
            ("--version", _) => version = Some(value),
            ("--tooldir", _) => tooldir = Some(value),
            ("--library", _) => library = Some(value),
            ("--out", _) => out = Some(value),
            ("--build", _) => build = Some(value),
            ("--guest", "i386") => guest = "i386",
            _ => usage(),
        }
    }
    let (Some(sdk), Some(version), Some(tooldir), Some(name), Some(out), Some(build)) =
        (sdk, version, tooldir, library, out, build)
    else {
        usage()
    };
    GUEST32.store(guest == "i386", std::sync::atomic::Ordering::Relaxed);
    let cfg = Config {
        sdk,
        version,
        tooldir,
        arch_name: [guest, "arm64"],
        name,
        install: String::new(),
        tbd: String::new(),
        language: String::new(),
    };
    Options { cfg, out, build }
}

/// An override scoped to this library that did nothing is a mistake in the overrides.
fn check_overrides_used(cfg: &Config, ex: &Exports, recs: &[Rec]) {
    let install = &cfg.install;
    for o in ovr().iter() {
        let (line, kind) = (o.line, &o.kind);
        if matches!(kind.as_str(), "struct" | "inplace") {
            let Some(&i) = ex.index.get(&o.f[1]) else {
                die!("overrides:{line}: {install} does not export {}", o.f[1])
            };
            if recs[i].kind != Kind::Fn {
                die!("overrides:{line}: {kind} record for {}, which is not fn", o.f[1]);
            }
            o.used.set(true);
        }
        if o.used.get() || o.scope.is_none() {
            continue;
        }
        if kind == "opaque" {
            die!(
                "overrides:{line}: no pointer in {install}'s signatures leads to a record named {}",
                o.f[1]
            );
        }
        die!("overrides:{line}: {kind} {} matches no export of {install}", o.f[1]);
    }
}

fn main() {
    let Options { mut cfg, out, build } = options();
    if let Err(e) = cl::load().and_then(|()| cl::resolve_kinds()) {
        die!("{e}");
    }
    let m32 = sdkgen::notation::guest32();
    let mut passes = load_config(&mut cfg);
    load_overrides(&cfg);
    let ex = collect(&cfg);
    if let Err(e) = host::open(&cfg.install) {
        die!("cannot open host {}: {e}", cfg.install);
    }

    let index: CXIndex = clang_createIndex(0, 0);
    eprintln!(
        "sdkgen: {}, {}, SDK {} at {}",
        cx(clang_getClangVersion()),
        cfg.install,
        cfg.version,
        cfg.sdk
    );
    for p in &mut passes {
        p.parse(&cfg, index);
        if m32 && std::env::var_os("SDKGEN_NO_HIDDEN").is_none() {
            p.declare_hidden(&cfg, index);
        }
    }

    // Shapes and overrides describe the 64-bit layouts
    if !m32 {
        verify_shapes(&passes);
    }
    let mut recs: Vec<Rec> = ex
        .names
        .iter()
        .map(|name| classify(name, ex.objc.get(name).copied(), &passes))
        .collect();
    if !m32 {
        let overrides = OverrideIndex::new();
        for r in &mut recs {
            overrides.apply(r);
        }
        check_overrides_used(&cfg, &ex, &recs);
    }
    output::write_database(&cfg, &ex, &recs, &passes, &out, &build);

    for tu in passes.iter().flat_map(|p| p.tu) {
        clang_disposeTranslationUnit(tu);
    }
    clang_disposeIndex(index);
}
