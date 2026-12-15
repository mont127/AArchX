//! The cache holder.  Mapping the x86_64 shared cache's files costs a launch 0.05 ms while some other process has
//! them mapped and 1.5-4 ms once none has (a busy Mac: the kernel builds each file's memory object anew), where
//! Rosetta's shared region costs a launch nothing: uname -m 11.6 ms against 8.7, perl -e 1 15.3 against 12.0.  So a
//! cache-mode launch sees that a holder runs: `ocerz -hold-cache`, a process that maps every file of the cache
//! read-only, touches none of their pages, and exits once no launch has come for ten minutes or the cache's file
//! is not the one it holds any more.  It holds the translation cache's store too, its index and its data files,
//! whose 64 MB index alone costs a launch 0.25-0.4 ms to map when nothing else has it: every 30 seconds it maps
//! the files that came since and lets go of those deleted or replaced, so a store emptied for space is not kept
//! on the disk.  It keeps a lock on a file in the user's temporary directory named for the cache's UUID and the
//! store's path, which a launch tries: held means a holder runs, and the launch only sets the file's time, which
//! is how the holder knows launches still come; free means none does, and the launch starts one.  The holder is
//! never the launch's child, or a guest waiting for all its children would wait ten minutes for it: the launch
//! spawns a first process, which forks the holder off in a session of its own and exits, and reaps that one at
//! once.  OCERZ_NO_CACHE_HOLDER=1 starts none (the tests set it), OCERZ_CACHE_HOLDER_IDLE=<seconds> is how long
//! a holder waits for a launch (600), OCERZ_CACHE_HOLDER_DIR=<dir> puts its lock there and not in the user's
//! temporary directory.

#[allow(unused_imports)]
use crate::prelude::*;
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicPtr, AtomicUsize, Ordering};

unsafe extern "C" {
    fn _NSGetExecutablePath(buf: *mut c_char, bufsize: *mut u32) -> i32;
}

const HOLDER_STEM: &str = "dyld_shared_cache_x86_64";
const HOLDER_MAX_FILES: i32 = 16;
const PATH_MAX: usize = libc::PATH_MAX as usize;

/// Copies `s` to `out` as snprintf would: truncated to `n - 1` bytes, NUL-terminated.
unsafe fn put(out: *mut c_char, n: usize, s: &[u8]) {
    if n == 0 {
        return;
    }
    let l = s.len().min(n - 1);
    // SAFETY: `out` has room for `n` bytes, as the caller guarantees.
    unsafe {
        core::ptr::copy_nonoverlapping(s.as_ptr(), out as *mut u8, l);
        *out.add(l) = 0;
    }
}

unsafe fn holder_lock_path(uuid: *const u8, store: *const c_char, out: *mut c_char, n: usize) -> i32 {
    let mut tmp: Vec<u8>;
    let d = crate::util::getenv(c"OCERZ_CACHE_HOLDER_DIR");
    let l: usize;
    match d {
        Some(d) if !d.to_bytes().is_empty() => {
            // strlcpy truncates to the buffer and returns the source length.
            l = d.to_bytes().len() + 1;
            tmp = d.to_bytes().to_vec();
        }
        _ => {
            let mut buf = [0 as c_char; PATH_MAX];
            // SAFETY: `buf` is a writable buffer of the size passed.
            l = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, buf.as_mut_ptr(), PATH_MAX) };
            // SAFETY: confstr NUL-terminates what it wrote.
            tmp = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_bytes().to_vec();
        }
    }
    if l < 2 || l > PATH_MAX {
        return 0;
    }
    let last = tmp[l - 2];
    let mut s: Vec<u8> = Vec::new();
    s.append(&mut tmp);
    if last != b'/' {
        s.push(b'/');
    }
    s.extend_from_slice(b"ocerz-cache-holder-");
    let mut k = s.len();
    let mut i = 0;
    while i < 16 && k + 3 < n {
        // SAFETY: `uuid` points to 16 readable bytes, as the caller guarantees.
        let b = unsafe { *uuid.add(i) };
        s.extend_from_slice(format!("{b:02x}").as_bytes());
        k += 2;
        i += 1;
    }
    let mut h: u64 = 0xcbf29ce484222325;
    // SAFETY: `store` is a NUL-terminated string, as the caller guarantees.
    for &c in unsafe { CStr::from_ptr(store) }.to_bytes() {
        h = (h ^ c as u64).wrapping_mul(0x100000001b3);
    }
    if k + 18 < n {
        s.extend_from_slice(format!("-{h:016x}").as_bytes());
        k += 17;
    }
    // SAFETY: `out` has room for `n` bytes, as the caller guarantees.
    unsafe { put(out, n, &s) };
    (k > 0 && k < n) as i32
}

/// Port of C `ocerz_cache_holder_note`.
///
/// # Safety
///
/// `uuid` points to 16 bytes and `dir` to a NUL-terminated string, or either is null.
pub unsafe fn cache_holder_note(uuid: *const u8, dir: *const c_char) {
    if uuid.is_null() || dir.is_null() || crate::util::getenv(c"OCERZ_NO_CACHE_HOLDER").is_some() {
        return;
    }
    let mut lock = [0 as c_char; PATH_MAX];
    let mut store = [0 as c_char; PATH_MAX];
    // SAFETY: every buffer is PATH_MAX bytes and every C string handed to libc is NUL-terminated.
    unsafe {
        if crate::tcache::tcache_store_path(store.as_mut_ptr(), PATH_MAX) == 0 {
            put(store.as_mut_ptr(), PATH_MAX, b"-");
        }
        if holder_lock_path(uuid, store.as_ptr(), lock.as_mut_ptr(), PATH_MAX) == 0 {
            return;
        }
        let fd = libc::open(
            lock.as_ptr(),
            libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            0o600,
        );
        if fd < 0 {
            return;
        }
        if libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) != 0 {
            libc::futimes(fd, core::ptr::null()); // a holder runs: a launch came
            libc::close(fd);
            return;
        }
        libc::close(fd);
        let mut self_path = [0 as c_char; PATH_MAX];
        let mut sz: u32 = PATH_MAX as u32;
        if _NSGetExecutablePath(self_path.as_mut_ptr(), &mut sz) != 0 {
            return;
        }
        let ie = crate::util::getenv(c"OCERZ_CACHE_HOLDER_IDLE");
        let ie_v = ie.map_or(0, |v| libc::atoi(v.as_ptr()));
        let idle = std::ffi::CString::new(format!("{}", if ie_v > 0 { ie_v } else { 600 })).unwrap();
        let args: [*mut c_char; 7] = [
            self_path.as_mut_ptr(),
            c"-hold-cache".as_ptr() as *mut c_char,
            lock.as_mut_ptr(),
            dir as *mut c_char,
            idle.as_ptr() as *mut c_char,
            store.as_mut_ptr(),
            core::ptr::null_mut(),
        ];
        let env: [*mut c_char; 1] = [core::ptr::null_mut()];
        let mut fa: libc::posix_spawn_file_actions_t = core::mem::zeroed();
        let mut at: libc::posix_spawnattr_t = core::mem::zeroed();
        if libc::posix_spawn_file_actions_init(&mut fa) != 0 {
            return;
        }
        if libc::posix_spawnattr_init(&mut at) != 0 {
            libc::posix_spawn_file_actions_destroy(&mut fa);
            return;
        }
        libc::posix_spawn_file_actions_addopen(&mut fa, 0, c"/dev/null".as_ptr(), libc::O_RDONLY, 0);
        libc::posix_spawn_file_actions_addopen(&mut fa, 1, c"/dev/null".as_ptr(), libc::O_WRONLY, 0);
        libc::posix_spawn_file_actions_addopen(&mut fa, 2, c"/dev/null".as_ptr(), libc::O_WRONLY, 0);
        let mut none: libc::sigset_t = core::mem::zeroed();
        let mut all: libc::sigset_t = core::mem::zeroed();
        libc::sigemptyset(&mut none);
        libc::sigfillset(&mut all);
        libc::posix_spawnattr_setsigmask(&mut at, &none);
        libc::posix_spawnattr_setsigdefault(&mut at, &all);
        libc::posix_spawnattr_setflags(
            &mut at,
            (libc::POSIX_SPAWN_CLOEXEC_DEFAULT | libc::POSIX_SPAWN_SETSIGMASK | libc::POSIX_SPAWN_SETSIGDEF) as i16,
        );
        let mut pid: libc::pid_t = 0;
        if libc::posix_spawn(&mut pid, self_path.as_ptr(), &fa, &at, args.as_ptr(), env.as_ptr()) == 0 {
            while libc::waitpid(pid, core::ptr::null_mut(), 0) < 0 && *libc::__error() == libc::EINTR {}
        }
        libc::posix_spawnattr_destroy(&mut at);
        libc::posix_spawn_file_actions_destroy(&mut fa);
    }
}

/// A file the holder keeps mapped, known by its inode so that a replaced one is let go.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HeldFile {
    pub dev: i32,
    pub ino: u64,
    pub p: *mut c_void,
    pub len: usize,
    pub name: [c_char; 24],
}

const _: () = {
    assert!(core::mem::offset_of!(HeldFile, dev) == 0);
    assert!(core::mem::offset_of!(HeldFile, ino) == 8);
    assert!(core::mem::offset_of!(HeldFile, p) == 16);
    assert!(core::mem::offset_of!(HeldFile, len) == 24);
    assert!(core::mem::offset_of!(HeldFile, name) == 32);
    assert!(core::mem::size_of::<HeldFile>() == 56);
    assert!(core::mem::align_of::<HeldFile>() == 8);
};

impl Default for HeldFile {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// The holder is a single-threaded process; these are only touched from `cache_holder_main`.
static G_HELD: AtomicPtr<HeldFile> = AtomicPtr::new(core::ptr::null_mut());
static G_NHELD: AtomicUsize = AtomicUsize::new(0);
static G_CAPHELD: AtomicUsize = AtomicUsize::new(0);

unsafe fn held_map(path: *const c_char, name: *const c_char) -> i32 {
    // SAFETY: `path` and `name` are NUL-terminated strings; the table is only touched by the holder's one thread.
    unsafe {
        let f = libc::open(path, libc::O_RDONLY | libc::O_CLOEXEC);
        let mut st: libc::stat = core::mem::zeroed();
        if f < 0 {
            return 0;
        }
        let mut ok = 0;
        let held_name_len = core::mem::size_of::<[c_char; 24]>();
        if libc::fstat(f, &mut st) == 0 && st.st_size > 0 && libc::strlen(name) < held_name_len {
            let nheld = G_NHELD.load(Ordering::Relaxed);
            for i in 0..nheld {
                let h = G_HELD.load(Ordering::Relaxed).add(i);
                if (*h).dev == st.st_dev && (*h).ino == st.st_ino {
                    libc::close(f);
                    return 1;
                }
            }
            if nheld == G_CAPHELD.load(Ordering::Relaxed) {
                let capheld = G_CAPHELD.load(Ordering::Relaxed);
                let cap = if capheld != 0 { 2 * capheld } else { 64 };
                let v = libc::realloc(
                    G_HELD.load(Ordering::Relaxed) as *mut c_void,
                    cap * core::mem::size_of::<HeldFile>(),
                ) as *mut HeldFile;
                if v.is_null() {
                    libc::close(f);
                    return 0;
                }
                G_HELD.store(v, Ordering::Relaxed);
                G_CAPHELD.store(cap, Ordering::Relaxed);
            }
            let p = libc::mmap(
                core::ptr::null_mut(),
                st.st_size as usize,
                libc::PROT_READ,
                libc::MAP_SHARED,
                f,
                0,
            );
            if p != libc::MAP_FAILED {
                let h = G_HELD.load(Ordering::Relaxed).add(G_NHELD.load(Ordering::Relaxed));
                G_NHELD.store(nheld + 1, Ordering::Relaxed);
                (*h).dev = st.st_dev;
                (*h).ino = st.st_ino;
                (*h).p = p;
                (*h).len = st.st_size as usize;
                libc::strcpy((*h).name.as_mut_ptr(), name); // strlen(name) < 24 was checked
                ok = 1;
            }
        }
        libc::close(f);
        ok
    }
}

/// The store's index and data files that came since the last look; those deleted or replaced let go.
unsafe fn held_store(store: *const c_char) {
    // SAFETY: `store` is a NUL-terminated string; the table is only touched by the holder's one thread.
    unsafe {
        let store_s = CStr::from_ptr(store).to_string_lossy().into_owned();
        let mut i = 0;
        while i < G_NHELD.load(Ordering::Relaxed) {
            let held = G_HELD.load(Ordering::Relaxed);
            let h = held.add(i);
            let name = CStr::from_ptr((*h).name.as_ptr()).to_string_lossy().into_owned();
            let path = std::ffi::CString::new(format!("{store_s}/{name}")).unwrap();
            let mut st: libc::stat = core::mem::zeroed();
            if libc::stat(path.as_ptr(), &mut st) != 0 || st.st_ino != (*h).ino || st.st_dev != (*h).dev {
                libc::munmap((*h).p, (*h).len);
                let n = G_NHELD.load(Ordering::Relaxed) - 1;
                G_NHELD.store(n, Ordering::Relaxed);
                *h = *held.add(n);
            } else {
                i += 1;
            }
        }
        let d = libc::opendir(store);
        while !d.is_null() {
            let e = libc::readdir(d);
            if e.is_null() {
                break;
            }
            let dname = CStr::from_ptr((*e).d_name.as_ptr());
            let nb = dname.to_bytes();
            let l = nb.len();
            if nb != b"index" && !(l > 5 && nb.starts_with(b"d-") && nb.ends_with(b".td")) {
                continue;
            }
            let path = std::ffi::CString::new(format!("{store_s}/{}", dname.to_string_lossy())).unwrap();
            held_map(path.as_ptr(), dname.as_ptr());
        }
        if !d.is_null() {
            libc::closedir(d);
        }
    }
}

/// Port of C `ocerz_cache_holder_main`.
///
/// # Safety
///
/// `argv` points to `argc` NUL-terminated strings.
pub unsafe fn cache_holder_main(argc: i32, argv: *mut *mut c_char) -> i32 {
    if argc < 5 {
        return 64;
    }
    // SAFETY: `argv` has `argc` valid entries; every libc call gets NUL-terminated strings.
    unsafe {
        let lock = *argv.add(2);
        let dir = CStr::from_ptr(*argv.add(3)).to_string_lossy().into_owned();
        let store: *const c_char = if argc > 5 && CStr::from_ptr(*argv.add(5)).to_bytes() != b"-" {
            *argv.add(5)
        } else {
            core::ptr::null()
        };
        let mut idle = libc::atoi(*argv.add(4));
        if idle <= 0 {
            idle = 600;
        }
        let pid = libc::fork();
        if pid != 0 {
            libc::_exit((pid < 0) as i32);
        }
        libc::setsid();
        libc::setpriority(libc::PRIO_PROCESS, 0, 10);
        let fd = libc::open(
            lock,
            libc::O_RDWR | libc::O_CREAT | libc::O_CLOEXEC | libc::O_NOFOLLOW,
            0o600,
        );
        if fd < 0 || libc::flock(fd, libc::LOCK_EX | libc::LOCK_NB) != 0 {
            libc::_exit(0);
        }
        let mut held = 0;
        let mut first: libc::stat = core::mem::zeroed();
        for i in 0..HOLDER_MAX_FILES {
            let path = if i != 0 {
                format!("{dir}{HOLDER_STEM}.{i:02}")
            } else {
                format!("{dir}{HOLDER_STEM}")
            };
            let path = std::ffi::CString::new(path).unwrap();
            let f = libc::open(path.as_ptr(), libc::O_RDONLY | libc::O_CLOEXEC);
            let mut st: libc::stat = core::mem::zeroed();
            if f < 0 {
                break;
            }
            if libc::fstat(f, &mut st) == 0
                && st.st_size > 0
                && libc::mmap(
                    core::ptr::null_mut(),
                    st.st_size as usize,
                    libc::PROT_READ,
                    libc::MAP_PRIVATE,
                    f,
                    0,
                ) != libc::MAP_FAILED
            {
                if held == 0 {
                    first = st;
                }
                held += 1;
            }
            libc::close(f);
        }
        if held == 0 {
            libc::_exit(0);
        }
        if !store.is_null() {
            held_store(store);
        }
        let line = format!("{}\n", libc::getpid());
        if libc::ftruncate(fd, 0) == 0 {
            let _ = libc::pwrite(fd, line.as_ptr() as *const c_void, line.len(), 0);
        }
        libc::futimes(fd, core::ptr::null());
        let path = std::ffi::CString::new(format!("{dir}{HOLDER_STEM}")).unwrap();
        loop {
            libc::sleep(if idle < 60 {
                (if idle > 1 { idle / 2 } else { 1 }) as u32
            } else {
                30
            });
            let mut st: libc::stat = core::mem::zeroed();
            let mut now: libc::stat = core::mem::zeroed();
            if libc::fstat(fd, &mut st) != 0 || libc::time(core::ptr::null_mut()) - st.st_mtime >= idle as libc::time_t
            {
                libc::_exit(0);
            }
            if libc::stat(path.as_ptr(), &mut now) != 0 || now.st_ino != first.st_ino || now.st_dev != first.st_dev {
                libc::_exit(0);
            }
            if !store.is_null() {
                held_store(store);
            }
        }
    }
}
