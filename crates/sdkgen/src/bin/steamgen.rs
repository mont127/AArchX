//! steamgen -- the Steamworks interface database m32's Steam bridge reads (src/m32_steam.c).
//!
//! ```text
//! steamgen --sdk <macOS SDK> --out <file> <steamworks_sdk_<ver> dir>...
//! ```
//!
//! A 32-bit Mac game's libsteam_api asks Steam's client for interfaces by version string (SteamUser018, ...) and
//! calls their virtual methods.  There is no 32-bit client any more, so m32 hands the game objects whose vtables
//! cross into the 64-bit one, and it needs every method of every interface version in vtable order, with its i386
//! and arm64 notations.  This tool parses each Steamworks header set twice, as i386 and as arm64 macOS C++, and
//! writes, for each interface class whose header defines its version macro, the first SDK declaring a version
//! string with the most methods winning: Valve appends methods to an interface without a new version string
//! (SteamUtils010 gained five in 1.64), which a game built against the shorter list never calls, and kept
//! STEAMCONTROLLER_INTERFACE_VERSION for an empty placeholder class in 1.24-1.26.  A longer list that is not the
//! shorter one with methods appended is reported:
//!
//! ```text
//! iface <version string> <class> <sdk dir name>
//! m <slot> <method> <i386 notation> <arm64 notation> [I|S]
//! bad <slot> <method> <reason>
//! ```
//!
//! Notations are m32's (src/m32_cross.c): a result class, then the argument classes in parentheses, `this` first.
//! Itanium vtables list virtual methods in declaration order, a virtual destructor taking two slots.  CSteamID and
//! CGameID are 8-byte trivially copyable classes: passed and returned as a 64-bit integer is in both ABIs (Darwin
//! i386 returns 8-byte structures in edx:eax).  I marks a method returning an interface, which the bridge wraps by
//! the version string among its arguments; S one returning a C string, which it copies into guest memory.  A
//! function pointer, a structure by value of another size or one holding floats is `bad`: that slot answers 0.
//!
//! The headers are Valve's (Steamworks SDK license); they are read here and never copied into the output, which
//! holds only names and notations.  tools/steamgen.sh fetches them from Valve's Proton at a pinned commit.

use std::ffi::c_int;
use std::fmt::Write;
use std::process::exit;

use sdkgen::cl::*;
use sdkgen::die_with;

macro_rules! die {
    ($($arg:tt)*) => { die_with("steamgen", format_args!("{}\n", format_args!($($arg)*))) };
}

// libclang's numbers for the cursor and type kinds a C++ header needs
const K_STRUCT: c_int = 2;
const K_CLASS: c_int = 4;
const K_CXXMETHOD: c_int = 21;
const K_NAMESPACE: c_int = 22;
const K_CONSTRUCTOR: c_int = 24;
const K_DESTRUCTOR: c_int = 25;
const K_BASE: c_int = 44;
const T_VOID: c_int = 2;
const T_BOOL: c_int = 3;
const T_CHAR_U: c_int = 4;
const T_UCHAR: c_int = 5;
const T_USHORT: c_int = 8;
const T_UINT: c_int = 9;
const T_ULONG: c_int = 10;
const T_ULONGLONG: c_int = 11;
const T_CHAR_S: c_int = 13;
const T_SCHAR: c_int = 14;
const T_SHORT: c_int = 16;
const T_INT: c_int = 17;
const T_LONG: c_int = 18;
const T_LONGLONG: c_int = 19;
const T_FLOAT: c_int = 21;
const T_DOUBLE: c_int = 22;
const T_POINTER: c_int = 101;
const T_LVALUEREF: c_int = 103;
const T_RECORD: c_int = 105;
const T_ENUM: c_int = 106;
const T_FUNCPROTO: c_int = 111;

/// What the bridge does with a method's result.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Flag {
    /// An interface, which it wraps.
    Interface,
    /// A C string, which it copies into guest memory.
    Str,
    /// A record it returns itself (src/m32_steam.c sp_record): its size, and how arm64 returns it.
    Record { size: i64, class: char },
}

impl Flag {
    fn letter(self) -> char {
        match self {
            Flag::Interface => 'I',
            Flag::Str => 'S',
            Flag::Record { .. } => 'R',
        }
    }
}

type Bad = &'static str;

struct Method {
    name: String,
    /// The notation, or why the slot is bad.
    note: Result<String, Bad>,
    /// What happens to the result.
    flag: Option<Flag>,
}

struct Class {
    name: String,
    methods: Vec<Method>,
}

struct Iface {
    version: String,
    class: String,
    sdk: String,
    text: String,
    /// Each slot without its method's name, for comparing.
    sig: String,
    slots: usize,
}

fn canon_of_field(c: CXCursor) -> CXType {
    clang_getCanonicalType(clang_getCursorType(c))
}

extern "C" fn float_field(c: CXCursor, d: CXClientData) -> c_int {
    let t = canon_of_field(c);
    if t.kind == T_FLOAT || t.kind == T_DOUBLE || (t.kind == T_RECORD && has_float(t)) {
        // SAFETY: `d` is the `&mut bool` that `has_float` passed to `visit_fields`.
        unsafe { *d.cast::<bool>() = true };
    }
    CXVISIT_CONTINUE
}

fn has_float(rec: CXType) -> bool {
    let mut f = false;
    visit_fields(rec, float_field, (&raw mut f).cast());
    f
}

#[derive(Default)]
struct Fields {
    all: usize,
    floats: usize,
    doubles: usize,
}

extern "C" fn count_field(c: CXCursor, d: CXClientData) -> c_int {
    // SAFETY: `d` is the `&mut Fields` that `return_class` passed to `visit_fields`.
    let f = unsafe { &mut *d.cast::<Fields>() };
    let kind = canon_of_field(c).kind;
    f.all += 1;
    f.floats += usize::from(kind == T_FLOAT);
    f.doubles += usize::from(kind == T_DOUBLE);
    CXVISIT_CONTINUE
}

/// How arm64 returns a record of up to 16 bytes: in s0-s3 when its fields are all floats (f), in d0-d3 when all
/// doubles (d), otherwise in x0 and x1 (x).  An array or a record among the fields counts as x.
fn return_class(rec: CXType) -> char {
    let mut f = Fields::default();
    visit_fields(rec, count_field, (&raw mut f).cast());
    match f.all {
        1..=4 if f.floats == f.all => 'f',
        1..=4 if f.doubles == f.all => 'd',
        _ => 'x',
    }
}

extern "C" fn own_copy(c: CXCursor, _parent: CXCursor, d: CXClientData) -> c_int {
    let copies = || clang_CXXConstructor_isCopyConstructor(c) != 0 || clang_CXXConstructor_isMoveConstructor(c) != 0;
    let special = (c.kind == K_CONSTRUCTOR && copies()) || c.kind == K_DESTRUCTOR;
    if special && clang_CXXMethod_isDefaulted(c) == 0 {
        // SAFETY: `d` is the `&mut bool` that `trivially_copied` passed to `visit_children`.
        unsafe { *d.cast::<bool>() = true };
    }
    CXCHILDVISIT_CONTINUE
}

/// A record a call passes as its bytes has no copy or move constructor and no destructor of its own (CSteamID and
/// CGameID have none); with one, both ABIs pass a hidden reference to a copy instead.  Its own members only, not its
/// fields' or bases'.
fn trivially_copied(rec: CXType) -> bool {
    let mut own = false;
    visit_children(clang_getTypeDeclaration(rec), own_copy, (&raw mut own).cast());
    !own
}

fn record_name(t: CXType) -> String {
    cx(clang_getCursorSpelling(clang_getTypeDeclaration(t)))
}

/// The class of one type, with what happens to it as a result.
fn type_class(t: CXType, is_result: bool) -> Result<(char, Option<Flag>), Bad> {
    let c = clang_getCanonicalType(t);
    let size = clang_Type_getSizeOf(c);
    let wide = |long, int| if size == 8 { long } else { int };
    let class = match c.kind {
        T_VOID if is_result => 'v',
        T_VOID => return Err("void-argument"),
        T_BOOL | T_CHAR_U | T_UCHAR => 'B',
        T_CHAR_S | T_SCHAR => 'b',
        T_USHORT => 'H',
        T_SHORT => 'h',
        T_UINT => 'u',
        T_INT => 'i',
        T_ULONG => wide('L', 'u'),
        T_LONG => wide('l', 'i'),
        T_ULONGLONG => 'L',
        T_LONGLONG => 'l',
        T_FLOAT => 'f',
        T_DOUBLE => 'd',
        T_ENUM => match size {
            4 => 'i',
            2 => 'h',
            1 => 'b',
            _ => return Err("enum-width"),
        },
        T_LVALUEREF => 'p',
        T_POINTER => return pointer_class(clang_getCanonicalType(clang_getPointeeType(c)), is_result),
        T_RECORD => return record_class(c, size, is_result),
        _ => return Err("unsupported-type"),
    };
    Ok((class, None))
}

fn pointer_class(p: CXType, is_result: bool) -> Result<(char, Option<Flag>), Bad> {
    let interface = || p.kind == T_RECORD && record_name(p).starts_with("ISteam");
    if p.kind == T_FUNCPROTO {
        return Err("function-pointer");
    }
    let flag = if is_result && (p.kind == T_CHAR_S || p.kind == T_CHAR_U) {
        Some(Flag::Str)
    } else if is_result && interface() {
        Some(Flag::Interface)
    } else {
        None
    };
    // an ISteam...Response the client calls back through its vtable
    if !is_result && interface() && record_name(p).ends_with("Response") {
        return Err("callback-object");
    }
    Ok(('p', flag))
}

fn record_class(c: CXType, size: i64, is_result: bool) -> Result<(char, Option<Flag>), Bad> {
    if !trivially_copied(c) {
        return Err("copied-by-constructor");
    }
    match size {
        8 if !has_float(c) => Ok(('L', None)),
        4 if !has_float(c) => Ok(('u', None)),
        1..=64 if is_result && size != 4 && size != 8 => {
            let class = return_class(c);
            Ok(('v', Some(Flag::Record { size, class })))
        }
        _ => Err("struct-by-value"),
    }
}

/// A virtual method: its notation, `this` first.
fn method(c: CXCursor) -> Method {
    let name = cx(clang_getCursorSpelling(c));
    let (result, mut flag) = match type_class(clang_getCursorResultType(c), true) {
        Ok(r) => r,
        Err(bad) => {
            let note = Err(bad);
            return Method { name, note, flag: None };
        }
    };
    let args = (0..clang_Cursor_getNumArguments(c)).map(|i| {
        let t = clang_getCursorType(clang_Cursor_getArgument(c, i as u32));
        type_class(t, false).map(|(class, _)| class)
    });
    let note = args
        .collect::<Result<String, Bad>>()
        .map(|args| format!("{result}(p{args})"));
    // GetISteamGenericInterface and the DEPRECATED_ ones return void *, but an interface all the same
    if note.is_ok() && result == 'p' && name.contains("GetISteam") {
        flag = Some(Flag::Interface);
    }
    Method { name, note, flag }
}

extern "C" fn method_visit(c: CXCursor, _parent: CXCursor, d: CXClientData) -> c_int {
    // SAFETY: `d` is the `&mut Class` that `class_visit` passed to `visit_children`.
    let class = unsafe { &mut *d.cast::<Class>() };
    if c.kind == K_BASE {
        // its virtual methods would take slots before these, as many as it has
        die!(
            "{} derives from another class, whose vtable slots steamgen does not count",
            class.name
        );
    }
    if (c.kind != K_DESTRUCTOR && c.kind != K_CXXMETHOD) || clang_CXXMethod_isVirtual(c) == 0 {
        return CXCHILDVISIT_CONTINUE;
    }
    if c.kind == K_DESTRUCTOR {
        class.methods.extend([(); 2].map(|()| Method {
            name: "~".to_string(),
            note: Err("destructor"),
            flag: None,
        }));
        return CXCHILDVISIT_CONTINUE;
    }
    class.methods.push(method(c));
    CXCHILDVISIT_CONTINUE
}

extern "C" fn class_visit(c: CXCursor, _parent: CXCursor, d: CXClientData) -> c_int {
    // SAFETY: `d` is the `&mut Vec<Class>` that `parse` passed to `visit_children`.
    let classes = unsafe { &mut *d.cast::<Vec<Class>>() };
    if c.kind == K_NAMESPACE {
        return CXCHILDVISIT_RECURSE;
    }
    if (c.kind != K_CLASS && c.kind != K_STRUCT) || clang_isCursorDefinition(c) == 0 {
        return CXCHILDVISIT_CONTINUE;
    }
    let name = cx(clang_getCursorSpelling(c));
    if name.starts_with("ISteam") && !classes.iter().any(|k| k.name == name) {
        let mut class = Class {
            name,
            methods: Vec::new(),
        };
        visit_children(c, method_visit, (&raw mut class).cast());
        classes.push(class);
    }
    CXCHILDVISIT_CONTINUE
}

/// The headers in a directory, in the order the directory lists them.
fn header_names(dir: &str) -> Vec<String> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.len() >= 3 && n.ends_with(".h"))
        .collect()
}

/// The interface classes a header set declares for `target`; none if it does not parse.
fn parse(index: CXIndex, dir: &str, target: &str, sdk: &str, headers: &[String]) -> Vec<Class> {
    let mut src = String::from("#include \"steam_api.h\"\n");
    for h in headers {
        if h.starts_with("isteam") || h == "steam_gameserver.h" {
            let _ = writeln!(src, "#include \"{h}\"");
        }
    }
    let args = [
        "-x",
        "c++",
        "-std=c++11",
        "-fsyntax-only",
        "-target",
        target,
        "-isysroot",
        sdk,
        "-I",
        dir,
        "-Wno-everything",
        "-DPOSIX",
        "-DOSX",
    ]
    .map(String::from);
    let mut classes: Vec<Class> = Vec::new();
    if let Some(tu) = parse_or_none(index, "steamgen.cpp", &args, &src) {
        visit_children(
            clang_getTranslationUnitCursor(tu),
            class_visit,
            (&raw mut classes).cast(),
        );
        clang_disposeTranslationUnit(tu);
    }
    classes
}

/// `#define <BASE>_INTERFACE_VERSION<suffix> "<string>"`: the base and the string.
fn version_macro(line: &str) -> Option<(&str, &str)> {
    let rest = line
        .trim_start_matches([' ', '\t'])
        .strip_prefix("#define")?
        .trim_ascii_start();
    let (base, rest) = rest.split_at(rest.find(|c: char| !c.is_ascii_alphanumeric())?);
    let string = rest
        .strip_prefix("_INTERFACE_VERSION")?
        .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
        .trim_ascii_start()
        .strip_prefix('"')?;
    let version = string.split('"').next()?;
    (!base.is_empty() && !version.is_empty()).then_some((base, version))
}

/// The database lines of an interface's slots, and the slots without their names.
fn slot_lines(x86: &Class, arm: &Class) -> (String, String) {
    let (mut text, mut sig) = (String::new(), String::new());
    for (slot, (x, a)) in x86.methods.iter().zip(&arm.methods).enumerate() {
        let (name, letter) = (&x.name, x.flag.map_or('-', Flag::letter));
        let line = match (&x.note, &a.note) {
            (Err(bad), _) | (_, Err(bad)) => Err(*bad),
            (Ok(guest), Ok(host)) => match (x.flag, a.flag) {
                // R<size><class>: the record's i386 size, and how arm64 returns it
                (Some(Flag::Record { size, .. }), Some(Flag::Record { size: s, class })) if s == size => {
                    Ok((guest, host, format!(" R{size}{class}")))
                }
                // the record's i386 and arm64 sizes differ: no byte copy will do
                (Some(Flag::Record { .. }), _) => Err("record-layout"),
                (Some(_), _) => Ok((guest, host, format!(" {letter}"))),
                (None, _) => Ok((guest, host, String::new())),
            },
        };
        let _ = match line {
            Ok((guest, host, flag)) => {
                let _ = write!(sig, "{guest} {host} {letter}|");
                writeln!(text, "m {slot} {name} {guest} {host}{flag}")
            }
            Err(bad) => {
                let _ = write!(sig, "bad  {letter}|");
                writeln!(text, "bad {slot} {name} {bad}")
            }
        };
    }
    (text, sig)
}

/// Adds the interfaces whose version strings a header set defines, a longer list of methods winning.
fn versions(ifaces: &mut Vec<Iface>, dir: &str, headers: &[String], x86: &[Class], arm: &[Class], sdk: &str) {
    for h in headers {
        let Ok(contents) = std::fs::read(format!("{dir}/{h}")) else {
            continue;
        };
        for line in String::from_utf8_lossy(&contents).split_inclusive('\n') {
            let Some((base, version)) = version_macro(line) else {
                continue;
            };
            // BASE is the class name without its I, upper case
            let Some(kx) = x86.iter().rfind(|k| k.name[1..].to_ascii_uppercase() == base) else {
                continue;
            };
            let twin = arm.iter().rfind(|k| k.name == kx.name);
            let Some(ka) = twin.filter(|k| k.methods.len() == kx.methods.len()) else {
                eprintln!("steamgen: {sdk} {version}: the arm64 parse differs, skipped");
                continue;
            };
            let (text, sig) = slot_lines(kx, ka);
            let new = Iface {
                version: version.to_string(),
                class: kx.name.clone(),
                sdk: sdk.to_string(),
                text,
                sig,
                slots: kx.methods.len(),
            };
            match ifaces.iter_mut().find(|f| f.version == version) {
                None => ifaces.push(new),
                Some(f) if new.slots > f.slots => {
                    if !new.sig.starts_with(&f.sig) {
                        eprintln!(
                            "steamgen: {version} in {sdk} is not {}'s with methods appended; taking the longer",
                            f.sdk
                        );
                    }
                    *f = new;
                }
                Some(f) => {
                    if !f.sig.starts_with(&new.sig) {
                        eprintln!(
                            "steamgen: {version} in {sdk} is not a prefix of {}'s; keeping {}",
                            f.sdk, f.sdk
                        );
                    }
                }
            }
        }
    }
}

fn main() {
    let (mut sdk, mut out) = (None, None);
    let mut args = std::env::args().skip(1).peekable();
    while let Some(flag) = args.next_if(|a| a.starts_with('-')) {
        let Some(value) = args.next() else {
            die!("missing value for {flag}")
        };
        match flag.as_str() {
            "--sdk" => sdk = Some(value),
            "--out" => out = Some(value),
            _ => die!("unknown option {flag}"),
        }
    }
    let dirs: Vec<String> = args.collect();
    let (Some(sdk), Some(out), false) = (sdk, out, dirs.is_empty()) else {
        die!("usage: steamgen --sdk <macOS SDK> --out <file> <steamworks_sdk dir>...")
    };
    if std::fs::write(&out, "").is_err() {
        die!("cannot write {out}");
    }
    if let Err(e) = load() {
        die!("{e}");
    }
    let mut ifaces = Vec::new();
    let index = clang_createIndex(0, 0);
    for dir in &dirs {
        let name = dir.rsplit('/').next().unwrap_or(dir);
        let headers = header_names(dir);
        if headers.is_empty() {
            continue;
        }
        let x86 = parse(index, dir, "i386-apple-macos10.7", &sdk, &headers);
        let arm = parse(index, dir, "arm64-apple-macos11", &sdk, &headers);
        versions(&mut ifaces, dir, &headers, &x86, &arm, name);
    }
    clang_disposeIndex(index);
    let mut text = String::from(
        "# m32 Steam bridge interfaces, generated by tools/steamgen.sh from the Steamworks headers: not for committing\n",
    );
    for f in &ifaces {
        let _ = write!(text, "iface {} {} {}\n{}", f.version, f.class, f.sdk, f.text);
    }
    if std::fs::write(&out, text).is_err() {
        die!("cannot write {out}");
    }
    eprintln!("steamgen: {} interface versions", ifaces.len());
    exit(i32::from(ifaces.is_empty()));
}

#[cfg(test)]
mod tests {
    use super::version_macro;

    #[test]
    fn version_macros() {
        let plain = "#define STEAMUSER_INTERFACE_VERSION \"SteamUser018\"\n";
        assert_eq!(version_macro(plain), Some(("STEAMUSER", "SteamUser018")));
        let suffixed = "  #define STEAMUTILS_INTERFACE_VERSION_010\t\"SteamUtils010\" // x\n";
        assert_eq!(version_macro(suffixed), Some(("STEAMUTILS", "SteamUtils010")));
        assert_eq!(version_macro("#define STEAM_USER_INTERFACE_VERSION \"x\"\n"), None);
        assert_eq!(version_macro("#define STEAMUSER_INTERFACE_VERSION 18\n"), None);
        assert_eq!(version_macro("// STEAMUSER_INTERFACE_VERSION \"x\"\n"), None);
    }
}
