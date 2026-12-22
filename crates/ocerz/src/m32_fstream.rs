//! Apple's layout of std::ofstream and std::fstream, on the runtime's GCC libstdc++ (include/ocerz/m32_image.h).
//!
//! Programs built for i386 with Apple's GCC 4 put a file stream's basic_filebuf on an 8-byte boundary, as Apple's
//! libstdc++.6.dylib did: an ofstream's filebuf at 8 and its basic_ios virtual base at 0x20c, where the GCC 15
//! libstdc++ in runtime/guest32 (tools/fetch_guest32_cxx.sh) has them at 4 and 0x208, as clang lays them out too.  An
//! ifstream comes out the same either way, its istream's gcount word ending at 8.  Such a program builds a stream
//! with inline code at its own offsets and then reaches the basic_ios through the library's vtable: Armagetron
//! Advanced's config save found its ios 4 bytes early, took the locale there for the tied stream and called flush
//! through it.
//!
//! So the library gets Apple's layout for basic_ofstream and basic_fstream, of char and of wchar_t.  Once it is bound,
//! the offsets in their vtables and construction vtables (the virtual base offset, and the ios's offset to top and
//! vcall offset), found through their VTTs, move by 4.  The members that use the filebuf's or the ios's offset
//! directly are answered here: the constructors (default and from a file name), the destructors (the library's D0
//! and thunks reach D1 through their stubs), open, close, is_open and rdbuf.  The work itself is the library's
//! (basic_ios, basic_ostream or basic_iostream, basic_filebuf), called with m32_call.  A failed open or close sets the
//! state as basic_ios::clear does and, when exceptions() asks for it, continues in __throw_ios_failure in place of
//! the call, so the exception unwinds straight into the program.  The C++11 members (move, swap, the string
//! overloads) keep GCC 15's code: nothing built for Apple's library calls them.  OCERZ_NO_M32_APPLE_FSTREAM=1 leaves
//! the library as it is.

use crate::cpu::{Cpu, RSP};
use crate::diag;
use crate::interp::STEP_OK;
use crate::m32::{m32_arg, m32_h, m32_ok, m32_rd, m32_wr};
use crate::m32_image::M32Image;
use crate::m32_mem::m32_static_alloc;
use crate::types::diag_write;
use crate::util::{RecursiveMutex, cstr_bytes, getenv};
use crate::vm::Vm;
use core::ffi::c_char;
use std::ffi::CString;
use std::sync::{Mutex, MutexGuard, PoisonError};

const IOS_EXCEPTIONS: u32 = 0x10; // ios_base::_M_exception
const IOS_STATE: u32 = 0x14; // ios_base::_M_streambuf_state
const FAILBIT: u32 = 4;
const BADBIT: u32 = 1;
const OPENMODE_OUT: u32 = 16;

const OP_C1: usize = 0;
const OP_C2: usize = 1;
const OP_C1_NAME: usize = 2;
const OP_C2_NAME: usize = 3;
const OP_D1: usize = 4;
const OP_D2: usize = 5;
const OP_D4: usize = 6;
const OP_OPEN: usize = 7;
const OP_CLOSE: usize = 8;
const OP_IS_OPEN: usize = 9;
const OP_IS_OPEN_CONST: usize = 10;
const OP_RDBUF: usize = 11;
const NOPS: usize = 12;

/// The members answered here; "%" is the class.
const OPS: [&str; NOPS] = [
    "__ZN%C1Ev",
    "__ZN%C2Ev",
    "__ZN%C1EPKcSt13_Ios_Openmode",
    "__ZN%C2EPKcSt13_Ios_Openmode",
    "__ZN%D1Ev",
    "__ZN%D2Ev",
    "__ZN%D4Ev",
    "__ZN%4openEPKcSt13_Ios_Openmode",
    "__ZN%5closeEv",
    "__ZN%7is_openEv",
    "__ZNK%7is_openEv",
    "__ZNK%5rdbufEv",
];

// the library calls a member makes; '@' is the character type
const H_IOS_C2: usize = 0;
const H_IOS_D2: usize = 1;
const H_INIT: usize = 2;
const H_BASE_C2: usize = 3;
const H_BASE_D2: usize = 4;
const H_FB_C1: usize = 5;
const H_FB_D1: usize = 6;
const H_FB_OPEN: usize = 7;
const H_FB_CLOSE: usize = 8;
const H_FB_IS_OPEN: usize = 9;
const NHELP: usize = 10;
const HELPERS: [&str; NHELP] = [
    "__ZNSt9basic_iosI@St11char_traitsI@EEC2Ev",
    "__ZNSt9basic_iosI@St11char_traitsI@EED2Ev",
    "__ZNSt9basic_iosI@St11char_traitsI@EE4initEPSt15basic_streambufI@S1_E",
    "",
    "",
    "__ZNSt13basic_filebufI@St11char_traitsI@EEC1Ev",
    "__ZNSt13basic_filebufI@St11char_traitsI@EED1Ev",
    "__ZNSt13basic_filebufI@St11char_traitsI@EE4openEPKcSt13_Ios_Openmode",
    "__ZNSt13basic_filebufI@St11char_traitsI@EE5closeEv",
    "__ZNKSt13basic_filebufI@St11char_traitsI@EE7is_openEv",
];

struct FsClass {
    cls: &'static str,
    ch: char,
    /// An iostream base, its ostream at 8; else an ostream.
    fstream: bool,
    /// Where GCC 15 has the basic_ios; Apple's is 4 further.
    ios_gcc: u32,
    base_c2: &'static str,
    base_d2: &'static str,
}

const fn class(
    cls: &'static str,
    ch: char,
    fstream: bool,
    ios_gcc: u32,
    base_c2: &'static str,
    base_d2: &'static str,
) -> FsClass {
    FsClass {
        cls,
        ch,
        fstream,
        ios_gcc,
        base_c2,
        base_d2,
    }
}

const NCLS: usize = 4;
static CLS: [FsClass; NCLS] = [
    class(
        "St14basic_ofstreamIcSt11char_traitsIcEE",
        'c',
        false,
        0x208,
        "__ZNSoC2Ev",
        "__ZNSoD2Ev",
    ),
    class(
        "St14basic_ofstreamIwSt11char_traitsIwEE",
        'w',
        false,
        0x20c,
        "__ZNSt13basic_ostreamIwSt11char_traitsIwEEC2Ev",
        "__ZNSt13basic_ostreamIwSt11char_traitsIwEED2Ev",
    ),
    class(
        "St13basic_fstreamIcSt11char_traitsIcEE",
        'c',
        true,
        0x210,
        "__ZNSdC2Ev",
        "__ZNSdD2Ev",
    ),
    class(
        "St13basic_fstreamIwSt11char_traitsIwEE",
        'w',
        true,
        0x214,
        "__ZNSt14basic_iostreamIwSt11char_traitsIwEEC2Ev",
        "__ZNSt14basic_iostreamIwSt11char_traitsIwEED2Ev",
    ),
];

impl FsClass {
    fn fb_off(&self) -> u32 {
        if self.fstream { 16 } else { 8 }
    }
    fn ios_off(&self) -> u32 {
        self.ios_gcc + 4
    }
    fn streambuf_off(&self) -> u32 {
        if self.ch == 'w' { 0x7c } else { 0x78 } // basic_ios::_M_streambuf
    }
    fn vtt_ios(&self) -> u32 {
        if self.fstream { 8 } else { 3 }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Checked {
    Unchecked,
    Checking,
    Ready,
    Off,
}

/// What [`check`] found, and the traps made.
struct State {
    checked: Checked,
    tt: [u32; NCLS],
    fns: [[u32; NHELP]; NCLS],
    trap: [[u32; NOPS]; NCLS],
    /// __throw_ios_failure(const char *), and "basic_ios::clear".
    throw: u32,
    throw_what: u32,
    /// Vtable words already moved.
    moved: Vec<u32>,
}

static G_STATE: Mutex<State> = Mutex::new(State {
    checked: Checked::Unchecked,
    tt: [0; NCLS],
    fns: [[0; NHELP]; NCLS],
    trap: [[0; NOPS]; NCLS],
    throw: 0,
    throw_what: 0,
    moved: Vec::new(),
});
/// Held across the check, whose own lookups come back in.
static G_LOCK: RecursiveMutex = RecursiveMutex::new();

fn state() -> MutexGuard<'static, State> {
    G_STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// # Safety
///
/// `img` a loaded image.
unsafe fn symbol(img: *mut M32Image, name: &str) -> u32 {
    let name = CString::new(name).unwrap_or_default();
    // SAFETY: per the contract.
    unsafe { crate::m32_dyld::m32_image_symbol(img, name.as_ptr()) }
}

/// Whether `img` is the libstdc++ this file knows: each class's vtable has GCC 15's offset, and every call is there.
///
/// # Safety
///
/// `img` a loaded image.
unsafe fn check(img: *mut M32Image) -> Result<(), &'static str> {
    if getenv(c"OCERZ_NO_M32_APPLE_FSTREAM").is_some() {
        return Err("OCERZ_NO_M32_APPLE_FSTREAM");
    }
    // SAFETY: per the contract.
    unsafe {
        for (i, c) in CLS.iter().enumerate() {
            let tv = symbol(img, &format!("__ZTV{}", c.cls));
            let tt = symbol(img, &format!("__ZTT{}", c.cls));
            state().tt[i] = tt;
            if tv == 0 || tt == 0 || m32_rd(tv) != c.ios_gcc {
                return Err("a vtable is not GCC 15's");
            }
            for (h, &pattern) in HELPERS.iter().enumerate() {
                let f = match h {
                    H_BASE_C2 => symbol(img, c.base_c2),
                    H_BASE_D2 => symbol(img, c.base_d2),
                    _ => symbol(img, &pattern.replace('@', &c.ch.to_string())),
                };
                state().fns[i][h] = f;
                if f == 0 {
                    return Err("a member it calls is missing");
                }
            }
        }
        let throw = symbol(img, "__ZSt19__throw_ios_failurePKc");
        let what = c"basic_ios::clear".to_bytes_with_nul();
        let g = m32_static_alloc(what.len() as u32, 4);
        core::ptr::copy_nonoverlapping(what.as_ptr(), m32_h(g).cast::<u8>(), what.len());
        let mut s = state();
        (s.throw, s.throw_what) = (throw, g);
    }
    Ok(())
}

/// Whether `img` is checked and found to be the library this file knows, checking it the first time; G_LOCK held.
///
/// # Safety
///
/// `img` a loaded image.
unsafe fn ready(img: *mut M32Image) -> bool {
    let checked = state().checked;
    if checked == Checked::Unchecked {
        state().checked = Checked::Checking; // its lookups, back through m32_fstream_symbol, answer nothing meanwhile
        // SAFETY: per the contract.
        let why = unsafe { check(img) };
        state().checked = if why.is_err() { Checked::Off } else { Checked::Ready };
        if let Err(why) = why {
            if why != "OCERZ_NO_M32_APPLE_FSTREAM" {
                // SAFETY: the image's path.
                let path = unsafe { cstr_bytes((*img).path.as_ptr()) };
                diag!(
                    "ocerz: m32: {}: file streams keep GCC's layout ({why})\n",
                    String::from_utf8_lossy(path)
                );
            }
        }
    }
    state().checked == Checked::Ready
}

/// Port of C `m32_fstream_symbol` (src/m32_fstream.c:190): the trap answering `name`, when `img` is the runtime's
/// libstdc++ and `name` one of the members above; else 0.
///
/// # Safety
///
/// `img` a loaded image, `name` a C string.
pub unsafe fn m32_fstream_symbol(img: *mut M32Image, name: *const c_char) -> u32 {
    // SAFETY: per the contract.
    let text = unsafe { cstr_bytes(name) };
    if !text.starts_with(b"__ZN") || !text.windows(8).any(|w| w == b"fstreamI") {
        return 0;
    }
    let _held = G_LOCK.lock();
    for (i, c) in CLS.iter().enumerate() {
        // SAFETY: per the contract.
        if !unsafe { ready(img) } {
            break;
        }
        if !text.windows(c.cls.len()).any(|w| w == c.cls.as_bytes()) {
            continue;
        }
        if let Some(op) = OPS.iter().position(|op| op.replace('%', c.cls).as_bytes() == text) {
            let mut trap = state().trap[i][op];
            if trap == 0 {
                // SAFETY: per the contract.
                trap = unsafe { crate::m32_bridge::m32_export_special(name, Some(sp_fstream)) };
                state().trap[i][op] = trap;
            }
            return trap;
        }
    }
    0
}

/// A vtable's offset word, moved by 4 away from 0 when it reaches the basic_ios (it is ios or ios - 8 from where it is
/// read); each word once, as two VTT entries could share an address point.
fn move_offset(at: u32, ios: u32, moved: &mut Vec<u32>) {
    if moved.contains(&at) {
        return;
    }
    let (w, lo, hi) = (m32_rd(at) as i32, ios as i32 - 8, ios as i32);
    let w = if (lo..=hi).contains(&w) {
        w + 4
    } else if (-hi..=-lo).contains(&w) {
        w - 4
    } else {
        return;
    };
    m32_wr(at, w as u32);
    if moved.len() < 4 * 10 * 2 {
        moved.push(at);
    }
}

/// Port of C `m32_fstream_fixup` (src/m32_fstream.c:232): Apple's offsets in the vtables of the runtime's libstdc++, once
/// it is bound and before it is protected.
///
/// # Safety
///
/// `img` a loaded image.
pub unsafe fn m32_fstream_fixup(img: *mut M32Image) {
    // SAFETY: per the contract.
    if unsafe { (*img).runtime_cxx } == 0 {
        return;
    }
    let ok = {
        let _held = G_LOCK.lock();
        // SAFETY: per the contract.
        unsafe { ready(img) }
    };
    if !ok {
        return;
    }
    let mut s = state();
    let tt = s.tt;
    for (i, c) in CLS.iter().enumerate() {
        for k in 0..if c.fstream { 10 } else { 4 } {
            let point = m32_rd(tt[i] + 4 * k); // an address point: its words before it
            move_offset(point - 12, c.ios_gcc, &mut s.moved); // virtual base offset, or the ios's vcall offset
            move_offset(point - 8, c.ios_gcc, &mut s.moved); // offset to top
        }
    }
}

/// The library's members of one class, for a call.
struct Lib {
    vm: *mut Vm,
    c: &'static FsClass,
    fns: [u32; NHELP],
    tt: u32,
    throw: u32,
    throw_what: u32,
}

impl Lib {
    /// # Safety
    ///
    /// This thread's vm.
    unsafe fn call(&self, h: usize, args: &[u32]) -> u32 {
        let none = core::ptr::null_mut();
        let st0 = core::ptr::null_mut();
        // SAFETY: per the contract.
        unsafe { crate::m32_callback::m32_call(self.vm, self.fns[h], args.as_ptr(), args.len() as i32, none, st0) }
    }

    /// The vptrs of `this` from `vtt`: the complete class's VTT or the one a derived class passed.
    fn set_vptrs(&self, this: u32, vtt: u32) {
        let primary = m32_rd(vtt);
        m32_wr(this, primary);
        m32_wr(
            this.wrapping_add(m32_rd(primary - 12)),
            m32_rd(vtt + 4 * self.c.vtt_ios()),
        );
        if self.c.fstream {
            m32_wr(this + 8, m32_rd(vtt + 36)); // the ostream inside the iostream
        }
    }

    /// As GCC's constructors: the virtual base when complete, the stream base, the vptrs, the filebuf, init.
    ///
    /// # Safety
    ///
    /// `this` a stream being built.
    unsafe fn construct(&self, this: u32, mut vtt: u32, complete: bool) {
        // SAFETY: per the contract.
        unsafe {
            if complete {
                vtt = self.tt;
                self.call(H_IOS_C2, &[this + self.c.ios_off()]);
            }
            self.call(H_BASE_C2, &[this, vtt + 4]);
            self.set_vptrs(this, vtt);
            self.call(H_FB_C1, &[this + self.c.fb_off()]);
            self.call(H_INIT, &[ios_of(this), this + self.c.fb_off()]);
        }
    }

    /// As GCC's destructors: flags bit 1 destroys the virtual base too (D1); `vtt` is a derived class's for D2.
    ///
    /// # Safety
    ///
    /// `this` a stream.
    unsafe fn destroy(&self, this: u32, flags: u32, mut vtt: u32) {
        if flags != 0 {
            vtt = self.tt;
        }
        self.set_vptrs(this, vtt);
        // SAFETY: per the contract.
        unsafe {
            self.call(H_FB_D1, &[this + self.c.fb_off()]);
            self.call(H_BASE_D2, &[this, vtt + 4]);
            if flags & 2 != 0 {
                self.call(H_IOS_D2, &[this + self.c.ios_off()]);
            }
        }
    }

    /// basic_ios::clear(state) on `ios`, then the return from the trapped call, or the throw clear makes in its place.
    ///
    /// # Safety
    ///
    /// `cpu` at the trapped call.
    unsafe fn clear_and_return(&self, cpu: *mut Cpu, ios: u32, mut st: u32) -> i32 {
        if m32_rd(ios + self.c.streambuf_off()) == 0 {
            st |= BADBIT;
        }
        m32_wr(ios + IOS_STATE, st);
        // SAFETY: per the contract.
        unsafe {
            if m32_rd(ios + IOS_EXCEPTIONS) & st == 0 || self.throw == 0 {
                return m32_ok(cpu, 0);
            }
            let c = &mut *cpu;
            m32_wr(c.gpr[RSP as usize] as u32 + 4, self.throw_what); // the call's own first argument slot
            c.rip = self.throw.into();
        }
        STEP_OK as i32
    }

    /// # Safety
    ///
    /// `cpu` at the trapped call on stream `this`.
    unsafe fn open_and_return(&self, cpu: *mut Cpu, this: u32, name: u32, mode: u32) -> i32 {
        let mode = mode | if self.c.fstream { 0 } else { OPENMODE_OUT };
        // SAFETY: per the contract.
        unsafe {
            let ok = self.call(H_FB_OPEN, &[this + self.c.fb_off(), name, mode]);
            let ios = ios_of(this);
            self.clear_and_return(cpu, ios, if ok != 0 { 0 } else { m32_rd(ios + IOS_STATE) | FAILBIT })
        }
    }
}

/// Where `this`'s basic_ios is, by its vtable (the library's, or the construction vtable of a class built on it).
fn ios_of(this: u32) -> u32 {
    this.wrapping_add(m32_rd(m32_rd(this) - 12))
}

unsafe extern "C" fn sp_fstream(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    // SAFETY: the special's arguments.
    unsafe {
        let trap = (*cpu).rip as u32;
        let found = {
            let s = state();
            let at = s
                .trap
                .iter()
                .enumerate()
                .find_map(|(i, t)| t.iter().position(|&x| x == trap).map(|op| (i, op)));
            at.map(|(i, op)| {
                let lib = Lib {
                    vm,
                    c: &CLS[i],
                    fns: s.fns[i],
                    tt: s.tt[i],
                    throw: s.throw,
                    throw_what: s.throw_what,
                };
                (lib, op)
            })
        };
        let Some((lib, op)) = found else { return m32_ok(cpu, 0) };
        let (this, a1) = (m32_arg(cpu, 0), m32_arg(cpu, 1));
        let fb = this + lib.c.fb_off();
        match op {
            OP_C1 => lib.construct(this, 0, true),
            OP_C2 => lib.construct(this, a1, false),
            OP_C1_NAME => {
                lib.construct(this, 0, true);
                let mode = m32_arg(cpu, 2);
                return lib.open_and_return(cpu, this, a1, mode);
            }
            OP_C2_NAME => {
                lib.construct(this, a1, false);
                let (name, mode) = (m32_arg(cpu, 2), m32_arg(cpu, 3));
                return lib.open_and_return(cpu, this, name, mode);
            }
            OP_D1 => lib.destroy(this, 2, 0),
            OP_D2 => lib.destroy(this, 0, a1),
            OP_D4 => lib.destroy(this, a1, m32_arg(cpu, 2)),
            OP_OPEN => {
                let mode = m32_arg(cpu, 2);
                return lib.open_and_return(cpu, this, a1, mode);
            }
            OP_CLOSE => {
                if lib.call(H_FB_CLOSE, &[fb]) == 0 {
                    let ios = ios_of(this);
                    return lib.clear_and_return(cpu, ios, m32_rd(ios + IOS_STATE) | FAILBIT);
                }
            }
            OP_IS_OPEN | OP_IS_OPEN_CONST => {
                let v = lib.call(H_FB_IS_OPEN, &[fb]) & 0xff;
                return m32_ok(cpu, v);
            }
            OP_RDBUF => return m32_ok(cpu, fb),
            _ => {}
        }
        m32_ok(cpu, 0)
    }
}
