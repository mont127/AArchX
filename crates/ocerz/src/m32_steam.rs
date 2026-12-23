//! The Steam bridge for i386 programs (include/ocerz/m32.h).
//!
//! A 32-bit Mac game ships Valve's i386 libsteam_api.dylib, which asks the running Steam where its client lives (Steam
//! answers the processes it launched itself, so the game starts from Steam with `ocerz -native %command%` as its
//! launch options), loads `<there>/steamclient.dylib` and calls CreateInterface for each interface version it was built
//! with.  Valve has shipped no i386 steamclient since 2019: the one there is x86_64 and arm64 only.  So when an i386
//! program dlopens a steamclient.dylib without an i386 slice, m32 opens the host's own (its arm64 slice) and hands
//! the program a handle whose dlsym answers the client's exports itself.  Nothing of Valve's is shipped: the game talks
//! to the user's own Steam, which still serves every interface version back to SteamClient006.
//!
//! Interfaces.  CreateInterface, and every method that returns an interface (GetISteamUser and the rest, flagged I in
//! the database), return a proxy: a guest object whose first word is a vtable of trap addresses and that is aliased
//! to the host object (m32_alias), so the generic crossing turns a proxy `this` into the host object by itself.  Each
//! slot is the host vtable's function at that index, crossed by the notations runtime/apis32/.../steam.api gives for
//! the version (tools/steamgen.sh writes it from the Steamworks headers, i386 and arm64 side by side).  Methods that
//! return a C string (S) copy it into guest memory, kept per host string; a record returned by value (R)
//! crosses between the two ABIs' ways of returning one (sp_record); a slot the database marks bad answers 0.
//! Steamworks 1.23 and later lay callback structures out with pack(4) on macOS, which i386 and arm64 share, so call
//! results land in the guest's buffer as they are; Steam_BGetCallback's CallbackMsg_t holds a pointer and is
//! converted, its payload copied into a guest buffer that stays valid until the next one.
//!
//! Breakpad's crash reporting answers nothing.  OCERZ_M32LOG=steam names the interfaces as they are handed out and the
//! bad slots as they are called; OCERZ_NO_M32_STEAM=1 leaves a steamclient.dylib to the ordinary loader, which refuses
//! one with no i386 slice.

use crate::cpu::{Cpu, RAX, RSP};
use crate::m32::{M32_EX_FN, M32Export, M32Special, m32_arg, m32_h, m32_ok, m32_rd, m32_ret, m32_wr};
use crate::m32_bridge::{m32_export_by_id, m32_export_hostfn, m32_export_special};
use crate::m32_cross::m32_cross;
use crate::m32_db::m32_db_dir;
use crate::m32_dyld::m32_is_i386;
use crate::m32_handle::{m32_alias, m32_host};
use crate::m32_mem::m32_static_alloc;
use crate::types::diag_write;
use crate::util::{cstr_bytes, fn_ptr, getenv};
use crate::vm::Vm;
use crate::{diag, env_set, m32_handlers};
use core::ffi::{CStr, c_char, c_void};
use core::sync::atomic::{AtomicU32, AtomicUsize, Ordering::*};
use std::collections::HashMap;
use std::ffi::CString;
use std::os::unix::ffi::OsStrExt;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

/// 'M2TS': a guest dlopen handle for the bridged client.
const STEAM_MAGIC: u32 = 0x5354_324d;

/// One method of an interface's vtable.
struct Slot {
    name: &'static CStr,
    /// b'I' returns an interface, b'S' a string, b'R' a record; 0 otherwise.
    flag: u8,
    bad: bool,
    /// The crossing, whose host function the vtable fills in.
    ex: *mut M32Export,
    rsize: usize,
    rclass: u8,
}

struct Iface {
    version: String,
    sdk: String,
    slots: Vec<Slot>,
}

struct Vtable {
    iface: usize,
    hostvt: usize,
    gvt: u32,
}

struct Proxy {
    host: usize,
    iface: usize,
    guest: u32,
}

#[derive(Default)]
struct Steam {
    ifaces: Vec<Iface>,
    loaded: bool,
    vtables: Vec<Vtable>,
    proxies: Vec<Proxy>,
    /// Trap id to (interface, slot).
    flagged: HashMap<u32, (usize, usize)>,
}

// SAFETY: the export records are leaked and written only under the lock.
unsafe impl Send for Steam {}

static STEAM: LazyLock<Mutex<Steam>> = LazyLock::new(Mutex::default);
static CLIENT: AtomicUsize = AtomicUsize::new(0);
static HANDLE: AtomicU32 = AtomicU32::new(0);

fn steam() -> MutexGuard<'static, Steam> {
    STEAM.lock().unwrap_or_else(PoisonError::into_inner)
}

/// OCERZ_M32LOG=steam.
fn steam_log() -> bool {
    static ON: LazyLock<bool> =
        LazyLock::new(|| getenv(c"OCERZ_M32LOG").is_some_and(|v| v.to_bytes().windows(5).any(|w| w == b"steam")));
    *ON
}

fn leaked(s: &str) -> *mut c_char {
    CString::new(s).unwrap_or_default().into_raw()
}

/// The slot of one `m` line: `(index, slot)`.
fn method_line(f: &[&str]) -> Option<(usize, Slot)> {
    let [_, k, name, gnote, hnote, rest @ ..] = f else {
        return None;
    };
    let k = k.parse().ok()?;
    let flags = rest.first().map_or(&b""[..], |e| e.as_bytes());
    let flag = flags.first().copied().unwrap_or(0);
    let (mut rsize, mut rclass, mut bad) = (0, 0, false);
    if flag == b'R' {
        let digits = flags[1..].iter().take_while(|c| c.is_ascii_digit()).count();
        let size = std::str::from_utf8(&flags[1..1 + digits])
            .ok()
            .and_then(|d| d.parse::<usize>().ok());
        match (size, flags.get(1 + digits)) {
            (Some(n @ 1..=64), Some(&c)) => (rsize, rclass) = (n, c),
            _ => bad = true,
        }
    }
    let name_ptr = leaked(name);
    // SAFETY: a record of pointers and integers, valid zeroed.
    let mut ex: Box<M32Export> = Box::new(unsafe { core::mem::zeroed() });
    ex.kind = M32_EX_FN as i32;
    ex.lib = leaked("(steamclient)");
    ex.name = name_ptr;
    ex.gnote = leaked(gnote);
    ex.hnote = leaked(hnote);
    // SAFETY: a C string leaked above.
    let name = unsafe { CStr::from_ptr(name_ptr) };
    Some((
        k,
        Slot {
            name,
            flag,
            bad,
            ex: Box::into_raw(ex),
            rsize,
            rclass,
        },
    ))
}

fn bad_line(f: &[&str]) -> Option<(usize, Slot)> {
    let [_, k, name, ..] = f else { return None };
    // SAFETY: a C string leaked here.
    let name = unsafe { CStr::from_ptr(leaked(name)) };
    Some((
        k.parse().ok()?,
        Slot {
            name,
            flag: 0,
            bad: true,
            ex: core::ptr::null_mut(),
            rsize: 0,
            rclass: 0,
        },
    ))
}

/// Reads runtime/apis32's steam.api, once.
fn load_db(s: &mut Steam) {
    if core::mem::replace(&mut s.loaded, true) {
        return;
    }
    // SAFETY: a static directory or null.
    let dir = unsafe { cstr_bytes(m32_db_dir()) };
    let dir = if dir.is_empty() { &b"."[..] } else { dir };
    let path = std::path::Path::new(std::ffi::OsStr::from_bytes(dir)).join("steam.api");
    let Ok(text) = std::fs::read(&path) else {
        diag!(
            "ocerz: m32: no Steam interface database at {} (make steam32)",
            path.display()
        );
        return;
    };
    let mut warned = None;
    for line in String::from_utf8_lossy(&text).lines() {
        let f: Vec<&str> = line.split_ascii_whitespace().collect();
        if line.starts_with("iface ")
            && let Some(version) = f.get(1)
        {
            let sdk = f.get(3).copied().unwrap_or("").to_string();
            s.ifaces.push(Iface {
                version: (*version).to_string(),
                sdk,
                slots: Vec::new(),
            });
            continue;
        }
        let parsed = if line.starts_with("m ") {
            method_line(&f)
        } else if line.starts_with("bad ") {
            bad_line(&f)
        } else {
            None
        };
        let i = s.ifaces.len().wrapping_sub(1);
        let Some(cur) = s.ifaces.last_mut() else { continue };
        let Some((k, slot)) = parsed else { continue };
        // the generator and the bridge disagree: the later slots would sit one off
        if k != cur.slots.len() {
            if warned != Some(i) {
                diag!(
                    "ocerz: m32: steam: {} in {} has slot {k} where {} belongs; its slots from there are left out \
                     (make steam32 again)",
                    cur.version,
                    path.display(),
                    cur.slots.len()
                );
            }
            warned = Some(i);
            continue;
        }
        cur.slots.push(slot);
    }
}

/// The trap id of the call.
///
/// # Safety
///
/// `cpu` at a trap.
unsafe fn trap_id(cpu: *mut Cpu) -> u32 {
    // SAFETY: per the contract.
    unsafe { ((*cpu).rip - crate::dyldapi::DYLDAPI_LO) as u32 }
}

m32_handlers! {
    /// A slot the database marks bad: answers 0.
    fn sp_bad(vm, cpu) {
        let e = m32_export_by_id(trap_id(cpu));
        if steam_log() {
            let name = e.as_ref().map_or(&b"?"[..], |e| cstr_bytes(e.name));
            diag!(
                "ocerz: m32: steam: {}, which the bridge cannot cross, was called (from {:#x}), answering 0",
                String::from_utf8_lossy(name),
                m32_rd((*cpu).gpr[RSP as usize] as u32)
            );
        }
        m32_ok(cpu, 0)
    }
}

/// The guest offset of the last pointer argument in a notation: an I method's version string.
fn last_ptr_arg(gnote: &[u8]) -> u32 {
    let args = gnote
        .iter()
        .position(|&c| c == b'(')
        .map_or(&b""[..], |i| &gnote[i + 1..]);
    let (mut off, mut at) = (4, 0);
    for &c in args.iter().take_while(|&&c| c != b')') {
        if c == b'p' || c == b's' {
            at = off;
        }
        off += if matches!(c, b'l' | b'L' | b'd') { 8 } else { 4 };
    }
    at
}

/// A C string Steam returns, copied into guest memory once per host string and content; game threads call in at once.
fn guest_string(host: *const c_char) -> u32 {
    // by the host string's address: what it held, and where the guest's copy is
    #[allow(clippy::type_complexity)]
    static STRINGS: LazyLock<Mutex<HashMap<usize, (Vec<u8>, u32)>>> = LazyLock::new(Mutex::default);
    if host.is_null() {
        return 0;
    }
    // SAFETY: a C string of Steam's.
    let s = unsafe { cstr_bytes(host) };
    let mut strings = STRINGS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((copy, g)) = strings.get(&(host as usize))
        && copy == s
    {
        return *g;
    }
    let g = m32_static_alloc(s.len() as u32 + 1, 1);
    if g == 0 {
        return 0;
    }
    // SAFETY: room for the string and its NUL.
    unsafe {
        core::ptr::copy_nonoverlapping(s.as_ptr(), m32_h(g).cast(), s.len());
        m32_h(g).cast::<u8>().add(s.len()).write(0);
    }
    strings.insert(host as usize, (s.to_vec(), g));
    g
}

/// The flagged slot of a trap: (flag, result size, result class, export, name).
fn flagged(id: u32) -> Option<(u8, usize, u8, *mut M32Export, &'static CStr)> {
    let s = steam();
    let &(i, k) = s.flagged.get(&id)?;
    let slot = &s.ifaces[i].slots[k];
    Some((slot.flag, slot.rsize, slot.rclass, slot.ex, slot.name))
}

m32_handlers! {
    /// An I or S method: the generic crossing, then its result wrapped or copied.
    fn sp_flagged(vm, cpu) {
        let Some((flag, _, _, ex, _)) = flagged(trap_id(cpu)) else { return m32_ok(cpu, 0) };
        let esp = (*cpu).gpr[RSP as usize] as u32;
        let vat = if flag == b'I' { last_ptr_arg(cstr_bytes((*ex).gnote)) } else { 0 };
        let mut version = Vec::new();
        if vat != 0 && m32_rd(esp + vat) != 0 {
            version = cstr_bytes(m32_h(m32_rd(esp + vat)).cast()).iter().copied().take(127).collect();
        }
        let rc = m32_cross(vm, cpu, ex);
        let r = (*cpu).gpr[RAX as usize] as u32;
        let host = if r != 0 { m32_host(r) } else { core::ptr::null_mut() };
        let out = if flag == b'I' {
            proxy_for(host, &String::from_utf8_lossy(&version))
        } else {
            guest_string(host.cast())
        };
        (*cpu).gpr[RAX as usize] = out.into();
        rc
    }

    /// A method returning a record by value (flag `R<size><class>`).  i386 code gets one of 1, 2, 4 or 8 bytes back in
    /// eax:edx; a larger one it hands a pointer for ahead of `this`, which the method fills, returns in eax and pops.
    /// arm64 returns one of up to 16 bytes in x0 and x1, or in s0-s3 or d0-d3 when its fields are all floats or doubles
    /// (class f or d), and a larger one through x8.  Steam Input's GetDigitalActionData and GetAnalogActionData are such
    /// methods, which Left 4 Dead 2 calls every frame once a controller is connected; answered as bad slots, the analog
    /// one left the hidden pointer on the stack and the game returned into it.  The arguments are this, integers and
    /// pointers.
    fn sp_record(vm, cpu) {
        let _ = vm;
        record_call(cpu)
    }
}

/// # Safety
///
/// `cpu` at a record method's trap.
unsafe fn record_call(cpu: *mut Cpu) -> i32 {
    // SAFETY: the guest's call, read by the slot's notation, and the host method with its registers.
    unsafe {
        let slot = flagged(trap_id(cpu));
        let esp = (*cpu).gpr[RSP as usize] as u32;
        let size = slot.map_or(0, |s| s.1);
        let in_regs = matches!(size, 1 | 2 | 4 | 8);
        let hidden = if in_regs || slot.is_none() { 0 } else { m32_rd(esp + 4) };
        let mut at = esp + if in_regs { 4 } else { 8 };
        let (mut x, v) = ([0u64; 8], [0u64; 8]);
        let (mut ox, mut ov) = ([0u64; 8], [0u64; 8]);
        let mut res = [0u8; 64];
        let host_fn = slot.map_or(core::ptr::null_mut(), |s| (*s.3).host_fn);
        let mut ok = !host_fn.is_null();
        if let Some((.., ex, _)) = slot.filter(|_| ok) {
            let gnote = cstr_bytes((*ex).gnote);
            let args = gnote
                .iter()
                .position(|&c| c == b'(')
                .map_or(&b""[..], |i| &gnote[i + 1..]);
            for (nx, &c) in args.iter().take_while(|&&c| c != b')').enumerate() {
                if nx == 8 {
                    ok = false;
                    break;
                }
                let w = m32_rd(at);
                let mut bytes = 4;
                x[nx] = match c {
                    b'p' => m32_host(w) as u64,
                    b'L' | b'l' => {
                        bytes = 8;
                        u64::from(w) | u64::from(m32_rd(at + 4)) << 32
                    }
                    b'u' => w.into(),
                    b'i' => i64::from(w as i32) as u64,
                    b'B' => u64::from(w as u8),
                    b'b' => i64::from(w as i8) as u64,
                    b'H' => u64::from(w as u16),
                    b'h' => i64::from(w as i16) as u64,
                    _ => {
                        ok = false;
                        break;
                    }
                };
                at += bytes;
            }
        }
        if ok {
            let mut exception = core::ptr::null_mut();
            let x8 = if size > 16 {
                res.as_mut_ptr().cast()
            } else {
                core::ptr::null_mut()
            };
            crate::m32_catch::m32_call_native_catching(
                host_fn,
                x.as_ptr(),
                v.as_ptr(),
                core::ptr::null(),
                0,
                x8,
                ox.as_mut_ptr(),
                ov.as_mut_ptr(),
                &mut exception,
            );
        } else if steam_log() {
            let name = slot.map_or("?", |s| s.4.to_str().unwrap_or("?"));
            diag!("ocerz: m32: steam: {name}'s arguments do not cross, answering zeros");
        }
        if ok && size <= 16 {
            let unit = match slot.map_or(0, |s| s.2) {
                b'f' => 4,
                b'd' => 8,
                _ => 0,
            };
            if unit != 0 {
                // one per register
                for i in 0..size.div_ceil(unit) {
                    res[i * unit..(i + 1) * unit].copy_from_slice(&ov[i].to_le_bytes()[..unit]);
                }
            } else {
                for (i, b) in res[..size].iter_mut().enumerate() {
                    *b = ox[i / 8].to_le_bytes()[i % 8];
                }
            }
        }
        if in_regs || slot.is_none() {
            let mut low = [0u8; 8];
            low[..size.min(4)].copy_from_slice(&res[..size.min(4)]);
            if size == 8 {
                low[4..].copy_from_slice(&res[4..8]);
            }
            let low = u64::from_le_bytes(low);
            m32_ret(cpu, low as u32, (low >> 32) as u32, 0);
        } else {
            if hidden != 0 {
                core::ptr::copy_nonoverlapping(res.as_ptr(), m32_h(hidden).cast(), size);
            }
            m32_ret(cpu, hidden, 0, 4);
        }
        crate::interp::STEP_OK as i32
    }
}

fn special(name: &str, f: M32Special) -> u32 {
    let name = CString::new(name).unwrap_or_default();
    // SAFETY: a C string.
    unsafe { m32_export_special(name.as_ptr(), f) }
}

/// The guest vtable of traps for a host vtable of interface `i`.
///
/// # Safety
///
/// `hostvt` a vtable of at least as many functions as the interface has slots.
unsafe fn vtable_for(s: &mut Steam, hostvt: *const *mut c_void, i: usize) -> u32 {
    if let Some(v) = s.vtables.iter().find(|v| v.hostvt == hostvt as usize && v.iface == i) {
        return v.gvt;
    }
    let n = s.ifaces[i].slots.len();
    let gvt = m32_static_alloc(4 * n.max(1) as u32, 4);
    if gvt == 0 {
        return 0;
    }
    for k in 0..n {
        let slot = &s.ifaces[i].slots[k];
        let full = format!("{}::{}", s.ifaces[i].version, slot.name.to_string_lossy());
        let trap = if slot.bad {
            special(&full, Some(sp_bad))
        } else {
            // SAFETY: per the contract; the slot's export record.
            unsafe {
                let host = hostvt.add(k).read();
                (*slot.ex).host_fn = host;
                if slot.flag != 0 {
                    let trap = if slot.flag == b'R' {
                        special(&full, Some(sp_record))
                    } else {
                        special(&slot.name.to_string_lossy(), Some(sp_flagged))
                    };
                    s.flagged
                        .entry(trap - crate::dyldapi::DYLDAPI_LO as u32)
                        .or_insert((i, k));
                    trap
                } else {
                    m32_export_hostfn(host, (*slot.ex).gnote, (*slot.ex).hnote)
                }
            }
        };
        m32_wr(gvt + 4 * k as u32, trap);
    }
    s.vtables.push(Vtable {
        iface: i,
        hostvt: hostvt as usize,
        gvt,
    });
    gvt
}

/// The guest proxy of a host interface object: a guest object whose first word is its vtable of traps.
///
/// # Safety
///
/// `host` null or an object of interface `version`.
unsafe fn proxy_for(host: *mut c_void, version: &str) -> u32 {
    if host.is_null() {
        return 0;
    }
    let mut s = steam();
    load_db(&mut s);
    let found = s.ifaces.iter().position(|f| f.version == version);
    if let Some(i) = found
        // one object may serve two versions
        && let Some(p) = s.proxies.iter().find(|p| p.host == host as usize && p.iface == i)
    {
        return p.guest;
    }
    // SAFETY: a C++ object's first word is its vtable.
    let gvt = found.map_or(0, |i| unsafe {
        vtable_for(&mut s, host.cast::<*const *mut c_void>().read(), i)
    });
    let mut g = 0;
    if let Some(i) = found.filter(|_| gvt != 0) {
        g = m32_static_alloc(8, 4);
        if g != 0 {
            m32_wr(g, gvt);
            // SAFETY: the host object the proxy stands for.
            unsafe { m32_alias(g, host) };
            s.proxies.push(Proxy {
                host: host as usize,
                iface: i,
                guest: g,
            });
        }
    }
    let sdk = found.map(|i| s.ifaces[i].sdk.clone());
    drop(s);
    if steam_log() || found.is_none() {
        let how = if found.is_none() {
            "is not in the interface database, answering 0"
        } else if g != 0 {
            "bridged"
        } else {
            "could not be bridged"
        };
        diag!("ocerz: m32: steam: {version} {how}");
    }
    // which SDK era the game's client is
    if let Some(sdk) = sdk.filter(|_| g != 0 && steam_log() && version.starts_with("SteamClient")) {
        diag!(
            "ocerz: m32: steam: {version} as {sdk} declares it; callbacks are copied as SDK 1.23 and later lay them out"
        );
    }
    g
}

fn client_symbol(name: &CStr) -> *mut c_void {
    // SAFETY: the host client's handle and a C string.
    unsafe { libc::dlsym(CLIENT.load(Acquire) as *mut c_void, name.as_ptr()) }
}

/// The client's CallbackMsg_t.
#[repr(C)]
struct CallbackMsg {
    user: i32,
    id: i32,
    param: *const u8,
    size: i32,
}

m32_handlers! {
    /// void *CreateInterface(const char *version, int *return_code).
    fn sp_create_interface(vm, cpu) {
        type Create = unsafe extern "C" fn(*const c_char, *mut i32) -> *mut c_void;
        let create = fn_ptr::<Create>(client_symbol(c"CreateInterface"));
        let (gv, gr) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let version = if gv != 0 { m32_h(gv).cast_const().cast() } else { c"".as_ptr() };
        let mut rc = 0;
        let host = create.map_or(core::ptr::null_mut(), |f| f(version, &mut rc));
        if gr != 0 {
            m32_wr(gr, rc as u32);
        }
        let proxy = proxy_for(host, &String::from_utf8_lossy(cstr_bytes(version)));
        m32_ok(cpu, proxy)
    }

    /// bool Steam_BGetCallback(HSteamPipe, CallbackMsg_t *): the i386 message is {user, id, param, size}, 16 bytes.  The
    /// payload is copied as it is: since SDK 1.23 the Mac's callback structures are pack(4) and hold no pointers, so the
    /// client's bytes are the i386 game's; a game built with an older SDK may read them differently (OCERZ_M32LOG=steam
    /// names the SDK its SteamClient version comes from).  ponytail: one static buffer, as a game drains callbacks from
    /// one thread (SteamAPI_RunCallbacks); two threads at once would need a lock.
    fn sp_bget_callback(vm, cpu) {
        type Get = unsafe extern "C" fn(i32, *mut CallbackMsg) -> i32;
        static BUF: AtomicU32 = AtomicU32::new(0);
        static CAP: AtomicU32 = AtomicU32::new(0);
        let get = fn_ptr::<Get>(client_symbol(c"Steam_BGetCallback"));
        let gm = m32_arg(cpu, 1);
        let mut m = CallbackMsg { user: 0, id: 0, param: core::ptr::null(), size: 0 };
        let r = get.map_or(0, |f| f(m32_arg(cpu, 0) as i32, &mut m));
        if r != 0 && gm != 0 {
            let size = u32::try_from(m.size).unwrap_or(0);
            if size > CAP.load(Relaxed) {
                let cap = if size < 4096 { 4096 } else { size * 2 };
                CAP.store(cap, Relaxed);
                BUF.store(m32_static_alloc(cap, 8), Relaxed);
            }
            let buf = BUF.load(Relaxed);
            if size != 0 && buf != 0 && !m.param.is_null() {
                core::ptr::copy_nonoverlapping(m.param, m32_h(buf).cast(), size as usize);
            }
            m32_wr(gm, m.user as u32);
            m32_wr(gm + 4, m.id as u32);
            m32_wr(gm + 8, buf);
            m32_wr(gm + 12, size);
            if steam_log() {
                diag!("ocerz: m32: steam: callback {} ({size} bytes) for user {}", m.id, m.user);
            }
        }
        m32_ok(cpu, (r & 0xff) as u32)
    }

    fn sp_nothing(vm, cpu) {
        m32_ok(cpu, 0)
    }
}

/// The handle of the host's Steam client for a steamclient.dylib without an i386 slice, or 0 to load it as usual.
///
/// # Safety
///
/// `path` a C string.
pub unsafe fn m32_steam_dlopen(path: *const c_char) -> u32 {
    // SAFETY: per the contract.
    let bytes = unsafe { cstr_bytes(path) };
    let leaf = bytes.rsplit(|&c| c == b'/').next().unwrap_or(bytes);
    // SAFETY: per the contract.
    if leaf != b"steamclient.dylib" || unsafe { m32_is_i386(path) } != 0 || env_set!(c"OCERZ_NO_M32_STEAM") {
        return 0;
    }
    let shown = String::from_utf8_lossy(bytes);
    let lock = steam();
    if CLIENT.load(Acquire) == 0 {
        // SAFETY: per the contract.
        let h = unsafe { libc::dlopen(path, libc::RTLD_NOW | libc::RTLD_LOCAL) };
        CLIENT.store(h as usize, Release);
    }
    if CLIENT.load(Acquire) != 0 && HANDLE.load(Relaxed) == 0 {
        let g = m32_static_alloc(8, 4);
        if g != 0 {
            m32_wr(g, STEAM_MAGIC);
            HANDLE.store(g, Relaxed);
        }
    }
    drop(lock);
    if CLIENT.load(Acquire) == 0 {
        // SAFETY: dlerror's string, when there is one.
        let why = unsafe { cstr_bytes(libc::dlerror()) };
        diag!(
            "ocerz: m32: steam: cannot open {shown}: {}",
            String::from_utf8_lossy(why)
        );
        return 0;
    }
    if steam_log() {
        diag!("ocerz: m32: steam: {shown} opened as the host's client");
    }
    HANDLE.load(Relaxed)
}

/// dlsym on the bridged client's handle: a trap, or 0.
///
/// # Safety
///
/// `sym` a C string.
pub unsafe fn m32_steam_dlsym(handle: u32, sym: *const c_char) -> u32 {
    if handle == 0 || handle != HANDLE.load(Relaxed) {
        return 0;
    }
    // SAFETY: per the contract.
    let sym = unsafe { cstr_bytes(sym) };
    let breakpad = |name: &'static CStr| {
        (
            name,
            Some(Some(sp_nothing as unsafe extern "C" fn(*mut Vm, *mut Cpu) -> i32)),
            c"",
        )
    };
    let table: [(&CStr, Option<M32Special>, &CStr); 10] = [
        (c"_CreateInterface", Some(Some(sp_create_interface)), c""),
        (c"_Steam_BGetCallback", Some(Some(sp_bget_callback)), c""),
        (c"_Steam_FreeLastCallback", None, c"B(i)"),
        (c"_Steam_GetAPICallResult", None, c"B(iLpiip)"),
        (c"_Steam_ReleaseThreadLocalMemory", None, c"v(B)"),
        breakpad(c"_Breakpad_SteamMiniDumpInit"),
        breakpad(c"_Breakpad_SteamSetAppID"),
        breakpad(c"_Breakpad_SteamSetSteamID"),
        breakpad(c"_Breakpad_SteamWriteMiniDumpSetComment"),
        breakpad(c"_Breakpad_SteamWriteMiniDumpUsingExceptionInfoWithBuildId"),
    ];
    let Some(&(name, f, note)) = table.iter().find(|e| e.0.to_bytes() == sym) else {
        if steam_log() {
            diag!("ocerz: m32: steam: no bridge for {}", String::from_utf8_lossy(sym));
        }
        return 0;
    };
    if let Some(f) = f {
        static MADE: LazyLock<Mutex<HashMap<&'static [u8], u32>>> = LazyLock::new(Mutex::default);
        let mut made = MADE.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: a static C string.
        return *made
            .entry(name.to_bytes())
            .or_insert_with(|| unsafe { m32_export_special(name.as_ptr(), f) });
    }
    let bare = CString::new(&name.to_bytes()[1..]).unwrap_or_default();
    let host = client_symbol(&bare);
    // SAFETY: the client's function and its notation.
    unsafe { m32_export_hostfn(host, note.as_ptr(), note.as_ptr()) }
}
