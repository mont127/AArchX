//! Reading the API database.
//!
//! ocerz/apidb.h states the format, where the files live and how a version
//! directory is chosen; what follows is what this file knows that the header
//! does not.
//!
//! ---- refusing whole, and saying where ----
//! The parser walks the file once, in order, and stops at the first line that
//! breaks a rule, writing path:line and the rule into the caller's buffer.  Every
//! rule is checked on that walk except the ones a struct record can only be held
//! to once the whole file has been read, since a struct record may come before
//! the fn and shape records it names: those are checked after the walk, in the
//! order the struct records appear, and a failure there names the struct
//! record's own line.  Nothing is published until every rule has held, so a
//! caller never sees a library that is correct up to some line.
//!
//! A signature is held to the notation by ocerz_abi_parse itself, the parser the
//! bridge will hand it to, not by a copy of its grammar, so a signature this file
//! accepts is one the crossing can take.  A shape word is held to the stricter
//! rule a callback signature has to meet, no callback of its own and short
//! enough for the bank to store, because that is what the bridge does with it.
//! A signature the engine refuses is a broken file rather than an export to skip:
//! the generator wrote a crossing, and a crossing that silently became a stub
//! would move the failure from generation time to the middle of some program.
//!
//! ---- the root is made absolute before anything uses it ----
//! The guest runs inside this process and its chdir is the process's chdir.  A
//! library is loaded the first time something asks for it, which for a dlopen
//! can be long after the guest has changed directory, so a relative OCERZ_APIDB
//! resolved late would name a different directory from the one resolved early.
//! The root is therefore put through realpath when the version directory is
//! chosen, and every later path is built on that.
//!
//! ---- versions are numbers ----
//! A version directory's name is read as up to three decimal components and
//! packed the way Mach-O packs a minimum OS version, sixteen bits of major and
//! eight each of minor and patch, and every comparison is between packed
//! numbers.  Compared as strings, 10.13 sorts below 10.9 and 27.0 would not
//! outrank 26.6 once a 100 appeared; packed, they order the way the releases do.
//! A name that is not such a version, or that is not a directory, is ignored,
//! and two names that pack to the same number are settled by the smaller name,
//! so the choice never depends on the order the file system lists them in.
//!
//! ---- one answer per install name, including no ----
//! The loader asks whether an install name has a library for every dependency it
//! resolves an import through, so an answer of no is asked for far more often
//! than a yes and is remembered exactly like one: a list of install names with
//! the library or the absence of one, published by a single atomic store of its
//! head under the lock, and read without the lock.  A name is loaded at most
//! once, the pointer handed out for it never changes, and nothing is freed.  A
//! file whose library record names a different install name answers no for the
//! name that led to it, since two install names can share a last component.
//! A refused file is announced on stderr whatever the verbosity, because the
//! consequence - a library native mode does not synthesize - otherwise shows up
//! only as a list of imports nothing binds.
//!
//! ---- lookup by name ----
//! An export is found through an open-addressed hash of the entries' indices,
//! built while parsing, which is also what catches a name declared twice on the
//! line where the second declaration is.  The table and the source text the
//! entries' strings point into belong to a private structure the public one is
//! the first member of.

use core::ffi::{CStr, c_char};
use core::sync::atomic::Ordering::{Acquire, Relaxed, Release};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicPtr, AtomicU32};
use std::collections::HashMap;
use std::ffi::{CString, OsStr, OsString};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Once;

use crate::abi::{ABI_CB_MAX, ABI_MAX_ARGS, AbiSig};
use crate::types::OK;
use crate::util::{cbuf, cbuf_set_raw, cstr_bytes, getenv};
use crate::{diag, ocerz_log};

/// C `OCERZ_API_FN`.
pub const API_FN: u32 = 1;

/// C `OCERZ_API_DATA`.
pub const API_DATA: u32 = 2;

/// C `OCERZ_API_VAR`.
pub const API_VAR: u32 = 3;

/// C `OCERZ_API_SPECIAL`.
pub const API_SPECIAL: u32 = 4;

/// C `OCERZ_API_STUB`.
pub const API_STUB: u32 = 5;

/// C `OCERZ_APIDB_SHAPE_WORDS`.
pub const APIDB_SHAPE_WORDS: u64 = 16u64;

/// C `OCERZ_APIDB_STRUCT_ARGS`.
pub const APIDB_STRUCT_ARGS: u64 = 2u64;

/// C `OCERZ_APIDB_INPLACE`.
pub const APIDB_INPLACE: u64 = 4u64;

/// C `OCERZ_APIDB_INPLACE_MAX_OFFSET`.
pub const APIDB_INPLACE_MAX_OFFSET: u64 = 4088u64;

/// C `OcerzApiShape` (apidb.h:122).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ApiShape {
    pub name: *const c_char,
    pub version: u64,
    pub words: i32,
    pub word: [*const c_char; 16],
}

const _: () = {
    assert!(core::mem::offset_of!(ApiShape, name) == 0);
    assert!(core::mem::offset_of!(ApiShape, version) == 8);
    assert!(core::mem::offset_of!(ApiShape, words) == 16);
    assert!(core::mem::offset_of!(ApiShape, word) == 24);
    assert!(core::mem::size_of::<ApiShape>() == 152);
    assert!(core::mem::align_of::<ApiShape>() == 8);
};

impl Default for ApiShape {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzApiStructArg` (apidb.h:129).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ApiStructArg {
    pub argpos: i32,
    pub shape: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(ApiStructArg, argpos) == 0);
    assert!(core::mem::offset_of!(ApiStructArg, shape) == 8);
    assert!(core::mem::size_of::<ApiStructArg>() == 16);
    assert!(core::mem::align_of::<ApiStructArg>() == 8);
};

impl Default for ApiStructArg {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzApiInplace` (apidb.h:134).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ApiInplace {
    pub argpos: i32,
    pub offset: u32,
    pub sig: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(ApiInplace, argpos) == 0);
    assert!(core::mem::offset_of!(ApiInplace, offset) == 4);
    assert!(core::mem::offset_of!(ApiInplace, sig) == 8);
    assert!(core::mem::size_of::<ApiInplace>() == 16);
    assert!(core::mem::align_of::<ApiInplace>() == 8);
};

impl Default for ApiInplace {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `OcerzApiEntry` (apidb.h:140).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ApiEntry {
    pub kind: ApiKind,
    pub export_name: *const c_char,
    pub host: *const c_char,
    pub sig: *const c_char,
    pub handler: *const c_char,
    pub filler: *const c_char,
    pub bytes: u32,
    pub reason: *const c_char,
    pub nstructs: i32,
    pub structs: [ApiStructArg; 2],
    pub ninplace: i32,
    pub inplace: [ApiInplace; 4],
}

const _: () = {
    assert!(core::mem::offset_of!(ApiEntry, kind) == 0);
    assert!(core::mem::offset_of!(ApiEntry, export_name) == 8);
    assert!(core::mem::offset_of!(ApiEntry, host) == 16);
    assert!(core::mem::offset_of!(ApiEntry, sig) == 24);
    assert!(core::mem::offset_of!(ApiEntry, handler) == 32);
    assert!(core::mem::offset_of!(ApiEntry, filler) == 40);
    assert!(core::mem::offset_of!(ApiEntry, bytes) == 48);
    assert!(core::mem::offset_of!(ApiEntry, reason) == 56);
    assert!(core::mem::offset_of!(ApiEntry, nstructs) == 64);
    assert!(core::mem::offset_of!(ApiEntry, structs) == 72);
    assert!(core::mem::offset_of!(ApiEntry, ninplace) == 104);
    assert!(core::mem::offset_of!(ApiEntry, inplace) == 112);
    assert!(core::mem::size_of::<ApiEntry>() == 176);
    assert!(core::mem::align_of::<ApiEntry>() == 8);
};

impl Default for ApiEntry {
    fn default() -> Self {
        let mut e = core::mem::MaybeUninit::<ApiEntry>::zeroed();
        // SAFETY: every other field is valid all-zero; `kind` has no zero value and is written first.
        unsafe {
            (&raw mut (*e.as_mut_ptr()).kind).write(ApiKind::Stub);
            e.assume_init()
        }
    }
}

/// C `OcerzApiLibrary` (apidb.h:155).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ApiLibrary {
    pub path: *const c_char,
    pub install_name: *const c_char,
    pub sdk_version: *const c_char,
    pub entries: *const ApiEntry,
    pub nentries: i32,
    pub shapes: *const ApiShape,
    pub nshapes: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(ApiLibrary, path) == 0);
    assert!(core::mem::offset_of!(ApiLibrary, install_name) == 8);
    assert!(core::mem::offset_of!(ApiLibrary, sdk_version) == 16);
    assert!(core::mem::offset_of!(ApiLibrary, entries) == 24);
    assert!(core::mem::offset_of!(ApiLibrary, nentries) == 32);
    assert!(core::mem::offset_of!(ApiLibrary, shapes) == 40);
    assert!(core::mem::offset_of!(ApiLibrary, nshapes) == 48);
    assert!(core::mem::size_of::<ApiLibrary>() == 56);
    assert!(core::mem::align_of::<ApiLibrary>() == 8);
};

impl Default for ApiLibrary {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `enum OcerzApiKind`.
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ApiKind {
    /// C `OCERZ_API_FN`.
    Fn = 1,
    /// C `OCERZ_API_DATA`.
    Data = 2,
    /// C `OCERZ_API_VAR`.
    Var = 3,
    /// C `OCERZ_API_SPECIAL`.
    Special = 4,
    /// C `OCERZ_API_STUB`.
    Stub = 5,
}

impl ApiKind {
    /// The variant whose C value is `raw`, if any.
    #[must_use]
    pub const fn from_raw(raw: u32) -> Option<Self> {
        match raw {
            1 => Some(Self::Fn),
            2 => Some(Self::Data),
            3 => Some(Self::Var),
            4 => Some(Self::Special),
            5 => Some(Self::Stub),
            _ => None,
        }
    }
}

const AD_VAR_BYTES_MAX: u64 = 1 << 20;
const AD_FIELDS_MAX: usize = APIDB_SHAPE_WORDS as usize + 8;

/// A parsed library: the public part first, then the name index.
#[repr(C)]
struct AdLibrary {
    pub_: ApiLibrary,
    /// The file's text, its fields cut out with NULs; the records' strings point into it.
    text: *const c_char,
    /// Open-addressed table of 1 + entry index, a power of two long or empty.
    hash: &'static [u32],
}

/// The string at `p`, empty for null.
///
/// # Safety
///
/// `p` null or a C string that outlives the use.
unsafe fn bytes_at<'a>(p: *const c_char) -> &'a [u8] {
    // SAFETY: per the contract.
    unsafe { cstr_bytes(p) }
}

fn ad_hash_name(s: &[u8]) -> u32 {
    s.iter()
        .fold(2_166_136_261u32, |h, &c| (h ^ u32::from(c)).wrapping_mul(16_777_619))
}

/// The capacity of the name index of `n` entries.
fn ad_hash_cap(n: usize) -> usize {
    if n == 0 { 0 } else { (2 * n).next_power_of_two().max(64) }
}

fn ad_hash_build(names: &[&[u8]]) -> Vec<u32> {
    let mut hash = vec![0u32; ad_hash_cap(names.len())];
    for (k, name) in names.iter().enumerate() {
        let mask = hash.len() - 1;
        let mut i = ad_hash_name(name) as usize & mask;
        while hash[i] != 0 {
            i = (i + 1) & mask;
        }
        hash[i] = k as u32 + 1;
    }
    hash
}

/// A decimal number without leading zeros, at most `max`.
fn ad_decimal(s: &[u8], max: u64) -> Option<u64> {
    if s.is_empty() || (s[0] == b'0' && s.len() > 1) {
        return None;
    }
    let mut v = 0u64;
    for &c in s {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v.checked_mul(10)?.checked_add(u64::from(c - b'0'))?;
    }
    (v <= max).then_some(v)
}

/// X, X.Y or X.Y.Z packed as Mach-O packs a version.
fn ad_version(s: &[u8]) -> Option<u32> {
    const LIMIT: [u32; 3] = [0xffff, 0xff, 0xff];
    let mut part = [0u32; 3];
    for (n, piece) in s.split(|&c| c == b'.').enumerate() {
        if n == 3 || piece.is_empty() {
            return None;
        }
        for &c in piece {
            if !c.is_ascii_digit() {
                return None;
            }
            part[n] = part[n] * 10 + u32::from(c - b'0');
            if part[n] > LIMIT[n] {
                return None;
            }
        }
    }
    Some(part[0] << 16 | part[1] << 8 | part[2])
}

fn ad_kind_name(k: ApiKind) -> &'static str {
    match k {
        ApiKind::Fn => "fn",
        ApiKind::Data => "data",
        ApiKind::Var => "var",
        ApiKind::Special => "special",
        ApiKind::Stub => "stub",
    }
}

/// The parsed signature of the C string at `s`, when it is one.
///
/// # Safety
///
/// `s` a C string.
unsafe fn ad_signature(s: *const c_char) -> Option<Box<AbiSig>> {
    // SAFETY: an all-zero AbiSig is valid; per the contract.
    unsafe {
        let mut sig: Box<AbiSig> = Box::new_zeroed().assume_init();
        (crate::abi::abi_parse(s, &raw mut *sig) == OK).then_some(sig)
    }
}

/// Whether `s` is a signature abi.h can call back through.
///
/// # Safety
///
/// `s` a C string.
unsafe fn ad_callback_sig(s: *const c_char) -> bool {
    // SAFETY: per the contract.
    unsafe {
        bytes_at(s).len() < ABI_CB_MAX as usize
            && ad_signature(s).is_some_and(|sig| !sig.arg[..sig.nargs as usize].contains(&(b'c' as c_char)))
    }
}

struct AdStructRec {
    line: usize,
    export_name: *const c_char,
    argpos: i32,
    shape: *const c_char,
}

struct AdInplaceRec {
    line: usize,
    export_name: *const c_char,
    argpos: i32,
    offset: u32,
    sig: *const c_char,
}

/// A rule a line broke: the line and what it is.
struct Refusal(usize, String);

/// The records read so far.  The strings point into the file's text.
#[derive(Default)]
struct AdParse {
    entries: Vec<ApiEntry>,
    entry_line: Vec<usize>,
    index: HashMap<&'static [u8], usize>,
    shapes: Vec<ApiShape>,
    shape_line: Vec<usize>,
    structs: Vec<AdStructRec>,
    inplace: Vec<AdInplaceRec>,
}

/// One field of a record: a string of the library's text.
#[derive(Clone, Copy)]
struct Field {
    p: *const c_char,
    s: &'static [u8],
}

impl Field {
    fn text(&self) -> std::borrow::Cow<'static, str> {
        String::from_utf8_lossy(self.s)
    }
}

impl AdParse {
    fn add_entry(&mut self, line: usize, kind: ApiKind, name: Field) -> Result<&mut ApiEntry, Refusal> {
        if let Some(&prior) = self.index.get(name.s) {
            return Err(Refusal(
                line,
                format!(
                    "export {} is already declared, as {}, on line {}",
                    name.text(),
                    ad_kind_name(self.entries[prior].kind),
                    self.entry_line[prior]
                ),
            ));
        }
        // SAFETY: all-zero is a valid entry once the kind is set.
        let mut e: ApiEntry = unsafe {
            let mut e = core::mem::MaybeUninit::<ApiEntry>::zeroed();
            (&raw mut (*e.as_mut_ptr()).kind).write(kind);
            e.assume_init()
        };
        e.export_name = name.p;
        let k = self.entries.len();
        self.index.insert(name.s, k);
        self.entries.push(e);
        self.entry_line.push(line);
        Ok(&mut self.entries[k])
    }

    /// One record after the header.
    ///
    /// # Safety
    ///
    /// The fields are strings of the text the library will keep.
    unsafe fn record(&mut self, line: usize, f: &[Field]) -> Result<(), Refusal> {
        let nf = f.len();
        let refuse = |msg: String| Err(Refusal(line, msg));
        let t = |i: usize| f[i].text();
        match f[0].s {
            b"fn" => {
                if nf != 4 {
                    return refuse(format!(
                        "a fn record has {nf} fields, want 4: fn <export> <host-symbol> <signature>"
                    ));
                }
                // SAFETY: a field.
                if unsafe { ad_signature(f[3].p) }.is_none() {
                    return refuse(format!(
                        "fn {} is declared {}, which is not a signature in the notation abi.h defines",
                        t(1),
                        t(3)
                    ));
                }
                let e = self.add_entry(line, ApiKind::Fn, f[1])?;
                e.host = f[2].p;
                e.sig = f[3].p;
            }
            b"data" => {
                if nf != 3 {
                    return refuse(format!(
                        "a data record has {nf} fields, want 3: data <export> <host-symbol>"
                    ));
                }
                self.add_entry(line, ApiKind::Data, f[1])?.host = f[2].p;
            }
            b"var" => {
                if nf != 4 {
                    return refuse(format!(
                        "a var record has {nf} fields, want 4: var <export> <bytes> <filler>"
                    ));
                }
                let Some(bytes) = ad_decimal(f[2].s, AD_VAR_BYTES_MAX).filter(|&n| n != 0) else {
                    return refuse(format!(
                        "var {} is {} bytes, want a decimal count from 1 to {AD_VAR_BYTES_MAX}",
                        t(1),
                        t(2)
                    ));
                };
                let e = self.add_entry(line, ApiKind::Var, f[1])?;
                e.bytes = bytes as u32;
                e.filler = f[3].p;
            }
            b"special" => {
                if nf != 3 {
                    return refuse(format!(
                        "a special record has {nf} fields, want 3: special <export> <handler>"
                    ));
                }
                self.add_entry(line, ApiKind::Special, f[1])?.handler = f[2].p;
            }
            b"stub" => {
                if nf != 3 {
                    return refuse(format!("a stub record has {nf} fields, want 3: stub <export> <reason>"));
                }
                self.add_entry(line, ApiKind::Stub, f[1])?.reason = f[2].p;
            }
            b"shape" => {
                if nf < 4 {
                    return refuse(format!(
                        "a shape record has {nf} fields, want at least 4: shape <name> <version> <words> <word>..."
                    ));
                }
                let Some(version) = ad_decimal(f[2].s, u64::MAX) else {
                    return refuse(format!("shape {} has version {}, want a decimal number", t(1), t(2)));
                };
                let Some(num) = ad_decimal(f[3].s, APIDB_SHAPE_WORDS).filter(|&n| n != 0) else {
                    return refuse(format!(
                        "shape {} version {} is {} words long, want a decimal count from 1 to {APIDB_SHAPE_WORDS}",
                        t(1),
                        t(2),
                        t(3)
                    ));
                };
                if (nf - 4) as u64 != num {
                    return refuse(format!(
                        "shape {} version {} declares {} words and lists {}",
                        t(1),
                        t(2),
                        t(3),
                        nf - 4
                    ));
                }
                let mut sh = ApiShape::default();
                for (w, word) in f[4..].iter().enumerate() {
                    if word.s == b"-" {
                        continue;
                    }
                    // SAFETY: a field.
                    if !unsafe { ad_callback_sig(word.p) } {
                        return refuse(format!(
                            "word {w} of shape {} version {} is {}, which is neither - nor a signature abi.h can \
                             call back through",
                            t(1),
                            t(2),
                            word.text()
                        ));
                    }
                    sh.word[w] = word.p;
                }
                for (s, &at) in self.shapes.iter().zip(&self.shape_line) {
                    // SAFETY: shape names are fields.
                    if s.version == version && unsafe { bytes_at(s.name) } == f[1].s {
                        return refuse(format!(
                            "shape {} version {} is already declared on line {at}",
                            t(1),
                            t(2)
                        ));
                    }
                }
                sh.name = f[1].p;
                sh.version = version;
                sh.words = num as i32;
                self.shapes.push(sh);
                self.shape_line.push(line);
            }
            b"struct" => {
                if nf != 4 {
                    return refuse(format!(
                        "a struct record has {nf} fields, want 4: struct <export> <argpos> <shape-name>"
                    ));
                }
                let Some(argpos) = ad_decimal(f[2].s, ABI_MAX_ARGS - 1) else {
                    return refuse(format!(
                        "struct {} names argument {}, want a decimal position from 0 to {}",
                        t(1),
                        t(2),
                        ABI_MAX_ARGS - 1
                    ));
                };
                self.structs.push(AdStructRec {
                    line,
                    export_name: f[1].p,
                    argpos: argpos as i32,
                    shape: f[3].p,
                });
            }
            b"inplace" => {
                if nf != 5 {
                    return refuse(format!(
                        "an inplace record has {nf} fields, want 5: inplace <export> <argpos> <offset> <signature>"
                    ));
                }
                let Some(argpos) = ad_decimal(f[2].s, ABI_MAX_ARGS - 1) else {
                    return refuse(format!(
                        "inplace {} names argument {}, want a decimal position from 0 to {}",
                        t(1),
                        t(2),
                        ABI_MAX_ARGS - 1
                    ));
                };
                let Some(off) = ad_decimal(f[3].s, APIDB_INPLACE_MAX_OFFSET).filter(|&o| o & 7 == 0) else {
                    return refuse(format!(
                        "inplace {} names offset {}, want a multiple of 8 from 0 to {APIDB_INPLACE_MAX_OFFSET}",
                        t(1),
                        t(3)
                    ));
                };
                // SAFETY: a field.
                if unsafe { ad_signature(f[4].p) }.is_none() {
                    return refuse(format!(
                        "inplace {} gives the signature {}, which is not notation",
                        t(1),
                        t(4)
                    ));
                }
                self.inplace.push(AdInplaceRec {
                    line,
                    export_name: f[1].p,
                    argpos: argpos as i32,
                    offset: off as u32,
                    sig: f[4].p,
                });
            }
            b"ocerz-apidb" | b"library" | b"sdk" => {
                return refuse(format!("a {} record may appear only once, in the header", t(0)));
            }
            _ => {
                return refuse(format!(
                    "{} is not a record kind; want fn, data, var, special, stub, shape, struct or inplace",
                    t(0)
                ));
            }
        }
        Ok(())
    }

    /// The fn entry a struct or inplace record binds argument `argpos` of, which must be a pointer.
    ///
    /// # Safety
    ///
    /// `export_name` a field.
    unsafe fn bound_fn(
        &self,
        verb: &str,
        line: usize,
        export_name: *const c_char,
        argpos: i32,
        check_shape: Option<*const c_char>,
    ) -> Result<usize, Refusal> {
        // SAFETY: per the contract; entry strings are fields.
        unsafe {
            let name = bytes_at(export_name);
            let shown = String::from_utf8_lossy(name);
            let Some(&k) = self.index.get(name) else {
                return Err(Refusal(
                    line,
                    format!("{verb} names {shown}, which no fn record declares"),
                ));
            };
            let e = &self.entries[k];
            if e.kind != ApiKind::Fn {
                return Err(Refusal(
                    line,
                    format!(
                        "{verb} names {shown}, which is a {} record on line {}, not a fn record",
                        ad_kind_name(e.kind),
                        self.entry_line[k]
                    ),
                ));
            }
            if let Some(shape) = check_shape {
                if !self.shapes.iter().any(|s| bytes_at(s.name) == bytes_at(shape)) {
                    return Err(Refusal(
                        line,
                        format!(
                            "struct names shape {}, which no shape record declares",
                            String::from_utf8_lossy(bytes_at(shape))
                        ),
                    ));
                }
            }
            let pointer =
                ad_signature(e.sig).is_some_and(|sig| argpos < sig.nargs && sig.arg[argpos as usize] == b'p' as c_char);
            if !pointer {
                return Err(Refusal(
                    line,
                    format!(
                        "{verb} binds argument {argpos} of {shown}, which its signature {} does not declare as a pointer",
                        String::from_utf8_lossy(bytes_at(e.sig))
                    ),
                ));
            }
            Ok(k)
        }
    }

    /// # Safety
    ///
    /// The records hold fields.
    unsafe fn resolve_structs(&mut self) -> Result<(), Refusal> {
        for i in 0..self.structs.len() {
            let r = &self.structs[i];
            // SAFETY: per the contract.
            let (k, name) = unsafe {
                (
                    self.bound_fn("struct", r.line, r.export_name, r.argpos, Some(r.shape))?,
                    bytes_at(r.export_name),
                )
            };
            let shown = String::from_utf8_lossy(name);
            for q in &self.structs[..i] {
                // SAFETY: a field.
                if q.argpos == r.argpos && unsafe { bytes_at(q.export_name) } == name {
                    return Err(Refusal(
                        r.line,
                        format!(
                            "argument {} of {shown} is already bound to a shape on line {}",
                            r.argpos, q.line
                        ),
                    ));
                }
            }
            let e = &mut self.entries[k];
            if e.nstructs as u64 >= APIDB_STRUCT_ARGS {
                return Err(Refusal(
                    r.line,
                    format!("{shown} already has the {APIDB_STRUCT_ARGS} struct records one fn may have"),
                ));
            }
            e.structs[e.nstructs as usize] = ApiStructArg {
                argpos: r.argpos,
                shape: r.shape,
            };
            e.nstructs += 1;
        }
        Ok(())
    }

    /// # Safety
    ///
    /// The records hold fields.
    unsafe fn resolve_inplace(&mut self) -> Result<(), Refusal> {
        for i in 0..self.inplace.len() {
            let r = &self.inplace[i];
            // SAFETY: per the contract.
            let (k, name) = unsafe {
                (
                    self.bound_fn("inplace", r.line, r.export_name, r.argpos, None)?,
                    bytes_at(r.export_name),
                )
            };
            let shown = String::from_utf8_lossy(name);
            let e = &mut self.entries[k];
            if e.inplace[..e.ninplace as usize]
                .iter()
                .any(|q| q.argpos == r.argpos && q.offset == r.offset)
            {
                return Err(Refusal(
                    r.line,
                    format!(
                        "offset {} of argument {} of {shown} is already converted in place",
                        r.offset, r.argpos
                    ),
                ));
            }
            if e.structs[..e.nstructs as usize].iter().any(|q| q.argpos == r.argpos) {
                return Err(Refusal(
                    r.line,
                    format!(
                        "argument {} of {shown} is bound to a shape, which copies it, and cannot also be converted \
                         in place",
                        r.argpos
                    ),
                ));
            }
            if e.ninplace as u64 >= APIDB_INPLACE {
                return Err(Refusal(
                    r.line,
                    format!("{shown} already has the {APIDB_INPLACE} inplace records one fn may have"),
                ));
            }
            e.inplace[e.ninplace as usize] = ApiInplace {
                argpos: r.argpos,
                offset: r.offset,
                sig: r.sig,
            };
            e.ninplace += 1;
        }
        Ok(())
    }
}

/// Parses the database text `text`, `path` naming it in refusals and in the library.
fn parse(path: &[u8], text: &[u8]) -> Result<&'static ApiLibrary, Refusal> {
    let len = text.len();
    let mut owned = Vec::with_capacity(len + 1);
    owned.extend_from_slice(text);
    owned.push(0);
    let base = owned.as_mut_ptr();
    // SAFETY: the buffer is not reallocated; it is kept if the file is good and freed if not.
    let buf: &'static mut [u8] = unsafe { core::slice::from_raw_parts_mut(base, len + 1) };

    let mut p = AdParse::default();
    let mut header: [*const c_char; 2] = [core::ptr::null(); 2];
    let mut stage = 0;
    let mut line = 0;
    let mut rest = buf;
    let mut pos = 0;
    while pos < len {
        line += 1;
        let ll = rest.iter().take(len - pos).position(|&c| c == b'\n');
        let newline = ll.is_some();
        let ll = ll.unwrap_or(len - pos);
        let step = ll + usize::from(newline);
        let (head, tail) = core::mem::take(&mut rest).split_at_mut((ll + 1).min(len + 1 - pos));
        rest = if head.len() == step {
            tail
        } else {
            &mut tail[step - head.len()..]
        };
        pos += step;
        let refuse = |msg: &str| Err(Refusal(line, msg.to_string()));
        if head[..ll].contains(&0) {
            return refuse("the line contains a NUL byte");
        }
        head[ll] = 0;
        let s = &mut head[..=ll];
        if ll == 0 || s[0] == b'#' {
            continue;
        }
        if let Some(&c) = s[..ll].iter().find(|&&c| c < 0x20 || c == 0x7f) {
            return refuse(&format!(
                "the line contains the control character 0x{c:02x}; fields are separated by single spaces"
            ));
        }
        if s[0] == b' ' {
            return refuse("the line starts with a space");
        }
        if s[ll - 1] == b' ' {
            return refuse("the line ends with a space, and nothing may follow the last field");
        }
        if s[..ll].windows(2).any(|w| w == b"  ") {
            return refuse("two fields are separated by more than one space");
        }
        for c in &mut s[..ll] {
            if *c == b' ' {
                *c = 0;
            }
        }
        let s: &'static [u8] = s;
        let fields: Vec<Field> = s[..ll]
            .split(|&c| c == 0)
            .map(|f| Field {
                p: f.as_ptr().cast(),
                s: f,
            })
            .collect();
        let (f, nf) = (&fields, fields.len());
        if nf > AD_FIELDS_MAX {
            return refuse(&if f[0].s == b"shape" {
                format!("a shape record has {nf} fields, and a shape may have at most {APIDB_SHAPE_WORDS} words")
            } else {
                format!("a {} record has {nf} fields, far more than any record has", f[0].text())
            });
        }
        match stage {
            0 => {
                if f[0].s != b"ocerz-apidb" || nf != 2 {
                    return refuse("the first record is not the header 'ocerz-apidb 1'");
                }
                if f[1].s != b"1" {
                    return refuse(&format!(
                        "the header declares format {}, and this ocerz reads format 1",
                        f[1].text()
                    ));
                }
                stage = 1;
            }
            1 => {
                if f[0].s != b"library" || nf != 2 {
                    return refuse("the second record is not 'library <install-name>'");
                }
                header[0] = f[1].p;
                stage = 2;
            }
            2 => {
                if f[0].s != b"sdk" || nf != 3 || f[1].s != b"macos" {
                    return refuse("the third record is not 'sdk macos <version>'");
                }
                if ad_version(f[2].s).is_none() {
                    return refuse(&format!(
                        "the sdk version {} is not X, X.Y or X.Y.Z in decimal",
                        f[2].text()
                    ));
                }
                header[1] = f[2].p;
                stage = 3;
            }
            // SAFETY: the fields point into the text.
            _ => unsafe { p.record(line, f)? },
        }
    }
    if stage < 3 {
        let missing = ["ocerz-apidb header", "library", "sdk"][stage];
        return Err(Refusal(
            line.max(1),
            format!("the file ends before its {missing} record"),
        ));
    }
    // SAFETY: the records hold fields.
    unsafe {
        p.resolve_structs()?;
        p.resolve_inplace()?;
    }
    // SAFETY: entry names are fields.
    let names: Vec<&[u8]> = p.entries.iter().map(|e| unsafe { bytes_at(e.export_name) }).collect();
    let hash: &'static [u32] = ad_hash_build(&names).leak();
    core::mem::forget(owned);
    Ok(publish_library(
        path,
        base.cast(),
        header,
        p.entries.leak(),
        p.shapes.leak(),
        hash,
    ))
}

fn publish_library(
    path: &[u8],
    text: *const c_char,
    header: [*const c_char; 2],
    entries: &'static [ApiEntry],
    shapes: &'static [ApiShape],
    hash: &'static [u32],
) -> &'static ApiLibrary {
    let lib = Box::leak(Box::new(AdLibrary {
        pub_: ApiLibrary {
            path: CString::new(path).unwrap_or_default().into_raw(),
            install_name: header[0],
            sdk_version: header[1],
            entries: entries.as_ptr(),
            nentries: entries.len() as i32,
            shapes: shapes.as_ptr(),
            nshapes: shapes.len() as i32,
        },
        text,
        hash,
    }));
    // SAFETY: `pub_` is the first member of a `repr(C)` structure that lives for ever.
    unsafe { &*core::ptr::from_ref(lib).cast::<ApiLibrary>() }
}

/// Port of C `ocerz_apidb_parse` (src/apidb.c:550).
///
/// # Safety
///
/// `path` null or a C string, `text` readable for `len` bytes or null, `err` null or writable for `errlen`.
pub unsafe fn apidb_parse(
    path: *const c_char,
    text: *const c_char,
    len: usize,
    err: *mut c_char,
    errlen: usize,
) -> *const ApiLibrary {
    // SAFETY: per the contract.
    unsafe {
        let path = if path.is_null() { b"(unnamed)" } else { cstr_bytes(path) };
        if !err.is_null() && errlen != 0 {
            *err = 0;
        }
        let parsed = if text.is_null() && len != 0 {
            Err(Refusal(0, "no text".into()))
        } else {
            let text = if len == 0 {
                &[][..]
            } else {
                core::slice::from_raw_parts(text.cast::<u8>(), len)
            };
            parse(path, text)
        };
        match parsed {
            Ok(lib) => lib,
            Err(Refusal(line, msg)) => {
                let full = format!("{}:{line}: {msg}", String::from_utf8_lossy(path));
                cbuf_set_raw(err, errlen, full.as_bytes());
                core::ptr::null()
            }
        }
    }
}

/// Port of C `ocerz_apidb_find` (src/apidb.c:690).
///
/// # Safety
///
/// `lib` null or a library of this module, `export_name` null or a C string.
pub unsafe fn apidb_find(lib: *const ApiLibrary, export_name: *const c_char) -> *const ApiEntry {
    // SAFETY: per the contract; every library this module hands out is the head of an AdLibrary.
    unsafe {
        if lib.is_null() || export_name.is_null() {
            return core::ptr::null();
        }
        let al = &*lib.cast::<AdLibrary>();
        if al.hash.is_empty() {
            return core::ptr::null();
        }
        let name = cstr_bytes(export_name);
        let mask = al.hash.len() - 1;
        let mut i = ad_hash_name(name) as usize & mask;
        while al.hash[i] != 0 {
            let e = al.pub_.entries.add(al.hash[i] as usize - 1);
            if cstr_bytes((*e).export_name) == name {
                return e;
            }
            i = (i + 1) & mask;
        }
    }
    core::ptr::null()
}

/// Port of C `ocerz_apidb_shape` (src/apidb.c:703).
///
/// # Safety
///
/// As [`apidb_find`].
pub unsafe fn apidb_shape(lib: *const ApiLibrary, name: *const c_char, version: u64) -> *const ApiShape {
    // SAFETY: per the contract.
    unsafe {
        if lib.is_null() || name.is_null() {
            return core::ptr::null();
        }
        let shapes = core::slice::from_raw_parts((*lib).shapes, (*lib).nshapes as usize);
        shapes
            .iter()
            .find(|s| s.version == version && cstr_bytes(s.name) == cstr_bytes(name))
            .map_or(core::ptr::null(), core::ptr::from_ref)
    }
}

/// The answer kept for one install name, a library or none.
struct AdSlot {
    install_name: CString,
    lib: Option<&'static ApiLibrary>,
    next: *const AdSlot,
}

static G_AD_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);
static G_AD_SLOTS: AtomicPtr<AdSlot> = AtomicPtr::new(core::ptr::null_mut());
static G_AD_CHOSEN: AtomicBool = AtomicBool::new(false);
static G_AD_MINOS: AtomicU32 = AtomicU32::new(0);
/// The version directory, or null.
static G_AD_DIR: AtomicPtr<c_char> = AtomicPtr::new(core::ptr::null_mut());

/// Runs `f` under the loading lock.
fn ad_locked<T>(f: impl FnOnce() -> T) -> T {
    // SAFETY: a static initialised mutex, unlocked by the same thread.
    unsafe {
        libc::pthread_mutex_lock(G_AD_LOCK.get());
        let r = f();
        libc::pthread_mutex_unlock(G_AD_LOCK.get());
        r
    }
}

fn ad_dir() -> Option<&'static CStr> {
    let p = G_AD_DIR.load(Acquire);
    // SAFETY: a leaked C string.
    (!p.is_null()).then(|| unsafe { CStr::from_ptr(p) })
}

/// Port of C `ocerz_apidb_preload` (src/apidb.c:734).
pub fn apidb_preload() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let mut n = 0;
        // SAFETY: a local count; the names are kept for ever.
        unsafe {
            let names = apidb_install_names(&raw mut n);
            for i in 0..n as usize {
                apidb_library(*names.add(i));
            }
        }
    });
}

/// Port of C `ocerz_apidb_postfork_child` (src/apidb.c:743).
pub fn apidb_postfork_child() {
    // SAFETY: the child has one thread.
    unsafe { *G_AD_LOCK.get() = libc::PTHREAD_MUTEX_INITIALIZER };
}

/// `runtime/apis` beside the executable.
fn ad_default_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let real = std::fs::canonicalize(exe).ok()?;
    Some(real.parent()?.join("runtime/apis"))
}

/// The version directory for a guest declaring `minos`, in `macos`.
fn ad_pick_version(macos: &Path, minos: u32) -> Option<Option<OsString>> {
    let dir = std::fs::read_dir(macos).ok()?;
    let mut best: Option<(u32, OsString)> = None;
    let mut oldest: Option<(u32, OsString)> = None;
    for entry in dir.flatten() {
        let name = entry.file_name();
        let bytes = name.as_bytes();
        if bytes.first() == Some(&b'.') || bytes.len() >= 256 {
            continue;
        }
        let Some(v) = ad_version(bytes) else { continue };
        if !std::fs::metadata(macos.join(&name)).is_ok_and(|m| m.is_dir()) {
            continue;
        }
        if oldest.as_ref().is_none_or(|(o, n)| v < *o || (v == *o && name < *n)) {
            oldest = Some((v, name.clone()));
        }
        if minos != 0 && v > minos {
            continue;
        }
        if best.as_ref().is_none_or(|(b, n)| v > *b || (v == *b && name < *n)) {
            best = Some((v, name));
        }
    }
    Some(best.or(oldest).map(|(_, n)| n))
}

/// Port of C `ad_choose_locked` (src/apidb.c:767).
fn ad_choose_locked() {
    if G_AD_CHOSEN.load(Acquire) {
        return;
    }
    let root = match getenv(c"OCERZ_APIDB") {
        Some(env) if !env.is_empty() => Some(PathBuf::from(OsStr::from_bytes(env.to_bytes()))),
        _ => ad_default_root(),
    };
    let macos = root
        .as_ref()
        .and_then(|r| std::fs::canonicalize(r).ok())
        .map(|r| r.join("macos"));
    let minos = G_AD_MINOS.load(Relaxed);
    let picked = macos.as_ref().and_then(|m| ad_pick_version(m, minos).map(|p| (m, p)));
    match picked {
        None => ocerz_log!(
            "apidb: no API database at {}/macos\n",
            root.as_ref().map_or("(no root)".into(), |r| r.display().to_string())
        ),
        Some((macos, pick)) => {
            let dir = pick
                .and_then(|p| CString::new(macos.join(p).into_os_string().into_vec()).ok())
                .filter(|d| d.as_bytes().len() < libc::PATH_MAX as usize);
            match dir {
                Some(dir) => {
                    ocerz_log!(
                        "apidb: using {} for a guest declaring macOS {}.{}.{}\n",
                        dir.to_string_lossy(),
                        minos >> 16,
                        (minos >> 8) & 0xff,
                        minos & 0xff
                    );
                    G_AD_DIR.store(dir.into_raw(), Release);
                }
                None => ocerz_log!("apidb: {} holds no version directory\n", macos.display()),
            }
        }
    }
    G_AD_CHOSEN.store(true, Release);
}

/// Port of C `ocerz_apidb_dir` (src/apidb.c:848).
///
/// # Safety
///
/// None.
pub unsafe fn apidb_dir() -> *const c_char {
    if !G_AD_CHOSEN.load(Acquire) {
        ad_locked(ad_choose_locked);
    }
    ad_dir().map_or(core::ptr::null(), CStr::as_ptr)
}

/// Port of C `ocerz_apidb_set_minos` (src/apidb.c:858).
pub fn apidb_set_minos(minos: u32) {
    ad_locked(|| {
        if !G_AD_CHOSEN.load(Acquire) {
            G_AD_MINOS.store(minos, Relaxed);
        } else if minos != G_AD_MINOS.load(Relaxed) {
            ocerz_log!(
                "apidb: minimum macOS {:#x} arrived after the version directory was chosen, which stands\n",
                minos
            );
        }
    });
}

fn ad_leaf(install_name: &[u8]) -> &[u8] {
    install_name.rsplit(|&c| c == b'/').next().unwrap_or(install_name)
}

/// The slots, newest first.
fn ad_slots() -> impl Iterator<Item = &'static AdSlot> {
    // SAFETY: published slots are never changed or freed.
    let first = unsafe { G_AD_SLOTS.load(Acquire).as_ref() };
    // SAFETY: the same.
    core::iter::successors(first, |s| unsafe { s.next.as_ref() })
}

fn ad_find_slot(install_name: &[u8]) -> Option<&'static AdSlot> {
    ad_slots().find(|s| s.install_name.as_bytes() == install_name)
}

/// Keeps the answer for `install_name`.  With the lock.
fn ad_publish_locked(install_name: &[u8], lib: Option<&'static ApiLibrary>) {
    let Ok(install_name) = CString::new(install_name) else {
        return;
    };
    let slot = Box::new(AdSlot {
        install_name,
        lib,
        next: G_AD_SLOTS.load(Relaxed),
    });
    G_AD_SLOTS.store(Box::into_raw(slot), Release);
}

// ---- the parsed form is kept ----
// A native launch parsed every database its program's libraries need, and the checks the walk makes are the whole cost:
// libSystem's 435 KB, CoreFoundation's and Foundation's took a Foundation program 6-8 ms of an 18 ms launch, every
// launch, for files that change only when ocerz is updated.  So a library parsed once is written, as parsed, beside the
// translation cache's store (<store>/apidb/<leaf>.<hash of the path>.bin): the text with its fields cut out, the entries
// and shapes with each string pointer kept as its offset into that text, and the name index.  A later load of the same
// file, the same size, time, inode and device, reads that back and turns the offsets into pointers, and parses nothing.
// The store is per build of ocerz, so the layout is the one this build wrote; a library any of whose strings lies
// outside its text is not kept, and with the translation cache off (the tests) nothing is.

const AD_CACHE_MAGIC: [u8; 8] = *b"oczapi1\0";

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AdCacheHdr {
    magic: [u8; 8],
    src_size: u64,
    src_mtime_s: u64,
    src_mtime_ns: u64,
    src_ino: u64,
    src_dev: u64,
    text_len: u64,
    nentries: u64,
    nshapes: u64,
    hcap: u64,
    install_off: u64,
    sdk_off: u64,
    text_at: u64,
    entries_at: u64,
    shapes_at: u64,
    hash_at: u64,
    total: u64,
}

const AD_HDR_SIZE: usize = size_of::<AdCacheHdr>();

impl AdCacheHdr {
    /// The header for the source file `st` describes.
    fn source(st: &std::fs::Metadata) -> Self {
        AdCacheHdr {
            magic: AD_CACHE_MAGIC,
            src_size: st.size(),
            src_mtime_s: st.mtime() as u64,
            src_mtime_ns: st.mtime_nsec() as u64,
            src_ino: st.ino(),
            src_dev: st.dev(),
            ..AdCacheHdr::default()
        }
    }

    fn words(&self) -> [u64; 16] {
        [
            self.src_size,
            self.src_mtime_s,
            self.src_mtime_ns,
            self.src_ino,
            self.src_dev,
            self.text_len,
            self.nentries,
            self.nshapes,
            self.hcap,
            self.install_off,
            self.sdk_off,
            self.text_at,
            self.entries_at,
            self.shapes_at,
            self.hash_at,
            self.total,
        ]
    }

    fn from_bytes(b: &[u8; AD_HDR_SIZE]) -> Self {
        let w = |i: usize| {
            let mut x = [0; 8];
            x.copy_from_slice(&b[8 + i * 8..16 + i * 8]);
            u64::from_ne_bytes(x)
        };
        let mut magic = [0; 8];
        magic.copy_from_slice(&b[..8]);
        AdCacheHdr {
            magic,
            src_size: w(0),
            src_mtime_s: w(1),
            src_mtime_ns: w(2),
            src_ino: w(3),
            src_dev: w(4),
            text_len: w(5),
            nentries: w(6),
            nshapes: w(7),
            hcap: w(8),
            install_off: w(9),
            sdk_off: w(10),
            text_at: w(11),
            entries_at: w(12),
            shapes_at: w(13),
            hash_at: w(14),
            total: w(15),
        }
    }
}

/// Where the parsed copy of `src` is kept, its directory made when `make`.
fn ad_cache_name(src: &[u8], make: bool) -> Option<PathBuf> {
    let mut dir = [0 as c_char; libc::PATH_MAX as usize];
    // SAFETY: a C string and a local buffer.
    let on = unsafe { crate::tcache::tcache_side_dir(c"apidb".as_ptr(), i32::from(make), dir.as_mut_ptr(), dir.len()) };
    if on == 0 {
        return None;
    }
    let h = src.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &c| {
        (h ^ u64::from(c)).wrapping_mul(0x100_0000_01b3)
    });
    let name = [cbuf(&dir), b"/", ad_leaf(src), format!(".{h:016x}.bin").as_bytes()].concat();
    (name.len() < libc::PATH_MAX as usize).then(|| PathBuf::from(OsString::from_vec(name)))
}

/// The offsets (within an entry) of its string pointers.
fn entry_strings(e: &ApiEntry) -> Vec<(usize, *const c_char)> {
    use core::mem::offset_of;
    let mut v = vec![
        (offset_of!(ApiEntry, export_name), e.export_name),
        (offset_of!(ApiEntry, host), e.host),
        (offset_of!(ApiEntry, sig), e.sig),
        (offset_of!(ApiEntry, handler), e.handler),
        (offset_of!(ApiEntry, filler), e.filler),
        (offset_of!(ApiEntry, reason), e.reason),
    ];
    for (i, s) in e.structs.iter().enumerate() {
        v.push((
            offset_of!(ApiEntry, structs) + i * size_of::<ApiStructArg>() + offset_of!(ApiStructArg, shape),
            s.shape,
        ));
    }
    for (i, s) in e.inplace.iter().enumerate() {
        v.push((
            offset_of!(ApiEntry, inplace) + i * size_of::<ApiInplace>() + offset_of!(ApiInplace, sig),
            s.sig,
        ));
    }
    v
}

fn shape_strings(s: &ApiShape) -> Vec<(usize, *const c_char)> {
    use core::mem::offset_of;
    let mut v = vec![(offset_of!(ApiShape, name), s.name)];
    for (i, &w) in s.word.iter().enumerate() {
        v.push((offset_of!(ApiShape, word) + i * 8, w));
    }
    v
}

/// The parsed library's file image; `None` when a string lies outside its text.
///
/// # Safety
///
/// `al` a library parsed from `st.size()` bytes of text, which it keeps.
unsafe fn ad_cache_image(st: &std::fs::Metadata, al: &AdLibrary) -> Option<Vec<u8>> {
    // SAFETY: per the contract.
    let (entries, shapes) = unsafe {
        (
            core::slice::from_raw_parts(al.pub_.entries, al.pub_.nentries as usize),
            core::slice::from_raw_parts(al.pub_.shapes, al.pub_.nshapes as usize),
        )
    };
    let len = st.size();
    // SAFETY: the library keeps its text, `len` bytes and a NUL.
    let text = unsafe { core::slice::from_raw_parts(al.text.cast::<u8>(), len as usize + 1) };
    let base = al.text as usize;
    let off = |p: *const c_char| -> Option<u64> {
        if p.is_null() {
            return Some(0);
        }
        (p as usize)
            .checked_sub(base)
            .filter(|&o| o as u64 <= len)
            .map(|o| o as u64 + 1)
    };
    let align = |n: u64| (n + 15) & !15;
    let mut h = AdCacheHdr::source(st);
    h.text_len = len;
    h.nentries = entries.len() as u64;
    h.nshapes = shapes.len() as u64;
    h.hcap = al.hash.len() as u64;
    h.install_off = off(al.pub_.install_name)?;
    h.sdk_off = off(al.pub_.sdk_version)?;
    h.text_at = align(AD_HDR_SIZE as u64);
    h.entries_at = align(h.text_at + len + 1);
    h.shapes_at = align(h.entries_at + h.nentries * size_of::<ApiEntry>() as u64);
    h.hash_at = align(h.shapes_at + h.nshapes * size_of::<ApiShape>() as u64);
    h.total = h.hash_at + h.hcap * 4;
    let mut out = vec![0u8; h.total as usize];
    fn put(out: &mut [u8], at: usize, bytes: &[u8]) {
        out[at..at + bytes.len()].copy_from_slice(bytes);
    }
    put(&mut out, 0, &h.magic);
    for (i, w) in h.words().iter().enumerate() {
        put(&mut out, 8 + i * 8, &w.to_ne_bytes());
    }
    put(&mut out, h.text_at as usize, text);
    for (k, e) in entries.iter().enumerate() {
        use core::mem::offset_of;
        let at = h.entries_at as usize + k * size_of::<ApiEntry>();
        put(
            &mut out,
            at + offset_of!(ApiEntry, kind),
            &(e.kind as u32).to_ne_bytes(),
        );
        put(&mut out, at + offset_of!(ApiEntry, bytes), &e.bytes.to_ne_bytes());
        put(&mut out, at + offset_of!(ApiEntry, nstructs), &e.nstructs.to_ne_bytes());
        put(&mut out, at + offset_of!(ApiEntry, ninplace), &e.ninplace.to_ne_bytes());
        for (i, s) in e.structs.iter().enumerate() {
            let s_at = at + offset_of!(ApiEntry, structs) + i * size_of::<ApiStructArg>();
            put(
                &mut out,
                s_at + offset_of!(ApiStructArg, argpos),
                &s.argpos.to_ne_bytes(),
            );
        }
        for (i, s) in e.inplace.iter().enumerate() {
            let s_at = at + offset_of!(ApiEntry, inplace) + i * size_of::<ApiInplace>();
            put(&mut out, s_at + offset_of!(ApiInplace, argpos), &s.argpos.to_ne_bytes());
            put(&mut out, s_at + offset_of!(ApiInplace, offset), &s.offset.to_ne_bytes());
        }
        for (field, p) in entry_strings(e) {
            put(&mut out, at + field, &off(p)?.to_ne_bytes());
        }
    }
    for (k, s) in shapes.iter().enumerate() {
        use core::mem::offset_of;
        let at = h.shapes_at as usize + k * size_of::<ApiShape>();
        put(&mut out, at + offset_of!(ApiShape, version), &s.version.to_ne_bytes());
        put(&mut out, at + offset_of!(ApiShape, words), &s.words.to_ne_bytes());
        for (field, p) in shape_strings(s) {
            put(&mut out, at + field, &off(p)?.to_ne_bytes());
        }
    }
    for (i, v) in al.hash.iter().enumerate() {
        put(&mut out, h.hash_at as usize + i * 4, &v.to_ne_bytes());
    }
    Some(out)
}

fn ad_cache_save(src: &[u8], st: &std::fs::Metadata, lib: &'static ApiLibrary) {
    let Some(name) = ad_cache_name(src, true) else { return };
    // SAFETY: every library of this module heads an AdLibrary, parsed from `st.size()` bytes of text.
    let image = unsafe { ad_cache_image(st, &*core::ptr::from_ref(lib).cast::<AdLibrary>()) };
    let Some(image) = image else { return };
    let mut tmp = name.clone().into_os_string();
    tmp.push(format!(".{}", std::process::id()));
    let tmp = PathBuf::from(tmp);
    let wrote = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(&tmp)
        .map(|mut f| f.write_all(&image).is_ok());
    if let Ok(wrote) = wrote {
        if !wrote || std::fs::rename(&tmp, &name).is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
    }
}

/// The library of the parsed copy of `src`, if there is one for the file `st` describes.
fn ad_cache_load(src: &[u8], st: &std::fs::Metadata) -> Option<&'static ApiLibrary> {
    let mut file = std::fs::File::open(ad_cache_name(src, false)?).ok()?;
    let size = file.metadata().ok()?.len();
    let mut head = [0; AD_HDR_SIZE];
    file.read_exact(&mut head).ok()?;
    let h = AdCacheHdr::from_bytes(&head);
    let want = AdCacheHdr::source(st);
    let end = |at: u64, n: u64, each: usize| n.checked_mul(each as u64).and_then(|b| at.checked_add(b));
    if h.magic != AD_CACHE_MAGIC
        || h.total != size
        || h.total > 1 << 30
        || h.words()[..5] != want.words()[..5]
        || h.nentries > 1 << 24
        || h.nshapes > 1 << 20
        || h.text_at < AD_HDR_SIZE as u64
        || end(h.text_at, h.text_len.checked_add(1)?, 1)? > h.entries_at
        || end(h.entries_at, h.nentries, size_of::<ApiEntry>())? > h.shapes_at
        || end(h.shapes_at, h.nshapes, size_of::<ApiShape>())? > h.hash_at
        || end(h.hash_at, h.hcap, 4)? > h.total
        || h.entries_at % 8 != 0
        || h.shapes_at % 8 != 0
        || h.hash_at % 4 != 0
        || (h.hcap != 0 && (!h.hcap.is_power_of_two() || h.hcap <= h.nentries))
        || (h.hcap == 0 && h.nentries != 0)
    {
        return None;
    }
    // words, so that the records are aligned
    let mut buf = vec![0u64; (h.total as usize).div_ceil(8)];
    let base = buf.as_mut_ptr().cast::<u8>();
    // SAFETY: the vector holds at least `total` bytes.
    let bytes = unsafe { core::slice::from_raw_parts_mut(base, h.total as usize) };
    file.seek(SeekFrom::Start(0)).ok()?;
    file.read_exact(bytes).ok()?;
    if bytes[(h.text_at + h.text_len) as usize] != 0 || h.install_off > h.text_len + 1 || h.sdk_off > h.text_len + 1 {
        return None;
    }
    let word = |bytes: &[u8], at: usize| {
        let mut x = [0; 4];
        x.copy_from_slice(&bytes[at..at + 4]);
        u32::from_ne_bytes(x)
    };
    let text = base.wrapping_add(h.text_at as usize).cast::<c_char>();
    // turns the offset + 1 at `at` into a pointer into the text
    let fix = |at: usize| -> Option<()> {
        // SAFETY: `at` is an aligned pointer field of a record within the buffer.
        unsafe {
            let slot = base.add(at).cast::<u64>();
            let o = slot.read();
            if o > h.text_len + 1 {
                return None;
            }
            let p: *const c_char = if o == 0 {
                core::ptr::null()
            } else {
                text.add(o as usize - 1)
            };
            base.add(at).cast::<*const c_char>().write(p);
        }
        Some(())
    };
    for k in 0..h.nentries as usize {
        use core::mem::offset_of;
        let at = h.entries_at as usize + k * size_of::<ApiEntry>();
        ApiKind::from_raw(word(bytes, at + offset_of!(ApiEntry, kind)))?;
        if u64::from(word(bytes, at + offset_of!(ApiEntry, nstructs))) > APIDB_STRUCT_ARGS
            || u64::from(word(bytes, at + offset_of!(ApiEntry, ninplace))) > APIDB_INPLACE
        {
            return None;
        }
        for (field, _) in entry_strings(&ApiEntry::default()) {
            fix(at + field)?;
        }
    }
    for k in 0..h.nshapes as usize {
        let at = h.shapes_at as usize + k * size_of::<ApiShape>();
        if u64::from(word(bytes, at + core::mem::offset_of!(ApiShape, words))) > APIDB_SHAPE_WORDS {
            return None;
        }
        for (field, _) in shape_strings(&ApiShape::default()) {
            fix(at + field)?;
        }
    }
    if h.install_off == 0 {
        return None;
    }
    let header_at = |o: u64| {
        if o == 0 {
            core::ptr::null()
        } else {
            text.wrapping_add(o as usize - 1).cast_const()
        }
    };
    let buf: &'static mut [u64] = buf.leak();
    let base = buf.as_ptr().cast::<u8>();
    // SAFETY: the records were checked and fixed up; the buffer lives for ever.
    unsafe {
        let entries = core::slice::from_raw_parts(base.add(h.entries_at as usize).cast(), h.nentries as usize);
        let shapes = core::slice::from_raw_parts(base.add(h.shapes_at as usize).cast(), h.nshapes as usize);
        let hash: &[u32] = core::slice::from_raw_parts(base.add(h.hash_at as usize).cast(), h.hcap as usize);
        if hash.iter().any(|&v| u64::from(v) > h.nentries) {
            return None;
        }
        let header = [header_at(h.install_off), header_at(h.sdk_off)];
        Some(publish_library(src, text, header, entries, shapes, hash))
    }
}

/// Port of C `ad_load_locked` (src/apidb.c:1151).
fn ad_load_locked(install_name: &[u8]) -> Option<&'static ApiLibrary> {
    ad_choose_locked();
    let dir = ad_dir()?;
    let leaf = ad_leaf(install_name);
    if leaf.is_empty() {
        return None;
    }
    let path = [dir.to_bytes(), b"/", leaf, b".api"].concat();
    if path.len() >= libc::PATH_MAX as usize {
        return None;
    }
    let shown = String::from_utf8_lossy(&path).into_owned();
    let file = Path::new(OsStr::from_bytes(&path));
    let st = std::fs::metadata(file).ok().filter(std::fs::Metadata::is_file);

    let mut lib = st.as_ref().and_then(|st| ad_cache_load(&path, st));
    if let Some(lib) = lib {
        ocerz_log!("apidb: {} from its parsed copy, {} exports\n", shown, lib.nentries);
    }
    if lib.is_none() {
        let text = match std::fs::read(file) {
            Ok(text) => text,
            Err(e) => {
                if !matches!(e.raw_os_error(), Some(libc::ENOENT | libc::ENOTDIR)) {
                    // SAFETY: strerror returns a C string.
                    let why = unsafe { crate::util::cs(libc::strerror(e.raw_os_error().unwrap_or(0))) };
                    diag!("ocerz: apidb: cannot read {shown}: {why}\n");
                }
                return None;
            }
        };
        let parsed = match parse(&path, &text) {
            Ok(parsed) => parsed,
            Err(Refusal(line, msg)) => {
                diag!("ocerz: apidb: refusing {shown}:{line}: {msg}\n");
                return None;
            }
        };
        if let Some(st) = st.as_ref().filter(|st| st.size() == text.len() as u64) {
            ad_cache_save(&path, st, parsed);
        }
        lib = Some(parsed);
    }
    let lib = lib?;
    // SAFETY: a library's install name is a C string.
    let described = unsafe { cstr_bytes(lib.install_name) };
    if described != install_name {
        ocerz_log!(
            "apidb: {} describes {}, not {}\n",
            shown,
            String::from_utf8_lossy(described),
            String::from_utf8_lossy(install_name)
        );
        ad_publish_locked(described, Some(lib));
        return None;
    }
    ocerz_log!(
        "apidb: loaded {}, {} exports and {} shapes\n",
        shown,
        lib.nentries,
        lib.nshapes
    );
    Some(lib)
}

/// Port of C `ocerz_apidb_library` (src/apidb.c:1223).
///
/// # Safety
///
/// `install_name` null or a C string.
pub unsafe fn apidb_library(install_name: *const c_char) -> *const ApiLibrary {
    // SAFETY: per the contract.
    let name = unsafe { cstr_bytes(install_name) };
    if name.is_empty() {
        return core::ptr::null();
    }
    let answer = |lib: Option<&'static ApiLibrary>| lib.map_or(core::ptr::null(), core::ptr::from_ref);
    if let Some(s) = ad_find_slot(name) {
        return answer(s.lib);
    }
    ad_locked(|| {
        if let Some(s) = ad_find_slot(name) {
            return answer(s.lib);
        }
        let taken = ad_slots().any(|s| ad_leaf(s.install_name.as_bytes()) == ad_leaf(name));
        let lib = if taken { None } else { ad_load_locked(name) };
        ad_publish_locked(name, lib);
        answer(lib)
    })
}

static G_AD_NAMES: AtomicPtr<*const c_char> = AtomicPtr::new(core::ptr::null_mut());
static G_AD_NAMES_N: AtomicI32 = AtomicI32::new(0);

/// The install name the database file `text` declares.
fn declared_name(text: &[u8]) -> Option<&[u8]> {
    let mut records = text.split(|&c| c == b'\n').filter(|l| !l.is_empty() && l[0] != b'#');
    if records.next()? != b"ocerz-apidb 1" {
        return None;
    }
    let second = records.next()?;
    second.strip_prefix(b"library ").filter(|_| second.len() > 9)
}

/// Port of C `ocerz_apidb_install_names` (src/apidb.c:1248): the install names the version directory describes.
///
/// # Safety
///
/// `count` null or writable.
pub unsafe fn apidb_install_names(count: *mut i32) -> *mut *const c_char {
    // SAFETY: per the contract.
    unsafe {
        if !count.is_null() {
            *count = 0;
        }
        ad_locked(|| {
            ad_choose_locked();
            if G_AD_NAMES.load(Acquire).is_null() {
                if let Some(dir) = ad_dir() {
                    let dir = Path::new(OsStr::from_bytes(dir.to_bytes()));
                    let names: Vec<*const c_char> = std::fs::read_dir(dir)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter(|e| e.file_name().as_bytes().len() >= 5 && e.file_name().as_bytes().ends_with(b".api"))
                        .filter_map(|e| std::fs::read(e.path()).ok())
                        .filter_map(|text| declared_name(&text).and_then(|n| CString::new(n).ok()))
                        .map(|n| n.into_raw().cast_const())
                        .collect();
                    if !names.is_empty() {
                        G_AD_NAMES_N.store(names.len() as i32, Release);
                        G_AD_NAMES.store(names.leak().as_mut_ptr(), Release);
                    }
                }
            }
            if !count.is_null() {
                *count = G_AD_NAMES_N.load(Acquire);
            }
            G_AD_NAMES.load(Acquire)
        })
    }
}
