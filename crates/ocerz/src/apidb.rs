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

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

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
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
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

/// C `AD_VAR_BYTES_MAX` (src/apidb.c:80).
const AD_VAR_BYTES_MAX: u64 = 1u64 << 20u64;

/// C `AD_FIELDS_MAX` (src/apidb.c:81).
const AD_FIELDS_MAX: u64 = crate::apidb::APIDB_SHAPE_WORDS + 8u64;

/// C `AdLibrary` (apidb.c:83).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AdLibrary {
    pub pub_: ApiLibrary,
    pub text: *mut c_char,
    pub path: *mut c_char,
    pub hash: *mut u32,
    pub hcap: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(AdLibrary, pub_) == 0);
    assert!(core::mem::offset_of!(AdLibrary, text) == 56);
    assert!(core::mem::offset_of!(AdLibrary, path) == 64);
    assert!(core::mem::offset_of!(AdLibrary, hash) == 72);
    assert!(core::mem::offset_of!(AdLibrary, hcap) == 80);
    assert!(core::mem::size_of::<AdLibrary>() == 88);
    assert!(core::mem::align_of::<AdLibrary>() == 8);
};

impl Default for AdLibrary {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `AdStructRec` (apidb.c:91).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AdStructRec {
    pub line: i32,
    pub export_name: *const c_char,
    pub argpos: i32,
    pub shape: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(AdStructRec, line) == 0);
    assert!(core::mem::offset_of!(AdStructRec, export_name) == 8);
    assert!(core::mem::offset_of!(AdStructRec, argpos) == 16);
    assert!(core::mem::offset_of!(AdStructRec, shape) == 24);
    assert!(core::mem::size_of::<AdStructRec>() == 32);
    assert!(core::mem::align_of::<AdStructRec>() == 8);
};

impl Default for AdStructRec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `AdInplaceRec` (apidb.c:98).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AdInplaceRec {
    pub line: i32,
    pub export_name: *const c_char,
    pub argpos: i32,
    pub offset: u32,
    pub sig: *const c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(AdInplaceRec, line) == 0);
    assert!(core::mem::offset_of!(AdInplaceRec, export_name) == 8);
    assert!(core::mem::offset_of!(AdInplaceRec, argpos) == 16);
    assert!(core::mem::offset_of!(AdInplaceRec, offset) == 20);
    assert!(core::mem::offset_of!(AdInplaceRec, sig) == 24);
    assert!(core::mem::size_of::<AdInplaceRec>() == 32);
    assert!(core::mem::align_of::<AdInplaceRec>() == 8);
};

impl Default for AdInplaceRec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `AdParse` (apidb.c:106).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AdParse {
    pub path: *const c_char,
    pub err: *mut c_char,
    pub errlen: usize,
    pub lib: *mut AdLibrary,
    pub entries: *mut ApiEntry,
    pub entry_line: *mut i32,
    pub nentries: i32,
    pub centries: i32,
    pub shapes: *mut ApiShape,
    pub shape_line: *mut i32,
    pub nshapes: i32,
    pub cshapes: i32,
    pub structs: *mut AdStructRec,
    pub nstructs: i32,
    pub cstructs: i32,
    pub inplace: *mut AdInplaceRec,
    pub ninplace: i32,
    pub cinplace: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(AdParse, path) == 0);
    assert!(core::mem::offset_of!(AdParse, err) == 8);
    assert!(core::mem::offset_of!(AdParse, errlen) == 16);
    assert!(core::mem::offset_of!(AdParse, lib) == 24);
    assert!(core::mem::offset_of!(AdParse, entries) == 32);
    assert!(core::mem::offset_of!(AdParse, entry_line) == 40);
    assert!(core::mem::offset_of!(AdParse, nentries) == 48);
    assert!(core::mem::offset_of!(AdParse, centries) == 52);
    assert!(core::mem::offset_of!(AdParse, shapes) == 56);
    assert!(core::mem::offset_of!(AdParse, shape_line) == 64);
    assert!(core::mem::offset_of!(AdParse, nshapes) == 72);
    assert!(core::mem::offset_of!(AdParse, cshapes) == 76);
    assert!(core::mem::offset_of!(AdParse, structs) == 80);
    assert!(core::mem::offset_of!(AdParse, nstructs) == 88);
    assert!(core::mem::offset_of!(AdParse, cstructs) == 92);
    assert!(core::mem::offset_of!(AdParse, inplace) == 96);
    assert!(core::mem::offset_of!(AdParse, ninplace) == 104);
    assert!(core::mem::offset_of!(AdParse, cinplace) == 108);
    assert!(core::mem::size_of::<AdParse>() == 112);
    assert!(core::mem::align_of::<AdParse>() == 8);
};

impl Default for AdParse {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ad_refuse` (src/apidb.c:127).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_refuse(p: *mut AdParse, line: i32, fmt: *const c_char) -> i32 {
    todo!("port ad_refuse")
}

/// Port of C `ad_hash_name` (src/apidb.c:141).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_hash_name(s: *const c_char) -> u32 {
    todo!("port ad_hash_name")
}

/// Port of C `ad_hash_find` (src/apidb.c:151).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_hash_find(lib: *const AdLibrary, entries: *const ApiEntry, name: *const c_char) -> i32 {
    todo!("port ad_hash_find")
}

/// Port of C `ad_hash_grow` (src/apidb.c:165).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_hash_grow(lib: *mut AdLibrary, entries: *const ApiEntry, n: i32) -> i32 {
    todo!("port ad_hash_grow")
}

/// Port of C `ad_hash_put` (src/apidb.c:187).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_hash_put(lib: *mut AdLibrary, entries: *const ApiEntry, k: i32) {
    todo!("port ad_hash_put")
}

/// Port of C `ad_grow` (src/apidb.c:196).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_grow(arr: *mut *mut c_void, cap: *mut i32, want: i32, elem: usize) -> i32 {
    todo!("port ad_grow")
}

/// Port of C `ad_decimal` (src/apidb.c:211).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_decimal(s: *const c_char, max: u64, out: *mut u64) -> i32 {
    todo!("port ad_decimal")
}

/// Port of C `ad_version` (src/apidb.c:230).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_version(s: *const c_char, packed: *mut u32) -> i32 {
    todo!("port ad_version")
}

/// Port of C `ad_kind_name` (src/apidb.c:257).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_kind_name(k: ApiKind) -> *const c_char {
    todo!("port ad_kind_name")
}

/// Port of C `ad_callback_sig` (src/apidb.c:269).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_callback_sig(s: *const c_char) -> i32 {
    todo!("port ad_callback_sig")
}

/// Port of C `ad_add_entry` (src/apidb.c:282).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_add_entry(p: *mut AdParse, line: i32, kind: ApiKind, name: *const c_char, out: *mut *mut ApiEntry) -> i32 {
    todo!("port ad_add_entry")
}

/// Port of C `ad_record` (src/apidb.c:309).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_record(p: *mut AdParse, line: i32, f: *mut *mut c_char, nf: i32) -> i32 {
    todo!("port ad_record")
}

/// Port of C `ad_resolve_inplace` (src/apidb.c:457).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_resolve_inplace(p: *mut AdParse) -> i32 {
    todo!("port ad_resolve_inplace")
}

/// Port of C `ad_resolve_structs` (src/apidb.c:494).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_resolve_structs(p: *mut AdParse) -> i32 {
    todo!("port ad_resolve_structs")
}

/// Port of C `ad_free_parse` (src/apidb.c:534).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_free_parse(p: *mut AdParse) {
    todo!("port ad_free_parse")
}

/// Port of C `ocerz_apidb_parse` (src/apidb.c:550).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn apidb_parse(
    path: *const c_char,
    text: *const c_char,
    len: usize,
    err: *mut c_char,
    errlen: usize,
) -> *const ApiLibrary {
    todo!("port ocerz_apidb_parse")
}

/// Port of C `ocerz_apidb_find` (src/apidb.c:694).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn apidb_find(lib: *const ApiLibrary, export_name: *const c_char) -> *const ApiEntry {
    todo!("port ocerz_apidb_find")
}

/// Port of C `ocerz_apidb_shape` (src/apidb.c:703).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn apidb_shape(lib: *const ApiLibrary, name: *const c_char, version: u64) -> *const ApiShape {
    todo!("port ocerz_apidb_shape")
}

/// C `AdSlot` (apidb.c:714).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AdSlot {
    pub install_name: *mut c_char,
    pub lib: *const ApiLibrary,
    pub next: *mut AdSlot,
}

const _: () = {
    assert!(core::mem::offset_of!(AdSlot, install_name) == 0);
    assert!(core::mem::offset_of!(AdSlot, lib) == 8);
    assert!(core::mem::offset_of!(AdSlot, next) == 16);
    assert!(core::mem::size_of::<AdSlot>() == 24);
    assert!(core::mem::align_of::<AdSlot>() == 8);
};

impl Default for AdSlot {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/apidb.c:720
/// C `static pthread_mutex_t g_ad_lock` (src/apidb.c:720).
static G_AD_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(AdSlot *) g_ad_slots` (src/apidb.c:721).
static G_AD_SLOTS: crate::util::RacyCell</* _Atomic AdSlot * */ AtomicU64> =
    // SAFETY: all-zero bytes are a valid `/* _Atomic AdSlot * */ AtomicU64`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static _Atomic(int) g_ad_chosen` (src/apidb.c:722).
static G_AD_CHOSEN: crate::util::RacyCell<AtomicI32> =
    // SAFETY: all-zero bytes are a valid `AtomicI32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t g_ad_minos` (src/apidb.c:723).
static G_AD_MINOS: AtomicU32 = AtomicU32::new(0);

/// C `static char[1024] g_ad_dir` (src/apidb.c:724).
static G_AD_DIR: crate::util::RacyCell<[c_char; 1024]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ad_preload_once` (src/apidb.c:726).
fn ad_preload_once() {
    todo!("port ad_preload_once")
}

/// Port of C `ocerz_apidb_preload` (src/apidb.c:734).
pub fn apidb_preload() {
    todo!("port ocerz_apidb_preload")
}

/// Port of C `ocerz_apidb_postfork_child` (src/apidb.c:740).
pub fn apidb_postfork_child() {
    todo!("port ocerz_apidb_postfork_child")
}

/// Port of C `ad_default_root` (src/apidb.c:746).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_default_root(out: *mut c_char, outlen: usize) -> i32 {
    todo!("port ad_default_root")
}

/// Port of C `ad_choose_locked` (src/apidb.c:772).
fn ad_choose_locked() {
    todo!("port ad_choose_locked")
}

/// Port of C `ocerz_apidb_dir` (src/apidb.c:848).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn apidb_dir() -> *const c_char {
    todo!("port ocerz_apidb_dir")
}

/// Port of C `ocerz_apidb_set_minos` (src/apidb.c:858).
pub fn apidb_set_minos(minos: u32) {
    todo!("port ocerz_apidb_set_minos")
}

/// Port of C `ad_read_file` (src/apidb.c:869).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_read_file(path: *const c_char, len_out: *mut usize, missing: *mut i32) -> *mut c_char {
    todo!("port ad_read_file")
}

/// Port of C `ad_leaf` (src/apidb.c:912).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_leaf(install_name: *const c_char) -> *const c_char {
    todo!("port ad_leaf")
}

/// Port of C `ad_find_leaf_locked` (src/apidb.c:918).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_find_leaf_locked(install_name: *const c_char) -> *mut AdSlot {
    todo!("port ad_find_leaf_locked")
}

/// Port of C `ad_publish_locked` (src/apidb.c:927).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_publish_locked(install_name: *const c_char, lib: *const ApiLibrary) -> *mut AdSlot {
    todo!("port ad_publish_locked")
}

/// C `AdCacheHdr` (apidb.c:958).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AdCacheHdr {
    pub magic: [c_char; 8],
    pub src_size: u64,
    pub src_mtime_s: u64,
    pub src_mtime_ns: u64,
    pub src_ino: u64,
    pub src_dev: u64,
    pub text_len: u64,
    pub nentries: u64,
    pub nshapes: u64,
    pub hcap: u64,
    pub install_off: u64,
    pub sdk_off: u64,
    pub text_at: u64,
    pub entries_at: u64,
    pub shapes_at: u64,
    pub hash_at: u64,
    pub total: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(AdCacheHdr, magic) == 0);
    assert!(core::mem::offset_of!(AdCacheHdr, src_size) == 8);
    assert!(core::mem::offset_of!(AdCacheHdr, src_mtime_s) == 16);
    assert!(core::mem::offset_of!(AdCacheHdr, src_mtime_ns) == 24);
    assert!(core::mem::offset_of!(AdCacheHdr, src_ino) == 32);
    assert!(core::mem::offset_of!(AdCacheHdr, src_dev) == 40);
    assert!(core::mem::offset_of!(AdCacheHdr, text_len) == 48);
    assert!(core::mem::offset_of!(AdCacheHdr, nentries) == 56);
    assert!(core::mem::offset_of!(AdCacheHdr, nshapes) == 64);
    assert!(core::mem::offset_of!(AdCacheHdr, hcap) == 72);
    assert!(core::mem::offset_of!(AdCacheHdr, install_off) == 80);
    assert!(core::mem::offset_of!(AdCacheHdr, sdk_off) == 88);
    assert!(core::mem::offset_of!(AdCacheHdr, text_at) == 96);
    assert!(core::mem::offset_of!(AdCacheHdr, entries_at) == 104);
    assert!(core::mem::offset_of!(AdCacheHdr, shapes_at) == 112);
    assert!(core::mem::offset_of!(AdCacheHdr, hash_at) == 120);
    assert!(core::mem::offset_of!(AdCacheHdr, total) == 128);
    assert!(core::mem::size_of::<AdCacheHdr>() == 136);
    assert!(core::mem::align_of::<AdCacheHdr>() == 8);
};

impl Default for AdCacheHdr {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): initializer at src/apidb.c:966
/// C `static const char[8] ad_cache_magic` (src/apidb.c:966).
static AD_CACHE_MAGIC: crate::util::RacyCell<[c_char; 8]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 8]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ad_cache_name` (src/apidb.c:968).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_cache_name(src: *const c_char, make: i32, out: *mut c_char, n: usize) -> i32 {
    todo!("port ad_cache_name")
}

/// Port of C `ad_cache_off` (src/apidb.c:982).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_cache_off(text: *const c_char, len: u64, p: *const c_char, out: *mut u64) -> i32 {
    todo!("port ad_cache_off")
}

/// Port of C `ad_cache_save` (src/apidb.c:994).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_cache_save(src: *const c_char, st: *const libc::stat, lib: *const AdLibrary) {
    todo!("port ad_cache_save")
}

// TODO(port): C macro AD_OFF = ( field ) do { ok = ok && ad_cache_off ( lib -> text , len , ( field ) , & o ) ; ( field ) = ( const char * ) ( uintptr_t ) o ; } while ( 0 ) (src/apidb.c:1034)

/// Port of C `ad_cache_load` (src/apidb.c:1066).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_cache_load(src: *const c_char, st: *const libc::stat) -> *const ApiLibrary {
    todo!("port ad_cache_load")
}

// TODO(port): C macro AD_FIX = ( field ) do { uint64_t o_ = ( uint64_t ) ( uintptr_t ) ( field ) ; ok = ok && o_ <= h . text_len + 1 ; ( field ) = o_ ? text + o_ - 1 : NULL ; } while ( 0 ) (src/apidb.c:1102)

/// Port of C `ad_load_locked` (src/apidb.c:1156).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_load_locked(install_name: *const c_char) -> *const ApiLibrary {
    todo!("port ad_load_locked")
}

/// Port of C `ad_find_slot` (src/apidb.c:1204).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ad_find_slot(install_name: *const c_char) -> *mut AdSlot {
    todo!("port ad_find_slot")
}

/// Port of C `ocerz_apidb_library` (src/apidb.c:1212).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn apidb_library(install_name: *const c_char) -> *const ApiLibrary {
    todo!("port ocerz_apidb_library")
}

/// C `static char ** g_ad_names` (src/apidb.c:1235).
static G_AD_NAMES: core::sync::atomic::AtomicPtr<*mut c_char> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ad_names_n` (src/apidb.c:1236).
static G_AD_NAMES_N: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_apidb_install_names` (src/apidb.c:1238).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn apidb_install_names(count: *mut i32) -> *mut *const c_char {
    todo!("port ocerz_apidb_install_names")
}
