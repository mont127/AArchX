//! The part of libclang's C API that sdkgen and steamgen use, through the `clang-sys` crate.
//!
//! The Command Line Tools ship /Library/Developer/CommandLineTools/usr/lib/libclang.dylib but not the clang-c
//! headers that describe it, and Xcode is not something these tools may assume.  The library is loaded at run
//! time, from that path or from `$SDKGEN_LIBCLANG`, by [`load`].  The structures are passed and returned by
//! value, which is why their layouts matter: clang-sys declares them as clang-c/Index.h does.
//!
//! Enumerations are plain `c_int`.  The enumerators that name cursor and type kinds are deliberately not used by
//! sdkgen: their numbers have moved between clang releases, so sdkgen asks `clang_getCursorKindSpelling` and
//! `clang_getTypeKindSpelling` for the spelling of every value at startup and takes the numbers from whichever
//! values spell the names it wants ([`resolve_kinds`]).  A cursor kind's spelling is asked for only when
//! `clang_isDeclaration`, a pure range test, accepts the value, because `clang_getCursorKindSpelling` ends in an
//! unreachable-code marker for a value that is not an enumerator.  The few constants that are kept - the visitor
//! results, the one parse flag, the error severity, the external linkage value and the no-thread-local value -
//! are part of the ABI every libclang client is compiled against and have never been renumbered.
//!
//! The printing policy is an opaque pointer.  sdkgen pretty-prints a union's declaration only to see whether it
//! carries `__attribute__((transparent_union))`, the one attribute that changes how an argument is passed and
//! that libclang exposes no other way.

#![allow(non_snake_case)] // libclang's own names
#![allow(clippy::not_unsafe_ptr_arg_deref)] // handles only libclang makes, which only it looks into

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::path::Path;
use std::sync::OnceLock;

pub use clang_sys::{
    CXClientData, CXCursor, CXCursorVisitor, CXDiagnostic, CXFieldVisitor, CXFile, CXIndex, CXSourceLocation, CXString,
    CXTranslationUnit, CXType,
};

pub const CXCHILDVISIT_BREAK: c_int = 0;
pub const CXCHILDVISIT_CONTINUE: c_int = 1;
pub const CXCHILDVISIT_RECURSE: c_int = 2;
pub const CXVISIT_BREAK: c_int = 0;
pub const CXVISIT_CONTINUE: c_int = 1;
pub const CXTRANSLATIONUNIT_SKIPFUNCTIONBODIES: c_uint = 0x40;
pub const CXDIAGNOSTIC_ERROR: c_int = 3;
pub const CXLINKAGE_EXTERNAL: c_int = 4;
pub const CXTLS_NONE: c_int = 0;

/// The libclang the Command Line Tools ship.
pub const DEFAULT_LIBCLANG: &str = "/Library/Developer/CommandLineTools/usr/lib/libclang.dylib";

/// Loads libclang from `$SDKGEN_LIBCLANG` or the Command Line Tools' copy.  Returns the message of a failure.
pub fn load() -> Result<(), String> {
    let path = std::env::var("SDKGEN_LIBCLANG").unwrap_or_else(|_| DEFAULT_LIBCLANG.to_string());
    let path = Path::new(&path);
    if !path.is_file() {
        return Err(format!("no libclang at {}", path.display()));
    }
    // clang-sys looks for a file named libclang.dylib in the directory $LIBCLANG_PATH names; a library with
    // another name gets a link of that name in a directory of its own.
    let mut dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    if path.file_name().and_then(|n| n.to_str()) != Some("libclang.dylib") {
        let tmp = std::env::temp_dir().join(format!("sdkgen-libclang-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).map_err(|e| format!("cannot create {}: {e}", tmp.display()))?;
        let link = tmp.join("libclang.dylib");
        let _ = std::fs::remove_file(&link);
        let abs = std::fs::canonicalize(path).map_err(|e| e.to_string())?;
        std::os::unix::fs::symlink(abs, &link).map_err(|e| e.to_string())?;
        dir = tmp;
    }
    // SAFETY: called first thing in main, before any other thread exists, so nothing else reads the environment.
    unsafe { std::env::set_var("LIBCLANG_PATH", &dir) };
    clang_sys::load()
}

/// Declares a safe function for each libclang function of the same name and signature.
macro_rules! wrap {
    ($( fn $name:ident($($a:ident: $t:ty),*) $(-> $r:ty)?; )*) => {
        $(
            /// The libclang function of this name; its handles must come from libclang itself.
            #[inline]
            pub fn $name($($a: $t),*) $(-> $r)? {
                // SAFETY: `load` has loaded libclang before any of these is called, and every handle passed
                // is one libclang returned, which is all these functions require of their arguments.
                unsafe { clang_sys::$name($($a),*) }
            }
        )*
    };
}

wrap! {
    fn clang_createIndex(a: c_int, b: c_int) -> CXIndex;
    fn clang_disposeIndex(i: CXIndex);
    fn clang_disposeTranslationUnit(t: CXTranslationUnit);
    fn clang_getTranslationUnitCursor(t: CXTranslationUnit) -> CXCursor;
    fn clang_getNullCursor() -> CXCursor;
    fn clang_getClangVersion() -> CXString;
    fn clang_getCString(s: CXString) -> *const c_char;
    fn clang_disposeString(s: CXString);
    fn clang_isDeclaration(k: c_int) -> c_uint;
    fn clang_getCursorKindSpelling(k: c_int) -> CXString;
    fn clang_getTypeKindSpelling(k: c_int) -> CXString;
    fn clang_getCursorSpelling(c: CXCursor) -> CXString;
    fn clang_Cursor_getMangling(c: CXCursor) -> CXString;
    fn clang_getCursorUSR(c: CXCursor) -> CXString;
    fn clang_getCursorLinkage(c: CXCursor) -> c_int;
    fn clang_getCursorTLSKind(c: CXCursor) -> c_int;
    fn clang_getCursorType(c: CXCursor) -> CXType;
    fn clang_getCursorLocation(c: CXCursor) -> CXSourceLocation;
    fn clang_getFileName(f: CXFile) -> CXString;
    fn clang_getCanonicalType(t: CXType) -> CXType;
    fn clang_getUnqualifiedType(t: CXType) -> CXType;
    fn clang_getPointeeType(t: CXType) -> CXType;
    fn clang_getResultType(t: CXType) -> CXType;
    fn clang_getNumArgTypes(t: CXType) -> c_int;
    fn clang_getArgType(t: CXType, i: c_uint) -> CXType;
    fn clang_isFunctionTypeVariadic(t: CXType) -> c_uint;
    fn clang_isConstQualifiedType(t: CXType) -> c_uint;
    fn clang_getTypeDeclaration(t: CXType) -> CXCursor;
    fn clang_getEnumDeclIntegerType(c: CXCursor) -> CXType;
    fn clang_getTypedefDeclUnderlyingType(c: CXCursor) -> CXType;
    fn clang_getArrayElementType(t: CXType) -> CXType;
    fn clang_getArraySize(t: CXType) -> i64;
    fn clang_Type_getNamedType(t: CXType) -> CXType;
    fn clang_Type_getModifiedType(t: CXType) -> CXType;
    fn clang_getTypedefName(t: CXType) -> CXString;
    fn clang_getTypeSpelling(t: CXType) -> CXString;
    fn clang_Type_getSizeOf(t: CXType) -> i64;
    fn clang_Type_getAlignOf(t: CXType) -> i64;
    fn clang_Cursor_getOffsetOfField(c: CXCursor) -> i64;
    fn clang_getFieldDeclBitWidth(c: CXCursor) -> c_int;
    fn clang_Cursor_isBitField(c: CXCursor) -> c_uint;
    fn clang_isCursorDefinition(c: CXCursor) -> c_uint;
    fn clang_CXXMethod_isVirtual(c: CXCursor) -> c_uint;
    fn clang_CXXMethod_isDefaulted(c: CXCursor) -> c_uint;
    fn clang_CXXConstructor_isCopyConstructor(c: CXCursor) -> c_uint;
    fn clang_CXXConstructor_isMoveConstructor(c: CXCursor) -> c_uint;
    fn clang_getCursorResultType(c: CXCursor) -> CXType;
    fn clang_Cursor_getNumArguments(c: CXCursor) -> c_int;
    fn clang_Cursor_getArgument(c: CXCursor, i: c_uint) -> CXCursor;
    fn clang_getDeclObjCTypeEncoding(c: CXCursor) -> CXString;
    fn clang_Type_getObjCEncoding(t: CXType) -> CXString;
    fn clang_Cursor_getObjCPropertyAttributes(c: CXCursor, reserved: c_uint) -> c_int;
    fn clang_Cursor_getObjCPropertyGetterName(c: CXCursor) -> CXString;
    fn clang_Cursor_getObjCPropertySetterName(c: CXCursor) -> CXString;
    fn clang_Cursor_isVariadic(c: CXCursor) -> c_uint;
    fn clang_getCursorPrintingPolicy(c: CXCursor) -> *mut c_void;
    fn clang_PrintingPolicy_dispose(p: *mut c_void);
    fn clang_getCursorPrettyPrinted(c: CXCursor, p: *mut c_void) -> CXString;
    fn clang_getNumDiagnostics(t: CXTranslationUnit) -> c_uint;
    fn clang_getDiagnostic(t: CXTranslationUnit, i: c_uint) -> CXDiagnostic;
    fn clang_getDiagnosticLocation(d: CXDiagnostic) -> CXSourceLocation;
    fn clang_getDiagnosticSeverity(d: CXDiagnostic) -> c_int;
    fn clang_formatDiagnostic(d: CXDiagnostic, o: c_int) -> CXString;
    fn clang_defaultDiagnosticDisplayOptions() -> c_int;
    fn clang_disposeDiagnostic(d: CXDiagnostic);
}

/// A CXString as an owned `String` (an absent string is empty); the CXString is disposed.
pub fn cx(s: CXString) -> String {
    let c = clang_getCString(s);
    let d = if c.is_null() {
        String::new()
    } else {
        // SAFETY: libclang returned a NUL-terminated string that stays valid until the CXString is disposed below.
        unsafe { CStr::from_ptr(c) }.to_string_lossy().into_owned()
    };
    clang_disposeString(s);
    d
}

/// The `(file, line)` of a location, as `clang_getSpellingLocation` reports them.
pub fn spelling_location(loc: CXSourceLocation) -> (CXFile, u32) {
    let mut f: CXFile = std::ptr::null_mut();
    let (mut line, mut col, mut off): (c_uint, c_uint, c_uint) = (0, 0, 0);
    // SAFETY: all four out-parameters point at live locals; `loc` came from libclang.
    unsafe { clang_sys::clang_getSpellingLocation(loc, &mut f, &mut line, &mut col, &mut off) };
    (f, line)
}

/// `clang_visitChildren` with a Rust-side client data pointer.
pub fn visit_children(parent: CXCursor, visitor: CXCursorVisitor, data: *mut c_void) -> c_uint {
    // SAFETY: the visitor is told its client data is `data`; the callers pass a pointer to a live local of the
    // type their visitor casts it to.
    unsafe { clang_sys::clang_visitChildren(parent, visitor, data) }
}

/// `clang_Type_visitFields` with a Rust-side client data pointer.
pub fn visit_fields(t: CXType, visitor: CXFieldVisitor, data: *mut c_void) -> c_int {
    // SAFETY: as `visit_children`.
    unsafe { clang_sys::clang_Type_visitFields(t, visitor, data) }
}

/// What a parse produced: the translation unit, or libclang's error code.
pub fn parse_translation_unit(
    index: CXIndex,
    file: &str,
    args: &[String],
    contents: &str,
) -> Result<CXTranslationUnit, i32> {
    let cfile = CString::new(file).unwrap_or_default();
    let ccontents = CString::new(contents).unwrap_or_default();
    let cargs: Vec<CString> = args
        .iter()
        .map(|a| CString::new(a.as_str()).unwrap_or_default())
        .collect();
    let argv: Vec<*const c_char> = cargs.iter().map(|a| a.as_ptr()).collect();
    let mut uf = clang_sys::CXUnsavedFile {
        Filename: cfile.as_ptr(),
        Contents: ccontents.as_ptr(),
        Length: ccontents.as_bytes().len() as std::ffi::c_ulong,
    };
    let mut tu: CXTranslationUnit = std::ptr::null_mut();
    // SAFETY: the file name, contents and arguments are NUL-terminated and outlive the call, `uf` and `tu` are
    // live locals, and the counts match.
    let rc = unsafe {
        clang_sys::clang_parseTranslationUnit2(
            index,
            cfile.as_ptr(),
            argv.as_ptr(),
            argv.len() as c_int,
            &mut uf,
            1,
            CXTRANSLATIONUNIT_SKIPFUNCTIONBODIES as c_int,
            &mut tu,
        )
    };
    if rc != 0 || tu.is_null() { Err(rc) } else { Ok(tu) }
}

/// Like [`parse_translation_unit`], but a failure with a translation unit is not distinguished: `None` for any.
pub fn parse_or_none(index: CXIndex, file: &str, args: &[String], contents: &str) -> Option<CXTranslationUnit> {
    parse_translation_unit(index, file, args, contents).ok()
}

/// The cursor kinds sdkgen looks for, by the number this libclang gives them.
#[derive(Default)]
pub struct CursorKinds {
    pub function_decl: c_int,
    pub var_decl: c_int,
    pub typedef_decl: c_int,
    pub linkage_spec: c_int,
    pub unexposed_decl: c_int,
    pub union_decl: c_int,
    pub objc_interface_decl: c_int,
    pub objc_category_decl: c_int,
    pub objc_protocol_decl: c_int,
    pub objc_instance_method_decl: c_int,
    pub objc_class_method_decl: c_int,
    pub objc_property_decl: c_int,
    /// M32's method encodings
    pub objc_class_ref: c_int,
}

/// The type kinds sdkgen looks for, by the number this libclang gives them.
#[derive(Default)]
pub struct TypeKinds {
    pub invalid: c_int,
    pub unexposed: c_int,
    pub void: c_int,
    pub bool: c_int,
    pub char_u: c_int,
    pub uchar: c_int,
    pub char16: c_int,
    pub char32: c_int,
    pub ushort: c_int,
    pub uint: c_int,
    pub ulong: c_int,
    pub ulonglong: c_int,
    pub uint128: c_int,
    pub char_s: c_int,
    pub schar: c_int,
    pub wchar: c_int,
    pub short: c_int,
    pub int: c_int,
    pub long: c_int,
    pub longlong: c_int,
    pub int128: c_int,
    pub float: c_int,
    pub double: c_int,
    pub longdouble: c_int,
    pub float128: c_int,
    pub half: c_int,
    pub float16: c_int,
    pub complex: c_int,
    pub pointer: c_int,
    pub blockpointer: c_int,
    pub record: c_int,
    pub enum_: c_int,
    pub typedef: c_int,
    pub objcobjectpointer: c_int,
    pub objcid: c_int,
    pub objcclass: c_int,
    pub objcsel: c_int,
    pub functionnoproto: c_int,
    pub functionproto: c_int,
    pub constantarray: c_int,
    pub vector: c_int,
    pub incompletearray: c_int,
    pub variablearray: c_int,
    pub elaborated: c_int,
    pub attributed: c_int,
    pub atomic: c_int,
}

static CK: OnceLock<CursorKinds> = OnceLock::new();
static TK: OnceLock<TypeKinds> = OnceLock::new();

/// The cursor kind numbers; [`resolve_kinds`] has run.
pub fn ck() -> &'static CursorKinds {
    CK.get().expect("resolve_kinds has not run")
}

/// The type kind numbers; [`resolve_kinds`] has run.
pub fn tk() -> &'static TypeKinds {
    TK.get().expect("resolve_kinds has not run")
}

/// Reads the cursor and type kind numbers from libclang by spelling, or returns the message of the first name
/// this libclang does not have.
pub fn resolve_kinds() -> Result<(), String> {
    let mut ck = CursorKinds::default();
    let mut tk = TypeKinds::default();
    let mut cursors: Vec<(&str, &mut c_int)> = vec![
        ("FunctionDecl", &mut ck.function_decl),
        ("VarDecl", &mut ck.var_decl),
        ("TypedefDecl", &mut ck.typedef_decl),
        ("LinkageSpec", &mut ck.linkage_spec),
        ("UnexposedDecl", &mut ck.unexposed_decl),
        ("UnionDecl", &mut ck.union_decl),
        ("ObjCInterfaceDecl", &mut ck.objc_interface_decl),
        ("ObjCCategoryDecl", &mut ck.objc_category_decl),
        ("ObjCProtocolDecl", &mut ck.objc_protocol_decl),
        ("ObjCInstanceMethodDecl", &mut ck.objc_instance_method_decl),
        ("ObjCClassMethodDecl", &mut ck.objc_class_method_decl),
        ("ObjCPropertyDecl", &mut ck.objc_property_decl),
    ];
    let mut types: Vec<(&str, &mut c_int)> = vec![
        ("Invalid", &mut tk.invalid),
        ("Unexposed", &mut tk.unexposed),
        ("Void", &mut tk.void),
        ("Bool", &mut tk.bool),
        ("Char_U", &mut tk.char_u),
        ("UChar", &mut tk.uchar),
        ("Char16", &mut tk.char16),
        ("Char32", &mut tk.char32),
        ("UShort", &mut tk.ushort),
        ("UInt", &mut tk.uint),
        ("ULong", &mut tk.ulong),
        ("ULongLong", &mut tk.ulonglong),
        ("UInt128", &mut tk.uint128),
        ("Char_S", &mut tk.char_s),
        ("SChar", &mut tk.schar),
        ("WChar", &mut tk.wchar),
        ("Short", &mut tk.short),
        ("Int", &mut tk.int),
        ("Long", &mut tk.long),
        ("LongLong", &mut tk.longlong),
        ("Int128", &mut tk.int128),
        ("Float", &mut tk.float),
        ("Double", &mut tk.double),
        ("LongDouble", &mut tk.longdouble),
        ("Float128", &mut tk.float128),
        ("Half", &mut tk.half),
        ("Float16", &mut tk.float16),
        ("Complex", &mut tk.complex),
        ("Pointer", &mut tk.pointer),
        ("BlockPointer", &mut tk.blockpointer),
        ("Record", &mut tk.record),
        ("Enum", &mut tk.enum_),
        ("Typedef", &mut tk.typedef),
        ("ObjCObjectPointer", &mut tk.objcobjectpointer),
        ("ObjCId", &mut tk.objcid),
        ("ObjCClass", &mut tk.objcclass),
        ("ObjCSel", &mut tk.objcsel),
        ("FunctionNoProto", &mut tk.functionnoproto),
        ("FunctionProto", &mut tk.functionproto),
        ("ConstantArray", &mut tk.constantarray),
        ("Vector", &mut tk.vector),
        ("IncompleteArray", &mut tk.incompletearray),
        ("VariableArray", &mut tk.variablearray),
        ("Elaborated", &mut tk.elaborated),
        ("Attributed", &mut tk.attributed),
        ("Atomic", &mut tk.atomic),
    ];
    let mut found_c = vec![false; cursors.len()];
    let mut found_t = vec![false; types.len()];
    for (_, slot) in cursors.iter_mut() {
        **slot = -1;
    }
    for (_, slot) in types.iter_mut() {
        **slot = -1;
    }
    let mut class_ref = -1;
    for k in 0..4096 {
        if clang_isDeclaration(k) == 0 {
            continue;
        }
        let s = clang_getCursorKindSpelling(k);
        let name = spelling_of(&s);
        for (i, (n, slot)) in cursors.iter_mut().enumerate() {
            if !found_c[i] && name.as_deref() == Some(*n) {
                **slot = k;
                found_c[i] = true;
            }
        }
        clang_disposeString(s);
    }
    for k in 0..4096 {
        let s = clang_getTypeKindSpelling(k);
        let name = spelling_of(&s);
        for (i, (n, slot)) in types.iter_mut().enumerate() {
            if !found_t[i] && name.as_deref() == Some(*n) {
                **slot = k;
                found_t[i] = true;
            }
        }
        clang_disposeString(s);
    }
    // a reference (CXCursor_FirstRef is 40); spelling other kinds crashes
    let mut k = 40;
    while k < 60 && class_ref < 0 {
        let sp = clang_getCursorKindSpelling(k);
        if spelling_of(&sp).as_deref() == Some("ObjCClassRef") {
            class_ref = k;
        }
        clang_disposeString(sp);
        k += 1;
    }
    for (name, slot) in &cursors {
        if **slot < 0 {
            return Err(format!("libclang has no cursor kind spelled {name}"));
        }
    }
    for (name, slot) in &types {
        if **slot < 0 {
            return Err(format!("libclang has no type kind spelled {name}"));
        }
    }
    drop(cursors);
    drop(types);
    ck.objc_class_ref = class_ref;
    let _ = CK.set(ck);
    let _ = TK.set(tk);
    Ok(())
}

/// The text of a CXString without disposing it.
fn spelling_of(s: &CXString) -> Option<String> {
    let c = clang_getCString(*s);
    if c.is_null() {
        None
    } else {
        // SAFETY: libclang returned a NUL-terminated string that stays valid until the CXString is disposed.
        Some(unsafe { CStr::from_ptr(c) }.to_string_lossy().into_owned())
    }
}
