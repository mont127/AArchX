//! Command-line parsing and the entry point.
//!
//! Three startup decisions are made here rather than lazily.  Some shared-cache
//! images' Objective-C categories must be visible before any class is realized,
//! because a dlopen registers them too late for classes that already exist:
//! CoreSpotlight adds encodeWithCSCoder: categories to Foundation's collection
//! classes, and without them the indexing AppKit kicks off about 20 s into a
//! session throws an unrecognized-selector NSException inside a dispatch block
//! and takes the process down.  A default list is preloaded;
//! OCERZ_PRELOAD_OBJC=@cat preloads every category-bearing image instead.
//!
//! The process also starts in the single-observer ("plain") memory model and
//! only retires it when a second observer actually appears - a thread, a
//! fork/spawn, a hostwq worker or a writable shared mapping - which the syscall
//! layer does through ocerz_jit_require_ordered().  Whether the processor keeps
//! the order for it (hardware TSO, src/cpu.c) is decided here as well, on the
//! main thread and after OCERZ_EXE_ENV, so a per-program OCERZ_NO_HW_TSO counts.
//! OCERZ_NOJIT_EXE interprets only the processes whose command line matches,
//! and since the environment inherits through Wine's exec chain that singles
//! one process out for the full-visibility interpreter while the rest stay on
//! the JIT.
//! OCERZ_STRACE_EXE turns on the syscall trace the same way, for one process of
//! Wine's tree instead of all of them, and OCERZ_EXE_ENV sets variables the same
//! way: "cs2.exe:OCERZ_NO_SUPERBLOCK=1,OCERZ_TSO_STRICT=1;other.exe:..." gives
//! each listed process its own JIT knobs before any of them is read.  A process whose loader is named wine is
//! marked as one of Wine's, which fixes the base of its memory arena (see mem.c).
//! So is one whose program carries a WINE_RESERVE segment, the range Wine's
//! preloader keeps for Windows: CrossOver starts each process through a link
//! named after the program, and for a hard link realpath keeps that name, so its
//! cmd.exe started with the ordinary layout and died reserving the low-shadow
//! base its Wine parent handed down.  OCERZ_NO_WINE_SEGMENT_DETECT=1 goes back
//! to the name alone.
//! OCERZ_STDERR_FILE appends every process's standard error to one file before
//! anything else runs: Chromium and others start their children with standard
//! error closed or pointed at nothing, and a child that dies early under ocerz
//! otherwise leaves no trace of why.
//!
//! The third decision is which universe the guest binds against.  -native and
//! -cache pick the mode outright and the last one on the command line wins;
//! with neither, OCERZ_MODE decides, which is how a child inherits the mode
//! across a spawn or an exec, so a value there that is neither native nor cache
//! is refused rather than quietly ignored.  Native mode has no static loader
//! path at all - a program that links against nothing has nothing to bridge
//! into - so a non-dynamic image is refused before the VM starts.
//!
//! The loader is handed a copy of the environment, not environ itself.  Loading
//! a guest in native mode opens the host's own frameworks, and their
//! initializers run then: CoreFoundation's calls setenv for
//! __CF_USER_TEXT_ENCODING, which reallocates environ and frees the array a
//! pointer taken earlier still names.  The guest's initial stack is built from
//! that pointer only after loading, so it read freed memory, and whether that
//! crashed depended on whether the block had been reused yet - which it was when
//! the environment happened to be the size bash passes and not the size zsh
//! passes.  The copy is taken once, owns its strings, and lives as long as the
//! process, so no framework the guest makes ocerz open can pull the guest's
//! environment out from under it.  It is also older than the CFProcessPath
//! variable bridge.c sets for the length of CoreFoundation's initializer to give
//! native CoreFoundation the guest's executable as the process path, so the
//! guest's initial stack never carries that variable, and the host environment,
//! which the guest's environ names, holds it only while that initializer runs.
//!
//! A program named by its application bundle runs the bundle's executable
//! (src/bundle.c): CFBundleExecutable from Contents/Info.plist, read as XML or
//! as a binary property list, or, when that cannot be read, the bundle's own
//! name, under Contents/MacOS.  Remote Desktop Manager's Info.plist is binary and its
//! executable is RemoteDesktopManager, so the name alone did not find it.  Steam's launch
//! options substitute the bundle for %command%, so without this a game
//! launched from Steam as "ocerz %command%" ended at once with "cannot read".
//! The guest's `argv[0]` becomes the executable's path, as it is for a bundle
//! started by the system.
//!
//! DYLD_INSERT_LIBRARIES names libraries for the guest, but the host's dyld
//! reads it first and loads their arm64 slices into ocerz itself.  Steam sets
//! it to its loader and overlay for every game it launches, and inside ocerz
//! they broke startup within half a second.  So ocerz started with the variable
//! set moves it to OCERZ_GUEST_DYLD_INSERT_LIBRARIES, removes it and re-executes
//! itself, which keeps the process ID Steam tracks; the clean copy puts the
//! variable back before the guest's environment is taken, so the guest sees it
//! as it was set and the loader inserts the libraries into the guest alone.
//!
//! `ocerz -aot image...` fills the translation cache with the images' code
//! without running it (src/dyld.c loads, src/jit.c translates; see "Ahead of
//! time" there), and with them the disk dylibs and bundles the program's
//! earlier launches loaded, by dlopen too (its profile's .images), or, when
//! there is no record of any, every disk dylib it loads statically;
//! -aot-deps does every static one whatever the profile says.  `ocerz
//! -aot-all` does every program that has a profile (its .path), the most
//! recently launched first, which is what a new build of ocerz, whose store
//! starts empty, wants run once.  An executable is loaded as the main image of a process, so
//! with more than one each image is done by a child of its own, one after the
//! other; a dylib or bundle named after a single executable is loaded into that
//! executable's process, and one named alone gets a process with no main image.
//! Before that, -aot reads which programs the named executables were seen to
//! execute (their profiles, src/tcache.c) and, when there are any, does the
//! named images in a child as above and then each of those programs in a child
//! of its own; the children get OCERZ_AOT_NO_EXECS=1, so nothing is done twice.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::vm::Vm;

use core::ffi::CStr;
use core::sync::atomic::Ordering::Relaxed;
use std::ffi::CString;

use crate::globals::{CMDLINE_SUMMARY, MODE, VERBOSE};
use crate::macho::*;
use crate::mode::{MODE_CACHE, MODE_NATIVE};
use crate::types::OK;

/// The process environment (`environ`).
fn environ() -> *mut *mut c_char {
    // SAFETY: `_NSGetEnviron` returns the address of the process's `environ`.
    unsafe { *libc::_NSGetEnviron() }
}

fn getenv(name: &CStr) -> Option<&'static CStr> {
    crate::util::getenv(name)
}

fn setenv(name: &CStr, value: &CStr) -> i32 {
    // SAFETY: setenv(3) with NUL-terminated strings; ocerz's own threads do not exist yet when main calls it.
    unsafe { libc::setenv(name.as_ptr(), value.as_ptr(), 1) }
}

fn unsetenv(name: &CStr) {
    // SAFETY: as `setenv`.
    unsafe { libc::unsetenv(name.as_ptr()) };
}

fn realpath(path: &CStr) -> Option<CString> {
    let mut buf = [0 as c_char; libc::PATH_MAX as usize];
    // SAFETY: realpath(3) into a PATH_MAX buffer.
    let r = unsafe { libc::realpath(path.as_ptr(), buf.as_mut_ptr()) };
    // SAFETY: on success `buf` holds a NUL-terminated path.
    (!r.is_null()).then(|| unsafe { CStr::from_ptr(buf.as_ptr()) }.to_owned())
}

/// `_NSGetExecutablePath`: the path the kernel started this process with.
fn executable_path() -> Option<CString> {
    let mut buf = [0 as c_char; libc::PATH_MAX as usize];
    let mut size = buf.len() as u32;
    // SAFETY: a PATH_MAX buffer and its size.
    let r = unsafe { crate::util::_NSGetExecutablePath(buf.as_mut_ptr(), &raw mut size) };
    // SAFETY: on success `buf` holds a NUL-terminated path.
    (r == 0).then(|| unsafe { CStr::from_ptr(buf.as_ptr()) }.to_owned())
}

/// The last component of a path.
fn basename(p: &[u8]) -> &[u8] {
    p.iter().rposition(|&c| c == b'/').map_or(p, |i| &p[i + 1..])
}

/// Port of C `env_snapshot` (src/main.c:126): a copy of the environment that owns its strings and lives as long
/// as the process.
///
/// # Safety
///
/// `env` must be null or a null-terminated vector of NUL-terminated strings.
unsafe fn env_snapshot(env: *mut *mut c_char) -> *mut *mut c_char {
    let mut copy: Vec<*mut c_char> = Vec::new();
    let mut k = 0;
    // SAFETY: per the contract.
    while !env.is_null() && unsafe { !(*env.add(k)).is_null() } {
        // SAFETY: each entry is a NUL-terminated string.
        copy.push(unsafe { CStr::from_ptr(*env.add(k)) }.to_owned().into_raw());
        k += 1;
    }
    copy.push(core::ptr::null_mut());
    Box::leak(copy.into_boxed_slice()).as_mut_ptr()
}

/// Port of C `aot_spawn` (src/main.c:144): runs `self -aot[-deps] images...` and waits for it; nonzero on failure.
fn aot_spawn(self_: &CStr, deps: bool, images: &[*mut c_char]) -> i32 {
    let mut args: Vec<*mut c_char> = vec![self_.as_ptr().cast_mut()];
    args.push(if deps { c"-aot-deps" } else { c"-aot" }.as_ptr().cast_mut());
    args.extend(images.iter().take(61));
    args.push(core::ptr::null_mut());
    let mut pid: libc::pid_t = 0;
    let mut status = 0;
    // SAFETY: posix_spawn(2) with a null-terminated argument vector of live strings and the process environment.
    let spawned = unsafe {
        libc::posix_spawn(
            &raw mut pid,
            self_.as_ptr(),
            core::ptr::null(),
            core::ptr::null(),
            args.as_ptr(),
            environ(),
        )
    };
    // SAFETY: waitpid(2) on the child just spawned.
    let r = spawned != 0
        || unsafe { libc::waitpid(pid, &raw mut status, 0) } < 0
        || !libc::WIFEXITED(status)
        || libc::WEXITSTATUS(status) != 0;
    i32::from(r)
}

/// Port of C `aot_execs` (src/main.c:159): the programs the named executables were seen to execute, and those
/// they did, each once and none of the named ones.
fn aot_execs(images: &[*mut c_char], cap: usize) -> Vec<CString> {
    let mut seen: Vec<CString> = Vec::new();
    let mut out = Vec::new();
    for &img in images {
        if seen.len() >= 64 {
            break;
        }
        // SAFETY: argv strings are NUL-terminated.
        if let Some(r) = realpath(unsafe { CStr::from_ptr(img) }) {
            seen.push(r);
        }
    }
    let mut at = 0;
    while at < seen.len() && seen.len() < 64 {
        // SAFETY: a NUL-terminated path.
        let ident = unsafe { crate::dyld::dyld_file_ident(seen[at].as_ptr()) };
        // SAFETY: the list is malloc'd and NUL-terminated, or null.
        let list = unsafe { crate::tcache::tcache_profile_execs(ident) };
        if !list.is_null() {
            // SAFETY: as above.
            let text = unsafe { CStr::from_ptr(list) }.to_bytes().to_vec();
            // SAFETY: the list came from malloc.
            unsafe { libc::free(list.cast()) };
            for line in text.split(|&c| c == b'\n').filter(|l| !l.is_empty()) {
                if seen.len() >= 64 || out.len() >= cap {
                    break;
                }
                let Ok(line) = CString::new(line) else { continue };
                let Some(abs) = realpath(&line) else { continue };
                // SAFETY: a NUL-terminated path.
                if unsafe { crate::dyld::dyld_filetype(abs.as_ptr()) } != MH_EXECUTE as i32 || seen.contains(&abs) {
                    continue;
                }
                seen.push(abs.clone());
                out.push(abs);
            }
        }
        at += 1;
    }
    out
}

/// Port of C `aot_all` (src/main.c:186): `-aot-all`, every program with a profile, the most recently launched
/// first, each in a process of its own.  A program whose file is gone, or is another build now (its identity
/// changed), is passed over; programs it executed have profiles of their own, so their children get
/// OCERZ_AOT_NO_EXECS=1.
fn aot_all(self_: &CStr) -> i32 {
    // SAFETY: the list is malloc'd and NUL-terminated, or null.
    let list = unsafe { crate::tcache::tcache_profile_programs() };
    let text = if list.is_null() {
        Vec::new()
    } else {
        // SAFETY: as above; then freed once.
        let t = unsafe { CStr::from_ptr(list) }.to_bytes().to_vec();
        // SAFETY: the list was allocated with malloc and is not used again.
        unsafe { libc::free(list.cast()) };
        t
    };
    let (mut done, mut skipped, mut failed) = (0, 0, 0);
    setenv(c"OCERZ_AOT_NO_EXECS", c"1");
    for line in text.split(|&c| c == b'\n').filter(|l| !l.is_empty()) {
        let Some(sp) = line.iter().position(|&c| c == b' ') else {
            continue;
        };
        let ident = u64::from_str_radix(core::str::from_utf8(&line[..sp]).unwrap_or("").trim(), 16).unwrap_or(0);
        let Ok(path) = CString::new(&line[sp + 1..]) else {
            continue;
        };
        // SAFETY: a NUL-terminated path.
        if realpath(&path).is_none_or(|abs| unsafe { crate::dyld::dyld_file_ident(abs.as_ptr()) } != ident) {
            skipped += 1;
            continue;
        }
        if aot_spawn(self_, false, &[path.as_ptr().cast_mut()]) != 0 {
            failed += 1;
        } else {
            done += 1;
        }
    }
    diag!(
        "ocerz: -aot-all: {} program{} done, {} gone or rebuilt since, {} failed\n",
        done,
        if done == 1 { "" } else { "s" },
        skipped,
        failed
    );
    i32::from(failed != 0)
}

/// Port of C `aot_main` (src/main.c:216): -aot with more than one program: each image in a process of its own,
/// since each program is loaded as the main image of one.
///
/// # Safety
///
/// `vm` must be valid; `images` must be NUL-terminated strings.
unsafe fn aot_main(vm: *mut Vm, images: &mut [*mut c_char], deps: bool, self_: &CStr) -> i32 {
    let execs = if getenv(c"OCERZ_AOT_NO_EXECS").is_some() {
        Vec::new()
    } else {
        aot_execs(images, 32)
    };
    if !execs.is_empty() {
        setenv(c"OCERZ_AOT_NO_EXECS", c"1");
        let mut rc = aot_spawn(self_, deps, images);
        for e in &execs {
            diag!(
                "ocerz: -aot {}: executed by {} before\n",
                e.to_string_lossy(),
                // SAFETY: argv strings are NUL-terminated.
                unsafe { CStr::from_ptr(images[0]) }.to_string_lossy()
            );
            rc |= aot_spawn(self_, deps, &[e.as_ptr().cast_mut()]);
        }
        return rc;
    }
    let mut nexe = 0;
    let mut exe = None;
    for (k, &img) in images.iter().enumerate() {
        // SAFETY: a NUL-terminated path.
        if unsafe { crate::dyld::dyld_filetype(img) } == MH_EXECUTE as i32 {
            nexe += 1;
            exe = Some(k);
        }
    }
    if nexe > 1 {
        let mut rc = 0;
        for k in 0..images.len() {
            rc |= aot_spawn(self_, deps, &images[k..=k]);
        }
        return rc;
    }
    if let Some(exe) = exe.filter(|&e| e > 0) {
        images.swap(0, exe);
    }
    // SAFETY: per the contract; the snapshot lives for the process.
    unsafe {
        crate::dyld::dyld_aot(
            vm,
            images.len() as i32,
            images.as_mut_ptr(),
            i32::from(deps),
            env_snapshot(environ()),
        )
    }
}

/// Port of C `usage` (src/main.c:250).
fn usage() {
    diag!(
        "usage: ocerz [-v] [-trace] [-strace] [-no-jit] [-native|-cache] [-fex] [-path file] [--] program [args...]\n\
       ocerz -check program\n\
       ocerz -report [flags] program [args...]\n\
       ocerz -aot|-aot-deps image [image...]\n\
       ocerz -aot-all\n\
       ocerz version\n"
    );
}

/// Port of C `x86_header` (src/main.c:261): the start of the x86_64 image in a Mach-O file, `cap` bytes at most;
/// `None` if it has none.
fn x86_header(path: &CStr, cap: usize) -> Option<(MachHeader64, Vec<u8>)> {
    use std::os::unix::fs::FileExt;
    let file = std::fs::File::open(std::ffi::OsStr::from_bytes(path.to_bytes())).ok()?;
    let mut buf = vec![0u8; cap];
    let mut got = file.read_at(&mut buf, 0).unwrap_or(0);
    let mut magic: u32 = if got >= 8 { read_at(&buf, 0)? } else { 0 };
    if magic == FAT_CIGAM {
        let n = read_at::<u32>(&buf, 4)?.swap_bytes();
        let fa_size = core::mem::size_of::<FatArch>();
        let mut at: Option<u64> = None;
        let mut i = 0;
        while i < n && 8 + (i as usize + 1) * fa_size <= got {
            let fa: FatArch = read_at(&buf, 8 + i as usize * fa_size)?;
            if (fa.cputype as u32).swap_bytes() as i32 == CPU_TYPE_X86_64 {
                at = Some(u64::from(fa.offset.swap_bytes()));
            }
            i += 1;
        }
        got = at.map_or(0, |at| file.read_at(&mut buf, at).unwrap_or(0));
        magic = if got >= 8 { read_at(&buf, 0)? } else { 0 };
    }
    if magic != MH_MAGIC_64 || got < core::mem::size_of::<MachHeader64>() {
        return None;
    }
    let mh: MachHeader64 = read_at(&buf, 0)?;
    if mh.cputype != CPU_TYPE_X86_64 {
        return None;
    }
    buf.truncate(got);
    Some((mh, buf))
}

use std::os::unix::ffi::OsStrExt;

/// The 64-bit segment commands of an image read by `x86_header`, as far as they fit.
fn segments(mh: &MachHeader64, buf: &[u8]) -> Vec<SegmentCommand64> {
    let mut out = Vec::new();
    let mut off = core::mem::size_of::<MachHeader64>();
    let lc_size = core::mem::size_of::<LoadCommand>();
    for _ in 0..mh.ncmds {
        if off + lc_size > buf.len() {
            break;
        }
        let Some(lc) = read_at::<LoadCommand>(buf, off) else {
            break;
        };
        if (lc.cmdsize as usize) < lc_size || off + lc.cmdsize as usize > buf.len() {
            break;
        }
        if lc.cmd == LC_SEGMENT_64 {
            // The C reads the segment fields through a cast; a command too short for them reads zeros here.
            let mut sc = SegmentCommand64::default();
            let n = (lc.cmdsize as usize).min(core::mem::size_of::<SegmentCommand64>());
            // SAFETY: `n` bytes of the command are in `buf` and `SegmentCommand64` is plain data.
            unsafe { core::ptr::copy_nonoverlapping(buf.as_ptr().add(off), (&raw mut sc).cast::<u8>(), n) };
            out.push(sc);
        }
        off += lc.cmdsize as usize;
    }
    out
}

/// Port of C `has_wine_reserve` (src/main.c:289): whether the x86_64 image in a Mach-O file has a WINE_RESERVE
/// segment.
fn has_wine_reserve(path: &CStr) -> bool {
    x86_header(path, 1 << 16).is_some_and(|(mh, buf)| {
        segments(&mh, &buf)
            .iter()
            .any(|sc| name16(&sc.segname) == b"WINE_RESERVE")
    })
}

/// Port of C `image_low_vmaddr` (src/main.c:310): the lowest address a static x86_64 image maps, __PAGEZERO
/// aside; 0 if there is none.
fn image_low_vmaddr(path: &CStr) -> u64 {
    let Some((mh, buf)) = x86_header(path, 1 << 16) else {
        return 0;
    };
    segments(&mh, &buf)
        .iter()
        .filter(|sc| !(sc.vmaddr == 0 && sc.initprot == 0))
        .map(|sc| sc.vmaddr)
        .min()
        .unwrap_or(0)
}

/// Port of C `is_wine_loader` (src/main.c:330).
fn is_wine_loader(path: &CStr) -> bool {
    let resolved = realpath(path);
    let path = resolved.as_deref().unwrap_or(path);
    let base = basename(path.to_bytes());
    if base == b"wine" || base == b"wine64" {
        return true;
    }
    getenv(c"OCERZ_NO_WINE_SEGMENT_DETECT").is_none() && has_wine_reserve(path)
}

/// Port of C `apply_wine_defaults` (src/main.c:342).
fn apply_wine_defaults(path: &CStr) {
    if !is_wine_loader(path) {
        return;
    }
    crate::mem::WINE_PROCESS.store(1, Relaxed);
    let preload = getenv(c"OCERZ_PRELOAD_OBJC");
    if preload.is_none_or(|p| p == c"1") {
        setenv(
            c"OCERZ_PRELOAD_OBJC",
            c"/AppKit.framework/,/QuartzCore.framework/,/HIToolbox.framework/,/CoreSpotlight.framework/",
        );
    }
}

/// C `MOCK_KEYCHAIN_ARGS` (src/main.c:358).
const MOCK_KEYCHAIN_ARGS: i32 = 512;

/// Port of C `mock_keychain_argv` (src/main.c:360): Steam Helper's arguments with --use-mock-keychain added.
///
/// # Safety
///
/// `argv` must hold `*argc` NUL-terminated strings followed by a null.
unsafe fn mock_keychain_argv(path: &CStr, argc: &mut i32, argv: *mut *mut c_char) -> *mut *mut c_char {
    if basename(path.to_bytes()) != b"Steam Helper"
        || getenv(c"OCERZ_NO_MOCK_KEYCHAIN").is_some()
        || *argc < 1
        || *argc >= MOCK_KEYCHAIN_ARGS
    {
        return argv;
    }
    // SAFETY: per the contract.
    let args = unsafe { core::slice::from_raw_parts(argv, *argc as usize) };
    for &a in &args[1..] {
        // SAFETY: an argument, NUL-terminated.
        let a = unsafe { CStr::from_ptr(a) }.to_bytes();
        if a == b"--use-mock-keychain" || a.starts_with(b"--type=crashpad-handler") {
            return argv;
        }
    }
    let mut out: Vec<*mut c_char> = vec![args[0], c"--use-mock-keychain".as_ptr().cast_mut()];
    out.extend_from_slice(&args[1..]);
    out.push(core::ptr::null_mut());
    *argc += 1;
    Box::leak(out.into_boxed_slice()).as_mut_ptr()
}

/// Port of C `has_x86_64` (src/main.c:384): whether `path` is an x86_64 Mach-O or a universal file with an
/// x86_64 slice.
fn has_x86_64(path: &CStr) -> bool {
    use std::os::unix::fs::FileExt;
    let mut buf = [0u8; 4096];
    let Ok(file) = std::fs::File::open(std::ffi::OsStr::from_bytes(path.to_bytes())) else {
        return false;
    };
    let got = file.read_at(&mut buf, 0).unwrap_or(0);
    if got < 8 {
        return false;
    }
    let magic: u32 = read_at(&buf, 0).unwrap_or(0);
    if magic == MH_MAGIC_64 {
        return read_at::<MachHeader64>(&buf, 0).is_some_and(|mh| mh.cputype == CPU_TYPE_X86_64);
    }
    if magic != FAT_CIGAM {
        return false;
    }
    let n = read_at::<u32>(&buf, 4).unwrap_or(0).swap_bytes();
    let fa_size = core::mem::size_of::<FatArch>();
    (0..n as usize).take_while(|&i| 8 + (i + 1) * fa_size <= got).any(|i| {
        read_at::<FatArch>(&buf, 8 + i * fa_size)
            .is_some_and(|fa| (fa.cputype as u32).swap_bytes() as i32 == CPU_TYPE_X86_64)
    })
}

/// `execv(2)`; returns only on failure.
fn execv(path: &CStr, argv: *const *mut c_char) {
    // SAFETY: a NUL-terminated path and a null-terminated vector of NUL-terminated strings.
    unsafe { libc::execv(path.as_ptr(), argv.cast()) };
}

/// Port of C `run_launch_script` (src/main.c:418).
///
/// A launch script rather than a program.  Steam's %command% for a Source game on the Mac is hl2.sh, which sets
/// DYLD_LIBRARY_PATH and starts the game as `${GAME_DEBUGGER} <game> <args>`.  The script runs as itself with
/// GAME_DEBUGGER naming this ocerz and the flags before the script, so `ocerz -native %command%` serves those games
/// as it serves the rest; a GAME_DEBUGGER already set wins.  The scripts expand it unquoted, so an ocerz path with a
/// space would split: it is refused with a message instead.
///
/// Any other script (Nexuiz.app's executable: set DYLD_LIBRARY_PATH, then `exec "$0"-bin "$@"`) runs on its
/// interpreter's x86_64 slice under this ocerz with the same flags, so the programs it starts are ocerz's to run:
/// run natively, /bin/sh handed the i386 game to the kernel, which refused it ("Bad CPU type in executable").  An
/// interpreter with no x86_64 slice runs the script natively, as before.  -1 when path is not a script.
///
/// # Safety
///
/// `argv` must be the process's null-terminated argument vector and `first < argc`.
unsafe fn run_launch_script(path: &CStr, argv: *mut *mut c_char, first: usize) -> i32 {
    use std::io::Read;
    let mut text = vec![0u8; 65535];
    let Ok(mut f) = std::fs::File::open(std::ffi::OsStr::from_bytes(path.to_bytes())) else {
        return -1;
    };
    let got = f.read(&mut text).unwrap_or(0);
    text.truncate(got);
    if got < 2 || text[0] != b'#' || text[1] != b'!' {
        return -1;
    }
    // The C works on a NUL-terminated copy, so a NUL ends the text.
    if let Some(z) = text.iter().position(|&c| c == 0) {
        text.truncate(z);
    }
    let rest = &text[2..];
    let line = &rest[..rest
        .iter()
        .position(|&c| c == b'\r' || c == b'\n')
        .unwrap_or(rest.len())
        .min(1023)];
    // sscanf(line, " %1023[^ \t] %255[^\n]")
    let is_ws = |c: u8| c == b' ' || (b'\t'..=b'\r').contains(&c);
    let mut p = line.iter().position(|&c| !is_ws(c)).unwrap_or(line.len());
    let istart = p;
    while p < line.len() && line[p] != b' ' && line[p] != b'\t' && p - istart < 1023 {
        p += 1;
    }
    let interp = line[istart..p].to_vec();
    while p < line.len() && is_ws(line[p]) {
        p += 1;
    }
    let mut iarg = if interp.is_empty() {
        Vec::new()
    } else {
        line[p..].iter().take(255).copied().collect::<Vec<_>>()
    };
    while iarg.last().is_some_and(|&c| c == b' ' || c == b'\t') {
        iarg.pop();
    }
    let has = |needle: &[u8]| text.windows(needle.len()).any(|w| w == needle);
    let interp_c = CString::new(interp.clone()).unwrap_or_default();
    // SAFETY: per the contract.
    let args: Vec<*mut c_char> = unsafe {
        let mut v = Vec::new();
        let mut k = 0;
        while !(*argv.add(k)).is_null() {
            v.push(*argv.add(k));
            k += 1;
        }
        v
    };
    if !has(b"$GAME_DEBUGGER")
        && !has(b"${GAME_DEBUGGER")
        && interp.first() == Some(&b'/')
        && has_x86_64(&interp_c)
        && let Some(real) = executable_path().and_then(|s| realpath(&s))
    {
        let iarg_c = CString::new(iarg.clone()).unwrap_or_default();
        let mut nargv: Vec<*mut c_char> = vec![real.as_ptr().cast_mut()];
        nargv.extend_from_slice(&args[1..first]);
        nargv.push(interp_c.as_ptr().cast_mut());
        if !iarg.is_empty() {
            nargv.push(iarg_c.as_ptr().cast_mut());
        }
        nargv.extend_from_slice(&args[first..]);
        nargv.push(core::ptr::null_mut());
        execv(&real, nargv.as_ptr());
    }
    if getenv(c"GAME_DEBUGGER").is_none() {
        let Some(real) = executable_path().and_then(|s| realpath(&s)) else {
            return -1;
        };
        if real.to_bytes().contains(&b' ') {
            ocerz_fatal!(
                "{} is a launch script, which starts its game through GAME_DEBUGGER, and ocerz's path has a \
                 space in it ({}): move ocerz to a path without one\n",
                path.to_string_lossy(),
                real.to_string_lossy()
            );
            return 64;
        }
        let mut debugger = real.to_bytes().to_vec();
        for &a in &args[1..first] {
            debugger.push(b' ');
            // SAFETY: argv strings are NUL-terminated.
            debugger.extend_from_slice(unsafe { CStr::from_ptr(a) }.to_bytes());
        }
        debugger.truncate(libc::PATH_MAX as usize + 255);
        setenv(c"GAME_DEBUGGER", &CString::new(debugger).unwrap_or_default());
    }
    // SAFETY: `first` is inside argv.
    execv(path, unsafe { argv.add(first) });
    ocerz_fatal!("cannot run the launch script {}\n", path.to_string_lossy());
    126
}

/// Port of C `reexec_without_host_insertion` (src/main.c:483): see the module documentation.
fn reexec_without_host_insertion(argv: *mut *mut c_char) {
    let Some(list) = getenv(c"DYLD_INSERT_LIBRARIES") else {
        return;
    };
    if list.is_empty() || getenv(c"OCERZ_GUEST_DYLD_INSERT_LIBRARIES").is_some() {
        return;
    }
    let Some(self_) = executable_path() else { return };
    let list = list.to_owned();
    if setenv(c"OCERZ_GUEST_DYLD_INSERT_LIBRARIES", &list) != 0 {
        return;
    }
    unsetenv(c"DYLD_INSERT_LIBRARIES");
    execv(&self_, argv);
    if let Some(v) = getenv(c"OCERZ_GUEST_DYLD_INSERT_LIBRARIES") {
        setenv(c"DYLD_INSERT_LIBRARIES", v);
    }
    unsetenv(c"OCERZ_GUEST_DYLD_INSERT_LIBRARIES");
}

/// Port of C `restore_guest_insertion` (src/main.c:500).
fn restore_guest_insertion() {
    let Some(list) = getenv(c"OCERZ_GUEST_DYLD_INSERT_LIBRARIES") else {
        return;
    };
    setenv(c"DYLD_INSERT_LIBRARIES", list);
    unsetenv(c"OCERZ_GUEST_DYLD_INSERT_LIBRARIES");
}

/// The VM of the process (C `static OcerzVM vm` in main).
static VM: RacyCell<Vm> = RacyCell::new(
    // SAFETY: all-zero bytes are a valid `Vm`, as for the C static.
    unsafe { core::mem::zeroed() },
);

unsafe extern "C" {
    fn pthread_setcancelstate(state: i32, oldstate: *mut i32) -> i32;
}

/// C `PTHREAD_CANCEL_DISABLE`.
const PTHREAD_CANCEL_DISABLE: i32 = 0;

/// Port of C `main` (src/main.c:528): the command line and the entry point.
///
/// # Safety
///
/// `argc` and `argv` must be the process's arguments as the C runtime passes them.
pub unsafe fn main(argc: i32, argv: *mut *mut c_char) -> i32 {
    // A panic ends the process wherever it happens, as a failed assert did in C.  The release profile unwinds only so
    // that a native exception can pass through Rust frames to the handler that catches it.
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(info);
        std::process::abort();
    }));
    // SAFETY: per the contract.
    unsafe { main_inner(argc, argv) }
}

/// Argument `k`.
///
/// # Safety
///
/// `k` must be below `argc`.
unsafe fn arg<'a>(argv: *mut *mut c_char, k: usize) -> &'a CStr {
    // SAFETY: per the contract.
    unsafe { CStr::from_ptr(*argv.add(k)) }
}

unsafe fn main_inner(argc: i32, argv: *mut *mut c_char) -> i32 {
    let argc_u = argc.max(0) as usize;
    // SAFETY (whole function): `argv` holds `argc` NUL-terminated strings and a null, per the contract.
    // SAFETY: there are at least two arguments.
    if argc >= 2 && unsafe { arg(argv, 1) } == c"-hold-cache" {
        // Before anything else: it is no launch.
        // SAFETY: the program's own arguments.
        return unsafe { crate::cache_holder::cache_holder_main(argc, argv) };
    }
    if let Some(ef) = getenv(c"OCERZ_STDERR_FILE").filter(|e| !e.is_empty()) {
        // SAFETY: open(2)/dup2(2)/close(2) on descriptors this process owns.
        unsafe {
            let efd = libc::open(ef.as_ptr(), libc::O_WRONLY | libc::O_CREAT | libc::O_APPEND, 0o644);
            if efd >= 0 {
                libc::dup2(efd, 2);
                libc::close(efd);
            }
        }
    }
    crate::vm::diag_init();
    reexec_without_host_insertion(argv);
    restore_guest_insertion();
    if getenv(c"OCERZ_HOSTMASKLOG").is_some() {
        // SAFETY: reading the calling thread's signal mask.
        unsafe {
            let mut hm: libc::sigset_t = 0;
            let mut hv: u32 = 0;
            if libc::pthread_sigmask(libc::SIG_BLOCK, core::ptr::null(), &raw mut hm) == 0 {
                for sg in 1..32 {
                    if libc::sigismember(&raw const hm, sg) == 1 {
                        hv |= 1 << sg;
                    }
                }
            }
            diag!(
                "ocerz: HOSTMASK-START[{}] mask={} argv1={}\n",
                libc::getpid(),
                Hx(u64::from(hv)),
                if argc > 1 {
                    arg(argv, 1).to_string_lossy()
                } else {
                    "".into()
                }
            );
        }
    }
    if getenv(c"OCERZ_EXECLOG").is_some() {
        let mut line = String::new();
        // SAFETY: getpid(2)/getppid(2).
        line.push_str(&format!(
            "ocerz: EXECSTART[{}<-{}]",
            // SAFETY: getpid(2) has no preconditions.
            unsafe { libc::getpid() },
            // SAFETY: getppid(2) has no preconditions.
            unsafe { libc::getppid() }
        ));
        for k in 0..argc_u {
            // SAFETY: `k < argc`.
            let a = unsafe { *argv.add(k) };
            line.push(' ');
            // SAFETY: a NUL-terminated string.
            line.push_str(&if a.is_null() {
                "(null)".into()
            } else {
                // SAFETY: an argument, NUL-terminated.
                unsafe { CStr::from_ptr(a) }.to_string_lossy()
            });
        }
        let env = environ();
        let (mut envc, mut noexec, mut reserve, mut socket) = (0i32, -1i32, -1i32, -1i32);
        // SAFETY: `environ` is null-terminated.
        while unsafe { !(*env.add(envc as usize)).is_null() } {
            // SAFETY: as above.
            let e = unsafe { CStr::from_ptr(*env.add(envc as usize)) }.to_bytes();
            if e.starts_with(b"WINELOADERNOEXEC=") {
                noexec = envc;
            } else if e.starts_with(b"WINEPRELOADRESERVE=") {
                reserve = envc;
            } else if e.starts_with(b"WINESERVERSOCKET=") {
                socket = envc;
            }
            envc += 1;
        }
        diag!("{} envc={} wine_env={}/{}/{}\n", line, envc, noexec, reserve, socket);
    }
    {
        let mut summary: Vec<u8> = Vec::new();
        for k in 1..argc_u {
            if summary.len() >= 255 {
                break;
            }
            // SAFETY: `k < argc`.
            let b = basename(unsafe { arg(argv, k) }.to_bytes());
            if !summary.is_empty() {
                summary.push(b' ');
            }
            summary.extend_from_slice(b);
        }
        summary.truncate(255);
        // SAFETY: main runs before any other thread reads the summary.
        let dst = unsafe { &mut *CMDLINE_SUMMARY.get() };
        for (d, &c) in dst.iter_mut().zip(summary.iter()) {
            *d = c as c_char;
        }
        dst[summary.len()] = 0;
    }
    let mut trace = 0;
    let mut strace = 0;
    let mut nojit = false;
    let mut mode_from_flag = false;
    let mut aot = 0;
    let mut load_path: Option<&CStr> = None;
    setenv(c"MallocNanoZone", c"0");
    let mut i = 1usize;
    if argc == 2 {
        // SAFETY: `argc == 2`.
        let a = unsafe { arg(argv, 1) };
        if a == c"version" || a == c"-version" || a == c"--version" {
            println!(
                "{} {}",
                crate::version::PROJECT.to_string_lossy(),
                crate::version::VERSION.to_string_lossy()
            );
            return 0;
        }
    }
    // SAFETY: `argc >= 2`.
    if argc >= 2 && unsafe { arg(argv, 1) } == c"-report" {
        let self_ = executable_path();
        // SAFETY: the program's own arguments.
        let sp = self_.as_ref().map_or(unsafe { *argv }.cast_const(), |s| s.as_ptr());
        // SAFETY: the report takes the remaining arguments.
        return unsafe { crate::report::report_main(sp, argc - 2, argv.add(2)) };
    }
    while i < argc_u {
        // SAFETY: `i < argc`.
        let a = unsafe { arg(argv, i) };
        if a.to_bytes().first() != Some(&b'-') {
            break;
        }
        match a.to_bytes() {
            b"--" => {
                i += 1;
                break;
            }
            b"-v" => {
                VERBOSE.fetch_add(1, Relaxed);
            }
            b"-trace" => trace = 1,
            b"-strace" => strace = 1,
            b"-no-jit" => nojit = true,
            b"-native" => {
                MODE.store(MODE_NATIVE as i32, Relaxed);
                mode_from_flag = true;
            }
            b"-cache" => {
                MODE.store(MODE_CACHE as i32, Relaxed);
                mode_from_flag = true;
            }
            b"-check" => {
                crate::dyld::NATIVE_CHECK.store(1, Relaxed);
                MODE.store(MODE_NATIVE as i32, Relaxed);
                mode_from_flag = true;
            }
            b"-fex" => {
                setenv(c"OCERZ_FEX", c"1");
            }
            b"-path" if i + 1 < argc_u => {
                i += 1;
                // SAFETY: `i < argc`.
                load_path = Some(unsafe { arg(argv, i) });
            }
            b"-aot" => aot = 1,
            b"-aot-deps" => aot = 2,
            b"-aot-all" => aot = 3,
            _ => {
                usage();
                return 64;
            }
        }
        i += 1;
    }
    // -fex, or OCERZ_FEX=1, which -fex sets so that the programs a guest starts run on FEXCore as well.
    if getenv(c"OCERZ_FEX").is_some_and(|f| !f.is_empty() && f != c"0") {
        #[cfg(feature = "fex")]
        {
            if let Err(needs) = crate::fex::fex_supported() {
                ocerz_fatal!("-fex needs {}; run without it to use ocerz's own translator\n", needs);
                return 64;
            }
            crate::fex::install_engine();
        }
        #[cfg(not(feature = "fex"))]
        {
            ocerz_fatal!(
                "this ocerz was built without FEXCore, so it has no -fex (cargo build --features fex builds it in)\n"
            );
            return 64;
        }
    }
    if !mode_from_flag && let Some(mode_env) = getenv(c"OCERZ_MODE").filter(|m| !m.is_empty()) {
        match mode_env.to_bytes() {
            b"native" => MODE.store(MODE_NATIVE as i32, Relaxed),
            b"cache" => MODE.store(MODE_CACHE as i32, Relaxed),
            _ => {
                ocerz_fatal!(
                    "unknown OCERZ_MODE value '{}', want native or cache\n",
                    mode_env.to_string_lossy()
                );
                return 64;
            }
        }
    }
    let native = || MODE.load(Relaxed) == MODE_NATIVE as i32;
    ocerz_log!("mode: {}\n", if native() { "native" } else { "cache" });
    // The main thread runs guest code too: the host may cancel it only where native mode's bridge lets it
    // (sysbridge, sys_cancel_open).
    // SAFETY: pthread_setcancelstate(3) for the calling thread.
    unsafe { pthread_setcancelstate(PTHREAD_CANCEL_DISABLE, core::ptr::null_mut()) };
    // SAFETY: read on the main thread before any other thread exists.
    let engine = unsafe { crate::vm::ENGINE_RUN.read() }.is_some();
    if !engine {
        crate::cpu::afp_enable();
    }
    // SAFETY: the program's own arguments, which the C runtime ends with a null.
    let self_path = || executable_path().unwrap_or_else(|| unsafe { arg(argv, 0) }.to_owned());
    if aot == 3 && i >= argc_u {
        return aot_all(&self_path());
    }
    if i >= argc_u || aot == 3 {
        usage();
        return 64;
    }
    if aot != 0 {
        let avm = Box::leak(Box::new(Vm::default()));
        // SAFETY: a fresh VM.
        unsafe { crate::vm::vm_init(avm) };
        avm.jit_enabled = i32::from(!nojit && getenv(c"OCERZ_NOJIT").is_none());
        avm.jit_plain_mem
            .store(i32::from(getenv(c"OCERZ_NO_PLAIN_MEM").is_none()), Relaxed);
        crate::cpu::hwtso_enable();
        // SAFETY: the remaining arguments.
        let images = unsafe { core::slice::from_raw_parts_mut(argv.add(i), argc_u - i) };
        // SAFETY: the VM made above and the program's own list of images.
        return unsafe { aot_main(avm, images, aot == 2, &self_path()) };
    }
    // SAFETY: `i < argc`.
    let mut load_path: &CStr = load_path.unwrap_or(unsafe { arg(argv, i) });
    if let Some(exe) = crate::bundle::bundle_executable(load_path.to_bytes(), libc::PATH_MAX as usize) {
        let exe: &'static CStr = Box::leak(CString::new(exe).unwrap_or_default().into_boxed_c_str());
        // SAFETY: `i < argc`; the replacement lives for the process.
        unsafe {
            if core::ptr::eq(load_path.as_ptr(), *argv.add(i)) {
                *argv.add(i) = exe.as_ptr().cast_mut();
            }
        }
        load_path = exe;
    }
    // SAFETY: per the contract.
    let script = unsafe { run_launch_script(load_path, argv, i) };
    if script >= 0 {
        return script;
    }
    // SAFETY: NUL-terminated paths.
    let peek = || unsafe { crate::dyld::peek_dynamic(load_path.as_ptr()) };
    // SAFETY: a NUL-terminated path.
    let is_i386 = || unsafe { crate::m32_dyld::m32_is_i386(load_path.as_ptr()) } != 0;
    // An i386 program has no x86 shared cache to map and crosses into arm64 frameworks on every call, so it runs in
    // native mode unless asked otherwise.  Cache mode's NaN results from FPCR.AH cost it two FPCR writes per call
    // (about 17 ns on an M5), more than the checks they save: Nexuiz's benchmark demo took 8% more cycles.
    if !mode_from_flag && getenv(c"OCERZ_MODE").is_none_or(|m| m.is_empty()) && !native() && peek() == -2 && is_i386() {
        MODE.store(MODE_NATIVE as i32, Relaxed);
        crate::cpu::afp_enable();
    }
    // Native mode's FPCR.AH is for 64-bit code; an i386 program keeps the checks however native mode was chosen.
    if crate::cpu::AFP_CROSSING.load(Relaxed) != 0 && peek() == -2 && is_i386() {
        crate::cpu::afp_off_i386();
    }

    apply_wine_defaults(load_path);

    if VERBOSE.load(Relaxed) >= 2 {
        trace = 1;
    }

    // SAFETY: the process's VM, set up here on the main thread before anything else uses it.
    let vm = unsafe { &mut *VM.get() };
    // SAFETY: as above.
    unsafe { crate::vm::vm_init(vm) };
    vm.trace = trace;
    vm.strace = strace;
    vm.jit_enabled = i32::from(!nojit && getenv(c"OCERZ_NOJIT").is_none() && !engine);
    // SAFETY: written above on this thread.
    let summary = unsafe { CStr::from_ptr((*CMDLINE_SUMMARY.get()).as_ptr()) }
        .to_bytes()
        .to_vec();
    let in_summary = |s: &[u8]| s.is_empty() || summary.windows(s.len()).any(|w| w == s);
    if getenv(c"OCERZ_STRACE_EXE").is_some_and(|sx| !sx.is_empty() && in_summary(sx.to_bytes())) {
        vm.strace = 1;
    }
    if let Some(ev) = getenv(c"OCERZ_EXE_ENV") {
        let spec = &ev.to_bytes()[..ev.to_bytes().len().min(1023)];
        for rule in spec.split(|&c| c == b';').filter(|r| !r.is_empty()) {
            let Some(colon) = rule.iter().position(|&c| c == b':') else {
                continue;
            };
            let (name, kvs) = (&rule[..colon], &rule[colon + 1..]);
            if name.is_empty() || !in_summary(name) {
                continue;
            }
            for kv in kvs.split(|&c| c == b',').filter(|k| !k.is_empty()) {
                let Some(eq) = kv.iter().position(|&c| c == b'=') else {
                    continue;
                };
                let (Ok(k), Ok(v)) = (CString::new(&kv[..eq]), CString::new(&kv[eq + 1..])) else {
                    continue;
                };
                setenv(&k, &v);
                diag!(
                    "ocerz: EXE-ENV {}={} for '{}'\n",
                    k.to_string_lossy(),
                    v.to_string_lossy(),
                    String::from_utf8_lossy(&summary)
                );
            }
        }
    }
    crate::syscall::bigring_init();
    if getenv(c"OCERZ_NOJIT_EXE").is_some_and(|nx| !nx.is_empty() && in_summary(nx.to_bytes())) {
        vm.jit_enabled = 0;
        diag!(
            "ocerz: NOJIT-EXE interpreting '{}'\n",
            String::from_utf8_lossy(&summary)
        );
    }

    crate::cpu::hwtso_enable(); // after OCERZ_EXE_ENV, before any guest code (cpu.rs)
    let dynamic = peek();
    let gargc = argc - i as i32;
    // SAFETY: the guest's arguments start at `i`.
    let gargv = unsafe { argv.add(i) };
    if dynamic == -2 {
        if is_i386() {
            // SAFETY: per the contract; the snapshot lives for the process.
            return unsafe { crate::m32::m32_run(vm, load_path.as_ptr(), gargc, gargv, env_snapshot(environ())) };
        }
        ocerz_fatal!(
            "{} has no x86_64 slice: it is not an Intel program, so there is nothing to translate\n",
            load_path.to_string_lossy()
        );
        return 64;
    }
    if dynamic < 0 {
        ocerz_fatal!("cannot read {}\n", load_path.to_string_lossy());
        return 65;
    }
    if crate::dyld::NATIVE_CHECK.load(Relaxed) != 0 && (!native() || is_i386()) {
        ocerz_fatal!(
            "-check looks at a 64-bit Intel program in native mode; {}\n",
            if !native() {
                "it does not apply in cache mode"
            } else {
                "this one is 32-bit (m32)"
            }
        );
        return 64;
    }
    if dynamic == 0 && native() {
        ocerz_fatal!(
            "native mode cannot run the static image {}\n",
            load_path.to_string_lossy()
        );
        return 64;
    }
    vm.jit_plain_mem
        .store(i32::from(getenv(c"OCERZ_NO_PLAIN_MEM").is_none()), Relaxed);

    if dynamic != 0 {
        let mut gargc = gargc;
        // SAFETY: per the contract.
        let gargv = unsafe { mock_keychain_argv(load_path, &mut gargc, gargv) };
        // SAFETY: per the contract; the snapshot lives for the process.
        return unsafe { crate::dyld::dyld_run(vm, load_path.as_ptr(), gargc, gargv, env_snapshot(environ())) };
    }

    // FEXCore runs guest code at its own addresses, so a static image under -fex gets identity memory reserved
    // where the image wants to be.
    let r = if engine {
        crate::mem::mem_init_identity_at(image_low_vmaddr(load_path), 32u64 << 30)
    } else {
        crate::mem::mem_init(0x1_0000_0000, 0x9_0000_0000)
    };
    if r != OK {
        return 70;
    }

    // SAFETY: a NUL-terminated path and the VM's image.
    if unsafe { crate::loader::load_image(load_path.as_ptr(), &raw mut vm.image) } != OK {
        ocerz_fatal!("cannot load {}\n", load_path.to_string_lossy());
        return 65;
    }

    // SAFETY: per the contract.
    if unsafe { crate::stack::setup_stack(vm, &raw const vm.image, gargc, gargv, environ()) } != OK {
        ocerz_fatal!("cannot build guest stack\n");
        return 70;
    }

    vm.cpu.rip = vm.image.entry;
    // SAFETY: the VM is set up.
    unsafe { crate::vm::vm_run(vm) }
}
