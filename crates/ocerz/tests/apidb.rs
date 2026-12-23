//! The API database reader, checked against files written for each rule.
//!
//! The first half drives apidb_parse directly.  One file carries every record kind, comments and blank lines between them,
//! a shape in two versions, one struct record ahead of the fn and shape records it names and one after them, and a final
//! line with no newline, and every field of every record is read back.  Then every rule is broken in a file of its own
//! that is otherwise valid, and each refusal is asserted to be null and to say exactly path:line: and the rule, so a
//! parser that refuses for the wrong reason, or names the wrong line, fails as surely as one that accepts.  The generated
//! databases are parsed the same way.
//!
//! The second half is the part that happens once per process: the choice of root and version directory, and the
//! per-install-name cache.  Each scenario therefore runs in a forked child.  The directory holds 10.9, 10.10, 10.13,
//! 10.13.5, 26.6 and 27.0, next to names that must be ignored - a README, a file named 28.0, a directory named latest, a
//! hidden directory, and 10.256 and 70000.0, which only a reader that lets a component overflow its packed field would
//! take for versions - and each version directory's file says in its sdk record which directory it came from.  10.10 is
//! there because it sorts below 10.9 as a string and above it as a version.  Every minimum OS is packed the way Mach-O
//! packs it.
//!
//! The default root, runtime/apis beside the executable, is checked by copying this binary into a temporary directory that
//! has such a root beside it and running the copy.  `harness = false`: the children fork and the copy takes an argument.

mod common;

use core::ffi::{CStr, c_char};
use ocerz::apidb::*;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const HEAD: &str = "ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\n";

/// (file, the line refused, the rule).
#[rustfmt::skip]
const REFUSALS: &[(&str, u32, &str)] = &[
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstub\t_a x\n", 4, "the line contains the control character 0x09"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstub _a x\r\n", 4, "the line contains the control character 0x0d"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\n stub _a x\n", 4, "the line starts with a space"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstub _a x \n", 4, "the line ends with a space, and nothing may follow the last field"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstub  _a x\n", 4, "two fields are separated by more than one space"),
    ("library /usr/lib/libTest.dylib\n", 1, "the first record is not the header 'ocerz-apidb 1'"),
    ("# c\n\nocerz-apidb 2\n", 3, "the header declares format 2, and this ocerz reads format 1"),
    ("ocerz-apidb 1 extra\n", 1, "the first record is not the header 'ocerz-apidb 1'"),
    ("ocerz-apidb 1\nsdk macos 27.0\n", 2, "the second record is not 'library <install-name>'"),
    ("ocerz-apidb 1\nlibrary a b\n", 2, "the second record is not 'library <install-name>'"),
    ("ocerz-apidb 1\nlibrary /x\nsdk ios 27.0\n", 3, "the third record is not 'sdk macos <version>'"),
    ("ocerz-apidb 1\nlibrary /x\nstub _a x\n", 3, "the third record is not 'sdk macos <version>'"),
    ("ocerz-apidb 1\nlibrary /x\nsdk macos 27.x\n", 3, "the sdk version 27.x is not X, X.Y or X.Y.Z in decimal"),
    ("ocerz-apidb 1\nlibrary /x\nsdk macos 1.2.3.4\n", 3, "the sdk version 1.2.3.4 is not X, X.Y or X.Y.Z in decimal"),
    ("ocerz-apidb 1\nlibrary /x\nsdk macos 10.256\n", 3, "the sdk version 10.256 is not X, X.Y or X.Y.Z in decimal"),
    ("", 1, "the file ends before its ocerz-apidb header record"),
    ("# only a comment\n", 1, "the file ends before its ocerz-apidb header record"),
    ("ocerz-apidb 1\n", 1, "the file ends before its library record"),
    ("ocerz-apidb 1\nlibrary /x\n\n", 3, "the file ends before its sdk record"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a\n", 4, "a fn record has 3 fields, want 4: fn <export> <host-symbol> <signature>"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a i(p) x\n", 4, "a fn record has 5 fields, want 4"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a x(p)\n", 4, "fn _a is declared x(p), which is not a signature in the notation abi.h defines"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a v(s)\n", 4, "fn _a is declared v(s), which is not a signature"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a i(p\n", 4, "fn _a is declared i(p, which is not a signature"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a v(pppppppppppppppppp)\n", 4, "fn _a is declared v(pppppppppppppppppp), which is not"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\ndata _a\n", 4, "a data record has 2 fields, want 3: data <export> <host-symbol>"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nvar _a 8\n", 4, "a var record has 3 fields, want 4: var <export> <bytes> <filler>"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nvar _a 0 stack_guard\n", 4, "var _a is 0 bytes, want a decimal count from 1 to 1048576"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nvar _a 8b stack_guard\n", 4, "var _a is 8b bytes, want a decimal count"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nvar _a 08 stack_guard\n", 4, "var _a is 08 bytes, want a decimal count"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nvar _a 1048577 stack_guard\n", 4, "var _a is 1048577 bytes, want a decimal count"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nspecial _a\n", 4, "a special record has 2 fields, want 3: special <export> <handler>"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstub _a\n", 4, "a stub record has 2 fields, want 3: stub <export> <reason>"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstub _a two words\n", 4, "a stub record has 4 fields, want 3"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S 0\n", 4, "a shape record has 3 fields, want at least 4"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S v0 1 -\n", 4, "shape S has version v0, want a decimal number"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S 0 0\n", 4, "shape S version 0 is 0 words long, want a decimal count from 1 to 16"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S 0 17 - - - - - - - - - - - - - - - - -\n", 4, "shape S version 0 is 17 words long, want a decimal count from 1 to 16"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S 0 3 - -\n", 4, "shape S version 0 declares 3 words and lists 2"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S 0 1 - -\n", 4, "shape S version 0 declares 1 words and lists 2"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S 0 30 - - - - - - - - - - - - - - - - - - - - - - - - - - - - - -\n", 4, "a shape record has 34 fields, and a shape may have at most 16 words"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S 0 2 - q(p)\n", 4, "word 1 of shape S version 0 is q(p), which is neither - nor a signature abi.h can call back through"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S 0 1 v(c{v()})\n", 4, "word 0 of shape S version 0 is v(c{v()}), which is neither"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S 0 1 v(pppppppppppppppppppppp)\n", 4, "word 0 of shape S version 0 is v(pppppppppppppppppppppp), which is neither"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S 1 1 -\nshape T 1 1 -\nshape S 1 2 - -\n", 6, "shape S version 1 is already declared on line 4"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstruct _a 1\n", 4, "a struct record has 3 fields, want 4: struct <export> <argpos> <shape-name>"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstruct _a x S\n", 4, "struct _a names argument x, want a decimal position from 0 to 15"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstruct _a 16 S\n", 4, "struct _a names argument 16, want a decimal position from 0 to 15"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstruct _a 0 S\nshape S 0 1 -\n", 4, "struct names _a, which no fn record declares"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nshape S 0 1 -\nstub _a x\nstruct _a 0 S\n", 6, "struct names _a, which is a stub record on line 5, not a fn record"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstruct _a 0 S\nfn _a a v(p)\n", 4, "struct names shape S, which no shape record declares"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a v(ip)\nshape S 0 1 -\nstruct _a 0 S\n", 6, "struct binds argument 0 of _a, which its signature v(ip) does not declare as a pointer"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a v(ip)\nshape S 0 1 -\nstruct _a 2 S\n", 6, "struct binds argument 2 of _a, which its signature v(ip) does not declare as a pointer"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstruct _a 1 S\nfn _a a v(pp)\nshape S 0 1 -\nstruct _a 1 S\n", 7, "argument 1 of _a is already bound to a shape on line 4"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a v(ppp)\nshape S 0 1 -\nstruct _a 0 S\nstruct _a 1 S\nstruct _a 2 S\n", 8, "_a already has the 2 struct records one fn may have"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a v()\n\n# c\nstub _a x\n", 7, "export _a is already declared, as fn, on line 4"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\ndata _a a\nvar _a 8 stack_guard\n", 5, "export _a is already declared, as data, on line 4"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstub _a x\nstub _a y\n", 5, "export _a is already declared, as stub, on line 4"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nspecial _a exit\nfn _a a v()\n", 5, "export _a is already declared, as special, on line 4"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfunc _a a v()\n", 4, "func is not a record kind; want fn, data, var, special, stub, shape, struct or inplace"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\ninplace _a 0 64\n", 4, "an inplace record has 4 fields, want 5: inplace <export> <argpos> <offset> <signature>"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\ninplace _a x 64 v(p)\n", 4, "inplace _a names argument x, want a decimal position from 0 to 15"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\ninplace _a 0 5 v(p)\n", 4, "inplace _a names offset 5, want a multiple of 8 from 0 to 4088"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\ninplace _a 0 4096 v(p)\n", 4, "inplace _a names offset 4096, want a multiple of 8 from 0 to 4088"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\ninplace _a 0 64 nope\n", 4, "inplace _a gives the signature nope, which is not notation"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\ninplace _a 0 64 v(p)\n", 4, "inplace names _a, which no fn record declares"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nstub _a x\ninplace _a 0 64 v(p)\n", 5, "inplace names _a, which is a stub record on line 4, not a fn record"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a v(ip)\ninplace _a 0 64 v(p)\n", 5, "inplace binds argument 0 of _a, which its signature v(ip) does not declare as a pointer"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a v(p)\ninplace _a 0 64 v(p)\ninplace _a 0 64 v(pp)\n", 6, "offset 64 of argument 0 of _a is already converted in place"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a v(p)\nshape S 0 1 -\nstruct _a 0 S\ninplace _a 0 64 v(p)\n", 7, "argument 0 of _a is bound to a shape, which copies it, and cannot also be converted in place"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nfn _a a v(p)\ninplace _a 0 0 v(p)\ninplace _a 0 8 v(p)\ninplace _a 0 16 v(p)\ninplace _a 0 24 v(p)\ninplace _a 0 32 v(p)\n", 9, "_a already has the 4 inplace records one fn may have"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nlibrary /y\n", 4, "a library record may appear only once, in the header"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nsdk macos 26.0\n", 4, "a sdk record may appear only once, in the header"),
    ("ocerz-apidb 1\nlibrary /usr/lib/libTest.dylib\nsdk macos 27.0\nocerz-apidb 1\n", 4, "a ocerz-apidb record may appear only once, in the header"),
];

fn committed() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime/apis/macos");
    let newest = std::fs::read_dir(&base)
        .ok()
        .and_then(|d| d.filter_map(Result::ok).map(|e| e.path()).max());
    let Some(dir) = newest else {
        check!(false, "no generated databases in {} (make apis)", base.display());
        return;
    };
    let files = [
        ("libSystem.B.dylib.api", "/usr/lib/libSystem.B.dylib"),
        (
            "CoreFoundation.api",
            "/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation",
        ),
        (
            "ExceptionHandling.api",
            "/System/Library/Frameworks/ExceptionHandling.framework/Versions/A/ExceptionHandling",
        ),
        (
            "LatentSemanticMapping.api",
            "/System/Library/Frameworks/LatentSemanticMapping.framework/Versions/A/LatentSemanticMapping",
        ),
        (
            "GLKit.api",
            "/System/Library/Frameworks/GLKit.framework/Versions/A/GLKit",
        ),
        (
            "ICADevices.api",
            "/System/Library/Frameworks/ICADevices.framework/Versions/A/ICADevices",
        ),
        (
            "MLCompute.api",
            "/System/Library/Frameworks/MLCompute.framework/Versions/A/MLCompute",
        ),
        (
            "ParavirtualizedGraphics.api",
            "/System/Library/Frameworks/ParavirtualizedGraphics.framework/Versions/A/ParavirtualizedGraphics",
        ),
        (
            "ReplayKit.api",
            "/System/Library/Frameworks/ReplayKit.framework/Versions/A/ReplayKit",
        ),
        (
            "InputMethodKit.api",
            "/System/Library/Frameworks/InputMethodKit.framework/Versions/A/InputMethodKit",
        ),
        (
            "SyncServices.api",
            "/System/Library/Frameworks/SyncServices.framework/Versions/A/SyncServices",
        ),
        ("libpcap.A.dylib.api", "/usr/lib/libpcap.A.dylib"),
        (
            "AdSupport.api",
            "/System/Library/Frameworks/AdSupport.framework/Versions/A/AdSupport",
        ),
        (
            "AppTrackingTransparency.api",
            "/System/Library/Frameworks/AppTrackingTransparency.framework/Versions/A/AppTrackingTransparency",
        ),
        (
            "CalendarStore.api",
            "/System/Library/Frameworks/CalendarStore.framework/Versions/A/CalendarStore",
        ),
        (
            "ExecutionPolicy.api",
            "/System/Library/Frameworks/ExecutionPolicy.framework/Versions/A/ExecutionPolicy",
        ),
        (
            "FinderSync.api",
            "/System/Library/Frameworks/FinderSync.framework/Versions/A/FinderSync",
        ),
        (
            "InstantMessage.api",
            "/System/Library/Frameworks/InstantMessage.framework/Versions/A/InstantMessage",
        ),
        (
            "IntentsUI.api",
            "/System/Library/Frameworks/IntentsUI.framework/Versions/A/IntentsUI",
        ),
        (
            "MediaLibrary.api",
            "/System/Library/Frameworks/MediaLibrary.framework/Versions/A/MediaLibrary",
        ),
        (
            "MultipeerConnectivity.api",
            "/System/Library/Frameworks/MultipeerConnectivity.framework/Versions/A/MultipeerConnectivity",
        ),
        (
            "NotificationCenter.api",
            "/System/Library/Frameworks/NotificationCenter.framework/Versions/A/NotificationCenter",
        ),
        (
            "Social.api",
            "/System/Library/Frameworks/Social.framework/Versions/A/Social",
        ),
    ];
    for (file, install_name) in files {
        let path = dir.join(file);
        let Ok(text) = std::fs::read(&path) else {
            check!(false, "cannot read {}", path.display());
            continue;
        };
        match parse(file, &text) {
            Ok(lib) => {
                check!(
                    s(lib.install_name) == install_name,
                    "{file} describes {}",
                    s(lib.install_name)
                );
                check!(lib.nentries > 0, "{file} declares nothing");
            }
            Err(e) => {
                check!(false, "the generated {file} is refused: {e}");
            }
        }
    }
}

fn s<'a>(p: *const c_char) -> &'a str {
    if p.is_null() {
        return "(null)";
    }
    // SAFETY: a C string of the database's.
    unsafe { CStr::from_ptr(p).to_str().unwrap_or("(not UTF-8)") }
}

fn cs(t: &str) -> std::ffi::CString {
    std::ffi::CString::new(t).unwrap()
}

/// apidb_parse of `text` with an error buffer: the library, or what it refused it with.
fn parse(path: &str, text: &[u8]) -> Result<&'static ApiLibrary, String> {
    let path = cs(path);
    let mut err = [0 as c_char; 512];
    err[0] = b'?' as c_char;
    // SAFETY: a C string, `len` readable bytes and a buffer of its length; libraries live for the process.
    unsafe {
        let lib = apidb_parse(
            path.as_ptr(),
            text.as_ptr().cast(),
            text.len(),
            err.as_mut_ptr(),
            err.len(),
        );
        match lib.as_ref() {
            Some(lib) => {
                check!(
                    err[0] == 0,
                    "a successful parse left {:?} in the error buffer",
                    s(err.as_ptr())
                );
                Ok(lib)
            }
            None => Err(s(err.as_ptr()).to_string()),
        }
    }
}

fn entries(lib: &ApiLibrary) -> &[ApiEntry] {
    // SAFETY: the library's entries.
    unsafe { core::slice::from_raw_parts(lib.entries, lib.nentries as usize) }
}

fn find<'a>(lib: &'a ApiLibrary, name: &str) -> Option<&'a ApiEntry> {
    let name = cs(name);
    // SAFETY: a library and a C string.
    unsafe { apidb_find(lib, name.as_ptr()).as_ref() }
}

fn shape<'a>(lib: &'a ApiLibrary, name: &str, version: u64) -> Option<&'a ApiShape> {
    let name = cs(name);
    // SAFETY: a library and a C string.
    unsafe { apidb_shape(lib, name.as_ptr(), version).as_ref() }
}

fn test_records() {
    let text = [
        "# a comment before the header",
        "",
        "ocerz-apidb 1",
        "# between header records",
        "library /System/Library/Frameworks/Test.framework/Versions/A/Test",
        "sdk macos 26.6.1",
        "struct _MakeThing 2 ThingCallBacks",
        "fn _MakeThing MakeThing p(plpp)",
        "",
        "data _kThingDefault kThingDefault",
        "var ___guard 8 stack_guard",
        "special _exit exit",
        "stub _printf variadic",
        "stub dyld_stub_binder override",
        "shape ThingCallBacks 0 3 - p(p) v(p)",
        "shape ThingCallBacks 1 4 - p(p) v(p) B(pp)",
        "fn _Other Other d(dp)",
        "struct _MakeThing 3 ThingCallBacks",
        "struct _Other 1 ThingCallBacks",
        "inplace _Stream 0 64 p(puu)",
        "fn _Stream Stream i(pi)",
        "inplace _Stream 0 72 v(pp)",
    ]
    .join("\n");
    let lib = match parse("t.api", text.as_bytes()) {
        Ok(l) => l,
        Err(e) => {
            check!(false, "the every-kind file was refused: {e}");
            return;
        }
    };
    check!(s(lib.path) == "t.api", "path is {}", s(lib.path));
    let want = "/System/Library/Frameworks/Test.framework/Versions/A/Test";
    check!(s(lib.install_name) == want, "install name is {}", s(lib.install_name));
    check!(s(lib.sdk_version) == "26.6.1", "sdk version is {}", s(lib.sdk_version));
    check!(lib.nentries == 8, "{} entries, want 8", lib.nentries);
    check!(lib.nshapes == 2, "{} shapes, want 2", lib.nshapes);
    if lib.nentries != 8 || lib.nshapes != 2 {
        return;
    }
    let order = [
        "_MakeThing",
        "_kThingDefault",
        "___guard",
        "_exit",
        "_printf",
        "dyld_stub_binder",
        "_Other",
        "_Stream",
    ];
    for (i, name) in order.iter().enumerate() {
        let e = &entries(lib)[i];
        check!(
            s(e.export_name) == *name,
            "entry {i} is {}, want {name}: not in file order",
            s(e.export_name)
        );
        check!(
            find(lib, name).is_some_and(|f| core::ptr::eq(f, e)),
            "find({name}) does not return entry {i}"
        );
    }
    let is = |name: &str, kind: u32| find(lib, name).filter(|e| e.kind as u32 == kind);

    let e = is("_MakeThing", API_FN);
    check!(
        e.is_some_and(|e| s(e.host) == "MakeThing"
            && s(e.sig) == "p(plpp)"
            && e.handler.is_null()
            && e.filler.is_null()
            && e.reason.is_null()
            && e.bytes == 0),
        "_MakeThing is not fn MakeThing p(plpp) with nothing else set"
    );
    check!(
        e.is_some_and(|e| e.nstructs == 2
            && e.structs[0].argpos == 2
            && s(e.structs[0].shape) == "ThingCallBacks"
            && e.structs[1].argpos == 3
            && s(e.structs[1].shape) == "ThingCallBacks"),
        "_MakeThing's struct records, one before it and one after, are not bound in order"
    );
    check!(
        is("_kThingDefault", API_DATA)
            .is_some_and(|e| s(e.host) == "kThingDefault" && e.sig.is_null() && e.nstructs == 0),
        "_kThingDefault is not data kThingDefault"
    );
    check!(
        is("___guard", API_VAR).is_some_and(|e| e.bytes == 8 && s(e.filler) == "stack_guard" && e.host.is_null()),
        "___guard is not var 8 stack_guard"
    );
    check!(
        is("_exit", API_SPECIAL).is_some_and(|e| s(e.handler) == "exit" && e.host.is_null()),
        "_exit is not special exit"
    );
    check!(
        is("_printf", API_STUB).is_some_and(|e| s(e.reason) == "variadic"),
        "_printf is not stub variadic"
    );
    check!(
        is("dyld_stub_binder", API_STUB).is_some_and(|e| s(e.reason) == "override"),
        "dyld_stub_binder, with no underscore, is not stub override"
    );
    let o = is("_Other", API_FN);
    check!(
        o.is_some_and(|e| e.nstructs == 1 && e.structs[0].argpos == 1),
        "_Other's struct record is not bound"
    );
    check!(
        o.is_some_and(|e| e.ninplace == 0),
        "_Other has inplace records, want none"
    );
    check!(
        is("_Stream", API_FN).is_some_and(|e| e.nstructs == 0
            && e.ninplace == 2
            && e.inplace[0].argpos == 0
            && e.inplace[0].offset == 64
            && s(e.inplace[0].sig) == "p(puu)"
            && e.inplace[1].argpos == 0
            && e.inplace[1].offset == 72
            && s(e.inplace[1].sig) == "v(pp)"),
        "_Stream's inplace records, one before it and one after, are not bound in order"
    );

    let (s0, s1) = (shape(lib, "ThingCallBacks", 0), shape(lib, "ThingCallBacks", 1));
    check!(
        s0.is_some_and(|x| x.version == 0
            && x.words == 3
            && x.word[0].is_null()
            && s(x.word[1]) == "p(p)"
            && s(x.word[2]) == "v(p)"),
        "ThingCallBacks version 0 is not - p(p) v(p)"
    );
    check!(
        s1.is_some_and(|x| x.version == 1 && x.words == 4 && x.word[0].is_null() && s(x.word[3]) == "B(pp)"),
        "ThingCallBacks version 1 is not - p(p) v(p) B(pp)"
    );
    check!(
        !matches!((s0, s1), (Some(a), Some(b)) if core::ptr::eq(a, b)),
        "both versions are the same record"
    );
    check!(
        shape(lib, "ThingCallBacks", 2).is_none(),
        "a version nobody declared resolved"
    );
    check!(
        shape(lib, "NoSuchShape", 0).is_none(),
        "a shape nobody declared resolved"
    );
    // SAFETY: a null library and a C string.
    unsafe {
        check!(
            apidb_shape(core::ptr::null(), c"ThingCallBacks".as_ptr(), 0).is_null(),
            "a shape in no library"
        );
    }
    check!(
        find(lib, "_NoSuchExport").is_none(),
        "an export nobody declared resolved"
    );
    check!(find(lib, "_MakeThin").is_none(), "a prefix of an export resolved");
    check!(find(lib, "MakeThing").is_none(), "a host symbol resolved as an export");
    // SAFETY: null arguments, refused.
    unsafe {
        check!(
            apidb_find(core::ptr::null(), c"_exit".as_ptr()).is_null(),
            "an export resolved in no library"
        );
        check!(
            apidb_find(lib, core::ptr::null()).is_null(),
            "a null export name resolved"
        );
    }

    let big = format!("{HEAD}shape Wide 7 16 - - - - - - - - - - - - - - - v()\n");
    let wide = parse("t.api", big.as_bytes());
    check!(
        wide.as_ref().is_ok_and(|w| w.nshapes == 1 && {
            // SAFETY: one shape.
            let x = unsafe { &*w.shapes };
            x.words == APIDB_SHAPE_WORDS as i32 && x.version == 7 && s(x.word[15]) == "v()"
        }),
        "a shape of exactly 16 words was not read: {:?}",
        wide.as_ref().err()
    );
    let none = parse("t.api", HEAD.as_bytes());
    check!(
        none.as_ref().is_ok_and(|n| n.nentries == 0 && n.nshapes == 0),
        "a file with a header and no records was refused: {:?}",
        none.as_ref().err()
    );
}

fn test_refusals() {
    for (i, (text, line, rule)) in REFUSALS.iter().enumerate() {
        let got = parse("dir/f.api", text.as_bytes());
        let want = format!("dir/f.api:{line}: {rule}");
        check!(got.is_err(), "case {i} ({rule}) was accepted");
        if let Err(e) = got {
            check!(e.starts_with(&want), "case {i}: refusal reads {e:?}, want {want:?}...");
        }
    }
    let nul = [HEAD.as_bytes(), b"stub _a\0b x\n"].concat();
    let got = parse("dir/f.api", &nul).err();
    check!(
        got.as_deref() == Some("dir/f.api:4: the line contains a NUL byte"),
        "a NUL byte was refused as {got:?}"
    );

    let mut small = [b'x' as c_char; 12];
    let junk = c"junk\n".as_ptr();
    // SAFETY: C strings and buffers of the lengths given.
    unsafe {
        let p = c"a-rather-long-path.api".as_ptr();
        check!(
            apidb_parse(p, junk, 5, small.as_mut_ptr(), 8).is_null(),
            "junk was accepted"
        );
        check!(
            small[7] == 0 && small[8] == b'x' as c_char,
            "a refusal overran an 8-byte error buffer"
        );
        let p = c"p".as_ptr();
        check!(
            apidb_parse(p, junk, 5, core::ptr::null_mut(), 0).is_null(),
            "junk was accepted with no buffer"
        );
        check!(
            apidb_parse(p, core::ptr::null(), 5, small.as_mut_ptr(), small.len()).is_null(),
            "no text accepted"
        );
    }
}

static ROOT: OnceLock<PathBuf> = OnceLock::new();

fn root() -> &'static Path {
    ROOT.get().unwrap()
}

/// Runs `f` in a forked child, whose failed checks fail this check.
fn in_child(what: &str, f: impl FnOnce()) {
    // SAFETY: the child runs `f` and exits with its verdict.
    unsafe {
        libc::fflush(core::ptr::null_mut());
        let pid = libc::fork();
        if pid == 0 {
            f();
            let failed = common::failed();
            libc::_exit(i32::from(failed != 0));
        }
        let mut status = 0;
        let ok = pid > 0 && libc::waitpid(pid, &mut status, 0) == pid && libc::WIFEXITED(status);
        check!(
            ok && libc::WEXITSTATUS(status) == 0,
            "{what}: the child failed (status {status:#x})"
        );
    }
}

fn write(path: &Path, text: &str) -> bool {
    std::fs::write(path, text).is_ok()
}

fn build_tree() -> PathBuf {
    let tmp = std::env::temp_dir().join(format!("ocerz-apidb-{}", std::process::id()));
    let macos = tmp.join("macos");
    std::fs::create_dir_all(&macos).unwrap();
    for v in ["10.9", "10.10", "10.13", "10.13.5", "26.6", "27.0"] {
        let dir = macos.join(v);
        std::fs::create_dir(&dir).unwrap();
        let t = format!("ocerz-apidb 1\nlibrary /usr/lib/libT.dylib\nsdk macos {v}\nstub _only_{v} x\n");
        write(&dir.join("libT.dylib.api"), &t);
        write(
            &dir.join("libBroken.dylib.api"),
            "ocerz-apidb 1\nlibrary /usr/lib/libBroken.dylib\nsdk macos 1\nnope\n",
        );
        write(
            &dir.join("libElse.dylib.api"),
            "ocerz-apidb 1\nlibrary /usr/lib/libSomethingElse.dylib\nsdk macos 1\n",
        );
    }
    for d in ["latest", ".hidden", "10.256", "70000.0"] {
        std::fs::create_dir(macos.join(d)).unwrap();
        write(
            &macos.join(d).join("libT.dylib.api"),
            "ocerz-apidb 1\nlibrary /usr/lib/libT.dylib\nsdk macos 99.0\n",
        );
    }
    write(&macos.join("28.0"), "not a directory\n");
    write(&macos.join("README"), "decoy\n");
    tmp
}

fn set_root(value: &str) {
    // SAFETY: a single-threaded child.
    unsafe { std::env::set_var("OCERZ_APIDB", value) };
}

fn dir() -> Option<String> {
    // SAFETY: a static or null.
    let d = unsafe { apidb_dir() };
    (!d.is_null()).then(|| s(d).to_string())
}

fn leaf(p: &str) -> &str {
    p.rsplit('/').next().unwrap_or(p)
}

fn library(name: &str) -> Option<&'static ApiLibrary> {
    let name = cs(name);
    // SAFETY: a C string; libraries live for the process.
    unsafe { apidb_library(name.as_ptr()).as_ref() }
}

fn choose(minos: u32, want: &str) {
    set_root(root().to_str().unwrap());
    apidb_set_minos(minos);
    let dir = dir();
    check!(
        dir.as_deref().map(leaf) == Some(want),
        "minos {minos:#x} was given {dir:?}, want {want}"
    );
    check!(
        dir.as_deref().is_some_and(|d| d.starts_with('/')),
        "the chosen directory {dir:?} is not absolute"
    );
    let lib = library("/usr/lib/libT.dylib");
    check!(
        lib.is_some_and(|l| s(l.sdk_version) == want),
        "libT came from the wrong directory, want {want}"
    );
    check!(
        lib.is_some_and(|l| find(l, &format!("_only_{want}")).is_some()),
        "libT does not export _only_{want}"
    );
}

fn test_selection() {
    let cases: [(u32, &str); 17] = [
        (0x0000_0000, "27.0"),
        (0x000a_0d00, "10.13"),
        (0x000a_0d04, "10.13"),
        (0x000a_0d05, "10.13.5"),
        (0x000a_0e00, "10.13.5"),
        (0x000a_0900, "10.9"),
        (0x000a_0901, "10.9"),
        (0x000a_0a00, "10.10"),
        (0x000a_0c00, "10.10"),
        (0x000a_0800, "10.9"),
        (0x000a_0000, "10.9"),
        (0x001a_0600, "26.6"),
        (0x001a_0700, "26.6"),
        (0x001b_0000, "27.0"),
        (0x001c_0000, "27.0"),
        (0x0063_0000, "27.0"),
        (0xffff_ffff, "27.0"),
    ];
    for (i, (minos, want)) in cases.into_iter().enumerate() {
        in_child(&format!("selection case {i}"), || choose(minos, want));
    }
}

fn choice_stands() {
    set_root(root().to_str().unwrap());
    apidb_set_minos(0x000a_0900);
    let first = dir();
    apidb_set_minos(0);
    let second = dir();
    check!(
        first.is_some() && second.as_deref().map(leaf) == Some("10.9"),
        "a later minimum OS moved it to {second:?}"
    );
    check!(
        library("/usr/lib/libT.dylib").is_some_and(|l| s(l.sdk_version) == "10.9"),
        "libT not from 10.9"
    );
}

fn libraries() {
    set_root(root().to_str().unwrap());
    let load = || library("/usr/lib/libT.dylib").map_or(0, |l| core::ptr::from_ref(l) as usize);
    let threads: Vec<_> = (0..8).map(|_| std::thread::spawn(load)).collect();
    let got: Vec<usize> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    let lib = load();
    check!(lib != 0, "libT does not load");
    check!(
        got.iter().all(|&g| g == lib),
        "threads loaded libT at {got:x?}, the main thread has {lib:x}"
    );
    check!(load() == lib, "a repeated load moved libT");
    let l = library("/usr/lib/libT.dylib");
    check!(
        l.is_some_and(|l| leaf(s(l.path)) == "libT.dylib.api" && s(l.path).starts_with('/')),
        "libT's path is wrong"
    );
    let missing = "/usr/lib/libNoSuchThing.dylib";
    check!(library(missing).is_none(), "a library with no file loaded");
    check!(
        library(missing).is_none(),
        "a library with no file loaded on the second ask"
    );
    check!(
        library("/opt/elsewhere/libT.dylib").is_none(),
        "another install name took libT's file"
    );
    check!(
        library("/usr/lib/libElse.dylib").is_none(),
        "a file describing another install name was taken"
    );
    check!(
        library("/usr/lib/libBroken.dylib").is_none(),
        "a file that breaks a rule loaded"
    );
    check!(
        library("/usr/lib/libBroken.dylib").is_none(),
        "a broken file loaded on the second ask"
    );
    check!(
        library("/usr/lib/").is_none(),
        "an install name with no last component loaded"
    );
    check!(library("").is_none(), "the empty install name loaded");
    // SAFETY: null is refused.
    check!(
        // SAFETY: as the function asks: null where it is allowed, and otherwise live test data.
        unsafe { apidb_library(core::ptr::null()) }.is_null(),
        "no install name loaded"
    );
    check!(load() == lib, "libT moved after the misses");
}

fn relative_root() {
    let (parent, base) = (root().parent().unwrap(), root().file_name().unwrap().to_str().unwrap());
    check!(
        std::env::set_current_dir(parent).is_ok(),
        "cannot enter {}",
        parent.display()
    );
    set_root(base);
    let d = dir();
    check!(
        d.as_deref().is_some_and(|d| d.starts_with('/')),
        "a relative root chose {d:?}, not absolute"
    );
    check!(std::env::set_current_dir("/").is_ok(), "cannot leave for /");
    check!(
        library("/usr/lib/libT.dylib").is_some(),
        "after a chdir a relative root no longer finds libT"
    );
}

fn missing_root() {
    set_root(root().join("nowhere").to_str().unwrap());
    check!(dir().is_none(), "a root that does not exist chose a directory");
    check!(
        library("/usr/lib/libT.dylib").is_none(),
        "a root that does not exist loaded libT"
    );
}

fn empty_root() {
    set_root(root().join("macos/latest").to_str().unwrap());
    check!(dir().is_none(), "a root with no macos directory chose one");
}

fn default_root() {
    let exe = std::env::current_exe().unwrap();
    let bin = root().join("bin");
    let apis = bin.join("runtime/apis/macos/5.0");
    let copy = bin.join("test_apidb_copy");
    check!(
        std::fs::create_dir_all(&apis).is_ok() && std::fs::copy(&exe, &copy).is_ok(),
        "cannot stage a copy"
    );
    let t = "ocerz-apidb 1\nlibrary /usr/lib/libT.dylib\nsdk macos 5.0\nstub _five x\n";
    check!(
        write(&apis.join("libT.dylib.api"), t),
        "cannot write the default-root file"
    );
    let out = std::process::Command::new(&copy)
        .arg("--print-default")
        .env_remove("OCERZ_APIDB")
        .output();
    let line = out
        .map(|o| String::from_utf8_lossy(&o.stdout).trim_end().to_string())
        .unwrap_or_default();
    let real = std::fs::canonicalize(&bin).unwrap_or(bin);
    let want = format!("{}/runtime/apis/macos/5.0 1", real.display());
    check!(
        line == want,
        "with no OCERZ_APIDB the copy chose {line:?}, want {want:?}"
    );
}

fn print_default() {
    let found = library("/usr/lib/libT.dylib").is_some_and(|l| find(l, "_five").is_some());
    println!("{} {}", dir().unwrap_or_else(|| "(none)".into()), u8::from(found));
}

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--print-default") {
        return print_default();
    }
    test_records();
    test_refusals();
    committed();
    let tree = ROOT.get_or_init(build_tree);
    test_selection();
    in_child("a choice stands", choice_stands);
    in_child("libraries", libraries);
    in_child("relative root", relative_root);
    in_child("missing root", missing_root);
    in_child("empty root", empty_root);
    in_child("default root", default_root);
    let _ = std::fs::remove_dir_all(tree);
    common::report("apidb");
}
