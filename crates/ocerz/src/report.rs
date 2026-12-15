//! ocerz -report [flags] program [args...]: a field report a tester can send (include/ocerz/report.h).
//!
//! A tester's log used to be whatever the terminal kept, from a command line built for that one bug, and it said
//! nothing about the Mac, the AArchX build or the program.  The report gathers that once and the same way for
//! everyone, into one text file:
//!
//!   - the AArchX version and when this ocerz was built, the Mac's model, chip and memory, the macOS version, whether
//!     Rosetta is installed and where the x86_64 shared cache cache mode maps is, if anywhere;
//!   - the program: its bundle's identifier and versions, its executable's architectures and the macOS each was
//!     built for, or the interpreter of a script;
//!   - the OCERZ_* and DYLD_* variables set, and the mode the program will run in and why;
//!   - for an x86_64 program, what ocerz -check says of it in native mode;
//!   - the run itself, made as `ocerz [flags] program [args]` would make it with OCERZ_ABORT_REPORT=1, so an abort
//!     in host code names its frames: how it ended and how long it took, every line ocerz printed (a crash report
//!     with its register lines), and the last lines of the program's own standard error.
//!
//! The run's standard error is shown on the terminal as it comes and kept; its standard output, the program's own,
//! is the terminal's and is not kept.  Ctrl-C ends the program, not the report.  Everything written is anonymized:
//! the home directory reads ~, any /Users/<name> /Users/<user>, the user's login and full name <user> and <name>,
//! and the computer's name <host>.  The file goes to the Desktop (OCERZ_REPORT_DIR names another directory), and
//! the last lines say where it is.

use crate::prelude::*;

use core::ffi::c_char;
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt as _;

/// A growing text: the report, or what a child printed.
type Buf = Vec<u8>;

/// Port of C `bput` (src/report.c:52).
fn bput(b: &mut Buf, s: &[u8]) {
    b.extend_from_slice(s);
}

/// Port of C `bprintf` (src/report.c:69).
macro_rules! bprintf {
    ($b:expr, $($a:tt)*) => {{
        let s = format!($($a)*);
        bput($b, s.as_bytes());
    }};
}

/// What is anonymized: the home directory, the login, the full name and the host name.
struct Anon {
    home: Vec<u8>,
    user: Vec<u8>,
    name: Vec<u8>,
    host: Vec<u8>,
}

/// Port of C `anon_init` (src/report.c:84).
fn anon_init() -> Anon {
    // SAFETY: getpwuid(3) answers a static record or null; its strings are NUL-terminated.
    let (pw_dir, pw_name, pw_gecos) = unsafe {
        let pw = libc::getpwuid(libc::getuid());
        let s = |p: *const c_char| {
            if p.is_null() {
                None
            } else {
                Some(cstr_bytes(p).to_vec())
            }
        };
        if pw.is_null() {
            (None, None, None)
        } else {
            (s((*pw).pw_dir), s((*pw).pw_name), s((*pw).pw_gecos))
        }
    };
    let mut home = match getenv(c"HOME").filter(|h| !h.is_empty()) {
        Some(h) => h.to_bytes().to_vec(),
        None => pw_dir.unwrap_or_default(),
    };
    if home.len() <= 1 {
        home.clear();
    }
    let user = pw_name
        .or_else(|| getenv(c"USER").map(|u| u.to_bytes().to_vec()))
        .unwrap_or_default();
    let mut name = pw_gecos.unwrap_or_default();
    if let Some(c) = name.iter().position(|&c| c == b',') {
        name.truncate(c);
    }
    let mut hb = [0 as c_char; 256];
    // SAFETY: gethostname(3) into a buffer of ours.
    let mut host = if unsafe { libc::gethostname(hb.as_mut_ptr(), hb.len()) } == 0 {
        cbuf(&hb).to_vec()
    } else {
        Vec::new()
    };
    if let Some(d) = host.windows(6).position(|w| w == b".local") {
        host.truncate(d);
    }
    Anon { home, user, name, host }
}

/// Port of C `word_at` (src/report.c:103): the length of `w` when it stands as a word at `s[i..]`, else 0.
fn word_at(s: &[u8], i: usize, w: &[u8]) -> usize {
    let k = w.len();
    if k < 2 || i + k > s.len() || &s[i..i + k] != w {
        return 0;
    }
    let before = i == 0 || !s[i - 1].is_ascii_alphanumeric();
    let after = i + k == s.len() || !s[i + k].is_ascii_alphanumeric();
    if before && after { k } else { 0 }
}

/// Port of C `anon` (src/report.c:114): s with the home directory, user directories, the login, the full name and
/// the host name replaced.
fn anon(a: &Anon, out: &mut Buf, s: &[u8]) {
    let n = s.len();
    let home = a.home.len();
    let mut i = 0;
    while i < n {
        let mut k;
        if home != 0
            && i + home <= n
            && s[i..i + home] == a.home[..]
            && (i + home == n || s[i + home] == b'/' || !s[i + home].is_ascii_alphanumeric())
        {
            bput(out, b"~");
            i += home;
        } else if i + 7 <= n
            && &s[i..i + 7] == b"/Users/"
            && i + 7 < n
            && s[i + 7] != b'/'
            && !s[i + 7..].starts_with(b"Shared")
        {
            bput(out, b"/Users/<user>");
            i += 7;
            while i < n && !matches!(s[i], b'/' | b'\n' | b'\'' | b'"') {
                i += 1;
            }
        } else if {
            k = word_at(s, i, &a.name);
            k != 0
        } && a.name.len() >= 3
        {
            bput(out, b"<name>");
            i += k;
        } else if {
            k = word_at(s, i, &a.user);
            k != 0
        } {
            bput(out, b"<user>");
            i += k;
        } else if {
            k = word_at(s, i, &a.host);
            k != 0
        } {
            bput(out, b"<host>");
            i += k;
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
}

/// Port of C `anon_str` (src/report.c:144).
fn anon_str(a: &Anon, out: &mut Buf, s: impl AsRef<[u8]>) {
    anon(a, out, s.as_ref());
}

/// Port of C `sysctl_text` (src/report.c:148).
fn sysctl_text(name: &core::ffi::CStr) -> Option<String> {
    let mut out = [0u8; 256];
    let mut len = out.len();
    // SAFETY: sysctlbyname(3) into a buffer of ours.
    if unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            out.as_mut_ptr().cast(),
            &raw mut len,
            core::ptr::null_mut(),
            0,
        )
    } != 0
        || len == 0
    {
        return None;
    }
    let t = &out[..len.min(out.len() - 1)];
    let t = t.iter().position(|&c| c == 0).map_or(t, |z| &t[..z]);
    Some(String::from_utf8_lossy(t).into_owned())
}

/// Port of C `sysctl_num` (src/report.c:157).
fn sysctl_num(name: &core::ffi::CStr) -> u64 {
    let mut v = 0u64;
    let mut len = size_of::<u64>();
    // SAFETY: sysctlbyname(3) into a u64 of ours.
    if unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            (&raw mut v).cast(),
            &raw mut len,
            core::ptr::null_mut(),
            0,
        )
    } == 0
    {
        v
    } else {
        0
    }
}

/// Port of C `plist_file_string` (src/report.c:164): a string value from the first 16 KB of an XML plist.
fn plist_file_string(path: &str, key: &str) -> Option<String> {
    use std::io::Read as _;
    let mut buf = vec![0u8; 16383];
    let len = std::fs::File::open(path).ok()?.read(&mut buf).ok()?;
    let buf = &buf[..len];
    let find = |h: &[u8], n: &[u8]| h.windows(n.len()).position(|w| w == n);
    let k = find(buf, format!("<key>{key}</key>").as_bytes())?;
    let v = k + find(&buf[k..], b"<string>")?;
    let e = v + find(&buf[v..], b"</string>")?;
    let s = &buf[v + 8..e];
    (s.len() < 256).then(|| String::from_utf8_lossy(s).into_owned())
}

/// Port of C `exists` (src/report.c:184).
fn exists(path: &str) -> bool {
    std::fs::metadata(path).is_ok()
}

/// strftime(3) of a time, in UTC.
fn utc_text(t: libc::time_t, fmt: &core::ffi::CStr) -> String {
    let mut out = [0 as c_char; 64];
    // SAFETY: gmtime_r and strftime on records and buffers of ours.
    unsafe {
        let mut tm: libc::tm = core::mem::zeroed();
        libc::gmtime_r(&raw const t, &raw mut tm);
        libc::strftime(out.as_mut_ptr(), out.len(), fmt.as_ptr(), &raw const tm);
    }
    String::from_utf8_lossy(cbuf(&out)).into_owned()
}

/// Port of C `mac_facts` (src/report.c:190).
fn mac_facts(a: &Anon, r: &mut Buf, self_: &[u8]) {
    use std::os::unix::fs::MetadataExt;
    bprintf!(r, "AArchX {}", crate::version::VERSION.to_string_lossy());
    if let Ok(st) = std::fs::metadata(std::ffi::OsStr::from_bytes(self_)) {
        bprintf!(r, ", this ocerz built {}", utc_text(st.mtime(), c"%Y-%m-%d %H:%M UTC"));
    }
    bprintf!(r, "\nocerz: ");
    anon_str(a, r, self_);
    bprintf!(r, "\n");
    if let Some(s) = sysctl_text(c"hw.model") {
        bprintf!(r, "Mac: {s}");
    }
    if let Some(t) = sysctl_text(c"machdep.cpu.brand_string") {
        bprintf!(r, ", {t}");
    }
    bprintf!(
        r,
        ", {} GB, {} cores\n",
        sysctl_num(c"hw.memsize") >> 30,
        sysctl_num(c"hw.ncpu")
    );
    let sv = "/System/Library/CoreServices/SystemVersion.plist";
    if let Some(s) = plist_file_string(sv, "ProductVersion") {
        bprintf!(r, "macOS {s}");
        if let Some(t) = plist_file_string(sv, "ProductBuildVersion") {
            bprintf!(r, " ({t})");
        }
        bprintf!(r, "\n");
    }
    bprintf!(
        r,
        "Rosetta: {}\n",
        if exists("/Library/Apple/usr/libexec/oah/libRosettaRuntime") {
            "installed"
        } else {
            "not installed"
        }
    );
    const CACHES: [&str; 2] = [
        "/System/Volumes/Preboot/Cryptexes/Rosetta/System/Library/dyld/dyld_shared_cache_x86_64",
        "/System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld/dyld_shared_cache_x86_64",
    ];
    let cache = CACHES.iter().find(|c| exists(c));
    bprintf!(
        r,
        "x86_64 shared cache: {}\n",
        cache.copied().unwrap_or("none (cache mode cannot run)")
    );
}

/// Port of C `cpu_name` (src/report.c:229).
fn cpu_name(type_: i32, sub: i32) -> &'static str {
    const CPU_TYPE_X86: i32 = 7;
    const CPU_TYPE_ARM: i32 = 12;
    const CPU_TYPE_POWERPC: i32 = 18;
    const ABI64: i32 = 0x0100_0000;
    const CPU_SUBTYPE_MASK: i32 = 0xff00_0000u32 as i32;
    const CPU_SUBTYPE_ARM64E: i32 = 2;
    match type_ {
        t if t == CPU_TYPE_X86 | ABI64 => "x86_64",
        CPU_TYPE_X86 => "i386",
        t if t == CPU_TYPE_ARM | ABI64 => {
            if sub & !CPU_SUBTYPE_MASK == CPU_SUBTYPE_ARM64E {
                "arm64e"
            } else {
                "arm64"
            }
        }
        CPU_TYPE_POWERPC => "ppc",
        t if t == CPU_TYPE_POWERPC | ABI64 => "ppc64",
        _ => "unknown",
    }
}

/// Port of C `version_text` (src/report.c:241).
fn version_text(v: u32) -> String {
    if v & 0xff != 0 {
        format!("{}.{}.{}", v >> 16, (v >> 8) & 0xff, v & 0xff)
    } else {
        format!("{}.{}", v >> 16, (v >> 8) & 0xff)
    }
}

/// Port of C `slice_versions` (src/report.c:250): the macOS a slice was built for and against, from its load
/// commands.
fn slice_versions(f: &std::fs::File, off: u64, r: &mut Buf) {
    use std::os::unix::fs::FileExt;
    const LC_BUILD_VERSION: u32 = 0x32;
    const LC_VERSION_MIN_MACOSX: u32 = 0x24;
    let mut buf = vec![0u8; 65536];
    let Ok(got) = f.read_at(&mut buf, off) else { return };
    if got < 28 {
        return;
    }
    let rd = |o: usize| u32::from_le_bytes(buf[o..o + 4].try_into().unwrap_or_default());
    let hdr = match rd(0) {
        0xfeed_facf => 32,
        0xfeed_face => 28,
        _ => return,
    };
    let ncmds = rd(16);
    let mut at = hdr;
    for _ in 0..ncmds {
        if at + 8 > got {
            break;
        }
        let (cmd, size) = (rd(at), rd(at + 4) as usize);
        if size < 8 || at + size > got {
            break;
        }
        if (cmd == LC_BUILD_VERSION && size >= 24) || (cmd == LC_VERSION_MIN_MACOSX && size >= 16) {
            let (min, sdk) = if cmd == LC_BUILD_VERSION {
                (rd(at + 12), rd(at + 16))
            } else {
                (rd(at + 8), rd(at + 12))
            };
            bprintf!(r, " (macOS {} and later, SDK {})", version_text(min), version_text(sdk));
            return;
        }
        at += size;
    }
}

/// Port of C `slices` (src/report.c:286): the executable's architectures; answers whether it has x86_64 and i386.
fn slices(a: &Anon, path: &[u8], r: &mut Buf) -> (bool, bool) {
    use std::os::unix::fs::FileExt;
    let (mut x86_64, mut i386) = (false, false);
    let f = std::fs::File::open(std::ffi::OsStr::from_bytes(path));
    let mut buf = vec![0u8; 4096];
    let got = f.as_ref().ok().and_then(|f| f.read_at(&mut buf, 0).ok()).unwrap_or(0);
    let Ok(f) = f else {
        bprintf!(r, "  not readable\n");
        return (false, false);
    };
    if got < 8 {
        bprintf!(r, "  not readable\n");
        return (false, false);
    }
    let le = |o: usize| u32::from_le_bytes(buf[o..o + 4].try_into().unwrap_or_default());
    let be = |o: usize| u32::from_be_bytes(buf[o..o + 4].try_into().unwrap_or_default());
    let magic = le(0);
    if buf[0] == b'#' && buf[1] == b'!' {
        let line: Vec<u8> = buf[2..got]
            .iter()
            .take(255)
            .take_while(|&&c| c != b'\n')
            .copied()
            .collect();
        bprintf!(r, "  a script for ");
        anon_str(a, r, &line);
        bprintf!(r, "\n");
    } else if magic == 0xfeed_facf || magic == 0xfeed_face {
        let (t, s) = (le(4) as i32, le(8) as i32);
        bprintf!(r, "  {}", cpu_name(t, s));
        slice_versions(&f, 0, r);
        bprintf!(r, "\n");
        x86_64 = cpu_name(t, 0) == "x86_64";
        i386 = cpu_name(t, 0) == "i386";
    } else if magic == 0xbeba_feca || magic == 0xbfba_feca {
        let n = be(4);
        let wide = magic == 0xbfba_feca;
        let step = if wide { 32 } else { 20 };
        for i in 0..n as usize {
            if 8 + (i + 1) * step > got {
                break;
            }
            let o = 8 + i * step;
            let (t, s) = (be(o) as i32, be(o + 4) as i32);
            let off = if wide {
                u64::from_be_bytes(buf[o + 8..o + 16].try_into().unwrap_or_default())
            } else {
                u64::from(be(o + 8))
            };
            bprintf!(r, "  {}", cpu_name(t, s));
            slice_versions(&f, off, r);
            bprintf!(r, "\n");
            x86_64 |= cpu_name(t, 0) == "x86_64";
            i386 |= cpu_name(t, 0) == "i386";
        }
    } else {
        bprintf!(r, "  not a Mach-O executable\n");
    }
    (x86_64, i386)
}

/// Port of C `run_capture` (src/report.c:342): argv run as a child of ours with OCERZ_ABORT_REPORT=1, its standard
/// error kept in err (and shown when tee), and its standard output too when both; answers the wait status, or None
/// if it did not start, and how long it ran.
fn run_capture(
    self_: &[u8],
    argv: &[Vec<u8>],
    err: &mut Buf,
    tee: bool,
    both: bool,
    timeout_s: i32,
) -> (Option<i32>, f64) {
    unsafe extern "C" {
        fn _NSGetEnviron() -> *mut *mut *mut c_char;
    }
    let mut fds = [0i32; 2];
    // SAFETY: pipe(2) into an array of ours.
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        return (None, 0.0);
    }
    let self_c = to_cstring(self_);
    let argv_c: Vec<std::ffi::CString> = argv.iter().map(|a| to_cstring(a)).collect();
    let mut argv_p: Vec<*mut c_char> = argv_c.iter().map(|a| a.as_ptr().cast_mut()).collect();
    argv_p.push(core::ptr::null_mut());
    let t0 = std::time::Instant::now();
    let mut pid: libc::pid_t = 0;
    // SAFETY: posix_spawn(3) with file actions, attributes and NUL-terminated vectors of ours; the environment is
    // the process's, read here only.
    let rc = unsafe {
        let mut fa: libc::posix_spawn_file_actions_t = core::ptr::null_mut();
        libc::posix_spawn_file_actions_init(&raw mut fa);
        libc::posix_spawn_file_actions_adddup2(&raw mut fa, fds[1], 2);
        if both {
            libc::posix_spawn_file_actions_adddup2(&raw mut fa, fds[1], 1);
        }
        libc::posix_spawn_file_actions_addclose(&raw mut fa, fds[0]);
        libc::posix_spawn_file_actions_addclose(&raw mut fa, fds[1]);
        let mut at: libc::posix_spawnattr_t = core::ptr::null_mut();
        libc::posix_spawnattr_init(&raw mut at);
        let mut def: libc::sigset_t = 0;
        libc::sigemptyset(&raw mut def);
        libc::sigaddset(&raw mut def, libc::SIGINT);
        libc::sigaddset(&raw mut def, libc::SIGTERM);
        libc::sigaddset(&raw mut def, libc::SIGPIPE);
        libc::posix_spawnattr_setsigdefault(&raw mut at, &raw const def);
        libc::posix_spawnattr_setflags(&raw mut at, libc::POSIX_SPAWN_SETSIGDEF as i16);
        let mut envp: Vec<*mut c_char> = Vec::new();
        let mut e = *_NSGetEnviron();
        while !(*e).is_null() {
            if !cstr_bytes(*e).starts_with(b"OCERZ_ABORT_REPORT=") {
                envp.push(*e);
            }
            e = e.add(1);
        }
        envp.push(c"OCERZ_ABORT_REPORT=1".as_ptr().cast_mut());
        envp.push(core::ptr::null_mut());
        let rc = libc::posix_spawn(
            &raw mut pid,
            self_c.as_ptr(),
            &raw const fa,
            &raw const at,
            argv_p.as_ptr(),
            envp.as_ptr(),
        );
        libc::posix_spawn_file_actions_destroy(&raw mut fa);
        libc::posix_spawnattr_destroy(&raw mut at);
        libc::close(fds[1]);
        rc
    };
    if rc != 0 {
        // SAFETY: our descriptor.
        unsafe { libc::close(fds[0]) };
        return (None, 0.0);
    }
    let mut chunk = vec![0u8; 16384];
    loop {
        let mut p = libc::pollfd {
            fd: fds[0],
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: poll(2) and read(2) on our pipe.
        let ready = unsafe { libc::poll(&raw mut p, 1, 1000) };
        if ready > 0 {
            // SAFETY: as above.
            let got = unsafe { libc::read(fds[0], chunk.as_mut_ptr().cast(), chunk.len()) };
            if got <= 0 {
                break;
            }
            let got = &chunk[..got as usize];
            if tee {
                let _ = std::io::stderr().write_all(got);
            }
            if err.len() < 64 << 20 {
                bput(err, got);
            }
        } else if ready < 0 && std::io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            break;
        }
        if timeout_s > 0 && t0.elapsed().as_secs() > timeout_s as u64 {
            // SAFETY: kill(2) of our child.
            unsafe { libc::kill(pid, libc::SIGKILL) };
            bprintf!(err, "\n(stopped after {timeout_s} s)\n");
            break;
        }
    }
    // SAFETY: our descriptor; waitpid(2) on our child.
    let st = unsafe {
        libc::close(fds[0]);
        let mut st = 0;
        while libc::waitpid(pid, &raw mut st, 0) < 0
            && std::io::Error::last_os_error().raw_os_error() == Some(libc::EINTR)
        {}
        st
    };
    (Some(st), t0.elapsed().as_secs_f64())
}

/// Port of C `signal_name` (src/report.c:419).
fn signal_name(sig: i32) -> String {
    unsafe extern "C" {
        static sys_signame: [*const c_char; 32];
    }
    let n = if sig > 0 && sig < 32 {
        // SAFETY: the C library's table of NSIG names.
        unsafe { crate::util::cs(sys_signame[sig as usize]) }.into_owned()
    } else {
        "?".to_string()
    };
    format!("SIG{}", n.to_ascii_uppercase())
}

/// Port of C `status_text` (src/report.c:426).
fn status_text(st: i32, r: &mut Buf) {
    let code = libc::WEXITSTATUS(st);
    if libc::WIFSIGNALED(st) {
        let s = libc::WTERMSIG(st);
        bprintf!(r, "killed by signal {} ({})", s, signal_name(s));
    } else if code > 128 && code < 128 + 32 {
        bprintf!(r, "exit {}: it crashed ({})", code, signal_name(code - 128));
    } else if code == 71 {
        bprintf!(r, "exit 71: an import did not bind, so native mode did not start it");
    } else if code == 72 {
        bprintf!(r, "exit 72: it called something native mode has no crossing for");
    } else {
        bprintf!(r, "exit {code}");
    }
}

/// Port of C `log_sections` (src/report.c:445): ocerz's lines (and the indented lines a crash report continues
/// with), repeats counted, then the program's own.
fn log_sections(a: &Anon, r: &mut Buf, err: &[u8]) {
    const OCERZ_MAX: usize = 3000;
    const OTHER_MAX: usize = 200;
    let mut other: Vec<&[u8]> = Vec::new();
    let (mut nocerz, mut repeats) = (0usize, 0usize);
    let mut last: Option<&[u8]> = None;
    let mut in_ocerz = false;
    bprintf!(r, "\n== What ocerz printed\n");
    let s = err.iter().position(|&c| c == 0).map_or(err, |z| &err[..z]);
    let mut lines: Vec<&[u8]> = s.split(|&c| c == b'\n').collect();
    if s.ends_with(b"\n") || s.is_empty() {
        lines.pop();
    }
    for l in lines {
        let ours = l.len() >= 6 && (l.starts_with(b"ocerz:") || l.starts_with(b"ocerz["));
        let cont = !ours && in_ocerz && !l.is_empty() && (l[0] == b' ' || l[0] == b'\t');
        if ours || cont {
            in_ocerz = true;
            if last == Some(l) {
                repeats += 1;
            } else {
                if repeats != 0 {
                    bprintf!(r, "  (the line above {repeats} more times)\n");
                }
                repeats = 0;
                if nocerz < OCERZ_MAX {
                    anon(a, r, l);
                    bput(r, b"\n");
                }
                nocerz += 1;
                last = Some(l);
            }
        } else if !l.is_empty() {
            in_ocerz = false;
            other.push(l);
        }
    }
    if repeats != 0 {
        bprintf!(r, "  (the line above {repeats} more times)\n");
    }
    if nocerz > OCERZ_MAX {
        bprintf!(r, "({} more lines left out)\n", nocerz - OCERZ_MAX);
    }
    if nocerz == 0 {
        bprintf!(r, "(nothing)\n");
    }
    bprintf!(r, "\n== The program's own standard error, last {OTHER_MAX} lines\n");
    for l in &other[other.len().saturating_sub(OTHER_MAX)..] {
        anon(a, r, l);
        bput(r, b"\n");
    }
    if other.is_empty() {
        bprintf!(r, "(nothing)\n");
    }
}

/// Port of C `file_name_part` (src/report.c:503): the program's name, safe for a file name, without .app.
fn file_name_part(path: &[u8]) -> String {
    let b = match path.iter().rposition(|&c| c == b'/') {
        Some(i) if i + 1 < path.len() => &path[i + 1..],
        _ => path,
    };
    let mut out: String = b
        .iter()
        .take(127)
        .map(|&c| {
            if c.is_ascii_alphanumeric() || c == b'.' || c == b'-' {
                c as char
            } else {
                '_'
            }
        })
        .collect();
    if let Some(i) = out.find(".app")
        && i + 4 == out.len()
    {
        out.truncate(i);
    }
    out
}

/// realpath(3), or None.
fn real_path(p: &[u8]) -> Option<Vec<u8>> {
    std::fs::canonicalize(std::ffi::OsStr::from_bytes(p))
        .ok()
        .map(|p| p.into_os_string().into_encoded_bytes())
}

/// Port of C `ocerz_report_main` (src/report.c:516): ocerz -report [flags] program [args...].
///
/// # Safety
///
/// `self_` a C string; `argv` holds `argc` C strings.
pub unsafe fn report_main(self_: *const c_char, argc: i32, argv: *mut *mut c_char) -> i32 {
    unsafe extern "C" {
        fn _NSGetEnviron() -> *mut *mut *mut c_char;
    }
    let a = anon_init();
    // SAFETY: per the contract.
    let args: Vec<Vec<u8>> = (0..argc as usize)
        .map(|i| unsafe { cstr_bytes(*argv.add(i)) }.to_vec())
        .collect();
    // SAFETY: as above.
    let self_ = unsafe { cstr_bytes(self_) }.to_vec();
    let mut first = 0;
    let mut mode_flag: Option<&[u8]> = None;
    while first < args.len() && args[first].first() == Some(&b'-') {
        let f = &args[first][..];
        if f == b"--" {
            first += 1;
            break;
        }
        if f == b"-native" || f == b"-cache" || f == b"-fex" {
            mode_flag = Some(f);
        }
        if f == b"-path" && first + 1 < args.len() {
            first += 1;
        }
        first += 1;
    }
    if first >= args.len() {
        diag!("usage: ocerz -report [flags] program [args...]\n");
        return 64;
    }
    let program = &args[first];
    let full = real_path(program);
    let where_ = full.as_deref().unwrap_or(program);
    let is_dir = std::fs::metadata(std::ffi::OsStr::from_bytes(where_)).is_ok_and(|m| m.is_dir());
    let bexe = if is_dir {
        crate::bundle::bundle_executable(where_, libc::PATH_MAX as usize)
    } else {
        None
    };
    let bundle = bexe.is_some();
    let exe = bexe.or_else(|| real_path(program)).unwrap_or_else(|| program.clone());

    let mut r = Buf::new();
    // SAFETY: time(3).
    let now = unsafe { libc::time(core::ptr::null_mut()) };
    bprintf!(
        &mut r,
        "AArchX field report, {}\n\n== This Mac and this AArchX\n",
        utc_text(now, c"%Y-%m-%d %H:%M:%S UTC")
    );
    mac_facts(&a, &mut r, &self_);

    bprintf!(&mut r, "\n== The program\n");
    anon_str(&a, &mut r, program);
    bprintf!(&mut r, "\n");
    if bundle {
        for key in [
            "CFBundleIdentifier",
            "CFBundleName",
            "CFBundleShortVersionString",
            "CFBundleVersion",
            "LSMinimumSystemVersion",
            "CFBundleExecutable",
        ] {
            if let Some(v) = crate::bundle::bundle_plist(program, key, 512) {
                bprintf!(&mut r, "  {key}: ");
                anon_str(&a, &mut r, &v);
                bprintf!(&mut r, "\n");
            }
        }
    }
    bprintf!(&mut r, "executable ");
    anon_str(&a, &mut r, &exe);
    bprintf!(&mut r, ":\n");
    let (x86_64, i386) = slices(&a, &exe, &mut r);

    bprintf!(&mut r, "\n== How it runs\ncommand: ocerz");
    for arg in &args {
        bprintf!(&mut r, " ");
        anon_str(&a, &mut r, arg);
    }
    let menv = getenv(c"OCERZ_MODE").filter(|m| !m.is_empty());
    let mode = match (mode_flag, menv) {
        (Some(b"-native"), _) => "native (-native)",
        (Some(b"-cache"), _) => "cache (-cache)",
        (Some(_), _) => "FEXCore (-fex)",
        (None, Some(m)) if m.to_bytes() == b"native" => "native (OCERZ_MODE)",
        (None, Some(_)) => "cache (OCERZ_MODE)",
        (None, None) if !x86_64 && i386 => "native, the 32-bit personality (an i386 program)",
        (None, None) => "cache (the default)",
    };
    bprintf!(&mut r, "\nmode: {mode}\n");
    let mut nenv = 0;
    // SAFETY: the process's environment, read here only.
    unsafe {
        let mut e = *_NSGetEnviron();
        while !(*e).is_null() {
            let v = cstr_bytes(*e);
            if v.starts_with(b"OCERZ_") || v.starts_with(b"DYLD_") {
                bprintf!(&mut r, "{}", if nenv == 0 { "environment:\n  " } else { "  " });
                nenv += 1;
                anon_str(&a, &mut r, v);
                bprintf!(&mut r, "\n");
            }
            e = e.add(1);
        }
    }
    if nenv == 0 {
        bprintf!(&mut r, "environment: no OCERZ_ or DYLD_ variables\n");
    }

    if x86_64 {
        diag!(
            "ocerz: report: checking how {} binds in native mode\n",
            String::from_utf8_lossy(&exe)
        );
        let mut out = Buf::new();
        let (cst, _) = run_capture(
            &self_,
            &[b"ocerz".to_vec(), b"-check".to_vec(), exe.clone()],
            &mut out,
            false,
            true,
            180,
        );
        bprintf!(&mut r, "\n== ocerz -check (native mode)\n");
        anon(&a, &mut r, &out);
        if let Some(cst) = cst
            && libc::WIFEXITED(cst)
        {
            bprintf!(
                &mut r,
                "{}\n",
                match libc::WEXITSTATUS(cst) {
                    0 => "(everything binds)",
                    1 => "(it binds, with stubs)",
                    71 => "(native mode would refuse it)",
                    _ => "(the check did not finish)",
                }
            );
        }
    }

    diag!("ocerz: report: running it; quit it as you normally would, or press Ctrl-C\n");
    let mut rargv = vec![b"ocerz".to_vec()];
    rargv.extend(args.iter().cloned());
    // SAFETY: sigaction(2)/signal(3) with records of ours.
    let (oint, oterm) = unsafe {
        let mut ign: libc::sigaction = core::mem::zeroed();
        ign.sa_sigaction = libc::SIG_IGN;
        let mut oint: libc::sigaction = core::mem::zeroed();
        let mut oterm: libc::sigaction = core::mem::zeroed();
        libc::sigaction(libc::SIGINT, &raw const ign, &raw mut oint);
        libc::sigaction(libc::SIGTERM, &raw const ign, &raw mut oterm);
        libc::signal(libc::SIGPIPE, libc::SIG_IGN);
        (oint, oterm)
    };
    let mut err = Buf::new();
    let (rst, secs) = run_capture(&self_, &rargv, &mut err, true, false, 0);
    let spawn_err = std::io::Error::last_os_error();
    // SAFETY: as above.
    unsafe {
        libc::sigaction(libc::SIGINT, &raw const oint, core::ptr::null_mut());
        libc::sigaction(libc::SIGTERM, &raw const oterm, core::ptr::null_mut());
    }

    bprintf!(&mut r, "\n== The run\n");
    match rst {
        None => bprintf!(
            &mut r,
            "it did not start: {}\n",
            crate::util::strerror_text(spawn_err.raw_os_error().unwrap_or(0))
        ),
        Some(st) => {
            status_text(st, &mut r);
            bprintf!(&mut r, " after {secs:.2} s\n");
        }
    }
    log_sections(&a, &mut r, &err);

    let dir = match getenv(c"OCERZ_REPORT_DIR").filter(|d| !d.is_empty()) {
        Some(d) => d.to_string_lossy().into_owned(),
        None => {
            let desk = format!("{}/Desktop", String::from_utf8_lossy(&a.home));
            let dc = to_cstring(desk.as_bytes());
            // SAFETY: access(2) of a NUL-terminated path.
            if !a.home.is_empty() && unsafe { libc::access(dc.as_ptr(), libc::W_OK) } == 0 {
                desk
            } else {
                std::env::current_dir().map_or_else(|_| ".".to_string(), |d| d.to_string_lossy().into_owned())
            }
        }
    };
    let path = format!(
        "{dir}/AArchX-report-{}-{}.txt",
        file_name_part(program),
        utc_text(now, c"%Y%m%d-%H%M%S")
    );
    if let Err(e) = std::fs::File::create(&path).and_then(|mut f| f.write_all(&r)) {
        diag!(
            "ocerz: report: cannot write {}: {}\n",
            path,
            crate::util::strerror_text(e.raw_os_error().unwrap_or(0))
        );
        return 74;
    }
    let mut shown = Buf::new();
    anon_str(&a, &mut shown, path.as_bytes());
    diag!(
        "\nocerz: the report is {}\nocerz: it holds what it says about this Mac and the program and what ocerz printed while it ran, with your name and home folder taken out; read it, then send it\n",
        String::from_utf8_lossy(&shown)
    );
    match rst {
        None => 70,
        Some(st) if libc::WIFSIGNALED(st) => 128 + libc::WTERMSIG(st),
        Some(st) => libc::WEXITSTATUS(st),
    }
}
