//! Lines 4329-8658 of the C file `src/dyld.c`, part 2 of 2 of [`super`].
//!
//! Items here are visible to the other parts through `super::*`.

#[allow(unused_imports)]
use super::*;
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::cache::Cache;
use crate::macho::SegmentCommand64;
use crate::types::OK;
use crate::vm::Vm;

/// Port of C `run_load_phase` (src/dyld.c:4328): runs the +load methods of `mh`'s closure, dependencies first.
///
/// # Safety
///
/// `vm` and `cache` valid; on a guest thread.
pub(super) unsafe fn run_load_phase(vm: *mut Vm, cache: *mut Cache, mh: u64, stack_top: u64, skip_mh: u64) {
    // SAFETY: per the contract.
    unsafe {
        if (*vm).exited != 0 || mh == 0 {
            return;
        }
        let h = crate::mem::g2h(mh).cast::<u8>().cast_const();
        if rd32(h) != crate::macho::MH_MAGIC_64 {
            return;
        }
        let idx = init_mark(mh);
        let cur = G_INIT_CUR_GEN.load(Relaxed);
        if idx >= 0 {
            let at = idx as usize;
            if (&*G_LOAD_DONE.get())[at] != 0 || (&*G_INIT_GEN.get())[at] == cur {
                return;
            }
            (*G_INIT_GEN.get())[at] = cur;
        }
        for (_, lc) in load_commands(h) {
            if dylib_lc_is_init_dep(lc) != 0 {
                let noff = rd32(lc.add(8));
                if noff < rd32(lc.add(4)) {
                    run_load_phase(
                        vm,
                        cache,
                        dep_mh(cache, lc.add(noff as usize).cast()),
                        stack_top,
                        skip_mh,
                    );
                }
            }
        }
        if (*vm).exited != 0 {
            return;
        }
        let force = G_INIT_FORCE.load(Relaxed) != 0;
        if mh != skip_mh && (force || G_EAGER_N.load(Relaxed) == 0 || eager_has(mh) != 0) {
            crate::dyldapi::dyldapi_run_image_loads(vm, mh, stack_top);
            if idx >= 0 {
                (*G_LOAD_DONE.get())[idx as usize] = 1;
            }
        }
        if dlopen_upward_enabled() == 0 || !force || (*vm).exited != 0 {
            return;
        }
        for (_, lc) in load_commands(h) {
            if dylib_lc_is_upward_dep(lc) != 0 {
                let noff = rd32(lc.add(8));
                let umh = if noff < rd32(lc.add(4)) {
                    dep_mh(cache, lc.add(noff as usize).cast())
                } else {
                    0
                };
                if umh != 0 && image_is_objc_core(umh) != 0 {
                    run_load_phase(vm, cache, umh, stack_top, skip_mh);
                }
            }
        }
    }
}

/// C `RPATH_MAX` (src/dyld.c:4375).
pub(super) const RPATH_MAX: u64 = 64u64;

/// C `RpathList` (dyld.c:4377).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct RpathList {
    pub entry: [[c_char; 1024]; 64],
    pub n: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(RpathList, entry) == 0);
    assert!(core::mem::offset_of!(RpathList, n) == 65536);
    assert!(core::mem::size_of::<RpathList>() == 65540);
    assert!(core::mem::align_of::<RpathList>() == 4);
};

impl Default for RpathList {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `path_dirname` (src/dyld.c:4373).
///
/// # Safety
///
/// `in_` null or a C string; `out` writable for `n` bytes.
pub(super) unsafe fn path_dirname(in_: *const c_char, out: *mut c_char, n: usize) {
    // SAFETY: per the contract.
    unsafe {
        let p = cstr_bytes(in_);
        put_path(out, n, &[if p.is_empty() { b"." } else { dirname(p) }]);
    }
}

/// Port of C `expand_at_prefix` (src/dyld.c:4393): expands @executable_path and @loader_path.
///
/// # Safety
///
/// `loader` null or live, `name` a C string, `out` writable for `n` bytes.
pub(super) unsafe fn expand_at_prefix(loader: *mut DynImage, name: *const c_char, out: *mut c_char, n: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let name = cstr_bytes(name);
        let (base, rest) = if let Some(rest) = after_tag(name, b"@executable_path") {
            (main_hostpath(), rest)
        } else if let Some(rest) = after_tag(name, b"@loader_path") {
            (
                if loader.is_null() {
                    main_hostpath()
                } else {
                    cbuf(&(*loader).path)
                },
                rest,
            )
        } else {
            return 0;
        };
        put_path(out, n, &[if base.is_empty() { b"." } else { dirname(base) }, rest]);
    }
    1
}

/// Port of C `expand_rpath_entry` (src/dyld.c:4410).
///
/// # Safety
///
/// As [`expand_at_prefix`].
pub(super) unsafe fn expand_rpath_entry(
    entry: *const c_char,
    loader: *mut DynImage,
    out: *mut c_char,
    n: usize,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if expand_at_prefix(loader, entry, out, n) == 0 {
            put_path(out, n, &[cstr_bytes(entry)]);
        }
    }
    1
}

/// Port of C `collect_rpaths` (src/dyld.c:4418): the inherited rpaths, then the image's own.
///
/// # Safety
///
/// `img` a parsed image, `inherited` null or valid, `merged` writable.
pub(super) unsafe fn collect_rpaths(img: *mut DynImage, inherited: *const RpathList, merged: *mut RpathList) {
    const LC_RPATH: u32 = 0x8000_001c;
    // SAFETY: per the contract.
    unsafe {
        let merged = &mut *merged;
        merged.n = 0;
        if !inherited.is_null() {
            for e in &(&(*inherited).entry)[..(*inherited).n as usize] {
                rpath_push(merged, cbuf(e));
            }
        }
        for (cmd, lc) in load_commands((*img).slice) {
            if cmd != LC_RPATH {
                continue;
            }
            let off = rd32(lc.add(8));
            if off < rd32(lc.add(4)) && (merged.n as u64) < RPATH_MAX {
                let mut exp = [0 as c_char; 1024];
                expand_rpath_entry(lc.add(off as usize).cast(), img, exp.as_mut_ptr(), exp.len());
                rpath_push(merged, cbuf(&exp));
            }
        }
    }
}

/// Port of C `rpath_supplied` (src/dyld.c:4440): whether an @rpath candidate is a library that can be loaded.
///
/// # Safety
///
/// `cache` null or valid, `path` a C string.
pub(super) unsafe fn rpath_supplied(cache: *mut Cache, path: *const c_char) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if libc::access(path, libc::F_OK) == 0 {
            return 1;
        }
        if !native() {
            return i32::from(!cache.is_null() && dep_find(cache, path) != 0);
        }
        let mut guest = [0 as c_char; 1024];
        i32::from(
            native_guest_path(path, guest.as_mut_ptr(), guest.len()) != 0 || crate::vdylib::vdylib_have(path) != 0,
        )
    }
}

/// Port of C `expand_install_name` (src/dyld.c:4450): the path a load command's name stands for.
///
/// # Safety
///
/// As [`expand_at_prefix`]; `rpaths` null or valid.
pub(super) unsafe fn expand_install_name(
    cache: *mut Cache,
    loader: *mut DynImage,
    name: *const c_char,
    rpaths: *const RpathList,
    out: *mut c_char,
    n: usize,
) -> i32 {
    if name.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let bytes = cstr_bytes(name);
        if bytes.first() != Some(&b'@') {
            put_path(out, n, &[bytes]);
            return 1;
        }
        if expand_at_prefix(loader, name, out, n) != 0 {
            return 1;
        }
        let Some(stem) = bytes.strip_prefix(b"@rpath/") else {
            return 0;
        };
        if !rpaths.is_null() {
            for e in &(&(*rpaths).entry)[..(*rpaths).n as usize] {
                let mut cand = [0 as c_char; 1024];
                put_path(cand.as_mut_ptr(), cand.len(), &[cbuf(e), b"/", stem]);
                if rpath_supplied(cache, cand.as_ptr()) != 0 {
                    put_path(out, n, &[cbuf(&cand)]);
                    return 1;
                }
            }
        }
    }
    0
}

/// Port of C `dimg_note_rpath_name` (src/dyld.c:4480).
///
/// An image already loaded and found again through an @rpath name no image is known by (Wine's win32u.so links
/// @rpath/ntdll.so, which ntdll.so dlopened by its path and named "ntdll.so") is known by that name too, so the binder
/// finds it for the ordinal, as dyld does, instead of each of its imports walking every image.
///
/// # Safety
///
/// `d` a live image, `name` a C string; on the loading thread.
pub(super) unsafe fn dimg_note_rpath_name(d: *mut DynImage, name: *const c_char) {
    // SAFETY: per the contract.
    unsafe {
        let bytes = cstr_bytes(name);
        if bytes.first() != Some(&b'@')
            || (*d).rpath_name[0] != 0
            || bytes.len() >= (*d).rpath_name.len()
            || !dimg_find_by_install_name(name).is_null()
        {
            return;
        }
        cbuf_set(&mut (*d).rpath_name, bytes);
        dimg_index(d);
    }
}

/// C `static DynImage *[2048] g_launch_objc` (src/dyld.c:4511).
pub(super) static G_LAUNCH_OBJC: crate::util::RacyCell<[*mut DynImage; 2048]> =
    // SAFETY: all-zero bytes are a valid `[*mut DynImage; 2048]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_launch_objc_n` (src/dyld.c:4512).
pub(super) static G_LAUNCH_OBJC_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_launch_objc_defer` (src/dyld.c:4512).
pub(super) static G_LAUNCH_OBJC_DEFER: AtomicI32 = AtomicI32::new(0);

/// Port of C `canonicalize_objc_selrefs` (src/dyld.c:4492): makes the image's selector references the runtime's own.
///
/// While a native launch binds the program and the libraries it loads at launch, their classes wait, and are defined
/// together with the main image's once all of them are bound (ocerz_objcbridge_define_images), as dyld hands the
/// runtime the whole launch at once.  One library at a time, Photoshop's dvaappsupport, which links a library that
/// links it back, read that library's classes before its fixups were applied, and the junk pointer it found ended the
/// launch with SIGSEGV.
///
/// # Safety
///
/// `img` a bound image; on the loading thread.
pub(super) unsafe fn canonicalize_objc_selrefs(img: *mut DynImage) {
    // SAFETY: per the contract.
    unsafe {
        let slide = (*img).slide;
        let h = crate::mem::g2h((*img).load_base).cast::<u8>().cast_const();
        if native() {
            crate::objcbridge::objcbridge_fix_selrefs(h, slide as i64);
            let n = G_LAUNCH_OBJC_N.load(Relaxed) as usize;
            if G_LAUNCH_OBJC_DEFER.load(Relaxed) != 0 && n < (*G_LAUNCH_OBJC.get()).len() {
                (*G_LAUNCH_OBJC.get())[n] = img;
                G_LAUNCH_OBJC_N.store(n as i32 + 1, Relaxed);
                return;
            }
            crate::objcclass::objcbridge_define_image(h, slide as i64);
            return;
        }
        if rd32(h) != crate::macho::MH_MAGIC_64 {
            return;
        }
        for (cmd, lc) in load_commands(h) {
            if cmd != LC_SEGMENT_64 {
                continue;
            }
            for j in 0..rd32(lc.add(64)) as usize {
                let sc = lc.add(72 + j * 80);
                if !core::slice::from_raw_parts(sc, 16).starts_with(b"__objc_selrefs") {
                    continue;
                }
                let a = rd64(sc.add(32)).wrapping_add(slide);
                let e = a + rd64(sc.add(40));
                let mut pp = a;
                while pp + 8 <= e {
                    let at = crate::mem::g2h(pp).cast::<u8>();
                    pp += 8;
                    let name = rd64(at);
                    if name == 0 {
                        continue;
                    }
                    let canon = crate::dyldapi::dyldapi_canonical_selector(crate::mem::g2h(name).cast());
                    if canon != 0 && canon != name {
                        wr64(at, canon);
                    }
                }
            }
        }
    }
}

/// C `NativeDlLoad` (dyld.c:4555).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NativeDlLoad {
    pub active: i32,
    pub host_only: i32,
    pub missing: [c_char; 1024],
    pub missing_from: [c_char; 1024],
    pub reason: [c_char; 256],
}

const _: () = {
    assert!(core::mem::offset_of!(NativeDlLoad, active) == 0);
    assert!(core::mem::offset_of!(NativeDlLoad, host_only) == 4);
    assert!(core::mem::offset_of!(NativeDlLoad, missing) == 8);
    assert!(core::mem::offset_of!(NativeDlLoad, missing_from) == 1032);
    assert!(core::mem::offset_of!(NativeDlLoad, reason) == 2056);
    assert!(core::mem::size_of::<NativeDlLoad>() == 2312);
    assert!(core::mem::align_of::<NativeDlLoad>() == 4);
};

impl Default for NativeDlLoad {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static NativeDlLoad g_ndl` (src/dyld.c:4563).
pub(super) static G_NDL: crate::util::RacyCell<NativeDlLoad> =
    // SAFETY: all-zero bytes are a valid `NativeDlLoad`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t g_dimg_seq` (src/dyld.c:4564).
pub(super) static G_DIMG_SEQ: AtomicU32 = AtomicU32::new(0);

/// C `static const char *(*)(const char *) g_host_cache_real_path` (src/dyld.c:4566).
pub(super) static G_HOST_CACHE_REAL_PATH: crate::util::RacyCell<
    Option<unsafe extern "C" fn(*const c_char) -> *const c_char>,
> =
    // SAFETY: all-zero bytes are a valid `Option<unsafe extern "C" fn(*const c_char) -> *const c_char>`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_once_t g_host_cache_real_path_once` (src/dyld.c:4567).
pub(super) static G_HOST_CACHE_REAL_PATH_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    crate::util::RacyCell::new(libc::PTHREAD_ONCE_INIT);

/// Port of C `host_cache_real_path_init` (src/dyld.c:4549).
pub(super) fn host_cache_real_path_init() {
    // SAFETY: dlsym of a C string; the symbol has this type, and pthread_once runs this once.
    unsafe {
        let p = libc::dlsym(libc::RTLD_DEFAULT, c"_dyld_shared_cache_real_path".as_ptr());
        G_HOST_CACHE_REAL_PATH.get().write(core::mem::transmute::<
            *mut c_void,
            Option<unsafe extern "C" fn(*const c_char) -> *const c_char>,
        >(p));
    }
}

/// Port of C `host_cache_real_path` (src/dyld.c:4555): the path the host's shared cache knows `path` by, or null.
///
/// # Safety
///
/// `path` null or a C string.
pub(super) unsafe fn host_cache_real_path(path: *const c_char) -> *const c_char {
    // SAFETY: the function pointer is written once under pthread_once.
    unsafe {
        libc::pthread_once(G_HOST_CACHE_REAL_PATH_ONCE.get(), Some(host_cache_real_path_once));
        match *G_HOST_CACHE_REAL_PATH.get() {
            Some(f) if !path.is_null() => f(path),
            _ => core::ptr::null(),
        }
    }
}

/// Port of C `native_dl_reason` (src/dyld.c:4561): records why the dlopen in progress fails; `what` may hold one `%s`
/// for `path`.
///
/// # Safety
///
/// `what` a C string, `path` null or a C string; on the loading thread.
pub(super) unsafe fn native_dl_reason(what: *const c_char, path: *const c_char) {
    // SAFETY: per the contract.
    unsafe {
        let ndl = ndl_load();
        if ndl.active == 0 || ndl.reason[0] != 0 {
            return;
        }
        let what = cstr_bytes(what);
        match what.windows(2).position(|w| w == b"%s") {
            Some(at) => cbuf_set(
                &mut ndl.reason,
                &[&what[..at], cstr_bytes(path), &what[at + 2..]].concat(),
            ),
            None => cbuf_set(&mut ndl.reason, what),
        }
    }
}

/// Port of C `native_guest_root` (src/dyld.c:4571): a guest root: the directory `env` names, or `leaf` beside ocerz's
/// own executable when it is unset, and none when it is set empty.
///
/// # Safety
///
/// `env` and `leaf` C strings; `buf` writable for `n` bytes.
pub(super) unsafe fn native_guest_root(
    env: *const c_char,
    leaf: *const c_char,
    buf: *mut c_char,
    n: usize,
) -> *const c_char {
    let none = core::ptr::null();
    // SAFETY: per the contract.
    unsafe {
        let root = libc::getenv(env);
        if !root.is_null() {
            return if *root != 0 { root } else { none };
        }
        let mut exe = [0 as c_char; libc::PATH_MAX as usize];
        let mut size = exe.len() as u32;
        if n < libc::PATH_MAX as usize
            || libc::_NSGetExecutablePath(exe.as_mut_ptr(), &raw mut size) != 0
            || libc::realpath(exe.as_ptr(), buf).is_null()
        {
            return none;
        }
        let real = cstr_bytes(buf);
        let leaf = cstr_bytes(leaf);
        let Some(slash) = real.iter().rposition(|&c| c == b'/') else {
            return none;
        };
        if slash + leaf.len() + 1 > n {
            return none;
        }
        core::ptr::copy_nonoverlapping(leaf.as_ptr().cast(), buf.add(slash), leaf.len());
        *buf.add(slash + leaf.len()) = 0;
    }
    buf
}

/// Port of C `native_guest_path` (src/dyld.c:4597): where the guest roots hold `name`.
///
/// The guest roots, in order: runtime/guest, the LLVM C++ runtime and Swift ocerz builds and ships (OCERZ_GUEST_ROOT),
/// then runtime/guest-gnu, GCC's libstdc++ and what it links, which tools/fetch_guest_gnu_cxx.sh fetches and no release
/// carries (OCERZ_GUEST_GNU_ROOT).  macOS on Apple silicon has no /usr/lib/libstdc++.6.dylib; Rosetta's x86_64 shared
/// cache still does, and VLC 2.2's matroska, DASH, live555, UPnP and taglib plugins import it.
///
/// # Safety
///
/// `name` null or a C string; `out` writable for `n` bytes.
pub(super) unsafe fn native_guest_path(name: *const c_char, out: *mut c_char, n: usize) -> i32 {
    const CRYPTEX: &[u8] = b"/System/Volumes/Preboot/Cryptexes/OS";
    if !native() || name.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let mut name = cstr_bytes(name);
        if name.first() != Some(&b'/') {
            return 0;
        }
        if name.strip_prefix(CRYPTEX).is_some_and(|r| r.first() == Some(&b'/')) {
            name = &name[CRYPTEX.len()..];
        }
        for (env, leaf) in [
            (c"OCERZ_GUEST_ROOT", c"/runtime/guest"),
            (c"OCERZ_GUEST_GNU_ROOT", c"/runtime/guest-gnu"),
        ] {
            let mut buf = [0 as c_char; libc::PATH_MAX as usize];
            let root = native_guest_root(env.as_ptr(), leaf.as_ptr(), buf.as_mut_ptr(), buf.len());
            if root.is_null() {
                continue;
            }
            let path = [cstr_bytes(root), name].concat();
            put_path(out, n, &[&path]);
            let mut st: libc::stat = core::mem::zeroed();
            if !path.is_empty() && path.len() < n && libc::lstat(out, &raw mut st) == 0 {
                return 1;
            }
        }
    }
    0
}

/// Port of C `virt_slot_of` (src/dyld.c:4626): where a virtual library's image exports `export_name`.
///
/// # Safety
///
/// `ctx` the image; `export_name` a C string.
pub(super) unsafe extern "C" fn virt_slot_of(ctx: *mut c_void, export_name: *const c_char) -> u64 {
    let mut found = 0;
    // SAFETY: per the contract.
    let at = unsafe { image_self_resolve_ex(ctx.cast(), export_name, &raw mut found) };
    if found != 0 { at } else { 0 }
}

/// Port of C `load_cache_image` (src/dyld.c:4660).
///
/// A library of the x86_64 shared cache taken as guest code (cacheguest.rs, OCERZ_NATIVE_CACHE_SWIFT=1).  It is mapped
/// where the cache puts it, moved by the one slide that puts the cache's window at the top of the guest arena, so its
/// slide is that slide, its load commands keep the cache's addresses, and every pointer the cache bound into another
/// image mapped the same way is already right once the slide info has added the slide.  Its file image is the host-side
/// one cacheguest builds: the image's own load commands, export trie and symbols, and no fixups, so apply_fixups and
/// the classic binder find nothing to do; its uses of the libraries native mode answers are pointed at the native
/// answers by cacheguest_bind_all once the launch's libraries are all loaded.  An alias of an image already taken
/// returns that image.
///
/// # Safety
///
/// `install_name` a C string, `loader` and `rpaths` null or live; on the loading thread.
pub(super) unsafe fn load_cache_image(
    cache: *mut Cache,
    ci: i32,
    install_name: *const c_char,
    loader: *mut DynImage,
    rpaths: *const RpathList,
    half: i32,
) -> *mut DynImage {
    let none = core::ptr::null_mut();
    let _ = loader;
    if ci < 0 {
        return none;
    }
    // SAFETY: per the contract.
    unsafe {
        if let Some(d) = dimg_ptrs().find(|&d| (*d).cache_image == ci + 1) {
            return d;
        }
        let why = |w: &core::ffi::CStr| native_dl_reason(w.as_ptr(), core::ptr::null());
        if G_DIMGS_N.load(Relaxed) as usize >= (*G_DIMGS.get()).len() {
            dimg_new();
            return none;
        }
        if crate::cacheguest::cacheguest_map_image(ci) != 0 {
            why(c"its pages in the x86_64 cache could not be mapped");
            return none;
        }
        let mut len = 0;
        let buf = crate::cacheguest::cacheguest_slice(ci, &raw mut len);
        if buf.is_null() {
            why(c"its load commands in the x86_64 cache could not be read");
            return none;
        }
        let d = dimg_new();
        if d.is_null() {
            return none;
        }
        let img = &mut *d;
        img.slice = buf;
        img.owned_buf = buf;
        img.cache_image = ci + 1;
        img.guest_root = 1;
        img.is_pie = 1;
        img.slide = crate::cacheguest::cacheguest_slide();
        img.load_base = crate::cacheguest::cacheguest_header(ci);
        cbuf_set(&mut img.path, cstr_bytes(crate::cacheguest::cacheguest_path(ci)));
        let suffix: &[u8] = if half != 0 { b" (Swift)" } else { b"" };
        cbuf_set(&mut img.install_name, &[cstr_bytes(install_name), suffix].concat());
        img.cache_half = half;
        for (cmd, lc) in load_commands(buf) {
            if cmd == LC_SEGMENT_64 && (img.seg_count as u64) < DYN_SEG_MAX {
                img.seg_vmaddr[img.seg_count as usize] = rd64(lc.add(24));
                img.seg_count += 1;
            }
        }
        dimg_record_id(d);
        dimg_record_extent(d);
        dimg_index(d);
        ocerz_log!(
            "dynamic: {} comes from the x86_64 cache, header at {}\n",
            String::from_utf8_lossy(cstr_bytes(install_name)),
            Hx((*d).load_base)
        );

        load_deps_of(cache, d, rpaths);
        (*d).seq = G_DIMG_SEQ.fetch_add(1, Relaxed) + 1;
        dimg_changed();
        if half != 0 {
            cacheguest_prepare_half(d);
        }
        if ndl_load().active == 0 {
            canonicalize_objc_selrefs(d);
        }
        d
    }
}

/// Port of C `load_cache_guest` (src/dyld.c:4722).
///
/// # Safety
///
/// As [`load_cache_image`].
pub(super) unsafe fn load_cache_guest(
    cache: *mut Cache,
    install_name: *const c_char,
    loader: *mut DynImage,
    rpaths: *const RpathList,
) -> *mut DynImage {
    // SAFETY: per the contract.
    unsafe {
        let ci = crate::cacheguest::cacheguest_find(install_name);
        load_cache_image(cache, ci, install_name, loader, rpaths, 0)
    }
}

/// C `HalfClassMap` (dyld.c:4743).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HalfClassMap {
    pub key: *mut u64,
    pub val: *mut u64,
    pub cap: u32,
    pub n: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(HalfClassMap, key) == 0);
    assert!(core::mem::offset_of!(HalfClassMap, val) == 8);
    assert!(core::mem::offset_of!(HalfClassMap, cap) == 16);
    assert!(core::mem::offset_of!(HalfClassMap, n) == 20);
    assert!(core::mem::size_of::<HalfClassMap>() == 24);
    assert!(core::mem::align_of::<HalfClassMap>() == 8);
};

impl Default for HalfClassMap {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `half_map_put` (src/dyld.c:4755).
///
/// # Safety
///
/// `m` a map whose tables hold `cap` (a power of two) entries.
pub(super) unsafe fn half_map_put(m: *mut HalfClassMap, k: u64, v: u64) {
    // SAFETY: per the contract.
    unsafe {
        let m = &mut *m;
        if k == 0 || v == 0 || m.n * 2 >= m.cap {
            return;
        }
        let mask = m.cap - 1;
        let mut s = (k >> 3) as u32 & mask;
        loop {
            let slot = m.key.add(s as usize);
            if *slot == 0 || *slot == k {
                m.n += u32::from(*slot == 0);
                *slot = k;
                *m.val.add(s as usize) = v;
                return;
            }
            s = (s + 1) & mask;
        }
    }
}

/// Port of C `half_map_get` (src/dyld.c:4769).
///
/// # Safety
///
/// As [`half_map_put`].
pub(super) unsafe fn half_map_get(m: *const HalfClassMap, k: u64) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let m = &*m;
        let mask = m.cap - 1;
        let mut s = (k >> 3) as u32 & mask;
        while *m.key.add(s as usize) != 0 {
            if *m.key.add(s as usize) == k {
                return *m.val.add(s as usize);
            }
            s = (s + 1) & mask;
        }
    }
    0
}

/// Port of C `half_redirect_slot` (src/dyld.c:4777): points a slot holding one of the half's classes at the host's.
///
/// # Safety
///
/// `ctx` a `HalfClassMap`; `location` a mapped slot.
pub(super) unsafe extern "C" fn half_redirect_slot(ctx: *mut c_void, location: u64, target: u64) {
    // SAFETY: per the contract.
    unsafe {
        let native = if target != 0 {
            half_map_get(ctx.cast(), target)
        } else {
            0
        };
        let at = crate::mem::g2h(location).cast::<u8>();
        if native != 0 && rd64(at) == target {
            wr64(at, native);
        }
    }
}

/// Port of C `cacheguest_prepare_half` (src/dyld.c:4785).
///
/// The Swift half of a library native mode synthesizes.  Foundation's Swift interface, Data, its protocols and the
/// rest, is inside the Foundation binary next to its Objective-C half, which native mode answers with the host's own
/// Foundation; on macOS 27 /usr/lib/swift/libswiftFoundation.dylib only re-exports it.  So the cache's x86_64
/// Foundation is mapped as well, as a second image of the same library, and the Swift names a guest imports from it,
/// the ones the database cannot answer, bind there, while everything else still binds to the synthesized library, which
/// keeps the lower index and so answers every lookup by name.  The half's Objective-C classes that are not Swift
/// classes are the host's own classes in x86 form: each pointer the half holds to one, a Swift subclass's superclass, a
/// class reference, an instance isa, is pointed at the host class of the same name, and the bridge defines only its
/// Swift classes, adds none of its categories and runs none of its +load methods (ocerz_objcbridge_swift_only); its
/// initializers do not run, since the host's Foundation has initialized itself, and Swift code initializes its globals
/// as it first touches them.
///
/// # Safety
///
/// `d` a mapped cache image; on the loading thread.
pub(super) unsafe fn cacheguest_prepare_half(d: *mut DynImage) {
    type GetClass = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    type ClassOf = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
    // SAFETY: per the contract; the runtime's functions with their declared types.
    unsafe {
        let get = libc::dlsym(libc::RTLD_DEFAULT, c"objc_getClass".as_ptr());
        let class_of = libc::dlsym(libc::RTLD_DEFAULT, c"object_getClass".as_ptr());
        let h = crate::mem::g2h((*d).load_base).cast::<u8>().cast_const();
        crate::objcclass::objcbridge_swift_only(h);
        const CAP: usize = 1 << 14;
        let mut keys = vec![0u64; CAP];
        let mut vals = vec![0u64; CAP];
        let mut m = HalfClassMap {
            key: keys.as_mut_ptr(),
            val: vals.as_mut_ptr(),
            cap: CAP as u32,
            n: 0,
        };
        if get.is_null() || class_of.is_null() {
            return;
        }
        let get_class = core::mem::transmute::<*mut c_void, GetClass>(get);
        let class_of = core::mem::transmute::<*mut c_void, ClassOf>(class_of);
        let mp = &raw mut m;
        let (mut redirected, mut missing) = (0u32, 0u32);
        let word = |a: u64| rd64(crate::mem::g2h(a).cast());
        let mapped = |a: u64| crate::cacheguest::cacheguest_mapped(a) != 0;
        for (cmd, lc) in load_commands(h) {
            if cmd != LC_SEGMENT_64 {
                continue;
            }
            for s in 0..rd32(lc.add(64)) as usize {
                let sec = lc.add(72 + s * 80);
                if !core::slice::from_raw_parts(sec, 16).starts_with(b"__objc_classlist") {
                    continue;
                }
                let lo = rd64(sec.add(32)).wrapping_add((*d).slide);
                let n = rd64(sec.add(40));
                let mut at = lo;
                while at + 8 <= lo + n {
                    let cls = word(at);
                    at += 8;
                    if cls == 0 || !mapped(cls) {
                        continue;
                    }
                    let bits = word(cls + 32);
                    let ro = bits & 0x0000_7fff_ffff_fff8;
                    if bits & 3 != 0 {
                        continue;
                    }
                    let name = if ro != 0 && mapped(ro) { word(ro + 24) } else { 0 };
                    let native = if name != 0 && mapped(name) {
                        get_class(crate::mem::g2h(name).cast())
                    } else {
                        core::ptr::null_mut()
                    };
                    if native.is_null() {
                        missing += 1;
                        continue;
                    }
                    half_map_put(mp, cls, crate::mem::h2g(native));
                    half_map_put(mp, word(cls), crate::mem::h2g(class_of(native)));
                    redirected += 1;
                }
            }
        }
        each_data_slot((*d).cache_image - 1, Some(half_redirect_slot), mp.cast());
        if crate::cacheguest::cacheguest_logging() != 0 {
            diag!(
                "ocerz: cacheguest: {}: {redirected} Objective-C classes are the host's, {missing} have no host class\n",
                String::from_utf8_lossy(cbuf(&(*d).install_name))
            );
        }
    }
}

/// Port of C `cacheguest_half` (src/dyld.c:4842): the Swift half of the synthesized library `vd`, loaded on first need;
/// null when vd has no image in the cache that exports Swift names, or cache guests are off.
///
/// # Safety
///
/// `vd` null or live; on the loading thread.
pub(super) unsafe fn cacheguest_half(cache: *mut Cache, vd: *mut DynImage) -> *mut DynImage {
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe {
        if vd.is_null() || (*vd).is_virtual == 0 || crate::cacheguest::cacheguest_enabled() == 0 {
            return none;
        }
        let ci = crate::cacheguest::cacheguest_find((*vd).install_name.as_ptr());
        if ci < 0 {
            return none;
        }
        if let Some(d) = dimg_ptrs().find(|&d| (*d).cache_image == ci + 1) {
            return d;
        }
        if crate::cacheguest::cacheguest_exports_swift(ci) == 0 {
            return none;
        }
        let main_loading = G_MAIN_LOADING.load(Relaxed);
        let loader = if !main_loading.is_null() {
            main_loading
        } else if G_MAIN_DIMG_VALID.load(Relaxed) != 0 {
            G_MAIN_DIMG.get()
        } else {
            vd
        };
        load_cache_image(cache, ci, (*vd).install_name.as_ptr(), loader, core::ptr::null(), 1)
    }
}

/// Port of C `is_swift_name` (src/dyld.c:4857).
///
/// # Safety
///
/// `name` null or a C string.
pub(super) unsafe fn is_swift_name(name: *const c_char) -> i32 {
    // SAFETY: per the contract.
    let n = unsafe { cstr_bytes(name) };
    i32::from(n.starts_with(b"_$s") || n.starts_with(b"_$S"))
}

/// Port of C `cacheguest_answerer` (src/dyld.c:4865): the loaded image that answers the exports of cache image `ci`
/// when ci itself is not mapped as a guest: the library of that install name native mode loaded (a database's or a guest
/// root's), libSystem for one of its members, or the umbrella framework a sub-framework lives in.
///
/// # Safety
///
/// On the loading thread.
pub(super) unsafe fn cacheguest_answerer(ci: i32) -> *mut DynImage {
    const SUB: &[u8] = b".framework/Versions/A/Frameworks/";
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe {
        let path = crate::cacheguest::cacheguest_path(ci);
        if path.is_null() {
            return none;
        }
        let mut d = dimg_find_by_install_name(path);
        if d.is_null() {
            d = dimg_find_by_path(path);
        }
        if !d.is_null() {
            return if (*d).cache_image != 0 { none } else { d };
        }
        let p = cstr_bytes(path);
        if p.starts_with(b"/usr/lib/system/") {
            return dimg_find_by_install_name(c"/usr/lib/libSystem.B.dylib".as_ptr());
        }
        let Some(sub) = p.windows(SUB.len()).position(|w| w == SUB) else {
            return none;
        };
        let start = p[..sub].iter().rposition(|&c| c == b'/').map_or(0, |i| i + 1);
        let umbrella = [&p[..sub], b".framework/Versions/A/", &p[start..sub], b"\0"].concat();
        if umbrella.len() <= 1024 {
            return dimg_find_by_install_name(umbrella.as_ptr().cast());
        }
    }
    none
}

/// C `CacheBindCtx` (dyld.c:4892).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CacheBindCtx {
    pub answerer: *mut DynImage,
    pub image: i32,
    pub bound: u32,
    pub missed: u32,
    pub missed_got: u32,
    pub kept: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(CacheBindCtx, answerer) == 0);
    assert!(core::mem::offset_of!(CacheBindCtx, image) == 8);
    assert!(core::mem::offset_of!(CacheBindCtx, bound) == 12);
    assert!(core::mem::offset_of!(CacheBindCtx, missed) == 16);
    assert!(core::mem::offset_of!(CacheBindCtx, missed_got) == 20);
    assert!(core::mem::offset_of!(CacheBindCtx, kept) == 24);
    assert!(core::mem::size_of::<CacheBindCtx>() == 32);
    assert!(core::mem::align_of::<CacheBindCtx>() == 8);
};

impl Default for CacheBindCtx {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `cacheguest_native_stub` (src/dyld.c:4901): whether a library native mode synthesizes answers a name with
/// nothing but a stub.
///
/// # Safety
///
/// `answerer` live, `name` a C string.
pub(super) unsafe fn cacheguest_native_stub(answerer: *const DynImage, name: *const c_char) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        if (*answerer).is_virtual == 0 {
            return 0;
        }
        let lib = crate::apidb::apidb_library((*answerer).install_name.as_ptr());
        let e = if lib.is_null() {
            core::ptr::null()
        } else {
            crate::apidb::apidb_find(lib, name)
        };
        i32::from(!e.is_null() && (*e).kind == crate::apidb::ApiKind::Stub)
    }
}

/// Port of C `cacheguest_resolve` (src/dyld.c:4909): the native answer for a name a cache image uses.
///
/// # Safety
///
/// `c` valid, `name` a C string, `found` writable; on the loading thread.
pub(super) unsafe fn cacheguest_resolve(c: *mut CacheBindCtx, name: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let (answerer, image) = ((*c).answerer, (*c).image);
        let mut value = image_self_resolve_ex(answerer, name, found);
        if *found == 0 && (*answerer).is_virtual != 0 {
            native_guest_runtime_for(G_RUN_CACHE.load(Relaxed), answerer, answerer, name);
            value = image_self_resolve_ex(answerer, name, found);
        }
        if *found != 0 && cacheguest_native_stub(answerer, name) == 0 {
            return value;
        }
        let mut nth = 0;
        loop {
            let alias = crate::cacheguest::cacheguest_alias(image, name, nth);
            if alias.is_null() {
                return value;
            }
            nth += 1;
            let mut alias_found = 0;
            let v = image_self_resolve_ex(answerer, alias, &raw mut alias_found);
            if alias_found != 0 && cacheguest_native_stub(answerer, alias) == 0 {
                *found = 1;
                return v;
            }
        }
    }
}

/// Port of C `cacheguest_bind_use` (src/dyld.c:4930): points one use of a native library at the native answer.
///
/// # Safety
///
/// `vctx` a `CacheBindCtx`, `name` a C string, `location` a mapped slot.
pub(super) unsafe extern "C" fn cacheguest_bind_use(
    vctx: *mut c_void,
    name: *const c_char,
    location: u64,
    addend: u64,
    got: i32,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let c = vctx.cast::<CacheBindCtx>();
        let answerer = (*c).answerer;
        let mut found = 0;
        let value = cacheguest_resolve(c, name, &raw mut found);
        if (found == 0 || cacheguest_native_stub(answerer, name) != 0) && (*answerer).is_virtual != 0 {
            // the library's Swift half, mapped where this use already points, answers what the database cannot
            let mut half = if is_swift_name(name) != 0 {
                cacheguest_half(G_RUN_CACHE.load(Relaxed), answerer)
            } else {
                core::ptr::null_mut()
            };
            if half.is_null() {
                half = dimg_ptrs()
                    .find(|&d| (*d).cache_half != 0 && (*d).cache_image == (*c).image + 1)
                    .unwrap_or(core::ptr::null_mut());
            }
            if !half.is_null() && (*half).cache_image == (*c).image + 1 {
                (*c).kept += 1;
                return 0;
            }
        }
        if found == 0 {
            if got != 0 {
                (*c).missed_got += 1;
            } else {
                (*c).missed += 1;
                if crate::cacheguest::cacheguest_logging() != 0 {
                    diag!(
                        "ocerz: cacheguest: no answer for {} in {}, used at {}\n",
                        String::from_utf8_lossy(cstr_bytes(name)),
                        String::from_utf8_lossy(cbuf(&(*answerer).install_name)),
                        Hx(location)
                    );
                }
            }
            return 0;
        }
        wr64(crate::mem::g2h(location).cast(), value.wrapping_add(addend));
        (*c).bound += 1;
    }
    0
}

/// C `CacheLeftCtx` (dyld.c:4960).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CacheLeftCtx {
    pub image: i32,
    pub left: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(CacheLeftCtx, image) == 0);
    assert!(core::mem::offset_of!(CacheLeftCtx, left) == 4);
    assert!(core::mem::size_of::<CacheLeftCtx>() == 8);
    assert!(core::mem::align_of::<CacheLeftCtx>() == 4);
};

impl Default for CacheLeftCtx {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `cacheguest_report_left` (src/dyld.c:4967): a data slot still pointing into a cache image not mapped.
///
/// # Safety
///
/// `vctx` a `CacheLeftCtx`, `location` a mapped slot.
pub(super) unsafe extern "C" fn cacheguest_report_left(vctx: *mut c_void, location: u64, target: u64) {
    // SAFETY: per the contract.
    unsafe {
        let c = vctx.cast::<CacheLeftCtx>();
        let ti = crate::cacheguest::cacheguest_image_at(target);
        if ti < 0
            || ti == (*c).image
            || dimg_ptrs().any(|d| (*d).cache_image == ti + 1)
            || rd64(crate::mem::g2h(location).cast()) != target
        {
            return;
        }
        let mut what = [0 as c_char; 512];
        (*c).left += 1;
        let described = crate::cacheguest::cacheguest_describe(target, what.as_mut_ptr(), what.len());
        diag!(
            "ocerz: cacheguest: {} still points at {} from {}\n",
            String::from_utf8_lossy(cstr_bytes(crate::cacheguest::cacheguest_path((*c).image))),
            String::from_utf8_lossy(cstr_bytes(described)),
            Hx(location)
        );
    }
}

/// Port of C `cacheguest_bind_all` (src/dyld.c:4994).
///
/// Points every use, in the cache images mapped as guests and in their subcaches' coalesced GOTs, of a library native
/// mode answers at the native answer, by name, through the cache's patch table.  A use whose name the answering library
/// does not export stays pointing at the cache's copy, which is not mapped, so calling it faults
/// (ocerz_cacheguest_describe names such an address); the coalesced GOT is shared by every image of a subcache, so most
/// of its slots belong to images that are not loaded and their misses are only counted.  libcorecrypto is loaded first
/// if any cache image is (cacheguest.rs says why).  Run once the launch's libraries are loaded and again after a dlopen.
///
/// # Safety
///
/// `loader` null or live; on the loading thread.
pub(super) unsafe fn cacheguest_bind_all(cache: *mut Cache, loader: *mut DynImage) {
    const CORECRYPTO: &core::ffi::CStr = c"/usr/lib/system/libcorecrypto.dylib";
    if crate::cacheguest::cacheguest_enabled() == 0 {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        if !dimg_ptrs().any(|d| (*d).cache_image != 0) {
            return;
        }
        if dimg_find_by_install_name(CORECRYPTO.as_ptr()).is_null()
            && crate::cacheguest::cacheguest_wants(CORECRYPTO.as_ptr()) != 0
        {
            load_cache_guest(cache, CORECRYPTO.as_ptr(), loader, core::ptr::null());
        }
        let (mut bound, mut missed, mut missed_got, mut kept);
        let n = crate::cacheguest::cacheguest_count();
        loop {
            let before = G_DIMGS_N.load(Relaxed);
            (bound, missed, missed_got, kept) = (0, 0, 0, 0);
            for ci in 0..n {
                let answerer = cacheguest_answerer(ci);
                if answerer.is_null() {
                    continue;
                }
                let mut c = CacheBindCtx {
                    answerer,
                    image: ci,
                    bound: 0,
                    missed: 0,
                    missed_got: 0,
                    kept: 0,
                };
                let cp = &raw mut c;
                crate::cacheguest::cacheguest_each_use(ci, Some(cacheguest_bind_use), cp.cast());
                bound += (*cp).bound;
                missed += (*cp).missed;
                missed_got += (*cp).missed_got;
                kept += (*cp).kept;
            }
            if G_DIMGS_N.load(Relaxed) == before {
                break;
            }
        }
        let logging = crate::cacheguest::cacheguest_logging();
        if logging != 0 {
            diag!(
                "ocerz: cacheguest: {bound} uses bound to native answers, {kept} kept for Swift halves, {missed} data \
                 uses and {missed_got} shared GOT slots without one\n"
            );
        }
        if logging >= 2 {
            for d in dimg_ptrs() {
                if (*d).cache_image == 0 {
                    continue;
                }
                let mut c = CacheLeftCtx {
                    image: (*d).cache_image - 1,
                    left: 0,
                };
                let image = c.image;
                each_data_slot(image, Some(cacheguest_report_left), (&raw mut c).cast());
            }
        }
    }
}

/// Port of C `load_disk_dylib` (src/dyld.c:5051): the image a dylib load command names, loading it and its
/// dependencies when it is not in the shared cache; null when the cache has it or it cannot be loaded.
///
/// # Safety
///
/// `install_name` a C string, `loader` and `rpaths` null or live; on the loading thread.
pub(super) unsafe fn load_disk_dylib(
    cache: *mut Cache,
    install_name: *const c_char,
    loader: *mut DynImage,
    rpaths: *const RpathList,
) -> *mut DynImage {
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe {
        ndl_load().host_only = 0;
        let by_name = dimg_find_by_install_name(install_name);
        if !by_name.is_null() {
            return by_name;
        }
        let name = cstr_bytes(install_name);
        let cache_want = if native() {
            crate::cacheguest::cacheguest_wants(install_name)
        } else {
            0
        };
        // A member of libSystem that a library of the cache links by its own path is answered by libSystem's
        // database: libsystem_kernel, libsystem_platform and libsystem_pthread are on disk as universal files, whose
        // x86_64 code must not run beside the native libSystem.
        if cache_want == 0 && !loader.is_null() && (*loader).cache_image != 0 && name.starts_with(b"/usr/lib/system/") {
            return load_disk_dylib(cache, c"/usr/lib/libSystem.B.dylib".as_ptr(), loader, rpaths);
        }
        // A Swift half brings only the libraries it links whose API is Swift alone (ocerz_cacheguest_swift_only).  Its
        // other dependencies are the Objective-C and C half's, which the host's own copy of the library already has
        // loaded natively; taken from the cache they dragged in whole subsystems, CoreGraphics' half 270 images with
        // SkyLight among them.  A use of one stays pointing at the cache's copy, which is not mapped, so it faults
        // instead of running x86 code beside the host's.
        if cache_want == 1
            && !loader.is_null()
            && (*loader).cache_half != 0
            && crate::cacheguest::cacheguest_swift_only(crate::cacheguest::cacheguest_find(install_name)) == 0
        {
            ocerz_log!(
                "dynamic: {}, which the Swift half {} links, is not taken from the x86_64 cache\n",
                String::from_utf8_lossy(name),
                String::from_utf8_lossy(cbuf(&(*loader).install_name))
            );
            return none;
        }
        let mut guest_path = [0 as c_char; 1024];
        let guest_override =
            cache_want != 2 && native_guest_path(install_name, guest_path.as_mut_ptr(), guest_path.len()) != 0;
        if cache_want != 0 && !guest_override {
            return load_cache_guest(cache, install_name, loader, rpaths);
        }
        if !guest_override && native() && crate::vdylib::vdylib_have(install_name) != 0 {
            return load_virtual_dylib(install_name);
        }
        let mut resolved = [0 as c_char; 1024];
        if guest_override {
            cbuf_set(&mut resolved, cbuf(&guest_path));
            ocerz_log!(
                "dynamic: guest override {} -> {}\n",
                String::from_utf8_lossy(name),
                String::from_utf8_lossy(cbuf(&resolved))
            );
        } else if expand_install_name(
            cache,
            loader,
            install_name,
            rpaths,
            resolved.as_mut_ptr(),
            resolved.len(),
        ) == 0
            || resolved[0] as u8 == b'@'
        {
            native_dl_reason(
                c"it is in no LC_RPATH directory of the images that load it".as_ptr(),
                core::ptr::null(),
            );
            return none;
        }
        if native() && name.first() == Some(&b'@') && libc::access(resolved.as_ptr(), libc::F_OK) != 0 {
            let d = load_disk_dylib(cache, resolved.as_ptr(), loader, rpaths);
            if !d.is_null() && (*d).rpath_name[0] == 0 {
                cbuf_set(&mut (*d).rpath_name, name);
                dimg_index(d);
            }
            return d;
        }
        if dep_find(cache, resolved.as_ptr()) != 0 {
            return none;
        }

        let mut canon = [0 as c_char; 1024];
        if canon_dylib_path(resolved.as_ptr(), canon.as_mut_ptr(), canon.len()) != 0 && cbuf(&canon) != cbuf(&resolved)
        {
            cbuf_set(&mut resolved, cbuf(&canon));
            if dep_find(cache, resolved.as_ptr()) != 0 {
                return none;
            }
        }
        let mut existing = dimg_find_by_path(resolved.as_ptr());
        let (mut fdev, mut fino) = (0, 0);
        if existing.is_null() && file_identity(resolved.as_ptr(), &raw mut fdev, &raw mut fino) != 0 {
            existing = dimg_find_by_identity(fdev, fino);
        }
        if !existing.is_null() {
            dimg_note_rpath_name(existing, install_name);
            return existing;
        }
        if G_DIMGS_N.load(Relaxed) as usize >= (*G_DIMGS.get()).len() {
            return dimg_new();
        }
        load_dylib_file(
            cache,
            install_name,
            resolved.as_ptr(),
            rpaths,
            guest_override,
            (fdev, fino),
        )
    }
}

/// Port of C `load_disk_deps` (src/dyld.c:5226): loads every library `loader` links.
///
/// # Safety
///
/// `loader` a mapped image, `rpaths` null or valid; on the loading thread.
pub(super) unsafe fn load_disk_deps(cache: *mut Cache, loader: *mut DynImage, rpaths: *const RpathList) {
    // SAFETY: per the contract.
    unsafe {
        for (cmd, lc) in load_commands((*loader).slice) {
            if !matches!(cmd, 0x0c | 0x8000_0018 | 0x8000_001f | 0x8000_0023) {
                continue;
            }
            let noff = rd32(lc.add(8));
            if noff >= rd32(lc.add(4)) {
                continue;
            }
            let name = lc.add(noff as usize).cast::<c_char>();
            let dep = load_disk_dylib(cache, name, loader, rpaths);
            // A library the host has but no database describes stops the dlopen only if something is imported from it:
            // the binds count those as misses, Symbol not found, so one nothing uses is passed over the way dyld would
            // load it unused.  So is a system library no Apple silicon Mac has (removed_system_library), and under
            // OCERZ_STUB_MISSING=1 any that exists nowhere, as at startup; their imports are stubbed.
            let ndl = ndl_load();
            let mut unused_host = dep.is_null() && ndl.host_only != 0 && getenv(c"OCERZ_NO_HOST_ONLY_DEP").is_none();
            let stubbed = dep.is_null()
                && ndl.host_only == 0
                && ndl.active != 0
                && (stub_missing_enabled() != 0 || removed_system_library(name) != 0);
            let shown = String::from_utf8_lossy(cstr_bytes(name));
            let from = String::from_utf8_lossy(cbuf(&(*loader).path));
            if unused_host {
                ocerz_log!("dynamic: {} has no API database; {} loads without it\n", shown, from);
            }
            if stubbed {
                diag!("ocerz: native: {shown} is not on this system; {from} loads without it\n");
                unused_host = true;
            }
            let ndl = ndl_load();
            if dep.is_null() && !unused_host && ndl.active != 0 && cmd != 0x8000_0018 && ndl.missing[0] == 0 {
                cbuf_set(&mut ndl.missing, cstr_bytes(name));
                cbuf_set(&mut ndl.missing_from, cbuf(&(*loader).path));
                if ndl.reason[0] == 0 {
                    cbuf_set(&mut ndl.reason, b"it could not be loaded");
                }
            }
            if ndl.active != 0 && ndl.missing[0] == 0 {
                ndl.reason[0] = 0;
            }
        }
    }
}

/// Port of C `dlerror_set` (src/dyld.c:5274): the message the next dlerror answers; `fmt` may hold one `%s` for `arg`.
///
/// # Safety
///
/// `fmt` a C string, `arg` null or a C string.
pub(super) unsafe fn dlerror_set(fmt: *const c_char, arg: *const c_char) {
    // SAFETY: per the contract.
    let (fmt, arg) = unsafe { (cstr_bytes(fmt), cstr_bytes(arg)) };
    let mut host = match fmt.windows(2).position(|w| w == b"%s") {
        Some(at) => [&fmt[..at], arg, &fmt[at + 2..]].concat(),
        None => fmt.to_vec(),
    };
    host.truncate(1279);
    if getenv(c"OCERZ_DLPATH").is_some() {
        diag!("ocerz: DLERR {}\n", String::from_utf8_lossy(&host));
    }
    if G_DLERROR_G.load(Relaxed) == 0 {
        let page = crate::mem::ocerz_map_anywhere(2048, libc::PROT_READ | libc::PROT_WRITE);
        G_DLERROR_G.store(page, Relaxed);
    }
    let buf = G_DLERROR_G.load(Relaxed);
    if buf != 0 {
        let n = host.len().min(2047);
        // SAFETY: the buffer holds 2048 bytes.
        unsafe {
            let p = crate::mem::g2h(buf).cast::<u8>();
            core::ptr::copy_nonoverlapping(host.as_ptr(), p, n);
            *p.add(n) = 0;
        }
    }
}

/// Loads the file at `install_path` for a dlopen.
///
/// # Safety
///
/// `install_path` a C string; on the loading thread with the load lock.
///
/// Port of C `dlopen_load_image` (src/dyld.c:5294).
pub(super) unsafe fn dlopen_load_image(cache: *mut Cache, install_path: *const c_char, caller: u64) -> *mut DynImage {
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe {
        let fail = |fmt: &core::ffi::CStr| dlerror_set(fmt.as_ptr(), install_path);
        let shown = String::from_utf8_lossy(cstr_bytes(install_path)).into_owned();
        if dep_find(cache, install_path) != 0 {
            return none;
        }
        let existing = dimg_find_by_path(install_path);
        if !existing.is_null() {
            return existing;
        }
        if G_DIMGS_N.load(Relaxed) as usize >= (*G_DIMGS.get()).len() {
            fail(c"dlopen(%s): image registry full");
            return none;
        }
        let mut flen = 0;
        let buf = read_file(install_path, &raw mut flen);
        if buf.is_null() {
            fail(c"dlopen(%s): image not found");
            return none;
        }
        let slice = select_slice(buf, flen);
        if slice.is_null() {
            fail(c"dlopen(%s): no compatible x86_64 slice");
            free_file(buf.cast());
            return none;
        }
        let d = dimg_new();
        if d.is_null() {
            free_file(buf.cast());
            return none;
        }
        (*d).slice = slice;
        (*d).owned_buf = buf;
        cbuf_set(&mut (*d).path, cstr_bytes(install_path));
        cbuf_set(&mut (*d).install_name, cstr_bytes(install_path));
        file_identity(install_path, &raw mut (*d).file_dev, &raw mut (*d).file_ino);
        dimg_record_id(d);
        dimg_index(d);
        if map_segments(d, 0) != OK {
            fail(c"dlopen(%s): cannot map segments");
            dimg_drop_last();
            free_file(buf.cast());
            return none;
        }
        let mut merged = rpath_list();
        collect_rpaths(d, core::ptr::null(), &raw mut *merged);
        if getenv(c"OCERZ_NO_DLOPEN_CALLER_RPATH").is_none() {
            let chain = ndl_rpaths(dimg_containing(caller));
            rpaths_append(&raw mut *merged, chain);
            libc::free(chain.cast());
        }
        load_disk_deps(cache, d, &raw const *merged);
        if apply_fixups(d, cache) != OK {
            fail(c"dlopen(%s): cannot apply fixups");
            return none;
        }
        if (*d).cf_off == 0 {
            apply_classic_fixups(d, cache);
        }
        if crate::globals::MODE.load(Relaxed) == crate::mode::MODE_CACHE as i32 {
            crate::dyldapi::dyldapi_register_image((*d).load_base, (*d).path.as_ptr());
            crate::tcache::tcache_profile_image((*d).path.as_ptr());
        }
        canonicalize_objc_selrefs(d);
        protect_ro_segments(d);
        if getenv(c"OCERZ_DLPATH").is_some() {
            diag!(
                "ocerz: DLPATH dlopen load_base={} install={} path={shown}\n",
                Hx((*d).load_base),
                String::from_utf8_lossy(cbuf(&(*d).install_name))
            );
        }
        ocerz_log!(
            "dynamic: dlopen loaded {} at load_base={} slide={}\n",
            shown,
            Hx((*d).load_base),
            Hx((*d).slide)
        );
        d
    }
}

/// Port of C `strip_framework_versions` (src/dyld.c:5380).
///
/// A system framework path with no file behind it, such as OpenGL.framework/Libraries/libGL.dylib (SDL's GL load) or
/// CoreFoundation.framework/CoreFoundation (Cuphead's Rewired), is matched against the API databases' install names
/// with any ".framework/Versions/<x>/" segment taken out of both, so it does not depend on the symlinks that make those
/// names the Versions/A library being there to follow.
///
/// # Safety
///
/// `in_` a C string; `out` writable for `n` bytes.
pub(super) unsafe fn strip_framework_versions(in_: *const c_char, out: *mut c_char, n: usize) {
    // SAFETY: per the contract.
    unsafe {
        let stripped = framework_unversioned(cstr_bytes(in_));
        put_path(out, n, &[&stripped]);
    }
}

/// Port of C `canon_framework_textual` (src/dyld.c:5398): the database install name a missing framework path stands for.
///
/// # Safety
///
/// `path` a C string; `out` writable for `outsz` bytes.
pub(super) unsafe fn canon_framework_textual(path: *const c_char, out: *mut c_char, outsz: usize) -> i32 {
    const NEST: &[u8] = b".framework/Frameworks/";
    // SAFETY: per the contract.
    unsafe {
        let p = cstr_bytes(path);
        if !p.windows(11).any(|w| w == b".framework/")
            || libc::access(path, libc::F_OK) == 0
            || crate::vdylib::vdylib_have(path) != 0
        {
            return 0;
        }
        let want = framework_unversioned(p);
        // macOS keeps the sub-frameworks it moved out of an umbrella as symlinks to the top-level ones
        // (ApplicationServices.framework/Frameworks/CoreText.framework -> ../../../../CoreText.framework), so a
        // "<dir>/<Umbrella>.framework/Frameworks/<Sub>.framework/<Sub>" with no install name of its own is
        // "<dir>/<Sub>.framework/<Sub>" (Cuphead's Rewired imports CoreText by the old path).
        let top = want.windows(NEST.len()).rposition(|w| w == NEST).map(|nest| {
            let umbrella = want[..nest].iter().rposition(|&c| c == b'/').map_or(0, |i| i + 1);
            [&want[..umbrella], &want[nest + NEST.len()..]].concat()
        });
        let mut n = 0;
        let names = crate::apidb::apidb_install_names(&raw mut n);
        let mut moved = None;
        for i in 0..n.max(0) as usize {
            let name = cstr_bytes(*names.add(i));
            let have = framework_unversioned(name);
            if have == want {
                put_path(out, outsz, &[name]);
                return i32::from(name.len() < outsz);
            }
            if moved.is_none() && top.as_ref() == Some(&have) {
                moved = Some(name);
            }
        }
        match moved {
            Some(name) => {
                put_path(out, outsz, &[name]);
                i32::from(name.len() < outsz)
            }
            None => 0,
        }
    }
}

/// Port of C `ocerz_canon_dylib_path` (src/dyld.c:5434): follows symlinks, then names the library the way the API
/// databases do, else by its directory's real path.
///
/// # Safety
///
/// `path` a C string; `out` writable for `outsz` bytes.
pub unsafe fn canon_dylib_path(path: *const c_char, out: *mut c_char, outsz: usize) -> i32 {
    const MAX: usize = libc::PATH_MAX as usize;
    // SAFETY: per the contract; libc writes into local buffers of their stated sizes.
    unsafe {
        let start = cstr_bytes(path);
        if start.len() >= MAX {
            return 0;
        }
        let mut cur = [0 as c_char; MAX];
        cbuf_set(&mut cur, start);
        for _ in 0..32 {
            let mut link = [0 as c_char; MAX];
            let n = libc::readlink(cur.as_ptr(), link.as_mut_ptr(), MAX - 1);
            if n < 0 {
                break;
            }
            link[n as usize] = 0;
            let target = cbuf(&link);
            let next = if target.first() == Some(&b'/') {
                target.to_vec()
            } else {
                let c = cbuf(&cur);
                let dlen = c.iter().rposition(|&b| b == b'/').map_or(0, |i| i + 1);
                [&c[..dlen], target].concat()
            };
            if next.len() >= MAX {
                return 0;
            }
            cbuf_set(&mut cur, &next);
        }
        if canon_framework_textual(cur.as_ptr(), out, outsz) != 0 {
            return 1;
        }
        let c = cbuf(&cur).to_vec();
        if let Some(slash) = c.iter().rposition(|&b| b == b'/') {
            let dlen = slash.max(1);
            let mut dir = [0 as c_char; MAX];
            let mut rdir = [0 as c_char; MAX];
            if dlen < MAX {
                cbuf_set(&mut dir, &c[..dlen]);
                if !libc::realpath(dir.as_ptr(), rdir.as_mut_ptr()).is_null() {
                    let joined = [cbuf(&rdir), b"/", &c[slash + 1..]].concat();
                    if joined.len() < outsz {
                        put_path(out, outsz, &[&joined]);
                        return 1;
                    }
                }
            }
        }
        put_path(out, outsz, &[&c]);
        i32::from(c.len() < outsz)
    }
}

/// C `static pthread_mutex_t g_load_lock` (src/dyld.c:5472).
pub(super) static G_LOAD_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: PTHREAD_RECURSIVE_MUTEX_INITIALIZER: the signature word _PTHREAD_RECURSIVE_MUTEX_SIG_init, the rest zero.
    crate::util::RacyCell::new(unsafe {
        core::mem::transmute::<(u64, [u8; 56]), libc::pthread_mutex_t>((0x32aa_aba2, [0; 56]))
    });

/// Port of C `cache_dlopen_hit` (src/dyld.c:5474): a dlopen of an image of the shared cache.
///
/// # Safety
///
/// `vm` valid, `cmh` a cache image; on a guest thread with the load lock.
pub(super) unsafe fn cache_dlopen_hit(vm: *mut Vm, cmh: u64) -> u64 {
    dlerror_clear();
    let mut sp = 0;
    // SAFETY: per the contract.
    unsafe {
        let run_vm = G_RUN_VM.load(Relaxed);
        let cache = G_RUN_CACHE.load(Relaxed);
        if G_RUN_INIT_READY.load(Relaxed) != 0 && !run_vm.is_null() && (*vm).exited == 0 {
            sp = load_stack();
            crate::dyldapi::dyldapi_objc_map_one(run_vm, cmh);
            if sp != 0 && (*vm).exited == 0 {
                G_INIT_CUR_GEN.fetch_add(1, Relaxed);
                let pf = G_INIT_FORCE.swap(1, Relaxed);
                run_load_phase(run_vm, cache, cmh, sp, 0);
                G_INIT_FORCE.store(pf, Relaxed);
            }
            if sp != 0 && G_FOUNDATION_INITED.load(Relaxed) == 0 && init_is_done(cmh) == 0 && (*vm).exited == 0 {
                let prev = G_INIT_DLOPEN_RESTRICTED.swap(1, Relaxed);
                init_closure(run_vm, cache, cmh, G_RUN_INIT_ARGS.get().cast(), sp);
                G_INIT_DLOPEN_RESTRICTED.store(prev, Relaxed);
            }
        }
        crate::dyldapi::dyldapi_register_cache_image(cmh);
        if sp != 0 && (*vm).exited == 0 {
            crate::dyldapi::dyldapi_notify_added(run_vm, sp);
        }
    }
    cmh
}

/// Port of C `try_soname_in_pathlist` (src/dyld.c:5509): `name` in one of a colon-separated list of directories.
///
/// # Safety
///
/// `list` null or a C string, `name` a C string; `out` writable for `n` bytes.
pub(super) unsafe fn try_soname_in_pathlist(
    list: *const c_char,
    name: *const c_char,
    out: *mut c_char,
    n: usize,
) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let name = cstr_bytes(name);
        for dir in cstr_bytes(list).split(|&c| c == b':') {
            if dir.is_empty() || dir.len() >= 900 {
                continue;
            }
            let mut cand = [0 as c_char; 1024];
            put_path(cand.as_mut_ptr(), cand.len(), &[dir, b"/", name]);
            if libc::access(cand.as_ptr(), libc::F_OK) == 0 {
                put_path(out, n, &[cbuf(&cand)]);
                return 1;
            }
        }
    }
    0
}

/// Port of C `resolve_bare_soname` (src/dyld.c:5530): a leaf name in dyld's search paths.
///
/// # Safety
///
/// As [`try_soname_in_pathlist`].
pub(super) unsafe fn resolve_bare_soname(name: *const c_char, out: *mut c_char, n: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let bytes = cstr_bytes(name);
        if name.is_null() || bytes.contains(&b'/') || bytes.first() == Some(&b'@') {
            return 0;
        }
        if try_soname_in_pathlist(libc::getenv(c"DYLD_LIBRARY_PATH".as_ptr()), name, out, n) != 0 {
            return 1;
        }
        let fb = libc::getenv(c"DYLD_FALLBACK_LIBRARY_PATH".as_ptr());
        if !fb.is_null() && *fb != 0 {
            return try_soname_in_pathlist(fb, name, out, n);
        }
        let home = cstr_bytes(libc::getenv(c"HOME".as_ptr()));
        let mut def = if home.is_empty() {
            b"/usr/local/lib:/usr/lib".to_vec()
        } else {
            [home, b"/lib:/usr/local/lib:/usr/lib"].concat()
        };
        def.truncate(1023);
        def.push(0);
        try_soname_in_pathlist(def.as_ptr().cast(), name, out, n)
    }
}

/// C `ROSETTA_CRYPTEX` (src/dyld.c:5544).
pub(super) const ROSETTA_CRYPTEX: &core::ffi::CStr = c"/System/Volumes/Preboot/Cryptexes/Rosetta";

/// Port of C `bare_in_caller_rpaths` (src/dyld.c:5555): a leaf name in the LC_RPATHs of the image that called dlopen
/// and then the main executable, which dyld tries after DYLD_LIBRARY_PATH and before the working directory.
///
/// # Safety
///
/// As [`try_soname_in_pathlist`].
pub(super) unsafe fn bare_in_caller_rpaths(name: *const c_char, caller: u64, out: *mut c_char, n: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let rp = ndl_rpaths(dimg_containing(caller));
        let mut ok = false;
        if !rp.is_null() {
            let name = cstr_bytes(name);
            for e in &(&(*rp).entry)[..(*rp).n as usize] {
                if ok {
                    break;
                }
                let e = cbuf(e);
                if e.len() + 1 + name.len() < n {
                    put_path(out, n, &[e, b"/", name]);
                    ok = rpath_supplied(G_RUN_CACHE.load(Relaxed), out) != 0 || !dimg_find_by_path(out).is_null();
                }
            }
        }
        libc::free(rp.cast());
        i32::from(ok)
    }
}

/// Port of C `dlopen_expand_at` (src/dyld.c:5568): expands the @ prefix of a dlopen path as the caller sees it.
///
/// # Safety
///
/// `p` a C string; `out` writable for `n` bytes.
pub(super) unsafe fn dlopen_expand_at(p: *const c_char, caller: u64, out: *mut c_char, n: usize) -> *const c_char {
    // SAFETY: per the contract.
    unsafe {
        let c = dimg_containing(caller);
        if let Some(leaf) = cstr_bytes(p).strip_prefix(b"@rpath/") {
            let rp = ndl_rpaths(c);
            let mut hit = p;
            if !rp.is_null() {
                let cache = G_RUN_CACHE.load(Relaxed);
                for e in &(&(*rp).entry)[..(*rp).n as usize] {
                    let e = cbuf(e);
                    if e.len() + 1 + leaf.len() >= n {
                        continue;
                    }
                    put_path(out, n, &[e, b"/", leaf]);
                    if rpath_supplied(cache, out) != 0 || !dimg_find_by_path(out).is_null() || dep_find(cache, out) != 0
                    {
                        hit = out;
                        break;
                    }
                }
            }
            libc::free(rp.cast());
            return hit;
        }
        if expand_at_prefix(c, p, out, n) != 0 { out } else { p }
    }
}

/// Port of C `ocerz_dlopen_inner` (src/dyld.c:5586).
///
/// # Safety
///
/// `vm` valid, `hostpath` null or a C string; on a guest thread with the load lock.
pub(super) unsafe fn dlopen_inner(vm: *mut Vm, mut hostpath: *const c_char, mode: i32, caller: u64) -> u64 {
    const MAX: usize = libc::PATH_MAX as usize;
    // The answer for something already loaded.
    let found = |mh: u64| {
        dlerror_clear();
        mh
    };
    // SAFETY: per the contract.
    unsafe {
        let mut atpath = [0 as c_char; MAX];
        if !hostpath.is_null() && *hostpath as u8 == b'@' && getenv(c"OCERZ_NO_DLOPEN_CALLER_RPATH").is_none() {
            hostpath = dlopen_expand_at(hostpath, caller, atpath.as_mut_ptr(), MAX);
        }
        let cache = G_RUN_CACHE.load(Relaxed);
        if cache.is_null() {
            dlerror_set(c"dlopen: runtime loader not initialized".as_ptr(), core::ptr::null());
            return 0;
        }
        let main_mh = MAIN_MH.load(Relaxed);
        if hostpath.is_null() {
            return found(if main_mh != 0 {
                main_mh
            } else {
                crate::mem::ARENA_LO.load(Relaxed)
            });
        }
        if main_mh != 0 && !main_hostpath().is_empty() {
            let mut rp = [0 as c_char; MAX];
            if cstr_bytes(hostpath) == main_hostpath()
                || (!libc::realpath(hostpath, rp.as_mut_ptr()).is_null() && cbuf(&rp) == main_hostpath())
            {
                return found(main_mh);
            }
        }
        let already = dimg_find_by_path(hostpath);
        if !already.is_null() {
            return found((*already).load_base);
        }
        let cmh = dep_find(cache, hostpath);
        if cmh != 0 {
            return cache_dlopen_hit(vm, cmh);
        }
        let mut canon = [0 as c_char; MAX];
        let mut loadpath = hostpath;
        if canon_dylib_path(hostpath, canon.as_mut_ptr(), MAX) != 0 && cbuf(&canon) != cstr_bytes(hostpath) {
            let already = dimg_find_by_path(canon.as_ptr());
            if !already.is_null() {
                return found((*already).load_base);
            }
            let cmh = dep_find(cache, canon.as_ptr());
            if cmh != 0 {
                return cache_dlopen_hit(vm, cmh);
            }
            loadpath = canon.as_ptr();
        }

        let mut sopath = [0 as c_char; MAX];
        let so = sopath.as_mut_ptr();
        let leaf = cstr_bytes(loadpath);
        if !leaf.contains(&b'/')
            && leaf.first() != Some(&b'@')
            && (try_soname_in_pathlist(libc::getenv(c"DYLD_LIBRARY_PATH".as_ptr()), loadpath, so, MAX) != 0
                || (getenv(c"OCERZ_NO_DLOPEN_CALLER_RPATH").is_none()
                    && bare_in_caller_rpaths(loadpath, caller, so, MAX) != 0)
                || (libc::access(loadpath, libc::F_OK) != 0 && resolve_bare_soname(loadpath, so, MAX) != 0))
        {
            let already = dimg_find_by_path(so);
            if !already.is_null() {
                return found((*already).load_base);
            }
            let cmh = dep_find(cache, so);
            if cmh != 0 {
                return cache_dlopen_hit(vm, cmh);
            }
            loadpath = so;
        }
        let mut cxpath = [0 as c_char; MAX];
        let lp = cstr_bytes(loadpath);
        let cryptex = ROSETTA_CRYPTEX.to_bytes();
        if !native()
            && lp.first() == Some(&b'/')
            && libc::access(loadpath, libc::F_OK) != 0
            && cryptex.len() + lp.len() < MAX
        {
            put_path(cxpath.as_mut_ptr(), MAX, &[cryptex, lp]);
            if libc::access(cxpath.as_ptr(), libc::F_OK) == 0 {
                let already = dimg_find_by_path(cxpath.as_ptr());
                if !already.is_null() {
                    return found((*already).load_base);
                }
                loadpath = cxpath.as_ptr();
            }
        }
        if mode & 0x10 != 0 {
            dlerror_set(c"dlopen(%s): not already loaded (RTLD_NOLOAD)".as_ptr(), hostpath);
            return 0;
        }
        let (mut fdev, mut fino) = (0, 0);
        if file_identity(loadpath, &raw mut fdev, &raw mut fino) != 0 {
            let mut same = 0;
            if main_mh != 0 && G_MAIN_INO.load(Relaxed) == fino && G_MAIN_DEV.load(Relaxed) == fdev {
                same = main_mh;
            } else {
                let already = dimg_find_by_identity(fdev, fino);
                if !already.is_null() {
                    same = (*already).load_base;
                }
            }
            if same != 0 {
                return found(same);
            }
        }
        let before = G_DIMGS_N.load(Relaxed);
        let d = dlopen_load_image(cache, loadpath, caller);
        if d.is_null() {
            return 0;
        }
        let run_vm = G_RUN_VM.load(Relaxed);
        let image = |i: i32| G_DIMGS.get().cast::<DynImage>().add(i as usize);
        let noagx = getenv(c"OCERZ_NO_AGXMAP").is_some();
        let skip = |d: *const DynImage| {
            noagx
                && cbuf(&(*d).path)
                    .windows(34)
                    .any(|w| w == b"/System/Library/Extensions/AGXMeta")
        };
        if G_RUN_INIT_READY.load(Relaxed) == 0 && !run_vm.is_null() && (*vm).exited == 0 {
            for i in (before..G_DIMGS_N.load(Relaxed)).rev() {
                if skip(image(i)) {
                    continue;
                }
                crate::dyldapi::dyldapi_objc_map_one(run_vm, (*image(i)).load_base);
                if (*vm).exited != 0 {
                    break;
                }
            }
        }
        let after = G_DIMGS_N.load(Relaxed);
        if G_RUN_INIT_READY.load(Relaxed) != 0 && !run_vm.is_null() && (*vm).exited == 0 && after > before {
            let itop = load_stack();
            if itop != 0 {
                for i in (before..after).rev() {
                    tlv_register_image(run_vm, cache, (*image(i)).load_base, itop);
                    if (*vm).exited != 0 {
                        break;
                    }
                }
                for i in (before..G_DIMGS_N.load(Relaxed)).rev() {
                    if (*vm).exited != 0 {
                        break;
                    }
                    if !skip(image(i)) {
                        crate::dyldapi::dyldapi_objc_map_one(run_vm, (*image(i)).load_base);
                    }
                }
                if crate::globals::MODE.load(Relaxed) == crate::mode::MODE_CACHE as i32 && (*vm).exited == 0 {
                    crate::dyldapi::dyldapi_notify_added(run_vm, itop);
                }
                init_closure(run_vm, cache, (*d).load_base, G_RUN_INIT_ARGS.get().cast(), itop);
            }
        }
        found((*d).load_base)
    }
}

/// Port of C `dlopen_piggyback` (src/dyld.c:5752): OCERZ_DLOPEN_PIGGYBACK=key:lib dlopens lib after the first dlopen
/// whose path holds key.
///
/// # Safety
///
/// As [`dlopen_inner`].
pub(super) unsafe fn dlopen_piggyback(vm: *mut Vm, path: *const c_char) {
    static CONFIG: std::sync::OnceLock<Option<(Vec<u8>, std::ffi::CString)>> = std::sync::OnceLock::new();
    static DONE: AtomicBool = AtomicBool::new(false);
    let config = CONFIG.get_or_init(|| {
        let e = getenv(c"OCERZ_DLOPEN_PIGGYBACK")?.to_bytes();
        let colon = e.iter().position(|&c| c == b':')?;
        let (key, lib) = (&e[..colon], &e[colon + 1..]);
        if key.len() >= 256 || lib.len() >= 1024 {
            return None;
        }
        Some((key.to_vec(), std::ffi::CString::new(lib).ok()?))
    });
    let Some((key, lib)) = config else { return };
    if path.is_null() || DONE.load(Relaxed) {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        let p = cstr_bytes(path);
        if !key.is_empty() && !p.windows(key.len()).any(|w| w == key.as_slice()) {
            return;
        }
        DONE.store(true, Relaxed);
        let pid = std::process::id();
        diag!(
            "ocerz: PIGGYBACK[{pid}] after \"{}\": dlopen \"{}\"\n",
            String::from_utf8_lossy(p),
            lib.to_string_lossy()
        );
        let pb = dlopen_inner(vm, lib.as_ptr(), 2, 0);
        diag!("ocerz: PIGGYBACK[{pid}] -> {}\n", Hx(pb));
    }
}

/// Port of C `ocerz_dlopen` (src/dyld.c:5774).
///
/// # Safety
///
/// `vm` valid, `hostpath` null or a C string; on a guest thread.
pub unsafe fn dlopen(vm: *mut Vm, hostpath: *const c_char, mode: i32) -> u64 {
    // SAFETY: per the contract.
    unsafe { dlopen_from(vm, hostpath, mode, 0) }
}

/// Port of C `ocerz_dlopen_from` (src/dyld.c:5779).
///
/// # Safety
///
/// As [`dlopen`].
pub unsafe fn dlopen_from(vm: *mut Vm, hostpath: *const c_char, mode: i32, caller: u64) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let shown = if hostpath.is_null() {
            "(null)".into()
        } else {
            String::from_utf8_lossy(cstr_bytes(hostpath)).into_owned()
        };
        if getenv(c"OCERZ_DLOPENLOG").is_some() {
            diag!("ocerz: DLOPEN \"{shown}\" mode={mode:#x} caller={}\n", Hx(caller));
        }
        libc::pthread_mutex_lock(G_LOAD_LOCK.get());
        let r = dlopen_inner(vm, hostpath, mode, caller);
        if r != 0 && (*vm).exited == 0 {
            dlopen_piggyback(vm, hostpath);
        }
        protect_ro_flush();
        libc::pthread_mutex_unlock(G_LOAD_LOCK.get());
        if getenv(c"OCERZ_DLOPENLOG").is_some() {
            let buf = G_DLERROR_G.load(Relaxed);
            let err = if r == 0 && buf != 0 {
                format!(
                    " err={}",
                    String::from_utf8_lossy(cstr_bytes(crate::mem::g2h(buf).cast()))
                )
            } else {
                String::new()
            };
            diag!("ocerz: DLOPEN[{}] \"{shown}\" -> {}{err}\n", std::process::id(), Hx(r));
        }
        r
    }
}

/// Port of C `symtab_all_build` (src/dyld.c:5796): every defined external symbol in the whole table, inserted in table
/// order so that linear probing finds a duplicated name's first entry first, value kept unslid.  An image without a
/// symbol table gets an empty index, so a miss on it is remembered too.
///
/// # Safety
///
/// `mh` a whole Mach-O file that outlives the index.
pub(super) unsafe fn symtab_all_build(mh: *const u8) -> *mut SymIndex {
    // SAFETY: per the contract.
    unsafe {
        let (mut symoff, mut nsyms, mut stroff, mut strsize) = (0, 0, 0, 0);
        if let Some((_, lc)) = load_commands(mh).find(|c| c.0 == crate::macho::LC_SYMTAB) {
            symoff = rd32(lc.add(8));
            nsyms = rd32(lc.add(12));
            stroff = rd32(lc.add(16));
            strsize = rd32(lc.add(20));
        }
        let ix = libc::calloc(1, size_of::<SymIndex>()).cast::<SymIndex>();
        if ix.is_null() || symoff == 0 || nsyms == 0 || stroff == 0 {
            return ix;
        }
        let nl = mh.add(symoff as usize);
        let entry = |i: u32| nl.add(i as usize * 16);
        let count = (0..nsyms)
            .filter(|&i| defined_external(entry(i), strsize).is_some())
            .count() as u32;
        if count == 0 {
            return ix;
        }
        let mut cap = 64u32;
        while cap < count.wrapping_mul(2) {
            cap <<= 1;
        }
        (*ix).ent = libc::calloc(cap as usize, size_of::<SymIndexEnt>()).cast();
        if (*ix).ent.is_null() {
            libc::free(ix.cast());
            return core::ptr::null_mut();
        }
        (*ix).cap = cap;
        (*ix).strtab = mh.add(stroff as usize).cast();
        for i in 0..nsyms {
            let Some(strx) = defined_external(entry(i), strsize) else {
                continue;
            };
            let mut h = symidx_hash((*ix).strtab.add(strx as usize)) & (cap - 1);
            while (*(*ix).ent.add(h as usize)).stroff != 0 {
                h = (h + 1) & (cap - 1);
            }
            *(*ix).ent.add(h as usize) = SymIndexEnt {
                stroff: strx,
                value: rd64(entry(i).add(8)),
            };
            (*ix).n += 1;
        }
        ix
    }
}

/// C `static pthread_mutex_t g_symtab_ix_lock` (src/dyld.c:5826).
pub(super) static G_SYMTAB_IX_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `image_symtab_resolve` (src/dyld.c:5828): `sym` in the image's whole symbol table.
///
/// # Safety
///
/// `img` a mapped image, `sym` a C string.
pub(super) unsafe fn image_symtab_resolve(img: *mut DynImage, sym: *const c_char) -> u64 {
    // SAFETY: per the contract; the index is published with a release store.
    unsafe {
        let slot = core::sync::atomic::AtomicPtr::from_ptr(&raw mut (*img).symtab_ix);
        let mut ix = slot.load(Acquire);
        if ix.is_null() {
            {
                let _g = locked(&G_SYMTAB_IX_LOCK);
                ix = slot.load(Relaxed);
                if ix.is_null() {
                    ix = symtab_all_build((*img).slice);
                    slot.store(ix, Release);
                }
            }
            if ix.is_null() {
                return 0;
            }
        }
        let ix = &*ix;
        if ix.cap == 0 {
            return 0;
        }
        let mut h = symidx_hash(sym) & (ix.cap - 1);
        loop {
            let e = *ix.ent.add(h as usize);
            if e.stroff == 0 {
                return 0;
            }
            if libc::strcmp(ix.strtab.add(e.stroff as usize), sym) == 0 {
                return e.value.wrapping_add((*img).slide);
            }
            h = (h + 1) & (ix.cap - 1);
        }
    }
}

/// Port of C `main_image_resolve` (src/dyld.c:5852).
///
/// # Safety
///
/// `sym` a C string.
pub(super) unsafe fn main_image_resolve(sym: *const c_char) -> u64 {
    if G_MAIN_DIMG_VALID.load(Relaxed) == 0 {
        return 0;
    }
    // SAFETY: the main image is valid.
    unsafe {
        let value = image_self_resolve(G_MAIN_DIMG.get(), sym);
        if value != 0 {
            value
        } else {
            image_symtab_resolve(G_MAIN_DIMG.get(), sym)
        }
    }
}

/// Port of C `main_image_resolve_ex` (src/dyld.c:5860).
///
/// # Safety
///
/// `sym` a C string, `found` writable.
pub(super) unsafe fn main_image_resolve_ex(sym: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        *found = 0;
        if G_MAIN_DIMG_VALID.load(Relaxed) == 0 {
            return 0;
        }
        let value = image_self_resolve_ex(G_MAIN_DIMG.get(), sym, found);
        if *found != 0 {
            return value;
        }
        let value = image_symtab_resolve(G_MAIN_DIMG.get(), sym);
        *found = i32::from(value != 0);
        value
    }
}

/// Port of C `dlsym_dependents` (src/dyld.c:5874): `sym` in the images `root` links, breadth first.
///
/// # Safety
///
/// `root` a loaded image, `sym` a C string.
pub(super) unsafe fn dlsym_dependents(root: u64, sym: *const c_char) -> u64 {
    let cache = G_RUN_CACHE.load(Relaxed);
    let mut q = vec![root];
    let mut head = 0;
    // SAFETY: per the contract.
    unsafe {
        while head < q.len() {
            let mh = q[head];
            head += 1;
            if mh != root {
                let mut f = 0;
                if !cache.is_null() && crate::cache::cache_has_image(cache, mh) != 0 {
                    let v = crate::cache::cache_dlsym_image(cache, mh, sym, &raw mut f);
                    if f != 0 {
                        return v;
                    }
                    continue;
                }
                if let Some(d) = dimg_ptrs().find(|&d| (*d).load_base == mh) {
                    let v = image_self_resolve_ex(d, sym, &raw mut f);
                    if f != 0 {
                        return v;
                    }
                }
            }
            let h = crate::mem::g2h(mh).cast::<u8>().cast_const();
            if rd32(h) != crate::macho::MH_MAGIC_64 {
                continue;
            }
            for (_, lc) in load_commands(h) {
                let noff = rd32(lc.add(8));
                if dylib_lc_is_init_dep(lc) != 0 && noff < rd32(lc.add(4)) {
                    let dep = dep_mh(cache, lc.add(noff as usize).cast());
                    if dep != 0 && q.len() < 1024 && !q.contains(&dep) {
                        q.push(dep);
                    }
                }
            }
        }
    }
    0
}

/// Port of C `ocerz_dlsym` (src/dyld.c:5916).
///
/// # Safety
///
/// `sym` null or a C string.
pub unsafe fn dlsym(handle: u64, sym: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let name = cstr_bytes(sym);
        if name.is_empty() {
            return 0;
        }
        let mut buf = [0 as c_char; 1024];
        put_path(buf.as_mut_ptr(), buf.len(), &[b"_", name]);
        let buf = buf.as_ptr();
        let cache = G_RUN_CACHE.load(Relaxed);

        let sh = handle as i64;
        if sh == NDL_MAIN_ONLY {
            return main_image_resolve(buf);
        }
        if sh == NDL_NEXT || sh == NDL_DEFAULT || sh == NDL_SELF {
            let mut v = main_image_resolve(buf);
            if v == 0 {
                v = disk_flat_resolve(buf);
            }
            if v != 0 {
                return v;
            }
            let mut found = 0;
            if !cache.is_null() {
                v = cache_flat_loaded_ex(cache, buf, &raw mut found);
                if found == 0 {
                    v = crate::cache::cache_resolve(cache, buf);
                }
            }
            return v;
        }
        // NULL is no handle, and dyld says so: XSLoader asks dlsym(NULL, "boot_POSIX") whether a module is linked in
        // already, and ocerz answered from everywhere, a walk of the whole cache for a name nothing exports
        if handle == 0 && flat_walk_first() == 0 {
            dlerror_set(c"dlsym(0x0, %s): invalid handle".as_ptr(), sym);
            return 0;
        }

        if let Some(d) = dimg_ptrs().find(|&d| (*d).load_base == handle) {
            let mut v = image_self_resolve(d, buf);
            if v == 0 {
                v = image_symtab_resolve(d, buf);
            }
            if v == 0 && getenv(c"OCERZ_NO_DLSYM_DEPS").is_none() {
                v = dlsym_dependents(handle, buf);
            }
            return v;
        }
        if !cache.is_null() && crate::cache::cache_has_image(cache, handle) != 0 {
            return crate::cache::cache_dlsym_image(cache, handle, buf, core::ptr::null_mut());
        }
        if !cache.is_null() {
            let v = crate::cache::cache_resolve(cache, buf);
            if v != 0 {
                return v;
            }
        }
        disk_flat_resolve(buf)
    }
}

/// Port of C `ocerz_dlclose` (src/dyld.c:5973): images stay loaded.
pub fn dlclose(handle: u64) -> i32 {
    let _ = handle;
    0
}

/// Port of C `ocerz_dlerror` (src/dyld.c:5979).
pub fn dlerror() -> u64 {
    let buf = G_DLERROR_G.load(Relaxed);
    if buf == 0 {
        return 0;
    }
    // SAFETY: the buffer is mapped.
    if unsafe { *crate::mem::g2h(buf).cast::<u8>() } == 0 {
        0
    } else {
        buf
    }
}

/// C `NDL_RTLD_LOCAL` (src/dyld.c:6001).
pub(super) const NDL_RTLD_LOCAL: u64 = 0x4u64;

/// C `NDL_RTLD_NOLOAD` (src/dyld.c:6002).
pub(super) const NDL_RTLD_NOLOAD: u64 = 0x10u64;

/// C `NDL_RTLD_FIRST` (src/dyld.c:6003).
pub(super) const NDL_RTLD_FIRST: u64 = 0x100u64;

/// C `NDL_NEXT` (src/dyld.c:6004).
pub(super) const NDL_NEXT: i64 = -1i64;

/// C `NDL_DEFAULT` (src/dyld.c:6005).
pub(super) const NDL_DEFAULT: i64 = -2i64;

/// C `NDL_SELF` (src/dyld.c:6006).
pub(super) const NDL_SELF: i64 = -3i64;

/// C `NDL_MAIN_ONLY` (src/dyld.c:6007).
pub(super) const NDL_MAIN_ONLY: i64 = -5i64;

/// C `NDL_ERR_BYTES` (src/dyld.c:6008).
pub(super) const NDL_ERR_BYTES: u64 = 2048u64;

/// C `NDL_TRIED_BYTES` (src/dyld.c:6009).
pub(super) const NDL_TRIED_BYTES: u64 = 1536u64;

/// C `static _Atomic(int) g_dimgs_pub` (src/dyld.c:6013).
pub(super) static G_DIMGS_PUB: crate::util::RacyCell<AtomicI32> =
    // SAFETY: all-zero bytes are a valid `AtomicI32`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint64_t[5] g_native_init_args` (src/dyld.c:6014).
pub(super) static G_NATIVE_INIT_ARGS: crate::util::RacyCell<[u64; 5]> =
    // SAFETY: all-zero bytes are a valid `[u64; 5]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `native_publish` (src/dyld.c:6011): the images loaded so far become visible to the guest's queries.
pub(super) fn native_publish() {
    dimgs_pub().store(G_DIMGS_N.load(Relaxed), Release);
    dimg_changed();
}

/// Port of C `ndl_pub` (src/dyld.c:6017).
pub(super) fn ndl_pub() -> i32 {
    dimgs_pub().load(Acquire)
}

/// C `NdlErr` (dyld.c:6027).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlErr {
    pub buf: u64,
    pub pending: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlErr, buf) == 0);
    assert!(core::mem::offset_of!(NdlErr, pending) == 8);
    assert!(core::mem::size_of::<NdlErr>() == 16);
    assert!(core::mem::align_of::<NdlErr>() == 8);
};

impl Default for NdlErr {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static pthread_key_t g_ndl_err_key` (src/dyld.c:6032).
pub(super) static G_NDL_ERR_KEY: AtomicU64 = AtomicU64::new(0);

/// C `static pthread_once_t g_ndl_err_once` (src/dyld.c:6033).
pub(super) static G_NDL_ERR_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    crate::util::RacyCell::new(libc::PTHREAD_ONCE_INIT);

/// Port of C `ndl_err_release` (src/dyld.c:6030): a thread's dlerror record at its exit.
///
/// # Safety
///
/// `p` null or the record.
pub(super) unsafe extern "C" fn ndl_err_release(p: *mut c_void) {
    let e = p.cast::<NdlErr>();
    if e.is_null() {
        return;
    }
    // SAFETY: per the contract.
    unsafe {
        if (*e).buf != 0 {
            crate::mem::unmap((*e).buf, NDL_ERR_BYTES);
        }
        libc::free(p);
    }
}

/// Port of C `ndl_err_init` (src/dyld.c:6040).
pub(super) fn ndl_err_init() {
    let mut key: libc::pthread_key_t = 0;
    // SAFETY: the destructor takes the record the key holds.
    unsafe { libc::pthread_key_create(&raw mut key, Some(ndl_err_release)) };
    G_NDL_ERR_KEY.store(key as u64, Release);
}

/// Port of C `ndl_err_self` (src/dyld.c:6045): the calling thread's dlerror record, made when `make` is set.
///
/// # Safety
///
/// None beyond the guest being set up.
pub(super) unsafe fn ndl_err_self(make: i32) -> *mut NdlErr {
    let none = core::ptr::null_mut();
    // SAFETY: the key is made once; the record is the calling thread's.
    unsafe {
        libc::pthread_once(G_NDL_ERR_ONCE.get(), Some(ndl_err_once));
        let key = G_NDL_ERR_KEY.load(Acquire) as libc::pthread_key_t;
        let e = libc::pthread_getspecific(key).cast::<NdlErr>();
        if !e.is_null() || make == 0 {
            return e;
        }
        let e = libc::calloc(1, size_of::<NdlErr>()).cast::<NdlErr>();
        if e.is_null() {
            return none;
        }
        (*e).buf = crate::mem::ocerz_map_anywhere(NDL_ERR_BYTES, libc::PROT_READ | libc::PROT_WRITE);
        if (*e).buf == 0 || libc::pthread_setspecific(key, e.cast()) != 0 {
            if (*e).buf != 0 {
                crate::mem::unmap((*e).buf, NDL_ERR_BYTES);
            }
            libc::free(e.cast());
            return none;
        }
        e
    }
}

/// Port of C `ndl_err_clear` (src/dyld.c:6062).
pub(super) fn ndl_err_clear() {
    // SAFETY: the calling thread's record.
    unsafe {
        let e = ndl_err_self(0);
        if !e.is_null() {
            (*e).pending = 0;
        }
    }
}

/// Port of C `ndl_err` (src/dyld.c:6070): records the next dlerror's message.
///
/// # Safety
///
/// `fmt` the formatted message, a C string.
pub(super) unsafe fn ndl_err(fmt: *const c_char) {
    // SAFETY: per the contract.
    let msg = unsafe { cstr_bytes(fmt) };
    ndl_err_bytes(msg);
}

/// Port of C `ocerz_dyld_native_dlerror` (src/dyld.c:6086).
pub fn dyld_native_dlerror() -> u64 {
    // SAFETY: the calling thread's record.
    unsafe {
        let e = ndl_err_self(0);
        if e.is_null() || (*e).pending == 0 {
            return 0;
        }
        (*e).pending = 0;
        (*e).buf
    }
}

/// C `NdlImage` (dyld.c:6102).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlImage {
    pub mh: u64,
    pub slide: i64,
    pub name: u64,
    pub d: *mut DynImage,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlImage, mh) == 0);
    assert!(core::mem::offset_of!(NdlImage, slide) == 8);
    assert!(core::mem::offset_of!(NdlImage, name) == 16);
    assert!(core::mem::offset_of!(NdlImage, d) == 24);
    assert!(core::mem::size_of::<NdlImage>() == 32);
    assert!(core::mem::align_of::<NdlImage>() == 8);
};

impl Default for NdlImage {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ocerz_dyld_image_count` (src/dyld.c:6102).
pub fn dyld_image_count() -> u32 {
    if MAIN_MH.load(Relaxed) != 0 {
        1 + ndl_pub() as u32
    } else {
        0
    }
}

/// Port of C `ndl_image` (src/dyld.c:6107): the image at `index` in dyld's order, the program first.
///
/// # Safety
///
/// `out` writable.
pub(super) unsafe fn ndl_image(index: u32, out: *mut NdlImage) -> i32 {
    // SAFETY: per the contract; published images are live.
    unsafe {
        out.write(ndl_image_none());
        let main_mh = MAIN_MH.load(Relaxed);
        if main_mh == 0 {
            return 0;
        }
        if index == 0 {
            (*out).mh = main_mh;
            (*out).slide = image_slide_d(main_mh);
            let path = crate::dyldapi::G_MAIN_PATH.load(Relaxed);
            (*out).name = if path != 0 {
                path
            } else {
                crate::mem::h2g(G_MAIN_HOSTPATH.get().cast())
            };
            (*out).d = if G_MAIN_DIMG_VALID.load(Relaxed) != 0 {
                G_MAIN_DIMG.get()
            } else {
                core::ptr::null_mut()
            };
            return 1;
        }
        if index - 1 >= ndl_pub() as u32 {
            return 0;
        }
        let d = G_DIMGS.get().cast::<DynImage>().add(index as usize - 1);
        (*out).mh = (*d).load_base;
        (*out).slide = (*d).slide as i64;
        (*out).name = crate::mem::h2g((*d).path.as_ptr().cast());
        (*out).d = d;
    }
    1
}

/// Port of C `ndl_covers` (src/dyld.c:6129): whether a segment of the image at `mh` holds `addr`; `readonly` says
/// whether `len` bytes there are never written.
///
/// # Safety
///
/// `mh` 0 or a mapped image; `readonly` null or writable.
pub(super) unsafe fn ndl_covers(mh: u64, addr: u64, len: u64, readonly: *mut i32) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let h = crate::mem::g2h(mh).cast::<u8>().cast_const();
        if mh == 0 || rd32(h) != crate::macho::MH_MAGIC_64 {
            return 0;
        }
        let slide = image_slide_d(mh) as u64;
        for (cmd, lc) in load_commands(h) {
            if cmd != LC_SEGMENT_64 {
                continue;
            }
            let (vmaddr, vmsize) = (rd64(lc.add(24)), rd64(lc.add(32)));
            let initprot = rd32(lc.add(60));
            let lo = vmaddr.wrapping_add(slide);
            if vmsize != 0 && !(vmaddr == 0 && initprot == 0) && addr >= lo && addr - lo < vmsize {
                if !readonly.is_null() {
                    *readonly = i32::from(initprot & 2 == 0 && len <= vmsize - (addr - lo));
                }
                return 1;
            }
        }
    }
    0
}

/// C `NdlSeg` (dyld.c:6163).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlSeg {
    pub lo: u64,
    pub size: u64,
    pub last_max: u64,
    pub index: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlSeg, lo) == 0);
    assert!(core::mem::offset_of!(NdlSeg, size) == 8);
    assert!(core::mem::offset_of!(NdlSeg, last_max) == 16);
    assert!(core::mem::offset_of!(NdlSeg, index) == 24);
    assert!(core::mem::size_of::<NdlSeg>() == 32);
    assert!(core::mem::align_of::<NdlSeg>() == 8);
};

impl Default for NdlSeg {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `struct (unnamed at /Users/maitr/AArchX/src/dyld.c:6170:8)` (dyld.c:6170).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct GNdlSegsT {
    pub v: *mut NdlSeg,
    pub n: i32,
    pub cap: i32,
    pub images: u32,
    pub main_mh: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(GNdlSegsT, v) == 0);
    assert!(core::mem::offset_of!(GNdlSegsT, n) == 8);
    assert!(core::mem::offset_of!(GNdlSegsT, cap) == 12);
    assert!(core::mem::offset_of!(GNdlSegsT, images) == 16);
    assert!(core::mem::offset_of!(GNdlSegsT, main_mh) == 24);
    assert!(core::mem::size_of::<GNdlSegsT>() == 32);
    assert!(core::mem::align_of::<GNdlSegsT>() == 8);
};

impl Default for GNdlSegsT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/dyld.c:6170:8) g_ndl_segs` (src/dyld.c:6176).
pub(super) static G_NDL_SEGS: crate::util::RacyCell<GNdlSegsT> =
    // SAFETY: all-zero bytes are a valid `GNdlSegsT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t g_ndl_segs_lock` (src/dyld.c:6177).
pub(super) static G_NDL_SEGS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `ndl_seg_cmp` (src/dyld.c:6168).
///
/// # Safety
///
/// Both point to an `NdlSeg`.
pub(super) unsafe fn ndl_seg_cmp(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: per the contract.
    let (x, y) = unsafe { ((*a.cast::<NdlSeg>()).lo, (*b.cast::<NdlSeg>()).lo) };
    x.cmp(&y) as i32
}

/// Port of C `ndl_segs_add` (src/dyld.c:6174).
///
/// # Safety
///
/// `G_NDL_SEGS_LOCK` held (the C function is static and only called so).
pub(super) fn ndl_segs_add(index: u32, mh: u64) -> i32 {
    // SAFETY: the callers hold the lock; `mh` is a published image.
    unsafe {
        let h = crate::mem::g2h(mh).cast::<u8>().cast_const();
        if mh == 0 || rd32(h) != crate::macho::MH_MAGIC_64 {
            return 1;
        }
        let slide = image_slide_d(mh) as u64;
        let segs = ndl_segs();
        for (cmd, lc) in load_commands(h) {
            if cmd != LC_SEGMENT_64 {
                continue;
            }
            let (vmaddr, vmsize) = (rd64(lc.add(24)), rd64(lc.add(32)));
            if vmsize == 0 || (vmaddr == 0 && rd32(lc.add(60)) == 0) {
                continue;
            }
            if segs.n == segs.cap {
                let cap = if segs.cap != 0 { segs.cap * 2 } else { 256 };
                let grown = libc::realloc(segs.v.cast(), cap as usize * size_of::<NdlSeg>()).cast::<NdlSeg>();
                if grown.is_null() {
                    return 0;
                }
                segs.v = grown;
                segs.cap = cap;
            }
            segs.v.add(segs.n as usize).write(NdlSeg {
                lo: vmaddr.wrapping_add(slide),
                size: vmsize,
                last_max: 0,
                index,
            });
            segs.n += 1;
        }
    }
    1
}

/// Port of C `ndl_segs_sync` (src/dyld.c:6205): images are only ever appended once published, so the index grows with
/// the image count.
pub(super) fn ndl_segs_sync(n: u32) -> i32 {
    // SAFETY: the callers hold the lock.
    unsafe {
        let segs = ndl_segs();
        let main_mh = MAIN_MH.load(Relaxed);
        if segs.main_mh != main_mh || n < segs.images {
            segs.n = 0;
            segs.images = 0;
            segs.main_mh = main_mh;
        }
        if segs.images == n {
            return 1;
        }
        let before = segs.n;
        let first = segs.images;
        for i in first..n {
            let mut im = ndl_image_none();
            if ndl_image(i, &raw mut im) != 0 && ndl_segs_add(i, im.mh) == 0 {
                ndl_segs().n = before;
                return 0;
            }
        }
        let segs = ndl_segs();
        if segs.n > 1 {
            libc::qsort(segs.v.cast(), segs.n as usize, size_of::<NdlSeg>(), Some(ndl_seg_order));
        }
        let mut m = 0;
        for j in 0..segs.n as usize {
            let s = &mut *segs.v.add(j);
            m = s.lo.saturating_add(s.size - 1).max(m);
            s.last_max = m;
        }
        segs.images = n;
    }
    1
}

/// Port of C `ndl_segs_find` (src/dyld.c:6234): the lowest image index with a segment holding `addr`, or `u32::MAX`.
pub(super) fn ndl_segs_find(addr: u64) -> u32 {
    // SAFETY: the callers hold the lock.
    let segs = unsafe { ndl_segs() };
    let list: &[NdlSeg] = if segs.n == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(segs.v, segs.n as usize) }
    };
    let lo = list.partition_point(|s| s.lo <= addr);
    let mut best = u32::MAX;
    for s in list[..lo].iter().rev() {
        if s.last_max < addr {
            break;
        }
        if addr - s.lo < s.size && s.index < best {
            best = s.index;
        }
    }
    best
}

/// Port of C `ndl_containing` (src/dyld.c:6251): the image holding `addr`.
///
/// # Safety
///
/// `out` writable, `index_out` null or writable.
pub(super) unsafe fn ndl_containing(addr: u64, out: *mut NdlImage, index_out: *mut u32) -> i32 {
    let n = dyld_image_count();
    let (indexed, mut hit) = {
        let _g = locked(&G_NDL_SEGS_LOCK);
        let indexed = ndl_segs_sync(n) != 0;
        (indexed, if indexed { ndl_segs_find(addr) } else { u32::MAX })
    };
    // SAFETY: per the contract.
    unsafe {
        let mut i = 0;
        while !indexed && hit == u32::MAX && i < n {
            if ndl_image(i, out) != 0 && ndl_covers((*out).mh, addr, 1, core::ptr::null_mut()) != 0 {
                hit = i;
            }
            i += 1;
        }
        if hit != u32::MAX && ndl_image(hit, out) != 0 {
            if !index_out.is_null() {
                *index_out = hit;
            }
            return 1;
        }
        out.write(ndl_image_none());
    }
    0
}

/// Port of C `ocerz_dyld_image_at` (src/dyld.c:6270).
///
/// # Safety
///
/// The out pointers null or writable.
pub unsafe fn dyld_image_at(index: u32, mh: *mut u64, slide: *mut u64, name: *mut u64) -> i32 {
    let mut im = ndl_image_none();
    // SAFETY: per the contract.
    unsafe {
        let ok = ndl_image(index, &raw mut im);
        if !mh.is_null() {
            *mh = im.mh;
        }
        if !slide.is_null() {
            *slide = im.slide as u64;
        }
        if !name.is_null() {
            *name = im.name;
        }
        ok
    }
}

/// Port of C `ocerz_dyld_unwind_sections` (src/dyld.c:6283): the guest's `_dyld_find_unwind_sections`.
pub fn dyld_unwind_sections(addr: u64, sections: u64) -> i32 {
    if sections == 0 {
        return 0;
    }
    let mut result = [0u64; 5];
    let store = |result: &[u64; 5]| {
        // SAFETY: the guest's structure.
        unsafe { core::ptr::copy_nonoverlapping(result.as_ptr(), crate::mem::g2h(sections).cast::<u64>(), 5) };
    };
    let mut im = ndl_image_none();
    // SAFETY: `im` is a local; the image's load commands are mapped.
    unsafe {
        if ndl_containing(addr, &raw mut im, core::ptr::null_mut()) == 0 || (!im.d.is_null() && (*im.d).is_virtual != 0)
        {
            store(&result);
            return 0;
        }
        result[0] = im.mh;
        for (lc, seg) in segments(crate::mem::g2h(im.mh).cast()) {
            let count = (seg.cmdsize as usize - size_of::<SegmentCommand64>()) / 80;
            for j in 0..(seg.nsects as usize).min(count) {
                let sec = lc.add(72 + j * 80);
                let name = core::slice::from_raw_parts(sec, 16);
                let segname = core::slice::from_raw_parts(sec.add(16), 16);
                if !segname.starts_with(b"__TEXT\0") {
                    continue;
                }
                let slot = if name.starts_with(b"__eh_frame") {
                    1
                } else if name.starts_with(b"__unwind_info") {
                    3
                } else {
                    continue;
                };
                let size = rd64(sec.add(40));
                if size != 0 {
                    result[slot] = rd64(sec.add(32)).wrapping_add(im.slide as u64);
                    result[slot + 1] = size;
                }
            }
        }
    }
    store(&result);
    1
}

/// Port of C `ocerz_dyld_image_containing` (src/dyld.c:6328).
///
/// # Safety
///
/// The out pointers null or writable.
pub unsafe fn dyld_image_containing(addr: u64, mh: *mut u64, name: *mut u64) -> i32 {
    let mut im = ndl_image_none();
    // SAFETY: per the contract.
    unsafe {
        let ok = ndl_containing(addr, &raw mut im, core::ptr::null_mut());
        if !mh.is_null() {
            *mh = im.mh;
        }
        if !name.is_null() {
            *name = im.name;
        }
        ok
    }
}

/// Port of C `ocerz_dyld_image_slide` (src/dyld.c:6339).
///
/// # Safety
///
/// `slide` writable.
pub unsafe fn dyld_image_slide(mh: u64, slide: *mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        for i in 0..dyld_image_count() {
            let mut im = ndl_image_none();
            if ndl_image(i, &raw mut im) != 0 && im.mh == mh {
                *slide = im.slide as u64;
                return 1;
            }
        }
        *slide = 0;
    }
    0
}

/// Port of C `ndl_dimg_for_mh` (src/dyld.c:6353).
///
/// # Safety
///
/// None; published images are live.
pub(super) unsafe fn ndl_dimg_for_mh(mh: u64) -> *mut DynImage {
    let none = core::ptr::null_mut();
    if mh == 0 {
        return none;
    }
    if mh == MAIN_MH.load(Relaxed) {
        return if G_MAIN_DIMG_VALID.load(Relaxed) != 0 {
            G_MAIN_DIMG.get()
        } else {
            none
        };
    }
    // SAFETY: published images are live.
    published().find(|&d| unsafe { (*d).load_base } == mh).unwrap_or(none)
}

/// Port of C `ndl_stub_only` (src/dyld.c:6373).
///
/// A name a synthesized library can only stub is not there as far as dlsym is concerned: a program that looks up an
/// optional function by name takes its own fallback when dlsym answers NULL, where calling the stub ends the process.
/// msync in Wine looks up mach_msg2_trap that way, and MacNdCheese's winemac.so IOAVServiceCreateWithService.  Binding
/// at load time is unchanged, so a program that links a stubbed name still loads and stops only if it calls it.
///
/// # Safety
///
/// `d` live, `usym` a C string.
pub(super) unsafe fn ndl_stub_only(d: *const DynImage, usym: *const c_char) -> i32 {
    // SAFETY: per the contract.
    unsafe { cacheguest_native_stub(d, usym) }
}

/// Port of C `ndl_lookup_in` (src/dyld.c:6382): `usym` in one image, its exports then its symbol table.
///
/// # Safety
///
/// `d` live, `usym` a C string, `found` writable.
pub(super) unsafe fn ndl_lookup_in(d: *mut DynImage, usym: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let v = image_self_resolve_ex(d, usym, found);
        if *found != 0 {
            if ndl_stub_only(d, usym) != 0 {
                *found = 0;
                return 0;
            }
            return v;
        }
        let v = image_symtab_resolve(d, usym);
        *found = i32::from(v != 0);
        v
    }
}

/// Port of C `ndl_dep_of` (src/dyld.c:6396): the published image a load command of `img` names.
///
/// # Safety
///
/// `img` live, `name` a C string.
pub(super) unsafe fn ndl_dep_of(img: *mut DynImage, name: *const c_char, pub_: i32) -> *mut DynImage {
    // SAFETY: per the contract.
    unsafe {
        let n = cstr_bytes(name);
        let mut ex = [0 as c_char; 1024];
        let alt = (n.first() == Some(&b'@') && expand_at_prefix(img, name, ex.as_mut_ptr(), ex.len()) != 0)
            .then(|| cbuf(&ex));
        for i in 0..pub_.max(0) as usize {
            let d = G_DIMGS.get().cast::<DynImage>().add(i);
            let (install, path) = (cbuf(&(*d).install_name), cbuf(&(*d).path));
            if install == n || cbuf(&(*d).id_name) == n || path == n || alt.is_some_and(|a| path == a || install == a) {
                return d;
            }
        }
    }
    core::ptr::null_mut()
}

/// Port of C `ndl_closure` (src/dyld.c:6413): `root` and what it links, breadth first.
///
/// # Safety
///
/// `root` live; `queue` holds 2049 entries.
pub(super) unsafe fn ndl_closure(root: *mut DynImage, queue: *mut *mut DynImage) -> i32 {
    let pub_ = ndl_pub();
    // SAFETY: per the contract.
    unsafe {
        *queue = root;
        let mut qn = 1;
        let mut qi = 0;
        while qi < qn {
            let d = *queue.add(qi);
            qi += 1;
            for (cmd, lc) in load_commands((*d).slice) {
                let noff = rd32(lc.add(8));
                if !matches!(cmd, 0x0c | 0x8000_0018 | 0x8000_001f | 0x8000_0023) || noff >= rd32(lc.add(4)) {
                    continue;
                }
                let dep = ndl_dep_of(d, lc.add(noff as usize).cast(), pub_);
                let seen = dep.is_null() || (0..qn).any(|k| *queue.add(k) == dep);
                if !seen && qn < (*G_DIMGS.get()).len() + 1 {
                    *queue.add(qn) = dep;
                    qn += 1;
                }
            }
        }
        qn as i32
    }
}

/// C `NdlDeps` (dyld.c:6454).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlDeps {
    pub gen_: u64,
    pub n: i32,
    pub v: *mut *mut DynImage,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlDeps, gen_) == 0);
    assert!(core::mem::offset_of!(NdlDeps, n) == 8);
    assert!(core::mem::offset_of!(NdlDeps, v) == 16);
    assert!(core::mem::size_of::<NdlDeps>() == 24);
    assert!(core::mem::align_of::<NdlDeps>() == 8);
};

impl Default for NdlDeps {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static NdlDeps[2048] g_ndl_deps` (src/dyld.c:6460).
pub(super) static G_NDL_DEPS: crate::util::RacyCell<[NdlDeps; 2048]> =
    // SAFETY: all-zero bytes are a valid `[NdlDeps; 2048]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t g_ndl_deps_lock` (src/dyld.c:6461).
pub(super) static G_NDL_DEPS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `ndl_search_deps` (src/dyld.c:6452).
///
/// A handle's dependency closure, in the order dlsym searches it, is kept for the image list's state it was walked in:
/// naming each dependency compares it with every loaded image, which a dlsym that misses its root would otherwise do
/// again for every name.
///
/// # Safety
///
/// `root` live, `usym` a C string, `found` writable.
pub(super) unsafe fn ndl_search_deps(root: *mut DynImage, usym: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let v = ndl_lookup_in(root, usym, found);
        if *found != 0 {
            return v;
        }
        let max = (*G_DIMGS.get()).len();
        let mut queue = vec![core::ptr::null_mut::<DynImage>(); max + 1];
        let q = queue.as_mut_ptr();
        let idx = root.offset_from(G_DIMGS.get().cast::<DynImage>());
        let qn;
        if idx < 0 || idx as usize >= max {
            qn = ndl_closure(root, q);
        } else {
            let _g = locked(&G_NDL_DEPS_LOCK);
            let c = &mut (*G_NDL_DEPS.get())[idx as usize];
            let gen_ = dimg_gen();
            if !c.v.is_null() && c.gen_ == gen_ {
                qn = c.n;
                core::ptr::copy_nonoverlapping(c.v, q, qn as usize);
            } else {
                qn = ndl_closure(root, q);
                let keep = libc::realloc(c.v.cast(), qn as usize * size_of::<*mut DynImage>()).cast::<*mut DynImage>();
                if !keep.is_null() {
                    core::ptr::copy_nonoverlapping(q, keep, qn as usize);
                    c.v = keep;
                    c.n = qn;
                    c.gen_ = gen_;
                }
            }
        }
        for &d in &queue[1..qn as usize] {
            let v = ndl_lookup_in(d, usym, found);
            if *found != 0 {
                return v;
            }
        }
        *found = 0;
    }
    0
}

/// C `NDL_MEMO_SLOTS` (src/dyld.c:6506).
pub(super) const NDL_MEMO_SLOTS: u64 = 1u64 << 14u64;

/// C `NdlMemo` (dyld.c:6507).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlMemo {
    pub handle: u64,
    pub gen_: u64,
    pub name: *mut c_char,
    pub val: u64,
    pub found: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlMemo, handle) == 0);
    assert!(core::mem::offset_of!(NdlMemo, gen_) == 8);
    assert!(core::mem::offset_of!(NdlMemo, name) == 16);
    assert!(core::mem::offset_of!(NdlMemo, val) == 24);
    assert!(core::mem::offset_of!(NdlMemo, found) == 32);
    assert!(core::mem::size_of::<NdlMemo>() == 40);
    assert!(core::mem::align_of::<NdlMemo>() == 8);
};

impl Default for NdlMemo {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static NdlMemo[16384] g_ndl_memo` (src/dyld.c:6515).
pub(super) static G_NDL_MEMO: crate::util::RacyCell<[NdlMemo; 16384]> =
    // SAFETY: all-zero bytes are a valid `[NdlMemo; 16384]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t g_ndl_memo_lock` (src/dyld.c:6516).
pub(super) static G_NDL_MEMO_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `ndl_memo_hash` (src/dyld.c:6501).
///
/// # Safety
///
/// `s` a C string.
pub(super) unsafe fn ndl_memo_hash(handle: u64, s: *const c_char) -> u32 {
    let seed = 2_166_136_261u32 ^ (handle >> 12) as u32 ^ (handle >> 32) as u32 ^ handle as u32;
    // SAFETY: per the contract.
    let h = unsafe { cstr_bytes(s) }
        .iter()
        .fold(seed, |h, &c| (h ^ u32::from(c)).wrapping_mul(16_777_619));
    h & (NDL_MEMO_SLOTS as u32 - 1)
}

/// Port of C `ndl_memo_get` (src/dyld.c:6509).
///
/// dlsym's answer for a handle and name is kept for the image list's state it was found in (dimg_gen), not found
/// included: each lookup through a disk image's handle or RTLD_DEFAULT otherwise searches image after image again, and
/// Wine looks its OpenGL entry points up by name.  RTLD_NEXT and RTLD_SELF depend on the caller and are not kept.
///
/// # Safety
///
/// `usym` a C string, the out pointers writable.
pub(super) unsafe fn ndl_memo_get(handle: u64, usym: *const c_char, gen_: u64, v: *mut u64, found: *mut i32) -> i32 {
    // SAFETY: per the contract; the table is changed under its lock.
    unsafe {
        let mut i = ndl_memo_hash(handle, usym) as usize;
        let _g = locked(&G_NDL_MEMO_LOCK);
        let memo = &*G_NDL_MEMO.get();
        for _ in 0..16 {
            let m = &memo[i];
            if m.name.is_null() {
                break;
            }
            if m.handle == handle && libc::strcmp(m.name, usym) == 0 {
                if m.gen_ != gen_ {
                    return 0;
                }
                *v = m.val;
                *found = m.found;
                return 1;
            }
            i = (i + 1) & (NDL_MEMO_SLOTS as usize - 1);
        }
    }
    0
}

/// Port of C `ndl_memo_put` (src/dyld.c:6529).
///
/// # Safety
///
/// `usym` a C string.
pub(super) unsafe fn ndl_memo_put(handle: u64, usym: *const c_char, gen_: u64, v: u64, found: i32) {
    if gen_ != dimg_gen() {
        return;
    }
    // SAFETY: per the contract; the table is changed under its lock.
    unsafe {
        let mut i = ndl_memo_hash(handle, usym) as usize;
        let _g = locked(&G_NDL_MEMO_LOCK);
        let memo = &mut *G_NDL_MEMO.get();
        for _ in 0..16 {
            let m = &mut memo[i];
            let same = !m.name.is_null() && m.handle == handle && libc::strcmp(m.name, usym) == 0;
            if !m.name.is_null() && !same && m.gen_ == gen_ {
                i = (i + 1) & (NDL_MEMO_SLOTS as usize - 1);
                continue;
            }
            if !same {
                let name = libc::strdup(usym);
                if name.is_null() {
                    break;
                }
                libc::free(m.name.cast());
                m.name = name;
                m.handle = handle;
            }
            m.gen_ = gen_;
            m.val = v;
            m.found = found;
            break;
        }
    }
}

/// Port of C `ndl_search_from` (src/dyld.c:6556): `usym` in the images from `start` on, skipping others' local ones.
///
/// # Safety
///
/// `usym` a C string, `found` writable.
pub(super) unsafe fn ndl_search_from(start: u32, own: u32, usym: *const c_char, found: *mut i32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        for i in start..dyld_image_count() {
            let mut im = ndl_image_none();
            if ndl_image(i, &raw mut im) == 0 || im.d.is_null() || ((*im.d).local != 0 && i != own) {
                continue;
            }
            let v = ndl_lookup_in(im.d, usym, found);
            if *found != 0 {
                return v;
            }
        }
        *found = 0;
    }
    0
}

/// Port of C `ocerz_dyld_native_image_export` (src/dyld.c:6571).
///
/// # Safety
///
/// Both C strings.
pub unsafe fn dyld_native_image_export(install_name: *const c_char, usym: *const c_char) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let d = dimg_find_by_install_name(install_name);
        let mut found = 0;
        let v = if d.is_null() {
            0
        } else {
            ndl_lookup_in(d, usym, &raw mut found)
        };
        if found != 0 { v } else { 0 }
    }
}

/// Port of C `ndl_handle_text` (src/dyld.c:6579).
///
/// # Safety
///
/// `out` writable for `n` bytes.
pub(super) unsafe fn ndl_handle_text(handle: u64, out: *mut c_char, n: usize) {
    // SAFETY: per the contract.
    unsafe { put_path(out, n, &[handle_text(handle).as_bytes()]) };
}

/// Port of C `ocerz_dyld_native_dlsym` (src/dyld.c:6597): OCERZ_DLOPENLOG also names each dlsym and its answer: what a
/// game looks up at run time.
///
/// # Safety
///
/// `name` null or a C string.
pub unsafe fn dyld_native_dlsym(handle: u64, name: *const c_char, caller: u64) -> u64 {
    // SAFETY: per the contract.
    let v = unsafe { native_dlsym_inner(handle, name, caller) };
    if cached!(bool, getenv(c"OCERZ_DLOPENLOG").is_some()) {
        let shown = if name.is_null() {
            "(null)".into()
        } else {
            // SAFETY: per the contract.
            String::from_utf8_lossy(unsafe { cstr_bytes(name) }).into_owned()
        };
        diag!("ocerz: DLSYM {} \"{shown}\" -> {}\n", Hx(handle), Hx(v));
    }
    v
}

/// Port of C `native_dlsym_inner` (src/dyld.c:6607).
///
/// # Safety
///
/// As [`dyld_native_dlsym`].
pub(super) unsafe fn native_dlsym_inner(handle: u64, name: *const c_char, caller: u64) -> u64 {
    let sh = handle as i64;
    ndl_err_clear();
    let htext = handle_text(handle);
    // SAFETY: per the contract.
    unsafe {
        let bytes = if name.is_null() {
            &b"(null)"[..]
        } else {
            cstr_bytes(name)
        };
        let shown = String::from_utf8_lossy(bytes).into_owned();
        let not_found = || ndl_err_bytes(format!("dlsym({htext}, {shown}): symbol not found").as_bytes());
        if name.is_null() || bytes.len() + 1 >= 1024 {
            not_found();
            return 0;
        }
        let mut buf = [0 as c_char; 1024];
        put_path(buf.as_mut_ptr(), buf.len(), &[b"_", bytes]);
        let usym = buf.as_ptr();
        let mut found = 0;
        let f = &raw mut found;
        let mut v = 0;
        let mut memo = sh != NDL_NEXT && sh != NDL_SELF;
        let gen_ = dimg_gen();
        if memo && ndl_memo_get(handle, usym, gen_, &raw mut v, f) != 0 {
            memo = false;
        } else if sh == NDL_DEFAULT {
            v = ndl_search_from(0, u32::MAX, usym, f);
            // RTLD_DEFAULT reaches frameworks the program never linked, because AppKit and the rest loaded them already
            // (Unity 2018 finds MTLCopyAllDevices so).  Such a library's virtual image is loaded on demand, as for an
            // import no linked library exports.
            if *f == 0 {
                v = ondemand_locked(usym, f);
            }
        } else if sh == NDL_MAIN_ONLY {
            if G_MAIN_DIMG_VALID.load(Relaxed) != 0 {
                v = ndl_lookup_in(G_MAIN_DIMG.get(), usym, f);
            }
        } else if sh == NDL_NEXT || sh == NDL_SELF {
            let mut im = ndl_image_none();
            let (mut ci, mut start, mut own) = (0, 0, u32::MAX);
            if ndl_containing(caller, &raw mut im, &raw mut ci) != 0 {
                start = if sh == NDL_NEXT { ci + 1 } else { ci };
                own = if sh == NDL_SELF { ci } else { u32::MAX };
            }
            v = ndl_search_from(start, own, usym, f);
        } else {
            let d = ndl_dimg_for_mh(handle & !1);
            if d.is_null() {
                ndl_err_bytes(format!("dlsym({htext}, {shown}): invalid handle").as_bytes());
                return 0;
            }
            v = if handle & 1 != 0 {
                ndl_lookup_in(d, usym, f)
            } else {
                ndl_search_deps(d, usym, f)
            };
            // A virtual system library records no dependents, yet a real one's handle also reaches the libraries it
            // depends on (dlsym(3)), all of them system libraries, so those are searched, loaded or not (Rewired asks
            // CoreText for CoreFoundation's CFStringGetTypeID).
            let has_db = |d: *const DynImage| !crate::apidb::apidb_library((*d).install_name.as_ptr()).is_null();
            if *f == 0 && handle & 1 == 0 && native() && has_db(d) {
                for other in published() {
                    if *f != 0 {
                        break;
                    }
                    if other != d && has_db(other) {
                        v = ndl_lookup_in(other, usym, f);
                    }
                }
                if *f == 0 {
                    v = ondemand_locked(usym, f);
                }
            }
        }
        if memo {
            ndl_memo_put(handle, usym, gen_, v, found);
        }
        if found == 0 {
            not_found();
            return 0;
        }
        v
    }
}

/// Port of C `ocerz_dyld_native_dlclose` (src/dyld.c:6686).
pub fn dyld_native_dlclose(handle: u64) -> i32 {
    ndl_err_clear();
    let sh = handle as i64;
    // SAFETY: published images are live.
    if sh == NDL_DEFAULT || sh == NDL_MAIN_ONLY || unsafe { !ndl_dimg_for_mh(handle & !1).is_null() } {
        return 0;
    }
    ndl_err_bytes(format!("dlclose({}): invalid handle", Hx(handle)).as_bytes());
    -1
}

/// C `NdlSym` (dyld.c:6705).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlSym {
    pub addr: u64,
    pub name: *mut c_char,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlSym, addr) == 0);
    assert!(core::mem::offset_of!(NdlSym, name) == 8);
    assert!(core::mem::size_of::<NdlSym>() == 16);
    assert!(core::mem::align_of::<NdlSym>() == 8);
};

impl Default for NdlSym {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `NdlSyms` (dyld.c:6710).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlSyms {
    pub v: *mut NdlSym,
    pub n: i32,
    pub cap: i32,
    pub lo: u64,
    pub hi: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlSyms, v) == 0);
    assert!(core::mem::offset_of!(NdlSyms, n) == 8);
    assert!(core::mem::offset_of!(NdlSyms, cap) == 12);
    assert!(core::mem::offset_of!(NdlSyms, lo) == 16);
    assert!(core::mem::offset_of!(NdlSyms, hi) == 24);
    assert!(core::mem::size_of::<NdlSyms>() == 32);
    assert!(core::mem::align_of::<NdlSyms>() == 8);
};

impl Default for NdlSyms {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static _Atomic(NdlSyms *)[2048] g_ndl_syms` (src/dyld.c:6718).
pub(super) static G_NDL_SYMS: crate::util::RacyCell<[/* _Atomic NdlSyms * */ AtomicU64; 2048]> =
    // SAFETY: all-zero bytes are a valid `[/* _Atomic NdlSyms * */ AtomicU64; 2048]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t g_ndl_syms_lock` (src/dyld.c:6719).
pub(super) static G_NDL_SYMS_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `ndl_syms_add` (src/dyld.c:6708): collects the exports inside the image for [`ndl_trie_nearest`].
///
/// # Safety
///
/// `ctx` the image's `NdlSyms`, `name` a C string.
pub(super) unsafe extern "C" fn ndl_syms_add(ctx: *mut c_void, name: *const c_char, value: u64, flags: u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let s = &mut *ctx.cast::<NdlSyms>();
        if flags & 0x08 != 0 || flags & 0x03 == 0x02 || value < s.lo || value >= s.hi {
            return 0;
        }
        if s.n == s.cap {
            let cap = if s.cap != 0 { s.cap * 2 } else { 256 };
            let grown = libc::realloc(s.v.cast(), cap as usize * size_of::<NdlSym>()).cast::<NdlSym>();
            if grown.is_null() {
                return 1;
            }
            s.v = grown;
            s.cap = cap;
        }
        let copy = libc::strdup(name);
        if copy.is_null() {
            return 1;
        }
        s.v.add(s.n as usize).write(NdlSym {
            addr: value,
            name: copy,
        });
        s.n += 1;
    }
    0
}

/// Port of C `ndl_sym_cmp` (src/dyld.c:6731).
///
/// # Safety
///
/// Both point to an `NdlSym`.
pub(super) unsafe fn ndl_sym_cmp(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: per the contract.
    let (x, y) = unsafe { ((*a.cast::<NdlSym>()).addr, (*b.cast::<NdlSym>()).addr) };
    x.cmp(&y) as i32
}

/// Port of C `ndl_syms_of` (src/dyld.c:6737): the image's exports sorted by address, built once.
///
/// # Safety
///
/// `d` live.
pub(super) unsafe fn ndl_syms_of(d: *mut DynImage) -> *mut NdlSyms {
    let none = core::ptr::null_mut();
    // SAFETY: per the contract; the table is published with a release store.
    unsafe {
        let idx = d.offset_from(G_DIMGS.get().cast::<DynImage>());
        if idx < 0 || idx as usize >= (*G_DIMGS.get()).len() {
            return none;
        }
        let slot = &(*G_NDL_SYMS.get())[idx as usize];
        let s = slot.load(Acquire) as *mut NdlSyms;
        if !s.is_null() {
            return s;
        }
        let _g = locked(&G_NDL_SYMS_LOCK);
        let mut s = slot.load(Relaxed) as *mut NdlSyms;
        if s.is_null() {
            s = libc::calloc(1, size_of::<NdlSyms>()).cast();
            if !s.is_null() {
                (*s).lo = (*d).map_base;
                (*s).hi = (*d).map_base + (*d).map_size;
                dyld_trie_each((*d).slice, (*d).load_base, Some(ndl_syms_add), s.cast());
                if (*s).n > 1 {
                    libc::qsort((*s).v.cast(), (*s).n as usize, size_of::<NdlSym>(), Some(ndl_sym_order));
                }
                slot.store(s as u64, Release);
            }
        }
        s
    }
}

/// Port of C `ndl_trie_nearest` (src/dyld.c:6764): the export nearest below `addr`.
///
/// # Safety
///
/// `d` live, the out pointers writable.
pub(super) unsafe fn ndl_trie_nearest(d: *mut DynImage, addr: u64, sname: *mut u64, saddr: *mut u64) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let s = ndl_syms_of(d);
        if s.is_null() || (*s).n == 0 {
            return 0;
        }
        let list = core::slice::from_raw_parts((*s).v, (*s).n as usize);
        let Some(at) = list.partition_point(|x| x.addr <= addr).checked_sub(1) else {
            return 0;
        };
        let nm = list[at].name;
        *sname = crate::mem::h2g(if *nm as u8 == b'_' { nm.add(1) } else { nm }.cast());
        *saddr = list[at].addr;
    }
    1
}

/// C `NdlNearSym` (dyld.c:6793).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlNearSym {
    pub addr: u64,
    pub strx: u32,
    pub order: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlNearSym, addr) == 0);
    assert!(core::mem::offset_of!(NdlNearSym, strx) == 8);
    assert!(core::mem::offset_of!(NdlNearSym, order) == 12);
    assert!(core::mem::size_of::<NdlNearSym>() == 16);
    assert!(core::mem::align_of::<NdlNearSym>() == 8);
};

impl Default for NdlNearSym {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `NdlNear` (dyld.c:6801).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlNear {
    pub v: *mut NdlNearSym,
    pub n: u32,
    pub strtab: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlNear, v) == 0);
    assert!(core::mem::offset_of!(NdlNear, n) == 8);
    assert!(core::mem::offset_of!(NdlNear, strtab) == 16);
    assert!(core::mem::size_of::<NdlNear>() == 24);
    assert!(core::mem::align_of::<NdlNear>() == 8);
};

impl Default for NdlNear {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static _Atomic(NdlNear *)[2049] g_ndl_near` (src/dyld.c:6807).
pub(super) static G_NDL_NEAR: crate::util::RacyCell<[/* _Atomic NdlNear * */ AtomicU64; 2049]> =
    // SAFETY: all-zero bytes are a valid `[/* _Atomic NdlNear * */ AtomicU64; 2049]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_mutex_t g_ndl_near_lock` (src/dyld.c:6808).
pub(super) static G_NDL_NEAR_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    crate::util::RacyCell::new(libc::PTHREAD_MUTEX_INITIALIZER);

/// Port of C `ndl_near_cmp` (src/dyld.c:6806).
///
/// # Safety
///
/// Both point to an `NdlNearSym`.
pub(super) unsafe fn ndl_near_cmp(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: per the contract.
    let (x, y) = unsafe { (&*a.cast::<NdlNearSym>(), &*b.cast::<NdlNearSym>()) };
    (x.addr, x.order).cmp(&(y.addr, y.order)) as i32
}

/// Port of C `ndl_near_build` (src/dyld.c:6814): an image's defined N_SECT nlist entries sorted by address, one per
/// address (the first in symtab order, as the linear scan picked); n == 0 when the image has no usable LC_SYMTAB.
///
/// # Safety
///
/// `mh` a mapped image.
pub(super) unsafe fn ndl_near_build(mh: u64, slide: i64) -> *mut NdlNear {
    // SAFETY: per the contract; the symbol table is checked to lie in __LINKEDIT.
    unsafe {
        let s = libc::calloc(1, size_of::<NdlNear>()).cast::<NdlNear>();
        if s.is_null() {
            return s;
        }
        let h = crate::mem::g2h(mh).cast::<u8>().cast_const();
        let (mut symoff, mut nsyms, mut stroff, mut strsize) = (0u64, 0u32, 0u64, 0u64);
        let mut linkedit = None;
        for (cmd, lc) in load_commands(h) {
            if cmd == crate::macho::LC_SYMTAB {
                symoff = rd32(lc.add(8)).into();
                nsyms = rd32(lc.add(12));
                stroff = rd32(lc.add(16)).into();
                strsize = rd32(lc.add(20)).into();
            } else if cmd == LC_SEGMENT_64 && core::slice::from_raw_parts(lc.add(8), 16).starts_with(b"__LINKEDIT\0") {
                linkedit = Some((rd64(lc.add(24)), rd64(lc.add(40)), rd64(lc.add(48))));
            }
        }
        let Some((le_vmaddr, le_fileoff, le_filesize)) = linkedit else {
            return s;
        };
        if nsyms == 0
            || symoff < le_fileoff
            || stroff < le_fileoff
            || symoff + u64::from(nsyms) * 16 > le_fileoff + le_filesize
            || stroff + strsize > le_fileoff + le_filesize
        {
            return s;
        }
        let le = le_vmaddr.wrapping_add(slide as u64);
        let symtab = le + (symoff - le_fileoff);
        (*s).strtab = le + (stroff - le_fileoff);
        (*s).v = libc::malloc(nsyms as usize * size_of::<NdlNearSym>()).cast();
        if (*s).v.is_null() {
            libc::free(s.cast());
            return core::ptr::null_mut();
        }
        for i in 0..nsyms {
            let e = crate::mem::g2h(symtab + u64::from(i) * 16).cast::<u8>();
            let strx = rd32(e);
            let kind = *e.add(4);
            if kind & 0xe0 != 0 || kind & 0x0e != 0x0e || strx == 0 || u64::from(strx) >= strsize {
                continue;
            }
            (*s).v.add((*s).n as usize).write(NdlNearSym {
                addr: rd64(e.add(8)).wrapping_add(slide as u64),
                strx,
                order: i,
            });
            (*s).n += 1;
        }
        let list = core::slice::from_raw_parts_mut((*s).v, (*s).n as usize);
        list.sort_by_key(|x| (x.addr, x.order));
        let mut kept = 0;
        for i in 0..list.len() {
            if kept == 0 || list[i].addr != list[kept - 1].addr {
                list[kept] = list[i];
                kept += 1;
            }
        }
        (*s).n = kept as u32;
        s
    }
}

/// Port of C `ndl_symtab_nearest` (src/dyld.c:6866): the symbol nearest below `addr` in the image at `index`.
///
/// # Safety
///
/// `mh` a mapped image, the out pointers writable.
pub(super) unsafe fn ndl_symtab_nearest(
    index: u32,
    mh: u64,
    slide: i64,
    addr: u64,
    sname: *mut u64,
    saddr: *mut u64,
) -> i32 {
    // SAFETY: per the contract; each table is published with a release store.
    unsafe {
        let slot = &(*G_NDL_NEAR.get())[index as usize];
        let mut s = slot.load(Acquire) as *mut NdlNear;
        if s.is_null() {
            let _g = locked(&G_NDL_NEAR_LOCK);
            s = slot.load(Relaxed) as *mut NdlNear;
            if s.is_null() {
                s = ndl_near_build(mh, slide);
                if !s.is_null() {
                    slot.store(s as u64, Release);
                }
            }
        }
        if s.is_null() || (*s).n == 0 {
            return 0;
        }
        let list = core::slice::from_raw_parts((*s).v, (*s).n as usize);
        let Some(at) = list.partition_point(|x| x.addr <= addr).checked_sub(1) else {
            return 0;
        };
        let mut namep = (*s).strtab + u64::from(list[at].strx);
        if *crate::mem::g2h(namep).cast::<u8>() == b'_' {
            namep += 1;
        }
        *sname = namep;
        *saddr = list[at].addr;
    }
    1
}

/// Port of C `ndl_host_dladdr` (src/dyld.c:6893): dladdr of an address in the host's own images.
pub(super) fn ndl_host_dladdr(addr: u64, info: u64) -> i32 {
    let h = crate::mem::g2h(addr);
    // SAFETY: dladdr only looks the address up; `di` is a local.
    unsafe {
        let mut di: libc::Dl_info = core::mem::zeroed();
        if crate::mem::host_in_guest_reservation(h) != 0 || libc::dladdr(h, &raw mut di) == 0 {
            return 0;
        }
        let at = |p: *const c_void| if p.is_null() { 0 } else { crate::mem::h2g(p) };
        store_dl_info(
            info,
            [
                at(di.dli_fname.cast()),
                at(di.dli_fbase),
                at(di.dli_sname.cast()),
                at(di.dli_saddr),
            ],
        );
    }
    1
}

/// Port of C `ocerz_dyld_native_dladdr` (src/dyld.c:6905).
pub fn dyld_native_dladdr(addr: u64, info: u64) -> i32 {
    if info == 0 {
        return 0;
    }
    let mut im = ndl_image_none();
    let mut index = 0;
    // SAFETY: locals; the image found is mapped.
    unsafe {
        if ndl_containing(addr, &raw mut im, &raw mut index) == 0 {
            return ndl_host_dladdr(addr, info);
        }
        let (mut sname, mut saddr) = (0, 0);
        if ndl_symtab_nearest(index, im.mh, im.slide, addr, &raw mut sname, &raw mut saddr) == 0
            && !im.d.is_null()
            && im.d != G_MAIN_DIMG.get()
        {
            ndl_trie_nearest(im.d, addr, &raw mut sname, &raw mut saddr);
        }
        store_dl_info(info, [im.name, im.mh, sname, saddr]);
    }
    1
}

/// C `NDL_NONE` (src/dyld.c).
pub(super) const NDL_NONE: i64 = 0;

/// C `NDL_MAIN` (src/dyld.c).
pub(super) const NDL_MAIN: i64 = 1;

/// C `NDL_LOADED` (src/dyld.c).
pub(super) const NDL_LOADED: i64 = 2;

/// C `NDL_VIRTUAL` (src/dyld.c).
pub(super) const NDL_VIRTUAL: i64 = 3;

/// C `NDL_FILE` (src/dyld.c).
pub(super) const NDL_FILE: i64 = 4;

/// C `NDL_NATIVE_ONLY` (src/dyld.c).
pub(super) const NDL_NATIVE_ONLY: i64 = 5;

/// C `NDL_BAD_FILE` (src/dyld.c).
pub(super) const NDL_BAD_FILE: i64 = 6;

/// C `NdlTarget` (dyld.c:6947).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlTarget {
    pub kind: u64,
    pub img: *mut DynImage,
    pub buf: *mut u8,
    pub len: usize,
    pub path: [c_char; 1024],
    pub why: [c_char; 1152],
    pub tried: [c_char; 1536],
    pub tried_len: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlTarget, kind) == 0);
    assert!(core::mem::offset_of!(NdlTarget, img) == 8);
    assert!(core::mem::offset_of!(NdlTarget, buf) == 16);
    assert!(core::mem::offset_of!(NdlTarget, len) == 24);
    assert!(core::mem::offset_of!(NdlTarget, path) == 32);
    assert!(core::mem::offset_of!(NdlTarget, why) == 1056);
    assert!(core::mem::offset_of!(NdlTarget, tried) == 2208);
    assert!(core::mem::offset_of!(NdlTarget, tried_len) == 3744);
    assert!(core::mem::size_of::<NdlTarget>() == 3752);
    assert!(core::mem::align_of::<NdlTarget>() == 8);
};

impl Default for NdlTarget {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `ndl_tried` (src/dyld.c:6958).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_tried(t: *mut NdlTarget, cand: *const c_char) {
    todo!("port ndl_tried")
}

/// Port of C `ndl_is_main_path` (src/dyld.c:6966).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_is_main_path(p: *const c_char) -> i32 {
    todo!("port ndl_is_main_path")
}

/// Port of C `ndl_known` (src/dyld.c:6973).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_known(p: *const c_char, t: *mut NdlTarget) -> i32 {
    todo!("port ndl_known")
}

/// Port of C `ndl_try` (src/dyld.c:6995).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_try(cand: *const c_char, t: *mut NdlTarget) -> i32 {
    todo!("port ndl_try")
}

/// Port of C `ndl_try_dirs` (src/dyld.c:7066).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_try_dirs(list: *const c_char, leaf: *const c_char, t: *mut NdlTarget) -> i32 {
    todo!("port ndl_try_dirs")
}

/// Port of C `ndl_rpaths` (src/dyld.c:7082).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_rpaths(caller: *mut DynImage) -> *mut RpathList {
    todo!("port ndl_rpaths")
}

/// Port of C `ndl_resolve` (src/dyld.c:7100).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_resolve(p: *const c_char, caller: *mut DynImage, t: *mut NdlTarget) -> i32 {
    todo!("port ndl_resolve")
}

/// Port of C `rpaths_append` (src/dyld.c:7140).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn rpaths_append(dst: *mut RpathList, src: *const RpathList) {
    todo!("port rpaths_append")
}

/// Port of C `ndl_load_file` (src/dyld.c:7146).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_load_file(t: *mut NdlTarget, chain: *const RpathList) -> *mut DynImage {
    todo!("port ndl_load_file")
}

/// Port of C `ndl_rollback` (src/dyld.c:7193).
pub(super) fn ndl_rollback(before: i32) {
    todo!("port ndl_rollback")
}

/// C `static uint64_t * g_ndl_add_funcs` (src/dyld.c:7207).
pub(super) static G_NDL_ADD_FUNCS: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ndl_add_n` (src/dyld.c:7208).
pub(super) static G_NDL_ADD_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ndl_add_cap` (src/dyld.c:7208).
pub(super) static G_NDL_ADD_CAP: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t * g_ndl_remove_funcs` (src/dyld.c:7209).
pub(super) static G_NDL_REMOVE_FUNCS: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ndl_remove_n` (src/dyld.c:7210).
pub(super) static G_NDL_REMOVE_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ndl_remove_cap` (src/dyld.c:7210).
pub(super) static G_NDL_REMOVE_CAP: AtomicI32 = AtomicI32::new(0);

/// C `static uint64_t * g_ndl_objc_funcs` (src/dyld.c:7211).
pub(super) static G_NDL_OBJC_FUNCS: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ndl_objc_n` (src/dyld.c:7212).
pub(super) static G_NDL_OBJC_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ndl_objc_cap` (src/dyld.c:7212).
pub(super) static G_NDL_OBJC_CAP: AtomicI32 = AtomicI32::new(0);

/// Port of C `ndl_append_func` (src/dyld.c:7214).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_append_func(arr: *mut *mut u64, n: *mut i32, cap: *mut i32, fn_: u64) -> i32 {
    todo!("port ndl_append_func")
}

/// Port of C `ndl_call_add` (src/dyld.c:7228).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_call_add(vm: *mut Vm, fn_: u64, mh: u64, slide: i64, stack_top: u64) {
    todo!("port ndl_call_add")
}

/// Port of C `ocerz_dyld_native_add_image_func` (src/dyld.c:7235).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_add_image_func(vm: *mut Vm, func: u64, stack_top: u64) -> i32 {
    todo!("port ocerz_dyld_native_add_image_func")
}

/// Port of C `ocerz_dyld_native_objc_load_func` (src/dyld.c:7250).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_objc_load_func(vm: *mut Vm, func: u64, stack_top: u64) -> i32 {
    todo!("port ocerz_dyld_native_objc_load_func")
}

// TODO(port): initializer at src/dyld.c:7281
/// C `static const char *const[21] g_section_kinds` (src/dyld.c:7281).
pub(super) static G_SECTION_KINDS: crate::util::RacyCell<[*const c_char; 21]> =
    // SAFETY: all-zero bytes are a valid `[*const c_char; 21]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ocerz_dyld_section_by_kind` (src/dyld.c:7289).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_section_by_kind(mh: u64, kind: u64, size: *mut u64) -> u64 {
    todo!("port ocerz_dyld_section_by_kind")
}

/// C `static uint64_t * g_ndl_objc2_funcs` (src/dyld.c:7320).
pub(super) static G_NDL_OBJC2_FUNCS: core::sync::atomic::AtomicPtr<u64> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_ndl_objc2_n` (src/dyld.c:7321).
pub(super) static G_NDL_OBJC2_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_ndl_objc2_cap` (src/dyld.c:7321).
pub(super) static G_NDL_OBJC2_CAP: AtomicI32 = AtomicI32::new(0);

/// Port of C `ocerz_dyld_native_objc_load_func2` (src/dyld.c:7323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_objc_load_func2(vm: *mut Vm, func: u64, stack_top: u64) -> i32 {
    todo!("port ocerz_dyld_native_objc_load_func2")
}

/// Port of C `ocerz_dyld_native_remove_image_func` (src/dyld.c:7341).
pub fn dyld_native_remove_image_func(func: u64) -> i32 {
    todo!("port ocerz_dyld_native_remove_image_func")
}

/// Port of C `ndl_seq_cmp` (src/dyld.c:7351).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_seq_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port ndl_seq_cmp")
}

/// Port of C `ndl_fail_load` (src/dyld.c:7357).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_fail_load(path: *const c_char, mode: i32, top: *mut DynImage, miss_before: i32) {
    todo!("port ndl_fail_load")
}

/// Port of C `ndl_dlopen_locked` (src/dyld.c:7374).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_dlopen_locked(
    vm: *mut Vm,
    path: *const c_char,
    mode: i32,
    caller: u64,
    stack_top: u64,
) -> u64 {
    todo!("port ndl_dlopen_locked")
}

/// Port of C `ocerz_dyld_native_dlopen` (src/dyld.c:7491).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_dlopen(vm: *mut Vm, path: *const c_char, mode: i32, caller: u64, stack_top: u64) -> u64 {
    todo!("port ocerz_dyld_native_dlopen")
}

/// Port of C `lazy_load_record` (src/dyld.c:7512).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn lazy_load_record(d: *const DynImage, flag: u64, size: *mut u32) -> *const u8 {
    todo!("port lazy_load_record")
}

/// Port of C `ocerz_dyld_native_lazy_load` (src/dyld.c:7551).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_lazy_load(vm: *mut Vm, flag: u64, mh: u64, caller: u64, stack_top: u64) -> i32 {
    todo!("port ocerz_dyld_native_lazy_load")
}

/// Port of C `ocerz_dyld_native_dlopen_preflight` (src/dyld.c:7612).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_dlopen_preflight(path: *const c_char, caller: u64) -> i32 {
    todo!("port ocerz_dyld_native_dlopen_preflight")
}

/// Port of C `ocerz_dyld_native_names_library` (src/dyld.c:7640).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_native_names_library(path: *const c_char) -> i32 {
    todo!("port ocerz_dyld_native_names_library")
}

/// C `NdlBuildVersion` (dyld.c:7654).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlBuildVersion {
    pub platform: u32,
    pub version: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlBuildVersion, platform) == 0);
    assert!(core::mem::offset_of!(NdlBuildVersion, version) == 4);
    assert!(core::mem::size_of::<NdlBuildVersion>() == 8);
    assert!(core::mem::align_of::<NdlBuildVersion>() == 4);
};

impl Default for NdlBuildVersion {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `NdlHostDyld` (dyld.c:7659).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct NdlHostDyld {
    pub immutable: Option<unsafe extern "C" fn(*const c_void, usize) -> bool>,
    pub sdk_at_least: Option<unsafe extern "C" fn(*const c_void, NdlBuildVersion) -> bool>,
    pub minos_at_least: Option<unsafe extern "C" fn(*const c_void, NdlBuildVersion) -> bool>,
}

const _: () = {
    assert!(core::mem::offset_of!(NdlHostDyld, immutable) == 0);
    assert!(core::mem::offset_of!(NdlHostDyld, sdk_at_least) == 8);
    assert!(core::mem::offset_of!(NdlHostDyld, minos_at_least) == 16);
    assert!(core::mem::size_of::<NdlHostDyld>() == 24);
    assert!(core::mem::align_of::<NdlHostDyld>() == 8);
};

impl Default for NdlHostDyld {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static NdlHostDyld g_ndl_host` (src/dyld.c:7665).
pub(super) static G_NDL_HOST: crate::util::RacyCell<NdlHostDyld> =
    // SAFETY: all-zero bytes are a valid `NdlHostDyld`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static pthread_once_t g_ndl_host_once` (src/dyld.c:7666).
pub(super) static G_NDL_HOST_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    crate::util::RacyCell::new(libc::PTHREAD_ONCE_INIT);

/// Port of C `ndl_host_init` (src/dyld.c:7668).
pub(super) fn ndl_host_init() {
    todo!("port ndl_host_init")
}

/// Port of C `ndl_host` (src/dyld.c:7676).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn ndl_host() -> *const NdlHostDyld {
    todo!("port ndl_host")
}

/// Port of C `ocerz_dyld_is_memory_immutable` (src/dyld.c:7682).
pub fn dyld_is_memory_immutable(addr: u64, len: u64) -> i32 {
    todo!("port ocerz_dyld_is_memory_immutable")
}

/// Port of C `ndl_is_image` (src/dyld.c:7697).
pub(super) fn ndl_is_image(mh: u64) -> i32 {
    todo!("port ndl_is_image")
}

/// Port of C `ocerz_dyld_build_version` (src/dyld.c:7703).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_build_version(mh: u64, platform: *mut u32, minos: *mut u32, sdk: *mut u32) -> i32 {
    todo!("port ocerz_dyld_build_version")
}

/// Port of C `ocerz_dyld_version_at_least` (src/dyld.c:7730).
pub fn dyld_version_at_least(mh: u64, version: u64, sdk: i32) -> i32 {
    todo!("port ocerz_dyld_version_at_least")
}

/// Port of C `native_image_minos` (src/dyld.c:7744).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_image_minos(mh: *const u8) -> u32 {
    todo!("port native_image_minos")
}

/// Port of C `progvars_point_at` (src/dyld.c:7767).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn progvars_point_at(
    fr: *const DynFrame,
    argc_at: u64,
    argv_at: u64,
    environ_at: u64,
    progname_at: u64,
) {
    todo!("port progvars_point_at")
}

/// Port of C `native_exit_through_libsystem` (src/dyld.c:7776).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn native_exit_through_libsystem(fr: *const DynFrame) {
    todo!("port native_exit_through_libsystem")
}

/// Port of C `load_inserted_libraries` (src/dyld.c:7797).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn load_inserted_libraries(vm: *mut Vm) {
    todo!("port load_inserted_libraries")
}

/// Port of C `wine_preload_skip_pinned` (src/dyld.c:7818).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn wine_preload_skip_pinned(img: *mut DynImage) {
    todo!("port wine_preload_skip_pinned")
}

/// C `static char ** g_aot_paths` (src/dyld.c:7852).
pub(super) static G_AOT_PATHS: core::sync::atomic::AtomicPtr<*mut c_char> =
    core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static int g_aot_n` (src/dyld.c:7853).
pub(super) static G_AOT_N: AtomicI32 = AtomicI32::new(0);

/// C `static int g_aot_deps` (src/dyld.c:7853).
pub(super) static G_AOT_DEPS: AtomicI32 = AtomicI32::new(0);

/// C `AotVec` (dyld.c:7855).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct AotVec {
    pub v: *mut u64,
    pub n: usize,
    pub cap: usize,
}

const _: () = {
    assert!(core::mem::offset_of!(AotVec, v) == 0);
    assert!(core::mem::offset_of!(AotVec, n) == 8);
    assert!(core::mem::offset_of!(AotVec, cap) == 16);
    assert!(core::mem::size_of::<AotVec>() == 24);
    assert!(core::mem::align_of::<AotVec>() == 8);
};

impl Default for AotVec {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `aot_push` (src/dyld.c:7857).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_push(a: *mut AotVec, x: u64) {
    todo!("port aot_push")
}

/// Port of C `aot_export` (src/dyld.c:7870).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_export(ctx: *mut c_void, name: *const c_char, value: u64, flags: u64) -> i32 {
    todo!("port aot_export")
}

/// Port of C `aot_fileoff_addr` (src/dyld.c:7878).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_fileoff_addr(d: *const DynImage, off: u64) -> u64 {
    todo!("port aot_fileoff_addr")
}

/// Port of C `aot_image` (src/dyld.c:7892).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_image(d: *const DynImage, seed: *mut AotVec, rng: *mut AotVec) {
    todo!("port aot_image")
}

/// Port of C `aot_cache_code` (src/dyld.c:7958).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_cache_code(mhaddr: u64, rng: *mut AotVec) {
    todo!("port aot_cache_code")
}

/// Port of C `cmp_u64` (src/dyld.c:7974).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cmp_u64(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cmp_u64")
}

/// Port of C `cmp_prof` (src/dyld.c:7980).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn cmp_prof(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port cmp_prof")
}

/// Port of C `aot_below` (src/dyld.c:7986).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_below(v: *const u64, n: usize, stride: usize, a: u64) -> usize {
    todo!("port aot_below")
}

/// Port of C `aot_profile` (src/dyld.c:8002).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_profile(cache: *mut Cache, pseed: *mut AotVec, dropped: *mut usize) -> usize {
    todo!("port aot_profile")
}

/// Port of C `aot_seen` (src/dyld.c:8039).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_seen(seen: *mut *const DynImage, n: *mut i32, d: *const DynImage) -> i32 {
    todo!("port aot_seen")
}

/// Port of C `aot_run` (src/dyld.c:8049).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub(super) unsafe fn aot_run(vm: *mut Vm, cache: *mut Cache, first: i32) -> i32 {
    todo!("port aot_run")
}

/// Port of C `ocerz_dyld_filetype` (src/dyld.c:8118).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_filetype(path: *const c_char) -> i32 {
    todo!("port ocerz_dyld_filetype")
}

/// Port of C `ocerz_dyld_aot` (src/dyld.c:8128).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_aot(vm: *mut Vm, n: i32, paths: *mut *mut c_char, deps: i32, envp: *mut *mut c_char) -> i32 {
    todo!("port ocerz_dyld_aot")
}

/// Port of C `ocerz_dyld_run` (src/dyld.c:8156).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_run(
    vm: *mut Vm,
    path: *const c_char,
    argc: i32,
    argv: *mut *mut c_char,
    envp: *mut *mut c_char,
) -> i32 {
    todo!("port ocerz_dyld_run")
}

/// Port of C `ocerz_dyld_lazy_bind` (src/dyld.c:8604).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn dyld_lazy_bind(image_private: u64, offset: u64, target: *mut u64, name: *mut c_char, n: usize) -> i32 {
    todo!("port ocerz_dyld_lazy_bind")
}

/// Whether dyld runs in native mode.
pub(super) fn native() -> bool {
    crate::globals::MODE.load(Relaxed) == crate::mode::MODE_NATIVE as i32
}

/// The directory of `path`, as dirname(1) but "." for none.
fn dirname(path: &[u8]) -> &[u8] {
    match path.iter().rposition(|&c| c == b'/') {
        Some(0) => b"/",
        Some(at) => &path[..at],
        None => b".",
    }
}

/// Writes the parts of a path into the C buffer `out` of `n` bytes, cut short if need be.
///
/// # Safety
///
/// `out` writable for `n` bytes.
unsafe fn put_path(out: *mut c_char, n: usize, parts: &[&[u8]]) {
    // SAFETY: per the contract.
    cbuf_set(unsafe { core::slice::from_raw_parts_mut(out, n) }, &parts.concat());
}

/// What follows `@tag` in `name`, when `name` is `@tag` or starts with `@tag/`.
fn after_tag<'a>(name: &'a [u8], tag: &[u8]) -> Option<&'a [u8]> {
    name.strip_prefix(tag).filter(|r| r.is_empty() || r[0] == b'/')
}

/// The host path of the main executable.
pub(super) fn main_hostpath() -> &'static [u8] {
    // SAFETY: written while the program is loaded, then only read.
    cbuf(unsafe { &*G_MAIN_HOSTPATH.get() })
}

/// Appends `path` to the list, when there is room.
fn rpath_push(list: &mut RpathList, path: &[u8]) {
    if (list.n as u64) < RPATH_MAX {
        cbuf_set(&mut list.entry[list.n as usize], path);
        list.n += 1;
    }
}

/// A new, empty rpath list.
fn rpath_list() -> Box<RpathList> {
    // SAFETY: all-zero bytes are an empty list.
    unsafe { Box::new_zeroed().assume_init() }
}

/// pthread_once(3) form of [`host_cache_real_path_init`].
extern "C" fn host_cache_real_path_once() {
    host_cache_real_path_init();
}

/// The record of the dlopen in progress in native mode.
///
/// # Safety
///
/// Held by the loading thread only.
pub(super) unsafe fn ndl_load<'a>() -> &'a mut NativeDlLoad {
    // SAFETY: per the contract.
    unsafe { &mut *G_NDL.get() }
}

/// Reserves and clears the next image slot; null, with a message, when the list is full.
///
/// # Safety
///
/// On the loading thread.
unsafe fn dimg_new() -> *mut DynImage {
    let n = G_DIMGS_N.load(Relaxed) as usize;
    // SAFETY: per the contract.
    unsafe {
        if n >= (*G_DIMGS.get()).len() {
            ocerz_fatal!("too many disk dylibs to load (limit {})\n", (*G_DIMGS.get()).len());
            native_dl_reason(c"the loader holds as many images as it can".as_ptr(), core::ptr::null());
            return core::ptr::null_mut();
        }
        let d = G_DIMGS.get().cast::<DynImage>().add(n);
        core::ptr::write_bytes(d, 0, 1);
        G_DIMGS_N.store(n as i32 + 1, Relaxed);
        d
    }
}

/// Gives up the image slot taken last.
fn dimg_drop_last() {
    G_DIMGS_N.fetch_sub(1, Relaxed);
    dimg_changed();
}

/// Loads the dependencies of `d` with the rpaths it inherits and adds.
///
/// # Safety
///
/// As [`load_disk_deps`].
unsafe fn load_deps_of(cache: *mut Cache, d: *mut DynImage, rpaths: *const RpathList) {
    let mut merged = rpath_list();
    // SAFETY: per the contract.
    unsafe {
        collect_rpaths(d, rpaths, &raw mut *merged);
        load_disk_deps(cache, d, &raw const *merged);
    }
}

/// Calls `visit` on every data segment of cache image `image`.
///
/// # Safety
///
/// `visit` callable with `ctx`.
unsafe fn each_data_slot(image: i32, visit: crate::cacheguest::CacheSlotVisit, ctx: *mut c_void) {
    let mut name = [0 as c_char; 17];
    let (mut vmaddr, mut vmsize) = (0, 0);
    let mut s = 0;
    // SAFETY: the out pointers are locals.
    unsafe {
        while crate::cacheguest::cacheguest_segment(image, s, name.as_mut_ptr(), &raw mut vmaddr, &raw mut vmsize) != 0
        {
            s += 1;
            let name = cbuf(&name);
            if name.starts_with(b"__DATA") || name.starts_with(b"__AUTH") {
                crate::cacheguest::cacheguest_each_slot(vmaddr, vmaddr + vmsize, visit, ctx);
            }
        }
    }
}

/// Synthesizes the virtual library `install_name` from its API database.
///
/// # Safety
///
/// `install_name` a C string; on the loading thread.
unsafe fn load_virtual_dylib(install_name: *const c_char) -> *mut DynImage {
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe {
        let name = String::from_utf8_lossy(cstr_bytes(install_name)).into_owned();
        if G_DIMGS_N.load(Relaxed) as usize >= (*G_DIMGS.get()).len() {
            return dimg_new();
        }
        let mut vlen = 0;
        let vbuf = crate::vdylib::vdylib_image(install_name, &raw mut vlen);
        if vbuf.is_null() || vlen == 0 {
            ocerz_fatal!("cannot synthesize {}\n", name);
            native_dl_reason(c"its API database would not build an image".as_ptr(), core::ptr::null());
            free_file(vbuf.cast());
            return none;
        }
        let v = dimg_new();
        (*v).slice = vbuf;
        (*v).owned_buf = vbuf;
        (*v).is_virtual = 1;
        cbuf_set(&mut (*v).path, cstr_bytes(install_name));
        cbuf_set(&mut (*v).install_name, cstr_bytes(install_name));
        dimg_record_id(v);
        dimg_index(v);
        if map_segments(v, 0) != OK {
            ocerz_fatal!("cannot map segments of virtual {}\n", name);
            native_dl_reason(c"its synthesized image could not be mapped".as_ptr(), core::ptr::null());
            dimg_drop_last();
            free_file(vbuf.cast());
            return none;
        }
        protect_ro_segments(v);
        crate::vdylib::vdylib_late_fill(install_name, Some(virt_slot_of), v.cast());
        (*v).seq = G_DIMG_SEQ.fetch_add(1, Relaxed) + 1;
        dimg_changed();
        ocerz_log!(
            "dynamic: registered virtual dylib {} at load_base={} slide={}\n",
            name,
            Hx((*v).load_base),
            Hx((*v).slide)
        );
        v
    }
}

/// Loads the dylib file at `resolved` for the load command `install_name`.
///
/// # Safety
///
/// Both C strings; on the loading thread.
unsafe fn load_dylib_file(
    cache: *mut Cache,
    install_name: *const c_char,
    resolved: *const c_char,
    rpaths: *const RpathList,
    guest_override: bool,
    identity: (u64, u64),
) -> *mut DynImage {
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe {
        let shown = String::from_utf8_lossy(cstr_bytes(resolved)).into_owned();
        let mut flen = 0;
        let buf = read_file(resolved, &raw mut flen);
        if buf.is_null() {
            if native() {
                ocerz_log!(
                    "dynamic: {} is not on disk, native mode has no image for it yet\n",
                    shown
                );
            } else {
                ocerz_fatal!("Library not loaded: {} (no such file)\n", shown);
            }
            if ndl_load().active != 0 {
                let real = host_cache_real_path(resolved);
                if real.is_null() {
                    native_dl_reason(c"no such file".as_ptr(), core::ptr::null());
                } else {
                    native_dl_reason(c"%s is a native library without an API database".as_ptr(), real);
                }
                ndl_load().host_only = i32::from(!real.is_null());
            }
            return none;
        }
        let slice = select_slice(buf, flen);
        if slice.is_null() {
            if ndl_load().active != 0 {
                ocerz_log!("dynamic: {} has no x86_64 slice\n", shown);
            } else {
                ocerz_fatal!("incompatible architecture: {} has no x86_64 slice\n", shown);
            }
            native_dl_reason(
                c"%s has no x86_64 slice, so it is a native library without an API database".as_ptr(),
                resolved,
            );
            ndl_load().host_only = 1;
            free_file(buf.cast());
            return none;
        }

        let d = dimg_new();
        if d.is_null() {
            free_file(buf.cast());
            return none;
        }
        (*d).slice = slice;
        (*d).owned_buf = buf;
        cbuf_set(&mut (*d).path, cstr_bytes(resolved));
        cbuf_set(&mut (*d).install_name, cstr_bytes(install_name));
        (*d).file_dev = identity.0;
        (*d).file_ino = identity.1;
        (*d).guest_root = i32::from(guest_override);
        dimg_record_id(d);
        dimg_index(d);

        if map_segments(d, 0) != OK {
            ocerz_fatal!("cannot map segments of {}\n", shown);
            native_dl_reason(c"its segments could not be mapped".as_ptr(), core::ptr::null());
            dimg_drop_last();
            free_file(buf.cast());
            return none;
        }

        load_deps_of(cache, d, rpaths);

        if apply_fixups(d, cache) != OK {
            ocerz_fatal!("cannot apply fixups of {}\n", shown);
            return none;
        }
        if (*d).cf_off == 0 {
            apply_classic_fixups(d, cache);
        }
        (*d).seq = G_DIMG_SEQ.fetch_add(1, Relaxed) + 1;
        dimg_changed();

        if crate::globals::MODE.load(Relaxed) == crate::mode::MODE_CACHE as i32 {
            crate::dyldapi::dyldapi_register_image((*d).load_base, (*d).path.as_ptr());
            crate::tcache::tcache_profile_image((*d).path.as_ptr());
        }
        if ndl_load().active == 0 {
            canonicalize_objc_selrefs(d);
        }
        protect_ro_segments(d);
        if getenv(c"OCERZ_DLPATH").is_some() {
            diag!(
                "ocerz: DLPATH disk-dep load_base={} install={} path={shown}\n",
                Hx((*d).load_base),
                String::from_utf8_lossy(cbuf(&(*d).install_name))
            );
        }
        ocerz_log!(
            "dynamic: loaded disk dylib {} at load_base={} slide={}\n",
            shown,
            Hx((*d).load_base),
            Hx((*d).slide)
        );
        d
    }
}

/// The bytes of the guest buffer `dlerror` answers from, when there is one.
fn dlerror_clear() {
    let buf = G_DLERROR_G.load(Relaxed);
    if buf != 0 {
        // SAFETY: the buffer was mapped read-write.
        unsafe { *crate::mem::g2h(buf).cast::<u8>() = 0 };
    }
}

/// `path` without its ".framework/Versions/<x>/" segments.
fn framework_unversioned(mut path: &[u8]) -> Vec<u8> {
    const VERSIONS: &[u8] = b".framework/Versions/";
    let mut out = Vec::with_capacity(path.len());
    while !path.is_empty() {
        let Some(v) = path.windows(VERSIONS.len()).position(|w| w == VERSIONS) else {
            out.extend_from_slice(path);
            break;
        };
        out.extend_from_slice(&path[..v + b".framework/".len()]);
        let seg = &path[v + VERSIONS.len()..];
        path = seg.iter().position(|&c| c == b'/').map_or(&[][..], |i| &seg[i + 1..]);
    }
    out
}

/// A stack for calls into the guest made while loading, or 0.
pub(super) fn load_stack() -> u64 {
    let stack = crate::mem::ocerz_map_anywhere(DYN_STACK_SIZE, libc::PROT_READ | libc::PROT_WRITE);
    if stack != 0 { stack + DYN_STACK_SIZE - 64 } else { 0 }
}

/// Whether a symbol table entry is a defined external symbol.
///
/// # Safety
///
/// `e` a 16-byte nlist_64 entry.
unsafe fn defined_external(e: *const u8, strsize: u32) -> Option<u32> {
    // SAFETY: per the contract.
    unsafe {
        let strx = rd32(e);
        let ntype = *e.add(4);
        (strx != 0 && strx < strsize && ntype & 0x0e == 0x0e && ntype & 0x01 != 0).then_some(strx)
    }
}

/// The count of published images.
fn dimgs_pub() -> &'static AtomicI32 {
    // SAFETY: an atomic.
    unsafe { &*G_DIMGS_PUB.get() }
}

/// The published images.
pub(super) fn published() -> impl Iterator<Item = *mut DynImage> {
    let n = ndl_pub().max(0) as usize;
    let base = G_DIMGS.get().cast::<DynImage>();
    (0..n).map(move |i| base.wrapping_add(i))
}

/// pthread_once(3) form of [`ndl_err_init`].
extern "C" fn ndl_err_once() {
    ndl_err_init();
}

/// [`ndl_err`] of a message already formatted.
pub(super) fn ndl_err_bytes(msg: &[u8]) {
    let msg = &msg[..msg.len().min(NDL_ERR_BYTES as usize - 1)];
    if getenv(c"OCERZ_DLPATH").is_some() {
        diag!("ocerz: DLERR {}\n", String::from_utf8_lossy(msg));
    }
    // SAFETY: the record's buffer holds NDL_ERR_BYTES.
    unsafe {
        let e = ndl_err_self(1);
        if e.is_null() {
            return;
        }
        let p = crate::mem::g2h((*e).buf).cast::<u8>();
        core::ptr::copy_nonoverlapping(msg.as_ptr(), p, msg.len());
        *p.add(msg.len()) = 0;
        (*e).pending = 1;
    }
}

/// An image query's empty answer.
pub(super) fn ndl_image_none() -> NdlImage {
    NdlImage {
        mh: 0,
        slide: 0,
        name: 0,
        d: core::ptr::null_mut(),
    }
}

/// qsort(3) form of [`ndl_seg_cmp`].
unsafe extern "C" fn ndl_seg_order(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: qsort passes elements of the table.
    unsafe { ndl_seg_cmp(a, b) }
}

/// The segment index, under its lock.
///
/// # Safety
///
/// `G_NDL_SEGS_LOCK` held.
unsafe fn ndl_segs<'a>() -> &'a mut GNdlSegsT {
    // SAFETY: per the contract.
    unsafe { &mut *G_NDL_SEGS.get() }
}

/// How dlsym's messages name a handle.
fn handle_text(handle: u64) -> String {
    match handle as i64 {
        NDL_DEFAULT => "RTLD_DEFAULT".into(),
        NDL_NEXT => "RTLD_NEXT".into(),
        NDL_SELF => "RTLD_SELF".into(),
        NDL_MAIN_ONLY => "RTLD_MAIN_ONLY".into(),
        _ => format!("{}", Hx(handle)),
    }
}

/// `usym` in the virtual library the database says exports it, loaded on demand under the load lock.
///
/// # Safety
///
/// `usym` a C string, `found` writable.
unsafe fn ondemand_locked(usym: *const c_char, found: *mut i32) -> u64 {
    let cache = G_RUN_CACHE.load(Relaxed);
    if !native() || cache.is_null() || G_MAIN_DIMG_VALID.load(Relaxed) == 0 {
        return 0;
    }
    // SAFETY: the main image is valid; the load lock is held around the loader.
    unsafe {
        libc::pthread_mutex_lock(G_LOAD_LOCK.get());
        let v = virt_ondemand_resolve_ex(cache, G_MAIN_DIMG.get(), usym, found, core::ptr::null_mut());
        libc::pthread_mutex_unlock(G_LOAD_LOCK.get());
        v
    }
}

/// qsort(3) form of [`ndl_sym_cmp`].
unsafe extern "C" fn ndl_sym_order(a: *const c_void, b: *const c_void) -> i32 {
    // SAFETY: qsort passes elements of the table.
    unsafe { ndl_sym_cmp(a, b) }
}

/// Stores a `Dl_info` at the guest address `info`.
fn store_dl_info(info: u64, words: [u64; 4]) {
    for (i, w) in words.into_iter().enumerate() {
        crate::mem::ocerz_st(info + i as u64 * 8, 8, w);
    }
}
