//! libSystem's specials, signals, threads, images and raw system calls.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;

use ocerz::m32::{M32_GL_ARRAY, M32_GL_BIND, M32_GL_BIND_VAO, M32_GL_ELEMENT, M32_GL_NONE};
use ocerz::m32_gl::{m32_gl_bound, m32_gl_ptr, m32_gl_ptr_kind};
use ocerz::m32_handle::{m32_handle, m32_host};
use ocerz::m32_image::{M32_MAX_IMAGES, M32Image};
use ocerz::m32_libsystem::{M32_SIG_PENDING, m32_page_size, m32_signals_deliver, m32_special_data};

use crate::*;

unsafe extern "C" {
    static __stdinp: *mut c_void;
    static __stdoutp: *mut c_void;
    static __stderrp: *mut c_void;
    static mut optreset: c_int;
    static mut optind: c_int;
}

/// `code` with each address written over its placeholder's four bytes.
fn patched<const N: usize>(mut code: [u8; N], at: &[(usize, u32)]) -> [u8; N] {
    for &(off, v) in at {
        code[off..off + 4].copy_from_slice(&v.to_le_bytes());
    }
    code
}

/// A new temporary file from an `XXXXXX` template: its path and descriptor.
pub fn temp_file(template: &CStr) -> Option<(CString, c_int)> {
    let path = template.to_owned().into_raw();
    let fd = unsafe { libc::mkstemp(path) };
    let path = unsafe { CString::from_raw(path) };
    (fd >= 0).then_some((path, fd))
}

pub fn write_fd(fd: c_int, b: &[u8]) {
    let n = unsafe { libc::write(fd, b.as_ptr().cast(), b.len()) };
    assert_eq!(n, b.len() as isize, "a write to a test's own descriptor");
}

pub fn close(fd: c_int) {
    unsafe { libc::close(fd) };
}

pub fn unlink(path: &CStr) {
    unsafe { libc::unlink(path.as_ptr()) };
}

pub fn contents(path: &CStr) -> Vec<u8> {
    let mut v = Vec::new();
    if let Ok(mut f) = std::fs::File::open(std::ffi::OsStr::from_bytes(path.to_bytes())) {
        let _ = f.read_to_end(&mut v);
    }
    v
}

/// An empty image that stays, as the C harness's static ones.
pub fn image(path: &str) -> &'static mut M32Image {
    let img = Box::leak(Box::<M32Image>::default());
    for (d, s) in img.path.iter_mut().zip(path.bytes()) {
        *d = s as c_char;
    }
    img
}

/// A call of guest code from the top of the test's stack.
pub fn guest_call(f: u32, args: &[u32]) -> u32 {
    set_esp();
    unsafe {
        ocerz::m32_callback::m32_call(
            vm(),
            f,
            args.as_ptr(),
            args.len() as i32,
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        )
    }
}

/// tsearch and its family: the guest's nodes and comparison.
pub fn test_tsearch() {
    // int compare(const int *a, const int *b) { return *a - *b; }
    const CMP: [u8; 13] = [
        0x8b, 0x44, 0x24, 0x04, 0x8b, 0x00, 0x8b, 0x4c, 0x24, 0x08, 0x2b, 0x01, 0xc3,
    ];
    let visits = DATA + 0x1100;
    // void action(const void *node, VISIT v, int level) { if (v == postorder || v == leaf) visits++; }
    let act = patched(
        [
            0x8b, 0x44, 0x24, 0x08, 0x83, 0xf8, 0x01, 0x74, 0x05, 0x83, 0xf8, 0x03, 0x75, 0x06, 0xff, 0x05, 0, 0, 0, 0,
            0xc3,
        ],
        &[(16, visits)],
    );
    put_bytes(CODE, &CMP);
    put_bytes(CODE + 0x40, &act);
    let (root, keys) = (DATA + 0x1104, DATA + 0x1120);
    m32_wr(root, 0);
    let mut inserted = true;
    for (i, v) in [50u32, 20, 80, 10, 30, 70, 90].into_iter().enumerate() {
        let key = keys + 4 * i as u32;
        m32_wr(key, v);
        let node = call(c"_tsearch", &[key, root, CODE]);
        inserted &= node != 0 && m32_rd(node) == key; // a node's first word is its key
    }
    check("tsearch inserts, its node's first word the key", inserted);
    m32_wr(DATA + 0x1140, 30);
    let found = call(c"_tfind", &[DATA + 0x1140, root, CODE]);
    check(
        "tfind finds by the guest comparison",
        found != 0 && m32_rd(found) == keys + 16,
    );
    let again = call(c"_tsearch", &[DATA + 0x1140, root, CODE]);
    check("tsearch of a key already there hands back its node", again == found);
    m32_wr(DATA + 0x1144, 31);
    check(
        "tfind of a missing key",
        call(c"_tfind", &[DATA + 0x1144, root, CODE]) == 0,
    );
    m32_wr(visits, 0);
    call(c"_twalk", &[m32_rd(root), CODE + 0x40]);
    check("twalk visits every node once in order", m32_rd(visits) == 7);
    check(
        "tdelete",
        call(c"_tdelete", &[DATA + 0x1140, root, CODE]) != 0 && call(c"_tfind", &[DATA + 0x1140, root, CODE]) == 0,
    );
    m32_wr(visits, 0);
    call(c"_twalk", &[m32_rd(root), CODE + 0x40]);
    check("... and six are left", m32_rd(visits) == 6);
}

/// Positional printf arguments, placed in position order.
pub fn test_positional() {
    put_str(DATA + 0x1200, "two");
    m32_wr(DATA + 0x1210, 7); // %1$d
    m32_wr(DATA + 0x1214, DATA + 0x1200); // %2$s
    put(DATA + 0x1218, 3.25f64); // %3$.*1$f
    let mut slots = [0u64; 8];
    let mut place = |fmt: &CStr| {
        let n = unsafe {
            ocerz::m32_stdio::m32_printf_slots(fmt.as_ptr(), DATA + 0x1210, slots.as_mut_ptr(), 8, c"test".as_ptr())
        };
        (n, slots)
    };
    let (n, s) = place(c"%2$s %1$d %3$.*1$f");
    check(
        "positional printf arguments in position order",
        n == 3 && s[0] == 7 && host_str(s[1] as *const c_char) == b"two" && f64::from_bits(s[2]) == 3.25,
    );
    check(
        "positional and sequential arguments mixed are refused",
        place(c"%1$d %d").0 == -1,
    );
    check("a position no conversion takes is refused", place(c"%2$d").0 == -1);
}

pub fn test_s_f() {
    let sf = unsafe { m32_special_data(c"___sF".as_ptr(), core::ptr::null_mut()) };
    check("__sF is three FILEs standing for the host's streams", unsafe {
        sf != 0
            && m32_host(sf) == __stdinp
            && m32_host(sf + 88) == __stdoutp
            && m32_host(sf + 176) == __stderrp
            && get::<i16>(sf + 88 + 14) == 1
    });
}

/// Calls arm64 macOS dropped.
pub fn test_removed_calls() {
    let (c, digest) = (DATA + 0x2100, DATA + 0x2180);
    put_str(DATA + 0x21a0, "abc");
    call(c"_MD5_Init", &[c]);
    call(c"_MD5_Update", &[c, DATA + 0x21a0, 3]);
    call(c"_MD5_Final", &[digest, c]);
    let abc = 0x9001_5098_3cd2_4fb0_d696_3f7d_28e1_7f72u128.to_be_bytes();
    check("MD5 of abc", bytes(digest, 16) == abc);
    let _: CfStringCreate = host_fn(c"CFStringCreateWithCString");
    m32_wr(DATA + 0x21b0, 0xdead_beef);
    let scheme = unsafe { m32_handle(cfstr(c"http")) };
    let st = call(c"__LSCopyDefaultSchemeHandlerURL", &[scheme, DATA + 0x21b0]) as i32;
    let app = m32_rd(DATA + 0x21b0);
    check(
        "_LSCopyDefaultSchemeHandlerURL answers a URL or none",
        (st == 0 && app != 0) || (st == -10814 && app == 0),
    );
}

fn fpcr() -> u64 {
    let v: u64;
    unsafe { core::arch::asm!("mrs {}, fpcr", out(reg) v, options(nomem, nostack, preserves_flags)) };
    v
}

/// What Neverball's and Wesnoth's libraries needed of libc, ATSUI and the FPCR.
pub fn test_game_libs() {
    // __srget is the next character, not the first of the next buffer (the i386 getc macro calls it every time)
    if let Some((path, fd)) = temp_file(c"/tmp/test_m32_srget.XXXXXX") {
        let data: Vec<u8> = (0..5000u32).map(|i| b'a' + (i % 26) as u8).collect();
        write_fd(fd, &data);
        close(fd);
        let f = unsafe { libc::fopen(path.as_ptr(), c"r".as_ptr()) };
        let twin = if f.is_null() {
            0
        } else {
            unsafe { ocerz::m32_stdio::m32_file(f.cast()) }
        };
        let next = || call(c"___srget", &[twin]);
        let read = [next(), next(), next()];
        check(
            "__srget reads the stream in order",
            read == [b'a', b'b', b'c'].map(u32::from),
        );
        if !f.is_null() {
            unsafe { libc::fclose(f) };
        }
        unlink(&path);
    }
    // the guest is told 4 KB pages, as on the Intel Macs, by every call that tells it, and valloc aligns to them
    check(
        "getpagesize and sysconf(_SC_PAGESIZE) say 4 KB",
        call(c"_getpagesize", &[]) == 4096
            && call(c"_sysconf", &[libc::_SC_PAGESIZE as u32]) == 4096
            && m32_page_size() == 4096,
    );
    m32_wr(DATA + 0x4f00, 0);
    check(
        "... as host_page_size does",
        call(c"_host_page_size", &[0, DATA + 0x4f00]) == 0 && m32_rd(DATA + 0x4f00) == 4096,
    );
    let var = |name: &CStr| m32_rd(unsafe { m32_special_data(name.as_ptr(), core::ptr::null_mut()) });
    check(
        "... and vm_page_size",
        var(c"_vm_page_size") == 4096 && var(c"_vm_page_mask") == 4095 && var(c"_vm_page_shift") == 12,
    );
    let v = call(c"_valloc", &[100]);
    check("valloc is page aligned", v != 0 && v.is_multiple_of(m32_page_size()));
    // localeconv: an i386 struct lconv, ten string pointers then the chars at 40
    let lc = call(c"_localeconv", &[]);
    let host = unsafe { &*libc::localeconv() };
    check(
        "localeconv's decimal point",
        lc != 0 && m32_rd(lc) != 0 && str_at(m32_rd(lc)) == host_str(host.decimal_point),
    );
    check(
        "... and its chars at 40",
        lc != 0 && get::<c_char>(lc + 40) == host.int_frac_digits,
    );
    // an ATSUI layout made empty and given its text and style afterwards, as Pango makes it
    let (st, lay) = (DATA + 0x2400, DATA + 0x2404);
    call(c"_ATSUCreateStyle", &[st]);
    put(DATA + 0x2410, [u16::from(b'O'), u16::from(b'K')]);
    check(
        "ATSUCreateTextLayout",
        call(c"_ATSUCreateTextLayout", &[lay]) == 0 && m32_rd(lay) != 0,
    );
    check(
        "ATSUSetTextPointerLocation",
        call(c"_ATSUSetTextPointerLocation", &[m32_rd(lay), DATA + 0x2410, 0, 2, 2]) == 0,
    );
    check(
        "ATSUSetRunStyle",
        call(c"_ATSUSetRunStyle", &[m32_rd(lay), m32_rd(st), 0, 0xffff_ffff]) == 0,
    );
    m32_wr(DATA + 0x2420, 0);
    call(c"_ATSUGetGlyphInfo", &[m32_rd(lay), 0, 2, DATA + 0x2420, 0]);
    check(
        "... the layout lays out its two glyphs",
        m32_rd(DATA + 0x2420) == 8 + 2 * 28,
    );
    call(c"_ATSUDisposeTextLayout", &[m32_rd(lay)]);
    // FPCR.AH: clear for host code, set for guest code, put back after
    ocerz::cpu::afp_enable();
    if ocerz::cpu::afp() != 0 {
        let before = fpcr();
        let g = ocerz::cpu::afp_guest();
        let set = fpcr() & 2 != 0;
        let h = ocerz::cpu::afp_host();
        let clear = fpcr() & 2 == 0;
        ocerz::cpu::afp_restore(h);
        let back = fpcr() & 2 != 0;
        ocerz::cpu::afp_restore(g);
        check(
            "FPCR.AH set for guest code, clear for host code, put back",
            set && clear && back && fpcr() == before,
        );
    }
}

/// OSAtomic's queues link the guest's elements through its own 4-byte pointers, and a pthread_rwlockattr_t is the
/// guest's 16 bytes.
pub fn test_queues() {
    let (lifo, fifo, e) = (DATA + 0x4400, DATA + 0x4410, DATA + 0x4420); // elements: {payload, link}
    fill(lifo, 0, 32);
    for i in 0..3 {
        m32_wr(e + 8 * i, i + 1);
        call(c"_OSAtomicEnqueue", &[lifo, e + 8 * i, 4]);
    }
    let a = call(c"_OSAtomicDequeue", &[lifo, 4]);
    let b = call(c"_OSAtomicDequeue", &[lifo, 4]);
    check("OSAtomicDequeue is last in, first out", a == e + 16 && b == e + 8);
    call(c"_OSAtomicDequeue", &[lifo, 4]);
    check("... and empty after", call(c"_OSAtomicDequeue", &[lifo, 4]) == 0);
    for i in 0..3 {
        call(c"_OSAtomicFifoEnqueue", &[fifo, e + 8 * i, 4]);
    }
    let a = call(c"_OSAtomicFifoDequeue", &[fifo, 4]);
    let b = call(c"_OSAtomicFifoDequeue", &[fifo, 4]);
    let c = call(c"_OSAtomicFifoDequeue", &[fifo, 4]);
    check(
        "OSAtomicFifoDequeue is first in, first out",
        a == e && b == e + 8 && c == e + 16 && call(c"_OSAtomicFifoDequeue", &[fifo, 4]) == 0 && m32_rd(fifo + 4) == 0,
    );
    let (attr, ps) = (DATA + 0x4460, DATA + 0x4474);
    m32_wr(attr + 16, 0xabcd);
    check(
        "pthread_rwlockattr_init in the guest's 16 bytes",
        call(c"_pthread_rwlockattr_init", &[attr]) == 0 && m32_rd(attr + 16) == 0xabcd,
    );
    call(c"_pthread_rwlockattr_setpshared", &[attr, 1]);
    m32_wr(ps, 0);
    call(c"_pthread_rwlockattr_getpshared", &[attr, ps]);
    check("pthread_rwlockattr_getpshared", m32_rd(ps) == 1);
}

/// OpenGL's buffer objects: with one bound, a gl*Pointer's or a glDraw*Elements' pointer is an offset into it and
/// crosses as it is; and a function pointer to an export is its trap, which the JIT translates as the stub it stands
/// for, through a slot holding the trap.
pub fn test_gl_buffers() {
    const ARRAY_BUFFER: u32 = 0x8892;
    const ELEMENT_ARRAY_BUFFER: u32 = 0x8893;
    let (array, element, bind) = (M32_GL_ARRAY as i32, M32_GL_ELEMENT as i32, M32_GL_BIND as i32);
    let kind = |name: &CStr| unsafe { m32_gl_ptr_kind(name.as_ptr()) } as u32;
    let host = |g: u32| m32_h(g) as u64;
    check(
        "gl*Pointer and glDraw*Elements are recognised",
        kind(c"_glTexCoordPointer") == M32_GL_ARRAY
            && kind(c"_glVertexAttribPointerARB") == M32_GL_ARRAY
            && kind(c"_glDrawRangeElements") == M32_GL_ELEMENT
            && kind(c"_glBindBufferARB") == M32_GL_BIND
            && kind(c"_glBindVertexArrayAPPLE") == M32_GL_BIND_VAO
            && kind(c"_glEnable") == M32_GL_NONE
            && kind(c"_strlen") == M32_GL_NONE,
    );
    check(
        "no buffer bound: a pointer is a guest address",
        m32_gl_ptr(array, 0x1f350) == host(0x1f350) && m32_gl_ptr(element, 0x1f350) == host(0x1f350),
    );
    m32_gl_bound(bind, ARRAY_BUFFER, 0x80);
    check(
        "an array buffer bound: a gl*Pointer's is an offset",
        m32_gl_ptr(array, 0x1f350) == 0x1f350 && m32_gl_ptr(element, 0x40) == host(0x40),
    );
    m32_gl_bound(bind, ELEMENT_ARRAY_BUFFER, 0x7f);
    check(
        "an element buffer bound: indices are an offset",
        m32_gl_ptr(element, 0x40) == 0x40,
    );
    m32_gl_bound(bind, ARRAY_BUFFER, 0);
    m32_gl_bound(bind, ELEMENT_ARRAY_BUFFER, 0);
    check(
        "unbound again: guest addresses",
        m32_gl_ptr(array, 0x1f350) == host(0x1f350) && m32_gl_ptr(element, 0x40) == host(0x40),
    );
    let slot_of = |trap: u64| ocerz::m32_bridge::m32_trap_slot(trap);
    let trap = export(LIBSYSTEM, c"_strlen");
    let slot = if trap != 0 { slot_of(u64::from(trap)) } else { 0 };
    check(
        "an export's trap has a slot holding it",
        slot != 0 && m32_rd(slot) == trap && slot_of(u64::from(trap)) == slot,
    );
    check(
        "... and the window's other traps have none",
        slot_of(ocerz::dyldapi::DYLDAPI_LO + 1) == 0,
    );
}

/// What `name` resolves to from `loader`, or None.
fn resolve_path(loader: *const M32Image, name: &CStr) -> Option<Vec<u8>> {
    let mut out = [0 as c_char; libc::PATH_MAX as usize];
    let r = unsafe { ocerz::m32_dyld::m32_resolve_path(loader, name.as_ptr(), out.as_mut_ptr(), out.len()) };
    (r == 0).then(|| host_str(out.as_ptr()).to_vec())
}

/// What Adium's frameworks needed of m32's dyld: rpaths that are directories relative to the loader, and images fixed
/// up and initialized after their dependencies.
pub fn test_image_order() {
    use ocerz::m32_dyld::{M32_IMAGES, M32_NIMAGES, m32_dep_order, m32_image_symbol};
    let template = c"/tmp/test_m32_rpath.XXXXXX".to_owned().into_raw();
    let made = unsafe { !libc::mkdtemp(template).is_null() };
    let dir = unsafe { CString::from_raw(template) };
    if made {
        let dir = std::path::Path::new(std::ffi::OsStr::from_bytes(dir.to_bytes()));
        let framework = dir.join("Frameworks/X.framework");
        std::fs::create_dir(dir.join("MacOS")).expect("MacOS"); // MacOS/.. resolves only through a directory
        std::fs::create_dir_all(&framework).expect("the framework's directory");
        std::fs::write(framework.join("X"), b"").expect("the framework's binary");
        let loader = image(&format!("{}/MacOS/prog", dir.display()));
        loader.rpath[0] = c"@loader_path/../Frameworks".as_ptr().cast_mut();
        loader.nrpath = 1;
        let want = std::fs::canonicalize(framework.join("X")).ok();
        check(
            "@rpath through an @loader_path directory",
            want.is_some_and(|w| {
                resolve_path(loader, c"@rpath/X.framework/X").as_deref() == Some(w.as_os_str().as_bytes())
            }),
        );
        let _ = std::fs::remove_dir_all(dir);
    }
    // loaded A, C, B, D with A needing B and B needing C: C, B, A in that order, D (independent) where it was
    let (a, b, c, d) = (image(""), image(""), image(""), image(""));
    let (a, b, c, d): (*mut M32Image, *mut M32Image, *mut M32Image, *mut M32Image) = (a, b, c, d);
    unsafe {
        (*a).dep_img[0] = b;
        (*a).ndeps = 1;
        (*b).dep_img[0] = c;
        (*b).ndeps = 1;
    }
    let from = M32_NIMAGES.load(Relaxed);
    if from + 4 > M32_MAX_IMAGES as i32 {
        return;
    }
    for (i, img) in [a, c, b, d].into_iter().enumerate() {
        M32_IMAGES[from as usize + i].store(img, Relaxed);
    }
    M32_NIMAGES.store(from + 4, Relaxed);
    let mut order = [core::ptr::null_mut::<M32Image>(); M32_MAX_IMAGES as usize];
    let n = unsafe { m32_dep_order(from, order.as_mut_ptr()) };
    let at = [a, b, c, d].map(|img| order[..n.max(0) as usize].iter().position(|&o| o == img));
    check(
        "images in dependency order",
        n == 4 && at.iter().all(Option::is_some) && at[2] < at[1] && at[1] < at[0],
    );
    M32_NIMAGES.store(from, Relaxed);
    // a leaf name alone is found as dyld finds it, /usr/lib last: DarkPlaces dlopens "libz.dylib"
    put_str(DATA + 0x4500, "libz.dylib");
    put_str(DATA + 0x4520, "inflateInit2_");
    put_str(DATA + 0x4540, "libm32_no_such_library.dylib");
    let z = call(c"_dlopen", &[DATA + 0x4500, 9]);
    check(
        "dlopen of a leaf name finds the system library",
        z != 0 && call(c"_dlsym", &[z, DATA + 0x4520]) != 0,
    );
    check(
        "... and not one that is nowhere",
        call(c"_dlopen", &[DATA + 0x4540, 9]) == 0,
    );
    // a library missing where its path says falls back to its leaf name as dyld does (LinCity-NG): the system's libz,
    // the runtime's libstdc++
    check(
        "a missing @executable_path library falls back to the system's",
        resolve_path(core::ptr::null(), c"@executable_path/../Frameworks/libz.1.dylib") == Some(Vec::new()),
    );
    if let Some(want) = realpath("runtime/guest32/usr/lib/libstdc++.6.dylib") {
        let got = resolve_path(core::ptr::null(), c"@executable_path/../Frameworks/libstdc++.6.dylib");
        check(
            "... and libstdc++ to the runtime's",
            got.as_deref() == Some(want.as_os_str().as_bytes()),
        );
    }
    // a libgcc_s a program bundles answers _Unwind_* with m32's unwinder too, as the runtime's does (Pingus)
    let gcc = image("/Applications/Game.app/Contents/libs/libgcc_s.1.dylib");
    let other = image("/Applications/Game.app/Contents/libs/libSDL-1.2.0.dylib");
    let raise = c"__Unwind_RaiseException";
    let unwinder = export(LIBSYSTEM, raise);
    check(
        "a bundled libgcc_s's _Unwind_RaiseException is m32's",
        unwinder != 0 && unsafe { m32_image_symbol(gcc, raise.as_ptr()) } == unwinder,
    );
    check("... and another library's is its own", unsafe {
        m32_image_symbol(other, raise.as_ptr()) == 0
    });
}

fn pending(sig: c_int) -> bool {
    M32_SIG_PENDING.load(Relaxed) & (1 << sig) != 0
}

fn raise_self(sig: c_int) {
    unsafe { libc::kill(libc::getpid(), sig) };
}

fn deliver() {
    set_esp();
    unsafe { m32_signals_deliver(vm()) };
}

/// An asynchronous signal's guest handler runs at the guest's next crossing: signal(), and sigaction() with
/// SA_SIGINFO and SA_RESETHAND.
pub fn test_signals() {
    const HANDLER: u32 = CODE + 0x3800;
    const SEEN: u32 = DATA + 0x4b00;
    const SIGNO: u32 = DATA + 0x4b04;
    const ACT: u32 = DATA + 0x4b10;
    const OLD: u32 = DATA + 0x4b20;
    const USR1: u32 = libc::SIGUSR1 as u32;
    const USR2: u32 = libc::SIGUSR2 as u32;
    #[rustfmt::skip]
    let code = patched([
        0x8b, 0x44, 0x24, 0x04,         // mov eax, [esp+4] (sig)
        0xa3, 0, 0, 0, 0,               // mov [SEEN], eax
        0x8b, 0x44, 0x24, 0x08,         // mov eax, [esp+8] (siginfo)
        0x85, 0xc0, 0x74, 0x07,         // test eax, eax; jz done
        0x8b, 0x00,                     // mov eax, [eax] (si_signo)
        0xa3, 0, 0, 0, 0,               // mov [SIGNO], eax
        0xc3,                           // done: ret
    ], &[(5, SEEN), (20, SIGNO)]);
    put_bytes(HANDLER, &code);
    m32_wr(SEEN, 0);
    m32_wr(SIGNO, 0);
    check("signal() hands back SIG_DFL", call(c"_signal", &[USR2, HANDLER]) == 0);
    raise_self(libc::SIGUSR2);
    check("the host catches the signal for the guest", pending(libc::SIGUSR2));
    deliver();
    check(
        "... and the guest's handler gets it",
        m32_rd(SEEN) == USR2 && !pending(libc::SIGUSR2),
    );

    m32_wr(SEEN, 0);
    raise_self(libc::SIGUSR2);
    let t = export(LIBSYSTEM, c"_signal");
    m32_wr(STACK, RET_ADDR);
    m32_wr(STACK + 4, USR2);
    m32_wr(STACK + 8, HANDLER);
    set_esp();
    set_rip(u64::from(t));
    trap();
    check(
        "a crossing runs a caught signal's handler first",
        m32_rd(SEEN) == USR2 && rip() == u64::from(RET_ADDR),
    );
    call(c"_signal", &[USR2, 0]);

    m32_wr(SEEN, 0);
    m32_wr(ACT, HANDLER);
    m32_wr(ACT + 4, 0);
    m32_wr(ACT + 8, (libc::SA_SIGINFO | libc::SA_RESETHAND) as u32);
    check("sigaction", call(c"_sigaction", &[USR1, ACT, 0]) == 0);
    raise_self(libc::SIGUSR1);
    deliver();
    check(
        "an SA_SIGINFO handler gets the signal and its siginfo",
        m32_rd(SEEN) == USR1 && m32_rd(SIGNO) == USR1,
    );
    m32_wr(OLD, 0xdead_beef);
    call(c"_sigaction", &[USR1, 0, OLD]);
    check("... and SA_RESETHAND puts SIG_DFL back", m32_rd(OLD) == 0);
}

/// iret in 32-bit code to its own privilege level pops EIP, CS and EFLAGS and leaves ESP just above them, as Wine's
/// i386 set_full_cpu_context expects (a zero CS keeps the current selector).
pub fn test_iret32() {
    const IRET: u32 = CODE + 0x3b80;
    #[rustfmt::skip]
    let code = patched([
        0x89, 0xe1,                     // mov ecx, esp
        0x9c, 0x6a, 0x00,               // pushfd; push 0 (CS: keep)
        0x68, 0, 0, 0, 0,               // push target
        0xcf,                           // iretd
        0x89, 0xe0, 0x29, 0xc8, 0xc3,   // target: mov eax, esp; sub eax, ecx; ret
    ], &[(6, IRET + 11)]);
    put_bytes(IRET, &code);
    check(
        "iretd in 32-bit code pops three words, not five",
        guest_call(IRET, &[]) == 0,
    );
}

/// A thread runs on the guest stack its attributes name (pthread_attr_setstack, as Wine gives each Windows thread its
/// own), or on one as large as they ask for.
pub fn test_thread_stacks() {
    const RECORD: u32 = CODE + 0x3c00;
    const PROBE: u32 = CODE + 0x3c40;
    const ATTR: u32 = DATA + 0x5000;
    const OUT: u32 = DATA + 0x5040;
    const ESP: u32 = DATA + 0x5044;
    const GOT: u32 = DATA + 0x5048;
    const STACKS: u32 = 0x0100_0000;
    // [arg] = esp; return 0
    put_bytes(RECORD, &[0x8b, 0x44, 0x24, 0x04, 0x89, 0x20, 0x31, 0xc0, 0xc3]);
    #[rustfmt::skip]
    put_bytes(PROBE, &[
        0x8b, 0x44, 0x24, 0x04, 0x89, 0x20,     // [arg] = esp
        0x81, 0xec, 0x00, 0x00, 0x30, 0x00,     // sub esp, 3 MB
        0xc7, 0x04, 0x24, 1, 0, 0, 0,           // mov dword [esp], 1: faults on 2 MB
        0x81, 0xc4, 0x00, 0x00, 0x30, 0x00,     // add esp, 3 MB
        0x31, 0xc0, 0xc3,
    ]);
    let rw = libc::PROT_READ | libc::PROT_WRITE;
    if ocerz::mem::map_fixed(u64::from(STACKS), 0x1_0000, rw) != ocerz::types::OK {
        return;
    }
    call(c"_pthread_attr_init", &[ATTR]);
    check(
        "pthread_attr_setstack takes a page-aligned stack",
        call(c"_pthread_attr_setstack", &[ATTR, STACKS, 0x1_0000]) == 0,
    );
    check(
        "... and refuses one smaller than PTHREAD_STACK_MIN",
        call(c"_pthread_attr_setstack", &[ATTR, STACKS, 0x1000]) == libc::EINVAL as u32,
    );
    m32_wr(GOT, 0);
    m32_wr(GOT + 4, 0);
    call(c"_pthread_attr_getstack", &[ATTR, GOT, GOT + 4]);
    check(
        "... and pthread_attr_getstack gives it back",
        m32_rd(GOT) == STACKS && m32_rd(GOT + 4) == 0x1_0000,
    );
    m32_wr(GOT, 0);
    call(c"_pthread_attr_getstackaddr", &[ATTR, GOT]);
    check(
        "... its top as the stack address, as Darwin keeps it",
        m32_rd(GOT) == STACKS + 0x1_0000,
    );
    m32_wr(ESP, 0);
    check(
        "pthread_create on that stack",
        call(c"_pthread_create", &[OUT, ATTR, RECORD, ESP]) == 0,
    );
    call(c"_pthread_join", &[m32_rd(OUT), 0]);
    check(
        "... runs the thread on it",
        m32_rd(ESP) > STACKS && m32_rd(ESP) <= STACKS + 0x1_0000,
    );

    call(c"_pthread_attr_init", &[ATTR]);
    call(c"_pthread_attr_setstacksize", &[ATTR, 4 << 20]);
    m32_wr(ESP, 0);
    check(
        "a thread asking for a 4 MB stack",
        call(c"_pthread_create", &[OUT, ATTR, PROBE, ESP]) == 0,
    );
    call(c"_pthread_join", &[m32_rd(OUT), 0]);
    check("... can use 3 MB of it", m32_rd(ESP) != 0);
    ocerz::mem::unmap(u64::from(STACKS), 0x1_0000);
}

/// syscall(number, ...) runs m32's raw system calls with libc's convention: getpid, the thread's 64-bit id in
/// edx:eax, and -1 with errno for a number m32 does not answer.
pub fn test_syscall() {
    check(
        "syscall(SYS_getpid)",
        call(c"_syscall", &[20]) == unsafe { libc::getpid() } as u32,
    );
    let mut tid = 0u64;
    unsafe { libc::pthread_threadid_np(libc::pthread_self(), &mut tid) };
    let lo = call(c"_syscall", &[372]);
    check(
        "syscall(SYS_thread_selfid) is the thread's 64-bit id",
        tid != 0 && (u64::from(lo) | u64::from(reg(RDX) as u32) << 32) == tid,
    );
    let slot = call(c"___error", &[]);
    m32_wr(slot, 0);
    check(
        "an unknown number is -1 with ENOSYS",
        call(c"_syscall", &[9998]) == 0xffff_ffff && m32_rd(slot) == libc::ENOSYS as u32,
    );
}

/// A fault in i386 code reaches the guest's own handler in i386's frame, and the context the handler changes is the
/// one the code goes on with, end to end through ocerz's host fault handler: a load from page zero (SIGSEGV) and a
/// division by zero (SIGFPE), each skipped by the handler, which also sets eax.  Last, since it installs the host
/// handlers.
pub fn test_fault_handlers() {
    const HANDLER: u32 = CODE + 0x3a00;
    const LOADER: u32 = CODE + 0x3a80;
    const DIVIDER: u32 = CODE + 0x3ac0;
    const SEEN: u32 = DATA + 0x4e00;
    const ADDR: u32 = DATA + 0x4e04;
    const AFTER: u32 = DATA + 0x4e08;
    const EBX: u32 = DATA + 0x4e0c;
    const SKIP: u32 = DATA + 0x4e10;
    const ACT: u32 = DATA + 0x4e20;
    const SEGV: u32 = libc::SIGSEGV as u32;
    const FPE: u32 = libc::SIGFPE as u32;
    #[rustfmt::skip]
    let handler = patched([
        0x8b, 0x44, 0x24, 0x04, 0xa3, 0, 0, 0, 0,       // mov eax, [esp+4]; mov [SEEN], eax
        0x8b, 0x44, 0x24, 0x08, 0x8b, 0x40, 0x18,       // mov eax, [esp+8]; mov eax, [eax+24] (si_addr)
        0xa3, 0, 0, 0, 0,                               // mov [ADDR], eax
        0x8b, 0x44, 0x24, 0x0c, 0x8b, 0x40, 0x1c,       // mov eax, [esp+12]; mov eax, [eax+28] (mcontext)
        0x8b, 0x0d, 0, 0, 0, 0, 0x01, 0x48, 0x34,       // mov ecx, [SKIP]; add [eax+52], ecx (ss.eip)
        0xc7, 0x40, 0x0c, 0x77, 0, 0, 0,                // mov dword [eax+12], 0x77 (ss.eax)
        0xc3,
    ], &[(5, SEEN), (17, ADDR), (30, SKIP)]);
    put_bytes(HANDLER, &handler);
    #[rustfmt::skip]
    let load = patched([
        0xbb, 0x11, 0x11, 0x11, 0x11,                   // mov ebx, 0x11111111
        0xa1, 0x10, 0, 0, 0,                            // mov eax, [0x10]: faults
        0xc7, 0x05, 0, 0, 0, 0, 0x22, 0x22, 0x22, 0x22, // mov dword [AFTER], 0x22222222
        0x89, 0x1d, 0, 0, 0, 0, 0xc3,                   // mov [EBX], ebx; ret
    ], &[(12, AFTER), (22, EBX)]);
    put_bytes(LOADER, &load);
    // xor edx, edx; mov eax, 5; xor ecx, ecx; div ecx: faults; ret
    put_bytes(DIVIDER, &[0x31, 0xd2, 0xb8, 5, 0, 0, 0, 0x31, 0xc9, 0xf7, 0xf1, 0xc3]);

    unsafe { ocerz::vm::vm_install_handlers(vm()) };
    // the handler's return is a trap, which reaches m32 as under m32_run
    let was_active = ocerz::m32::M32_ACTIVE.swap(1, Relaxed);
    m32_wr(ACT, HANDLER);
    m32_wr(ACT + 4, 0);
    m32_wr(ACT + 8, libc::SA_SIGINFO as u32);
    call(c"_sigaction", &[SEGV, ACT, 0]);
    call(c"_sigaction", &[FPE, ACT, 0]);

    m32_wr(SKIP, 5);
    let eax = guest_call(LOADER, &[]);
    check(
        "a load from page zero reaches the guest's SIGSEGV handler with its address",
        m32_rd(SEEN) == SEGV && m32_rd(ADDR) == 0x10,
    );
    check(
        "... and goes on after it with the context the handler changed",
        eax == 0x77 && m32_rd(AFTER) == 0x2222_2222 && m32_rd(EBX) == 0x1111_1111,
    );

    m32_wr(SEEN, 0);
    m32_wr(SKIP, 2);
    let eax = guest_call(DIVIDER, &[]);
    check(
        "a division by zero reaches the guest's SIGFPE handler, and goes on",
        m32_rd(SEEN) == FPE && eax == 0x77,
    );
    call(c"_sigaction", &[SEGV, 0, 0]);
    ocerz::m32::M32_ACTIVE.store(was_active, Relaxed);
}

/// Two connected descriptors from pipe() or socketpair().
fn pair(make: impl FnOnce(*mut c_int) -> c_int) -> Option<[c_int; 2]> {
    let mut fds = [0; 2];
    (make(fds.as_mut_ptr()) == 0).then_some(fds)
}

/// What WineHQ's 32-bit Wine and the free games ScummVM, DOSBox and Armagetron Advanced needed: the preloader's dyld
/// calls and raw mincore, mmap hints, the calls whose i386 arrays the database converted one element of (kevent,
/// iovecs), getopt_long, the LDT, getsegmentdata over a 32-bit header, ___dso_handle and Foundation's memory pages.
pub fn test_unix_calls() {
    const FREE: u32 = 0x3100_0000;
    put_str(DATA + 0x100, "__dyld_dlopen");
    check(
        "_dyld_func_lookup answers the preloader's __dyld_dlopen",
        call(c"__dyld_func_lookup", &[DATA + 0x100, DATA + 0x200]) == 1 && m32_rd(DATA + 0x200) != 0,
    );
    // mincore: a mapped page is in core, a range with no mapping is ENOMEM
    let r = sysenter(78, &[DATA, 0x1000, DATA + 0x300]);
    check(
        "raw mincore of a mapped page",
        !carry() && r == 0 && get::<u8>(DATA + 0x300) == 1,
    );
    let r = sysenter(78, &[FREE, 0x2000, DATA + 0x300]);
    check(
        "raw mincore of a free range fails",
        carry() && r == libc::ENOMEM as u32 && reg(RAX) == u64::from(r),
    );
    // an mmap hint where the range is free is taken
    let prot = (libc::PROT_READ | libc::PROT_WRITE) as u32;
    let flags = (libc::MAP_ANON | libc::MAP_PRIVATE) as u32;
    let got = call(c"_mmap", &[FREE, 0x4000, prot, flags, 0xffff_ffff, 0, 0]);
    check("an mmap hint over a free range is taken", got == FREE);
    sysenter(78, &[FREE, 0x1000, DATA + 0x300]);
    check("... and mincore sees the mapping", !carry());
    call(c"_munmap", &[FREE, 0x4000]);
    // readv and writev over two i386 iovecs
    if let Some(fds) = pair(|p| unsafe { libc::pipe(p) }) {
        put_str(DATA + 0x400, "ab");
        put_str(DATA + 0x410, "cde");
        let iov = DATA + 0x420;
        put(iov, [DATA + 0x400, 2, DATA + 0x410, 3]);
        check(
            "writev of two i386 iovecs",
            call(c"_writev", &[fds[1] as u32, iov, 2]) == 5,
        );
        fill(DATA + 0x440, 0, 16);
        put(iov, [DATA + 0x440, 3, DATA + 0x450, 2]);
        check(
            "readv into two i386 iovecs",
            call(c"_readv", &[fds[0] as u32, iov, 2]) == 5
                && bytes(DATA + 0x440, 3) == b"abc"
                && bytes(DATA + 0x450, 2) == b"de",
        );
        // kevent: two changes in, an event out, with a zero timeout
        let kq = unsafe { libc::kqueue() };
        if kq >= 0
            && let Some(other) = pair(|p| unsafe { libc::pipe(p) })
        {
            write_fd(fds[1], b"xyz");
            let (ch, ev, ts) = (DATA + 0x500, DATA + 0x540, DATA + 0x5a0);
            fill(ch, 0, 0x40);
            for (at, fd, udata) in [(ch, fds[0], 0x1111u32), (ch + 20, other[0], 0x2222)] {
                put(at, fd as u32);
                put(at + 4, libc::EVFILT_READ);
                put(at + 6, libc::EV_ADD);
                put(at + 16, udata);
            }
            put(ts, [0u32; 2]);
            let n = call(c"_kevent", &[kq as u32, ch, 2, ev, 4, ts]);
            check(
                "kevent takes two i386 changes and answers the readable one",
                n == 1 && m32_rd(ev) == fds[0] as u32 && m32_rd(ev + 12) == 3 && m32_rd(ev + 16) == 0x1111,
            );
            other.into_iter().for_each(close);
        }
        if kq >= 0 {
            close(kq);
        }
        fds.into_iter().for_each(close);
    }
    // sendmsg and recvmsg with i386 msghdrs
    if let Some(sv) = pair(|p| unsafe { libc::socketpair(libc::AF_UNIX, libc::SOCK_STREAM, 0, p) }) {
        let (iov, msg) = (DATA + 0x600, DATA + 0x620);
        put_str(DATA + 0x640, "hi");
        put_str(DATA + 0x650, "there");
        put(iov, [DATA + 0x640, 2, DATA + 0x650, 5]);
        fill(msg, 0, 28);
        put(msg + 8, [iov, 2]);
        check(
            "sendmsg of an i386 msghdr",
            call(c"_sendmsg", &[sv[0] as u32, msg, 0]) == 7,
        );
        fill(DATA + 0x660, 0, 16);
        put(iov, [DATA + 0x660, 16]);
        fill(msg, 0, 28);
        put(msg + 8, [iov, 1]);
        m32_wr(msg + 24, 0xffff_ffff);
        check(
            "recvmsg into an i386 msghdr",
            call(c"_recvmsg", &[sv[1] as u32, msg, 0]) == 7
                && bytes(DATA + 0x660, 7) == b"hithere"
                && m32_rd(msg + 24) == 0,
        );
        sv.into_iter().for_each(close);
    }
    // getopt_long over a guest argv and a 16-byte i386 struct option
    put_str(DATA + 0x700, "prog");
    put_str(DATA + 0x708, "-a");
    put_str(DATA + 0x710, "--foreground");
    put_str(DATA + 0x720, "ab:");
    put_str(DATA + 0x728, "foreground");
    let (argv, lo) = (DATA + 0x740, DATA + 0x760);
    put(argv, [DATA + 0x700, DATA + 0x708, DATA + 0x710, 0]);
    fill(lo, 0, 32);
    m32_wr(lo, DATA + 0x728);
    m32_wr(lo + 12, u32::from(b'f'));
    unsafe {
        optreset = 1;
        optind = 1;
    }
    let next = || call(c"_getopt_long", &[3, argv, DATA + 0x720, lo, 0]);
    let options = [next(), next(), next()];
    check(
        "getopt_long reads a guest argv and long options",
        options == [u32::from(b'a'), u32::from(b'f'), 0xffff_ffff],
    );
    // i386_set_ldt with LDT_AUTO_ALLOC: an index whose selector has the descriptor's base
    let descriptor = 0x0fffu64 | 0x45000 << 16 | 0x12 << 56 | 0xf2 << 40 | 0x4 << 52;
    put(DATA + 0x800, descriptor);
    let idx = call(c"_i386_set_ldt", &[0xffff_ffff, DATA + 0x800, 1]);
    check(
        "i386_set_ldt allocates an entry",
        idx > 0 && idx < 8192 && ocerz::syscall::ldt_base(idx << 3 | 7) == 0x1204_5000,
    );
    // getsegmentdata over a 32-bit header slid to DATA + 0x6000
    let mh = DATA + 0x6000;
    fill(mh, 0, 0x200);
    put(mh, [0xfeed_faceu32, 7]);
    put(mh + 12, [2u32, 2, 2 * 56]);
    for (cmd, name, addr, size) in [
        (mh + 28, "__TEXT", 0x1000u32, 0x2000u32),
        (mh + 28 + 56, "__DATA", 0x3000, 0x1000),
    ] {
        put(cmd, [1u32 /* LC_SEGMENT */, 56]);
        put_str(cmd + 8, name);
        put(cmd + 24, [addr, size]);
    }
    put_str(DATA + 0x6300, "__DATA");
    let seg = call(c"_getsegmentdata", &[mh, DATA + 0x6300, DATA + 0x6310]);
    check(
        "getsegmentdata walks a 32-bit header",
        seg == 0x3000 + (mh - 0x1000) && m32_rd(DATA + 0x6310) == 0x1000,
    );
    // ___dso_handle is the importing image's header
    let img = image("");
    img.base = 0x0765_4000;
    check("___dso_handle resolves to the image's header", unsafe {
        ocerz::m32_dyld::m32_resolve(img, 0, c"___dso_handle".as_ptr(), 0) == 0x0765_4000
    });
    // Foundation's memory pages are window pages
    let pages = call(c"_NSAllocateMemoryPages", &[0x5000]);
    check(
        "NSAllocateMemoryPages hands out zeroed window pages",
        pages != 0
            && pages & 0xfff == 0
            && u64::from(pages) < M32_HANDLE_LO
            && m32_rd(pages) == 0
            && m32_rd(pages + 0x4ffc) == 0,
    );
    put_str(DATA + 0x900, "copied");
    call(c"_NSCopyMemoryPages", &[DATA + 0x900, pages, 7]);
    check("NSCopyMemoryPages copies in the window", str_at(pages) == b"copied");
    call(c"_NSDeallocateMemoryPages", &[pages, 0x5000]);
}

/// posix_spawn from i386 code: the 4-byte argument vector, the PATH search of posix_spawnp, and file actions a guest
/// made through the database's crossings, whose handles stand for the host's objects.  The child is this harness
/// itself (`spawned <file> <text>` appends a line, "-" being stdout): an arm64 program, which ocerz starts as it is,
/// where a shell would be started under ocerz, here this harness.
pub fn test_posix_spawn(me: Option<&std::path::Path>) {
    const PID: u32 = DATA + 0x5100;
    const ARGV: u32 = DATA + 0x5110;
    const FA: u32 = DATA + 0x5130;
    const STR: u32 = DATA + 0x5200;
    let Some(me) = me else { return };
    let (Some(name), Some(dir)) = (me.file_name().and_then(|n| n.to_str()), me.parent()) else {
        return;
    };
    let Some((path, fd)) = temp_file(c"/tmp/test_m32_spawn.XXXXXX") else {
        return;
    };
    close(fd);
    let wait = || {
        let mut st = 0;
        unsafe { libc::waitpid(m32_rd(PID) as i32, &mut st, 0) };
    };
    put_str(STR, &me.display().to_string());
    put_str(STR + 0x400, name);
    put_str(STR + 0x480, "spawned");
    put_str(STR + 0x500, path.to_str().unwrap_or_default());
    put_str(STR + 0x580, "one");
    put_str(STR + 0x600, "-");
    put_str(STR + 0x680, "through-dup2");
    put_str(STR + 0x700, "test_m32_no_such_program");
    put(ARGV, [STR, STR + 0x480, STR + 0x500, STR + 0x580, 0]);
    m32_wr(PID, 0);
    check(
        "posix_spawn of a program",
        call(c"_posix_spawn", &[PID, STR, 0, 0, ARGV, 0]) == 0 && m32_rd(PID) > 0,
    );
    wait();

    // posix_spawnp: the harness's own directory first in PATH
    let old_path = std::env::var_os("PATH");
    unsafe { std::env::set_var("PATH", format!("{}:/usr/bin:/bin", dir.display())) };
    m32_wr(PID, 0);
    check(
        "posix_spawnp finds a name in PATH",
        call(c"_posix_spawnp", &[PID, STR + 0x400, 0, 0, ARGV, 0]) == 0 && m32_rd(PID) > 0,
    );
    wait();
    check(
        "... and a name that is nowhere is ENOENT",
        call(c"_posix_spawnp", &[PID, STR + 0x700, 0, 0, ARGV, 0]) == libc::ENOENT as u32,
    );
    if let Some(p) = old_path {
        unsafe { std::env::set_var("PATH", p) };
    }

    // stdout through a file action the guest made: dup2 of an open descriptor onto 1
    let out = unsafe { libc::open(path.as_ptr(), libc::O_WRONLY | libc::O_APPEND) };
    put(ARGV, [STR, STR + 0x480, STR + 0x600, STR + 0x680, 0]);
    m32_wr(FA, 0);
    check(
        "posix_spawn_file_actions_init and adddup2 cross",
        cross(LIBSYSTEM, c"_posix_spawn_file_actions_init", &[FA]) == 0
            && m32_rd(FA) != 0
            && cross(LIBSYSTEM, c"_posix_spawn_file_actions_adddup2", &[FA, out as u32, 1]) == 0,
    );
    m32_wr(PID, 0);
    check(
        "... and posix_spawn applies them",
        call(c"_posix_spawn", &[PID, STR, FA, 0, ARGV, 0]) == 0,
    );
    wait();
    cross(LIBSYSTEM, c"_posix_spawn_file_actions_destroy", &[FA]);
    close(out);
    check(
        "the spawned programs wrote what they were given",
        contents(&path) == b"one\none\nthrough-dup2\n",
    );
    unlink(&path);
}

fn cxx_sym(lib: u32, name: &str) -> u32 {
    put_str(DATA + 0x4700, name);
    let v = call(c"_dlsym", &[lib, DATA + 0x4700]);
    check(name, v != 0);
    v
}

/// Apple's file streams on the runtime's GCC libstdc++: an ofstream and an fstream at Apple's offsets, opened, written
/// through the library's operator<< (whose sentry finds the basic_ios by the vtable, where Armagetron Advanced's
/// config save went wrong), closed and destroyed through the vtable.
pub fn test_fstreams() {
    use ocerz::m32_dyld::{M32_ARGC_VAR, M32_ARGV_VAR, M32_ENVIRON_VAR};
    use ocerz::m32_mem::{m32_calloc, m32_free};
    if realpath("runtime/guest32/usr/lib/libstdc++.6.dylib").is_none() {
        println!("test_m32: no runtime/guest32 libstdc++ (tools/fetch_guest32_cxx.sh): file streams not checked");
        return;
    }
    // guest code's calls of traps reach m32, as under m32_run
    let was_active = ocerz::m32::M32_ACTIVE.swap(1, Relaxed);
    if M32_ARGC_VAR.load(Relaxed) == 0 {
        // what dlopen hands the initializers, which m32_run sets up
        M32_ARGC_VAR.store(DATA + 0x4a00, Relaxed);
        M32_ARGV_VAR.store(DATA + 0x4a04, Relaxed);
        M32_ENVIRON_VAR.store(DATA + 0x4a08, Relaxed);
    }
    put_str(DATA + 0x4600, "/usr/lib/libstdc++.6.dylib");
    let h = call(c"_dlopen", &[DATA + 0x4600, 2]);
    check("dlopen of the runtime's libstdc++", h != 0);
    let file = temp_file(c"/tmp/test_m32_fstream.XXXXXX");
    let (true, Some((path, fd))) = (h != 0, file) else {
        ocerz::m32::M32_ACTIVE.store(was_active, Relaxed);
        return;
    };
    close(fd);
    for (tv, ios) in [
        ("_ZTVSt14basic_ofstreamIcSt11char_traitsIcEE", 0x20c),
        ("_ZTVSt14basic_ofstreamIwSt11char_traitsIwEE", 0x210),
        ("_ZTVSt13basic_fstreamIcSt11char_traitsIcEE", 0x214),
        ("_ZTVSt13basic_fstreamIwSt11char_traitsIwEE", 0x218),
        ("_ZTVSt14basic_ifstreamIcSt11char_traitsIcEE", 0x20c),
    ] {
        let v = cxx_sym(h, tv);
        check(
            "a file stream's vtable has Apple's basic_ios offset",
            v != 0 && m32_rd(v) == ios,
        );
    }

    let (os, fs, bad) = (m32_calloc(1, 0x300), m32_calloc(1, 0x300), m32_calloc(1, 0x300));
    put_str(DATA + 0x4800, path.to_str().unwrap_or_default());
    put_str(DATA + 0x4900, "hello ");
    put_str(DATA + 0x4910, "/nonexistent-dir/test_m32/x");
    let open_ctor = "_ZNSt14basic_ofstreamIcSt11char_traitsIcEEC1EPKcSt13_Ios_Openmode";
    guest_call(cxx_sym(h, open_ctor), &[os, DATA + 0x4800, 16]);
    check(
        "an ofstream from a file name: its filebuf at 8, its basic_ios at 0x20c, good",
        m32_rd(os + 0x20c + 0x78) == os + 8 && m32_rd(m32_rd(os) - 12) == 0x20c && m32_rd(os + 0x20c + 0x14) == 0,
    );
    let is_open = cxx_sym(h, "_ZNSt14basic_ofstreamIcSt11char_traitsIcEE7is_openEv");
    check("... is_open", guest_call(is_open, &[os]) & 0xff == 1);
    let rdbuf = cxx_sym(h, "_ZNKSt14basic_ofstreamIcSt11char_traitsIcEE5rdbufEv");
    check("... rdbuf", guest_call(rdbuf, &[os]) == os + 8);
    let print = cxx_sym(h, "_ZStlsISt11char_traitsIcEERSt13basic_ostreamIcT_ES5_PKc");
    check(
        "operator<< writes through the library's sentry",
        guest_call(print, &[os, DATA + 0x4900]) == os && m32_rd(os + 0x20c + 0x14) == 0,
    );
    guest_call(cxx_sym(h, "_ZNSt14basic_ofstreamIcSt11char_traitsIcEE5closeEv"), &[os]);
    let is_open = cxx_sym(h, "_ZNKSt14basic_ofstreamIcSt11char_traitsIcEE7is_openEv");
    check(
        "... close leaves it good and closed",
        m32_rd(os + 0x20c + 0x14) == 0 && guest_call(is_open, &[os]) & 0xff == 0,
    );
    guest_call(m32_rd(m32_rd(os)), &[os]); // its complete destructor, from the vtable
    check(
        "... its destructor runs down to ios_base's, at Apple's offset",
        m32_rd(os + 0x20c) == cxx_sym(h, "_ZTVSt8ios_base") + 8,
    );

    // an fstream built by its default constructor and opened afterwards: in | out | app
    guest_call(cxx_sym(h, "_ZNSt13basic_fstreamIcSt11char_traitsIcEEC1Ev"), &[fs]);
    let open = "_ZNSt13basic_fstreamIcSt11char_traitsIcEE4openEPKcSt13_Ios_Openmode";
    guest_call(cxx_sym(h, open), &[fs, DATA + 0x4800, 8 | 16 | 1]);
    check(
        "an fstream: its filebuf at 16, its basic_ios at 0x214, open",
        m32_rd(fs + 0x214 + 0x78) == fs + 16 && m32_rd(m32_rd(fs) - 12) == 0x214 && m32_rd(fs + 0x214 + 0x14) == 0,
    );
    check(
        "... its ostream's vtable finds the same basic_ios",
        m32_rd(m32_rd(fs + 8) - 12) == 0x20c,
    );
    guest_call(print, &[fs + 8, DATA + 0x4900]);
    guest_call(m32_rd(m32_rd(fs) + 4), &[fs]); // deleting destructor: closes, frees

    guest_call(cxx_sym(h, open_ctor), &[bad, DATA + 0x4910, 16]);
    check(
        "an ofstream that cannot open is failed",
        m32_rd(bad + 0x20c + 0x14) & 4 != 0,
    );
    guest_call(m32_rd(m32_rd(bad)), &[bad]);

    check(
        "the file has what both streams wrote",
        contents(&path) == b"hello hello ",
    );
    unlink(&path);
    m32_free(os);
    m32_free(bad);
    ocerz::m32::M32_ACTIVE.store(was_active, Relaxed);
}
