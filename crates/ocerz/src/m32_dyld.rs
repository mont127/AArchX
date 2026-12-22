//! i386 Mach-O images for m32 (include/ocerz/m32.h).
//!
//! The main executable of an i386 game is non-PIE and linked at 0x1000; the window is ours, so it maps at its own
//! addresses and needs no rebase.  Dylibs slide to wherever ocerz_map_anywhere puts them.  Every bind (lazy ones
//! included) is applied at load, so dyld_stub_binder is never reached and each __la_symbol_ptr holds its final
//! target from the first call on.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::cpu::Cpu;
use crate::m32_image::M32Image;
use crate::m32_image::M32Sect;
use crate::vm::Vm;

/// C `M32Image *[256] m32_images`.
pub static M32_IMAGES: crate::util::RacyCell<[*mut M32Image; 256]> =
    // SAFETY: all-zero bytes are a valid `[*mut M32Image; 256]`, as for the C global.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `int m32_nimages`.
pub static M32_NIMAGES: AtomicI32 = AtomicI32::new(0);

/// Port of C `le32` (src/m32_dyld.c:35).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn le32(p: *const u8) -> u32 {
    todo!("port le32")
}

/// Port of C `be32` (src/m32_dyld.c:36).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn be32(p: *const u8) -> u32 {
    todo!("port be32")
}

/// Port of C `be64` (src/m32_dyld.c:37).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn be64(p: *const u8) -> u64 {
    todo!("port be64")
}

/// Port of C `slice_i386` (src/m32_dyld.c:40).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn slice_i386(buf: *const u8, len: usize, slen: *mut usize, has_x86_64: *mut i32) -> *const u8 {
    todo!("port slice_i386")
}

/// Port of C `read_all` (src/m32_dyld.c:73).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn read_all(path: *const c_char, len: *mut usize) -> *mut u8 {
    todo!("port read_all")
}

/// Which of the i386 (1) and x86_64 (2) architectures a Mach-O file holds.
///
/// # Safety
///
/// `path` a C string.
unsafe fn slices(path: *const c_char) -> i32 {
    const MH_MAGIC: u32 = 0xfeed_face;
    const FAT_MAGIC: u32 = 0xcafe_babe;
    const FAT_MAGIC_64: u32 = 0xcafe_babf;
    const CPU_TYPE_I386: u32 = 7;
    const CPU_TYPE_X86_64: u32 = 0x0100_0007;
    let mut head = [0u8; 4096];
    // SAFETY: per the contract; the read stays within the buffer.
    let n = unsafe {
        let fd = libc::open(path, libc::O_RDONLY);
        if fd < 0 {
            return 0;
        }
        let n = libc::read(fd, head.as_mut_ptr().cast(), head.len());
        libc::close(fd);
        n
    };
    if n < 28 {
        return 0;
    }
    let word = |at: usize| [head[at], head[at + 1], head[at + 2], head[at + 3]];
    let be = |at: usize| u32::from_be_bytes(word(at));
    // a fat file's slices can lie beyond the first page; its arch table cannot
    if u32::from_le_bytes(word(0)) == MH_MAGIC {
        return i32::from(u32::from_le_bytes(word(4)) == CPU_TYPE_I386);
    }
    let mut found = 0;
    if be(0) == FAT_MAGIC || be(0) == FAT_MAGIC_64 {
        let stride = if be(0) == FAT_MAGIC_64 { 32 } else { 20 };
        for i in 0..be(4) as usize {
            if 8 + (i + 1) * stride > n as usize {
                break;
            }
            let cpu = be(8 + i * stride);
            found |= i32::from(cpu == CPU_TYPE_I386) | i32::from(cpu == CPU_TYPE_X86_64) << 1;
        }
    }
    found
}

/// An i386-only program: one with an x86_64 slice runs through the x86_64 path.
///
/// # Safety
///
/// `path` a C string.
pub unsafe fn m32_is_i386(path: *const c_char) -> i32 {
    // SAFETY: per the contract.
    i32::from(unsafe { slices(path) } == 1)
}

/// Port of C `uleb` (src/m32_dyld.c:126).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn uleb(p: *mut *const u8, end: *const u8) -> u64 {
    todo!("port uleb")
}

/// Port of C `sleb` (src/m32_dyld.c:141).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sleb(p: *mut *const u8, end: *const u8) -> i64 {
    todo!("port sleb")
}

/// Port of C `seg_addr` (src/m32_dyld.c:159).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn seg_addr(img: *const M32Image, seg: u32, off: u64) -> u32 {
    todo!("port seg_addr")
}

/// Port of C `rebase` (src/m32_dyld.c:166).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn rebase(img: *mut M32Image) {
    todo!("port rebase")
}

// TODO(port): C macro M32_REBASE_ONE = ( ) do { uint32_t a = seg_addr ( img , seg , off ) ; if ( a ) m32_wr ( a , m32_rd ( a ) + ( uint32_t ) img -> slide ) ; off += 4 ; } while ( 0 ) (src/m32_dyld.c:174)

/// Port of C `m32_weak_definition` (src/m32_dyld.c:204).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn m32_weak_definition(name: *const c_char) -> u32 {
    todo!("port m32_weak_definition")
}

/// Port of C `bind_stream` (src/m32_dyld.c:215).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bind_stream(img: *mut M32Image, boff: u32, bsize: u32, lazy: i32, weak_stream: i32) -> i32 {
    todo!("port bind_stream")
}

// TODO(port): C macro M32_BIND_ONE = ( ) do { uint32_t a = seg_addr ( img , seg , off ) ; if ( weak_stream ) { /* dyld coalesces a weak symbol to its first definition in load order */ if ( name != weak_name ) { weak_name = name ; w = m32_weak_definition ( name ) ; } if ( a && w ) m32_wr ( a , type == BIND_TYPE_TEXT_PCREL32 ? w + ( uint32_t ) addend - ( a + 4 ) : w + ( uint32_t ) addend ) ; off += 4 ; break ; } uint32_t v = m32_resolve ( img , ordinal , name , flags & BIND_SYMBOL_FLAGS_WEAK_IMPORT ) ; if ( ! v && ! ( flags & BIND_SYMBOL_FLAGS_WEAK_IMPORT ) ) bad ++ ; if ( a ) { if ( type == BIND_TYPE_TEXT_PCREL32 ) m32_wr ( a , v + ( uint32_t ) addend - ( a + 4 ) ) ; else m32_wr ( a , v ? v + ( uint32_t ) addend : 0 ) ; } off += 4 ; } while ( 0 ) (src/m32_dyld.c:227)

/// Port of C `parse` (src/m32_dyld.c:278).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn parse(img: *mut M32Image) -> i32 {
    todo!("port parse")
}

/// Port of C `map` (src/m32_dyld.c:374).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn map(img: *mut M32Image, want_fixed: i32) -> i32 {
    todo!("port map")
}

/// Port of C `m32_section` (src/m32_dyld.c:414).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_section(img: *const M32Image, seg: *const c_char, sect: *const c_char) -> *const M32Sect {
    todo!("port m32_section")
}

/// Port of C `defined_ext` (src/m32_dyld.c:422).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn defined_ext(nl: *const u8) -> i32 {
    todo!("port defined_ext")
}

/// Port of C `sym_hash` (src/m32_dyld.c:424).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sym_hash(s: *const c_char) -> u32 {
    todo!("port sym_hash")
}

/// Port of C `index_symbols` (src/m32_dyld.c:435).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn index_symbols(img: *mut M32Image) {
    todo!("port index_symbols")
}

/// Port of C `m32_image_load` (src/m32_dyld.c:465).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_image_load(path: *const c_char, is_main: i32) -> *mut M32Image {
    todo!("port m32_image_load")
}

/// Port of C `legacy_ordinal` (src/m32_dyld.c:507).
fn legacy_ordinal(n_desc: u16) -> i32 {
    todo!("port legacy_ordinal")
}

/// Port of C `legacy_symbol` (src/m32_dyld.c:514).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn legacy_symbol(img: *mut M32Image, symidx: u32, name_out: *mut *const c_char, weak: *mut i32) -> u32 {
    todo!("port legacy_symbol")
}

/// Port of C `legacy_fixups` (src/m32_dyld.c:533).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn legacy_fixups(img: *mut M32Image) -> i32 {
    todo!("port legacy_fixups")
}

/// Port of C `protect_segments` (src/m32_dyld.c:614).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn protect_segments(img: *mut M32Image) {
    todo!("port protect_segments")
}

/// Port of C `sp_stub_binding_helper` (src/m32_dyld.c:628).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_stub_binding_helper(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_stub_binding_helper")
}

/// Port of C `dyld_section` (src/m32_dyld.c:639).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dyld_section(img: *mut M32Image) {
    todo!("port dyld_section")
}

/// Port of C `m32_image_fixup` (src/m32_dyld.c:650).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_image_fixup(img: *mut M32Image) -> i32 {
    todo!("port m32_image_fixup")
}

/// C `static char[1024] g_exe_dir` (src/m32_dyld.c:675).
static G_EXE_DIR: crate::util::RacyCell<[c_char; 1024]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static char[1024] g_guest32_root` (src/m32_dyld.c:675).
static G_GUEST32_ROOT: crate::util::RacyCell<[c_char; 1024]> =
    // SAFETY: all-zero bytes are a valid `[c_char; 1024]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_dir` (src/m32_dyld.c:678).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dir(out: *mut c_char, n: usize) -> i32 {
    todo!("port ocerz_dir")
}

/// Port of C `guest32_root` (src/m32_dyld.c:693).
fn guest32_root() {
    todo!("port guest32_root")
}

/// Port of C `cxx_runtime_name` (src/m32_dyld.c:716).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cxx_runtime_name(name: *const c_char) -> i32 {
    todo!("port cxx_runtime_name")
}

/// Port of C `runtime_libstdcxx` (src/m32_dyld.c:725).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn runtime_libstdcxx(path: *const c_char) -> i32 {
    todo!("port runtime_libstdcxx")
}

/// Port of C `m32_fontconfig_default` (src/m32_dyld.c:736).
pub fn m32_fontconfig_default() {
    todo!("port m32_fontconfig_default")
}

/// Port of C `file_exists` (src/m32_dyld.c:745).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn file_exists(p: *const c_char) -> i32 {
    todo!("port file_exists")
}

/// Port of C `rpath_dir` (src/m32_dyld.c:754).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn rpath_dir(img: *const M32Image, rp: *const c_char, out: *mut c_char, outlen: usize) {
    todo!("port rpath_dir")
}

/// Port of C `fallback_path` (src/m32_dyld.c:776).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fallback_path(name: *const c_char, out: *mut c_char, outlen: usize) -> i32 {
    todo!("port fallback_path")
}

/// Port of C `m32_resolve_path` (src/m32_dyld.c:805).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_resolve_path(loader: *const M32Image, name: *const c_char, out: *mut c_char, outlen: usize) -> i32 {
    todo!("port m32_resolve_path")
}

/// Port of C `find_loaded` (src/m32_dyld.c:868).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn find_loaded(path: *const c_char) -> *mut M32Image {
    todo!("port find_loaded")
}

/// C `SYSTEM_OPENAL` (src/m32_dyld.c:880).
const SYSTEM_OPENAL: &core::ffi::CStr = c"/System/Library/Frameworks/OpenAL.framework/Versions/A/OpenAL";

/// Port of C `bundled_openal` (src/m32_dyld.c:881).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bundled_openal(path: *const c_char) -> i32 {
    todo!("port bundled_openal")
}

/// Port of C `load_deps` (src/m32_dyld.c:891).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn load_deps(img: *mut M32Image) -> i32 {
    todo!("port load_deps")
}

/// Port of C `trie_lookup` (src/m32_dyld.c:932).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn trie_lookup(img: *mut M32Image, name: *const c_char, depth: i32) -> u32 {
    todo!("port trie_lookup")
}

/// Port of C `nlist_lookup` (src/m32_dyld.c:979).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn nlist_lookup(img: *mut M32Image, name: *const c_char) -> u32 {
    todo!("port nlist_lookup")
}

/// Port of C `guest_libgcc` (src/m32_dyld.c:1002).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn guest_libgcc(img: *const M32Image) -> i32 {
    todo!("port guest_libgcc")
}

/// Port of C `lookup_in` (src/m32_dyld.c:1008).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn lookup_in(img: *mut M32Image, name: *const c_char, depth: i32) -> u32 {
    todo!("port lookup_in")
}

/// Port of C `m32_image_symbol` (src/m32_dyld.c:1031).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_image_symbol(img: *mut M32Image, name: *const c_char) -> u32 {
    todo!("port m32_image_symbol")
}

/// Port of C `m32_resolve` (src/m32_dyld.c:1037).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_resolve(img: *mut M32Image, ordinal: i32, name: *const c_char, weak_import: i32) -> u32 {
    todo!("port m32_resolve")
}

/// Port of C `m32_load_program` (src/m32_dyld.c:1065).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_load_program(path: *const c_char) -> *mut M32Image {
    todo!("port m32_load_program")
}

/// Port of C `m32_adopt_program` (src/m32_dyld.c:1085).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_adopt_program(mh: u32, path: *const c_char) -> *mut M32Image {
    todo!("port m32_adopt_program")
}

/// Port of C `dep_visit` (src/m32_dyld.c:1163).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dep_visit(
    img: *mut M32Image,
    from: i32,
    out: *mut *mut M32Image,
    n: *mut i32,
    seen: *mut *mut M32Image,
    nseen: *mut i32,
) {
    todo!("port dep_visit")
}

/// Port of C `m32_dep_order` (src/m32_dyld.c:1180).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_dep_order(from: i32, out: *mut *mut M32Image) -> i32 {
    todo!("port m32_dep_order")
}

/// Port of C `m32_fixup_all` (src/m32_dyld.c:1189).
pub fn m32_fixup_all(from: i32) -> i32 {
    todo!("port m32_fixup_all")
}

/// Port of C `m32_run_initializers` (src/m32_dyld.c:1199).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_run_initializers(vm: *mut Vm, img: *mut M32Image, args: *mut u32) {
    todo!("port m32_run_initializers")
}

/// C `DL_SYSTEM_MAGIC` (src/m32_dyld.c:1219).
const DL_SYSTEM_MAGIC: u64 = 0x4d33534cu64;

// TODO(port): C macro RTLD_DEFAULT32 = 0xfffffffeu (src/m32_dyld.c:1220)

// TODO(port): C macro RTLD_NEXT32 = 0xffffffffu (src/m32_dyld.c:1221)

// TODO(port): C macro RTLD_SELF32 = 0xfffffffdu (src/m32_dyld.c:1222)

// TODO(port): C macro RTLD_MAIN32 = 0xfffffffbu (src/m32_dyld.c:1223)

/// C `static pthread_mutex_t g_dl_lock` (src/m32_dyld.c:1225).
static G_DL_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// C `static char *[256] g_syslibs` (src/m32_dyld.c:1226).
static G_SYSLIBS: crate::util::RacyCell<[*mut c_char; 256]> =
    // SAFETY: all-zero bytes are a valid `[*mut c_char; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t[256] g_syshandles` (src/m32_dyld.c:1227).
static G_SYSHANDLES: crate::util::RacyCell<[u32; 256]> =
    // SAFETY: all-zero bytes are a valid `[u32; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_nsyslibs` (src/m32_dyld.c:1228).
static G_NSYSLIBS: AtomicI32 = AtomicI32::new(0);

thread_local! {
    /// C `static __thread uint32_t t_dlerror` (src/m32_dyld.c:1229).
    static T_DLERROR: core::cell::Cell<u32> = const { core::cell::Cell::new(0) };
}

/// C `static uint32_t[32] g_add_image_cb` (src/m32_dyld.c:1230).
static G_ADD_IMAGE_CB: crate::util::RacyCell<[u32; 32]> =
    // SAFETY: all-zero bytes are a valid `[u32; 32]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_nadd_image_cb` (src/m32_dyld.c:1231).
static G_NADD_IMAGE_CB: AtomicI32 = AtomicI32::new(0);

/// C `uint32_t m32_argc_var`.
pub static M32_ARGC_VAR: AtomicU32 = AtomicU32::new(0);

/// C `uint32_t m32_argv_var`.
pub static M32_ARGV_VAR: AtomicU32 = AtomicU32::new(0);

/// C `uint32_t m32_environ_var`.
pub static M32_ENVIRON_VAR: AtomicU32 = AtomicU32::new(0);

/// C `uint32_t m32_progname_var`.
pub static M32_PROGNAME_VAR: AtomicU32 = AtomicU32::new(0);

/// Port of C `set_dlerror` (src/m32_dyld.c:1234).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_dlerror(fmt: *const c_char, what: *const c_char) {
    todo!("port set_dlerror")
}

/// Port of C `install_name` (src/m32_dyld.c:1244).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn install_name(path: *const c_char, out: *mut c_char, n: usize) {
    todo!("port install_name")
}

/// Port of C `system_handle` (src/m32_dyld.c:1269).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn system_handle(install: *const c_char) -> u32 {
    todo!("port system_handle")
}

/// Port of C `run_add_image_callbacks` (src/m32_dyld.c:1284).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn run_add_image_callbacks(vm: *mut Vm, from: i32, cb_from: i32, cb_to: i32) {
    todo!("port run_add_image_callbacks")
}

/// Port of C `dl_open` (src/m32_dyld.c:1295).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dl_open(vm: *mut Vm, name: *const c_char, only_loaded: i32) -> u32 {
    todo!("port dl_open")
}

/// Port of C `sp_dlopen` (src/m32_dyld.c:1336).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_dlopen(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_dlopen")
}

/// Port of C `system_symbol` (src/m32_dyld.c:1347).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn system_symbol(lib: *const c_char, sym: *const c_char) -> u32 {
    todo!("port system_symbol")
}

/// Port of C `dl_sym` (src/m32_dyld.c:1361).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn dl_sym(h: u32, sym: *const c_char) -> u32 {
    todo!("port dl_sym")
}

/// Port of C `sp_dlsym` (src/m32_dyld.c:1379).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_dlsym(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_dlsym")
}

/// Port of C `sp_dlclose` (src/m32_dyld.c:1396).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_dlclose(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_dlclose")
}

/// C `ADDIMAGE_RETURN_ONLY_IF_LOADED` (src/m32_dyld.c).
const ADDIMAGE_RETURN_ONLY_IF_LOADED: i64 = 4;

/// Port of C `ret32` (src/m32_dyld.c:1404).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ret32(cpu: *mut Cpu, v: u32) {
    todo!("port ret32")
}

/// Port of C `sp_NSAddImage` (src/m32_dyld.c:1405).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsadd_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSAddImage")
}

/// Port of C `sp_NSLookupSymbolInImage` (src/m32_dyld.c:1411).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nslookup_symbol_in_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSLookupSymbolInImage")
}

/// Port of C `sp_NSLinkEditError` (src/m32_dyld.c:1418).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nslink_edit_error(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSLinkEditError")
}

/// Port of C `sp_NSCreateObjectFileImageFromFile` (src/m32_dyld.c:1435).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nscreate_object_file_image_from_file(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSCreateObjectFileImageFromFile")
}

/// Port of C `sp_NSLinkModule` (src/m32_dyld.c:1448).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nslink_module(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSLinkModule")
}

/// Port of C `sp_NSTrue` (src/m32_dyld.c:1454).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nstrue(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSTrue")
}

/// Port of C `sp_dlerror` (src/m32_dyld.c:1456).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_dlerror(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_dlerror")
}

/// Port of C `image_at` (src/m32_dyld.c:1464).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn image_at(addr: u32) -> *mut M32Image {
    todo!("port image_at")
}

/// Port of C `byaddr_cmp` (src/m32_dyld.c:1472).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn byaddr_cmp(x: *const c_void, y: *const c_void) -> i32 {
    todo!("port byaddr_cmp")
}

/// Port of C `index_addresses` (src/m32_dyld.c:1479).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn index_addresses(img: *mut M32Image) {
    todo!("port index_addresses")
}

/// Port of C `sp_dladdr` (src/m32_dyld.c:1502).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_dladdr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_dladdr")
}

/// Port of C `ns_lookup` (src/m32_dyld.c:1532).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ns_lookup(cpu: *mut Cpu) -> u32 {
    todo!("port ns_lookup")
}

/// Port of C `sp_NSIsSymbolNameDefined` (src/m32_dyld.c:1540).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsis_symbol_name_defined(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSIsSymbolNameDefined")
}

/// Port of C `sp_NSLookupAndBindSymbol` (src/m32_dyld.c:1541).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nslookup_and_bind_symbol(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSLookupAndBindSymbol")
}

/// Port of C `sp_NSAddressOfSymbol` (src/m32_dyld.c:1542).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsaddress_of_symbol(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSAddressOfSymbol")
}

/// Port of C `sp_NSModuleForSymbol` (src/m32_dyld.c:1543).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsmodule_for_symbol(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSModuleForSymbol")
}

/// Port of C `sp_NSLibraryNameForModule` (src/m32_dyld.c:1549).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nslibrary_name_for_module(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSLibraryNameForModule")
}

/// Port of C `sp_image_count` (src/m32_dyld.c:1556).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_image_count(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_image_count")
}

/// Port of C `sp_image_name` (src/m32_dyld.c:1557).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_image_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_image_name")
}

/// Port of C `sp_image_header` (src/m32_dyld.c:1563).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_image_header(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_image_header")
}

/// Port of C `sp_image_slide` (src/m32_dyld.c:1569).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_image_slide(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_image_slide")
}

/// Port of C `sp_image_slide_of` (src/m32_dyld.c:1577).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_image_slide_of(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_image_slide_of")
}

/// Port of C `sp_register_add_image` (src/m32_dyld.c:1586).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_register_add_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_register_add_image")
}

/// Port of C `sp_ret0` (src/m32_dyld.c:1601).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_ret0(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ret0")
}

/// Port of C `sp_dyld_func_lookup` (src/m32_dyld.c:1606).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_dyld_func_lookup(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_dyld_func_lookup")
}

/// Port of C `sp_NSGetExecutablePath` (src/m32_dyld.c:1622).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsget_executable_path(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSGetExecutablePath")
}

/// Port of C `sp_NSGetArgc` (src/m32_dyld.c:1636).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsget_argc(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSGetArgc")
}

/// Port of C `sp_NSGetArgv` (src/m32_dyld.c:1637).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsget_argv(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSGetArgv")
}

/// Port of C `sp_NSGetEnviron` (src/m32_dyld.c:1638).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsget_environ(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSGetEnviron")
}

/// Port of C `sp_NSGetProgname` (src/m32_dyld.c:1639).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_nsget_progname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NSGetProgname")
}

/// Port of C `sp_getprogname` (src/m32_dyld.c:1640).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getprogname(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getprogname")
}

/// Port of C `sect_addr` (src/m32_dyld.c:1643).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sect_addr(img: *mut M32Image, seg: *const c_char, sect: *const c_char, size: *mut u32) -> u32 {
    todo!("port sect_addr")
}

/// Port of C `sp_getsectdata` (src/m32_dyld.c:1649).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getsectdata(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getsectdata")
}

/// Port of C `sp_getsectdatafromheader` (src/m32_dyld.c:1658).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getsectdatafromheader(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getsectdatafromheader")
}

/// Port of C `sp_getsegmentdata` (src/m32_dyld.c:1673).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_getsegmentdata(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_getsegmentdata")
}

/// C `const M32SpecialEntry[39] m32_dyld_specials`.
pub static M32_DYLD_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
