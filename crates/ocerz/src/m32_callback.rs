//! Calls into i386 guest code (include/ocerz/m32.h).
//!
//! m32_call runs a guest function with 32-bit arguments on the calling thread's guest cpu (loader work: initializers,
//! atexit handlers).  m32_callback turns a guest function pointer handed to a host function into something the host
//! can call: a slot of AArchX's callback bank reserved for m32, whose dispatcher reads the arm64 arguments by the
//! host notation, converts them to i386 cdecl words by the guest notation, runs the guest function and converts its
//! EAX / EDX:EAX / ST0 result back.

use crate::abi::{ABI_CALLBACK_SLOTS, ABI_ROUND_MASK, ABI_ROUND_NEAREST};
use crate::bridge::BridgeFrame;
use crate::cpu::{Cpu, RSP};
use crate::diag;
use crate::m32::{M32_CS, M32_EX_FN, M32_ID_SENTINEL, m32_h, m32_rd, m32_trap_addr, m32_wr};
use crate::m32_sig::{M32Sig, M32Type};
use crate::types::diag_write;
use crate::util::{cstr_bytes, getenv};
use crate::vm::{GuestCall, Vm};
use core::ffi::{c_char, c_void};
use core::sync::atomic::{AtomicI32, AtomicPtr, Ordering::*};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{LazyLock, Mutex, PoisonError};

/// The main cpu is running (before: loader calls use it).
pub static M32_STARTED: AtomicI32 = AtomicI32::new(0);

/// The calling thread's guest cpu, attaching a 32-bit one to a thread the host started.
///
/// # Safety
///
/// `vm` live.
unsafe fn guest_cpu(vm: *mut Vm) -> *mut Cpu {
    let cpu = crate::vm::vm_current_cpu();
    // SAFETY: per the contract.
    unsafe {
        if cpu.is_null() && M32_STARTED.load(Relaxed) == 0 {
            return &raw mut (*vm).cpu; // loader work on the main thread before the program starts
        }
        if cpu.is_null() || (*cpu).mode32 == 0 {
            return m32_thread_attach(vm);
        }
    }
    cpu
}

/// Port of C `m32_thread_attach` (src/m32_callback.c:45): AArchX's attach gives the thread a cpu, a 2 MB guest stack
/// from the window and a thread block; it becomes 32-bit.
///
/// # Safety
///
/// `vm` live.
pub unsafe fn m32_thread_attach(vm: *mut Vm) -> *mut Cpu {
    // SAFETY: per the contract.
    unsafe {
        let cpu = crate::vm::thread_attach(vm);
        if !cpu.is_null() && (*cpu).mode32 == 0 {
            (*cpu).mode32 = 1;
            (*cpu).cs_sel = M32_CS as u16;
            (*cpu).seg_sel[crate::decode::SREG_CS as usize] = M32_CS as u16;
        }
        cpu
    }
}

/// Port of C `m32_call` (src/m32_callback.c:55): calls guest function `fn_` with `nargs` stack words.
///
/// # Safety
///
/// `vm` live, `args` of `nargs` words, `edx` and `st0` null or writable.
pub unsafe fn m32_call(vm: *mut Vm, fn_: u32, args: *const u32, nargs: i32, edx: *mut u32, st0: *mut f64) -> u32 {
    // SAFETY: per the contract.
    unsafe {
        let cpu = guest_cpu(vm);
        if cpu.is_null() || nargs > 16 {
            return 0;
        }
        let mut call = GuestCall::default();
        for i in 0..nargs.max(0) as usize {
            call.stack[i] = (*args.add(i)).into();
        }
        call.nstack = nargs;
        let top = ((*cpu).gpr[RSP as usize] as u32).wrapping_sub(256) & !15;
        let mut saved = core::mem::MaybeUninit::<BridgeFrame>::zeroed();
        crate::bridge::bridge_guest_enter(saved.as_mut_ptr());
        let fpcr = crate::cpu::afp_guest(); // translated code relies on FPCR.AH
        crate::vm::vm_call32(vm, fn_, &mut call, top, m32_trap_addr(M32_ID_SENTINEL));
        crate::cpu::afp_restore(fpcr);
        crate::bridge::bridge_guest_leave(saved.as_ptr());
        if !edx.is_null() {
            *edx = call.rdx as u32;
        }
        if !st0.is_null() {
            *st0 = f64::from_bits(call.xmm0);
        }
        call.rax as u32
    }
}

struct M32Cb {
    fn_: u32,
    g: *const M32Sig,
    h: *const M32Sig,
    gnote: CString,
}

static G_CBS: [AtomicPtr<M32Cb>; ABI_CALLBACK_SLOTS as usize] =
    [const { AtomicPtr::new(core::ptr::null_mut()) }; ABI_CALLBACK_SLOTS as usize];

/// (guest function, guest notation, host notation) to the callback made for them.
type Known = HashMap<(u32, Vec<u8>, Vec<u8>), usize>;
static G_KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Default::default);

/// The host arguments of a callback, read the way Apple's arm64 ABI placed them.
struct HostArgs {
    x: *const u64,
    v: *const u64,
    stack: *const u8,
    nx: usize,
    nv: usize,
    sp: u32,
}

impl HostArgs {
    /// # Safety
    ///
    /// The stack holds the argument.
    unsafe fn take_stack(&mut self, size: u32, align: u32) -> u64 {
        let align = align.max(1);
        self.sp = (self.sp + align - 1) & !(align - 1);
        let mut v = 0u64;
        // SAFETY: per the contract.
        unsafe {
            let from = self.stack.add(self.sp as usize);
            core::ptr::copy_nonoverlapping(from, (&raw mut v).cast(), size.min(8) as usize);
        }
        self.sp += size;
        v
    }

    /// # Safety
    ///
    /// The caller passed an integer or pointer here.
    unsafe fn int(&mut self, size: u32) -> u64 {
        // SAFETY: per the contract.
        unsafe {
            if self.nx < 8 {
                self.nx += 1;
                *self.x.add(self.nx - 1)
            } else {
                self.take_stack(size, size)
            }
        }
    }

    /// # Safety
    ///
    /// The caller passed a float or double here.
    unsafe fn float(&mut self, size: u32) -> u64 {
        // SAFETY: per the contract.
        unsafe {
            if self.nv < 8 {
                self.nv += 1;
                *self.v.add(self.nv - 1)
            } else {
                self.take_stack(size, size)
            }
        }
    }

    /// # Safety
    ///
    /// The caller passed a structure of type `t` here.
    unsafe fn structure(&mut self, t: &M32Type, buf: &mut [u8; 256]) {
        let size = usize::from(t.size);
        // SAFETY: per the contract.
        unsafe {
            if crate::m32_cross::m32_is_hfa(t) != 0 {
                if self.nv + usize::from(t.n) <= 8 {
                    for i in 0..usize::from(t.n) {
                        core::ptr::copy_nonoverlapping(
                            self.v.add(self.nv).cast::<u8>(),
                            buf.as_mut_ptr().add(t.moff[i].into()),
                            t.msize[i].into(),
                        );
                        self.nv += 1;
                    }
                } else {
                    self.nv = 8;
                    let align = u32::from(t.align).max(1);
                    self.sp = (self.sp + align - 1) & !(align - 1);
                    core::ptr::copy_nonoverlapping(self.stack.add(self.sp as usize), buf.as_mut_ptr(), size);
                    self.sp += u32::from(t.size);
                }
            } else if size <= 16 {
                let words = size.div_ceil(8);
                if self.nx + words <= 8 {
                    core::ptr::copy_nonoverlapping(self.x.add(self.nx).cast::<u8>(), buf.as_mut_ptr(), size);
                    self.nx += words;
                } else {
                    self.nx = 8;
                    self.sp = (self.sp + 7) & !7;
                    core::ptr::copy_nonoverlapping(self.stack.add(self.sp as usize), buf.as_mut_ptr(), size);
                    self.sp += words as u32 * 8;
                }
            } else {
                let p = self.int(8) as *const u8;
                core::ptr::copy_nonoverlapping(p, buf.as_mut_ptr(), size);
            }
        }
    }
}

/// The `n`th member of a structure in `buf`.
fn get(buf: &[u8], off: u16, size: u8) -> u64 {
    let mut b = [0; 8];
    let n = usize::from(size).min(8);
    b[..n].copy_from_slice(&buf[usize::from(off)..usize::from(off) + n]);
    u64::from_le_bytes(b)
}

fn put(buf: &mut [u8], off: u16, size: u8, v: u64) {
    let n = usize::from(size).min(8);
    buf[usize::from(off)..usize::from(off) + n].copy_from_slice(&v.to_le_bytes()[..n]);
}

/// The members both layouts have.
fn members(a: &M32Type, b: &M32Type) -> usize {
    usize::from(a.n.min(b.n))
}

/* A host pointer to an id or to one structure (class E, O, R or r in the guest notation: the host calling a guest
readFromURL:ofType:error: or attributesAtIndex:effectiveRange:) reaches the guest as a guest copy: a 4-byte id cell,
or the structure in its i386 layout.  Handed the host address, the guest wrote 4 bytes over a handle cell and the
host never saw them.  After the call the copy goes back, an E cell only if the guest stored into it. */

/// An E cell until the guest stores an id: odd, so no object.
const CB_UNWRITTEN: u32 = 0x5752_4945;

struct CbOut {
    cls: u8,
    guest: u32,
    host: *mut c_void,
    g: M32Type,
    h: M32Type,
}

/// # Safety
///
/// `host` what `ha` describes.
unsafe fn out_in(ga: &M32Type, ha: &M32Type, host: *mut c_void) -> Option<CbOut> {
    let cls = ga.cls as u8;
    let size = if matches!(cls, b'R' | b'r') && ga.ssize != 0 {
        ga.ssize.into()
    } else {
        4
    };
    let g = crate::m32_mem::m32_malloc(size);
    if g == 0 {
        return None;
    }
    // SAFETY: per the contract; the guest block holds the i386 layout.
    unsafe {
        match cls {
            b'E' => m32_wr(g, CB_UNWRITTEN),
            b'O' => m32_wr(g, crate::m32_objc::m32_objc_to_guest(*host.cast())),
            _ => {
                let out = core::slice::from_raw_parts_mut(m32_h(g).cast::<u8>(), size as usize);
                out.fill(0);
                for k in 0..members(ga, ha) {
                    let mut raw = 0u64;
                    let from = host.cast::<u8>().add(ha.moff[k].into());
                    core::ptr::copy_nonoverlapping(from, (&raw mut raw).cast(), usize::from(ha.msize[k]).min(8));
                    let gv = crate::m32_cross::m32_scalar_out(ga.mcls[k], ha.mcls[k], raw);
                    put(out, ga.moff[k], ga.msize[k], gv);
                }
            }
        }
    }
    Some(CbOut {
        cls,
        guest: g,
        host,
        g: *ga,
        h: *ha,
    })
}

/// # Safety
///
/// `o` from [`out_in`].
unsafe fn out_back(o: &CbOut, gnote: *const c_char) {
    // SAFETY: per the contract.
    unsafe {
        if o.cls == b'E' || o.cls == b'O' {
            let id = m32_rd(o.guest);
            if o.cls == b'O' || id != CB_UNWRITTEN {
                *o.host.cast::<*mut c_void>() = crate::m32_objc::m32_objc_to_host(id);
            }
        } else if o.cls == b'R' {
            let from = core::slice::from_raw_parts(m32_h(o.guest).cast::<u8>(), usize::from(o.g.ssize).max(4));
            for k in 0..members(&o.g, &o.h) {
                let raw = get(from, o.g.moff[k], o.g.msize[k]);
                let hv = crate::m32_cross::m32_scalar_in(o.g.mcls[k], o.h.mcls[k], raw, gnote, -1);
                core::ptr::copy_nonoverlapping(
                    (&raw const hv).cast::<u8>(),
                    o.host.cast::<u8>().add(o.h.moff[k].into()),
                    usize::from(o.h.msize[k]).min(8),
                );
            }
        }
    }
    crate::m32_mem::m32_free(o.guest);
}

/// The entry every callback slot lands in.
unsafe extern "C" fn dispatch(
    slot: u32,
    x: *const u64,
    v: *const u64,
    stack: *const u8,
    x8: *mut c_void,
    out_x: *mut u64,
    out_v: *mut u64,
) {
    // SAFETY: the ABI engine's argument block and result registers.
    unsafe {
        core::ptr::write_bytes(out_x, 0, 2);
        core::ptr::write_bytes(out_v, 0, 4);
        let cb = G_CBS.get(slot as usize).and_then(|c| c.load(Acquire).as_ref());
        let vm = crate::vm::vm_process();
        let Some(cb) = cb.filter(|_| !vm.is_null() && (*vm).exited == 0) else {
            return;
        };
        let (g, h) = (&*cb.g, &*cb.h);
        let mut a = HostArgs {
            x,
            v,
            stack,
            nx: 0,
            nv: 0,
            sp: 0,
        };
        let mut words = [0u32; 17];
        let mut nw = 0;
        let mut outs: Vec<CbOut> = Vec::new();
        let nargs = h.nargs.clamp(0, 16) as usize;
        for i in 0..nargs {
            if nw >= 16 {
                break;
            }
            let (ha, ga) = (&h.arg[i], &g.arg[i]);
            if b"EORr".contains(&(ga.cls as u8)) && outs.len() < 4 {
                let raw = a.int(8);
                let made = if raw != 0 {
                    out_in(ga, ha, raw as *mut c_void)
                } else {
                    None
                };
                words[nw] = made.as_ref().map_or(0, |o| o.guest);
                nw += 1;
                outs.extend(made);
                continue;
            }
            if ha.cls as u8 == b'{' {
                let (mut hbuf, mut gbuf) = ([0u8; 256], [0u8; 256]);
                a.structure(ha, &mut hbuf);
                for k in 0..members(ga, ha) {
                    let raw = get(&hbuf, ha.moff[k], ha.msize[k]);
                    let gv = crate::m32_cross::m32_scalar_out(ga.mcls[k], ha.mcls[k], raw);
                    put(&mut gbuf, ga.moff[k], ga.msize[k], gv);
                }
                for off in (0..usize::from(ga.size)).step_by(4) {
                    if nw >= 16 {
                        break;
                    }
                    words[nw] = get(&gbuf, off as u16, 4) as u32;
                    nw += 1;
                }
                continue;
            }
            let fp = matches!(ha.cls as u8, b'f' | b'd');
            let raw = if fp {
                a.float(ha.size.into())
            } else {
                a.int(ha.size.into())
            };
            let gv = crate::m32_cross::m32_scalar_out(ga.cls, ha.cls, raw);
            words[nw] = gv as u32;
            nw += 1;
            if ga.size == 8 && nw < 16 {
                words[nw] = (gv >> 32) as u32;
                nw += 1;
            }
        }
        static LOG: LazyLock<bool> = LazyLock::new(|| {
            getenv(c"OCERZ_M32LOG").is_some_and(|v| v.to_bytes().windows(9).any(|w| w == b"callbacks"))
        });
        if *LOG {
            diag!(
                "ocerz: m32: callback slot {slot} -> guest {:#x} {} ({nw} words)\n",
                cb.fn_,
                cb.gnote.to_string_lossy()
            );
        }
        let (gr, hr) = (&g.ret, &h.ret);
        let mut sret = 0; // a structure i386 returns through memory: its address goes first
        if gr.cls as u8 == b'{' && crate::m32_cross::m32_struct_in_regs(gr) == 0 && nw < 16 {
            sret = crate::m32_mem::m32_malloc(u32::from(gr.size).max(1));
            if sret != 0 {
                words.copy_within(0..nw, 1);
                words[0] = sret;
                nw += 1;
            }
        }
        let mut edx = 0;
        let mut st0 = 0.0f64;
        let fpcr = crate::abi::abi_round_swap(ABI_ROUND_NEAREST);
        let eax = m32_call(vm, cb.fn_, words.as_ptr(), nw as i32, &mut edx, &mut st0);
        crate::abi::abi_round_swap(fpcr & ABI_ROUND_MASK);
        let gnote = cb.gnote.as_ptr();
        for o in &outs {
            out_back(o, gnote);
        }
        match gr.cls as u8 {
            b'v' => {}
            b'f' | b'd' => {
                *out_v = if hr.cls as u8 == b'f' {
                    (st0 as f32).to_bits().into()
                } else {
                    st0.to_bits()
                };
            }
            b'l' | b'L' => *out_x = u64::from(eax) | u64::from(edx) << 32,
            b'{' => {
                // i386 Darwin: up to 8 bytes in EAX:EDX, a lone float or double in ST0, the rest through sret;
                // arm64: an HFA in v0-v3, up to 16 bytes in x0 and x1, the rest at x8.  AppKit asks a window delegate
                // written in i386 code windowWillResize:toSize:, an NSSize.
                let (mut gbuf, mut hbuf) = ([0u8; 256], [0u8; 256]);
                let first = gr.mcls[0] as u8;
                if sret != 0 {
                    core::ptr::copy_nonoverlapping(m32_h(sret).cast(), gbuf.as_mut_ptr(), gr.size.into());
                    crate::m32_mem::m32_free(sret);
                } else if gr.n == 1 && matches!(first, b'f' | b'd') {
                    if first == b'f' {
                        put(&mut gbuf, 0, 4, (st0 as f32).to_bits().into());
                    } else {
                        put(&mut gbuf, 0, 8, st0.to_bits());
                    }
                } else {
                    put(&mut gbuf, 0, 4, eax.into());
                    put(&mut gbuf, 4, 4, edx.into());
                }
                for k in 0..members(gr, hr) {
                    let raw = get(&gbuf, gr.moff[k], gr.msize[k]);
                    let hv = crate::m32_cross::m32_scalar_in(gr.mcls[k], hr.mcls[k], raw, gnote, -1);
                    put(&mut hbuf, hr.moff[k], hr.msize[k], hv);
                }
                if crate::m32_cross::m32_is_hfa(hr) != 0 {
                    for k in 0..usize::from(hr.n) {
                        *out_v.add(k) = get(&hbuf, hr.moff[k], hr.msize[k]);
                    }
                } else if hr.size <= 16 {
                    core::ptr::copy_nonoverlapping(hbuf.as_ptr(), out_x.cast(), hr.size.into());
                } else if !x8.is_null() {
                    core::ptr::copy_nonoverlapping(hbuf.as_ptr(), x8.cast(), hr.size.into());
                }
            }
            _ => {
                let what = c"callback result";
                *out_x = crate::m32_cross::m32_scalar_in(gr.cls, hr.cls, eax.into(), what.as_ptr(), -1);
            }
        }
    }
}

/// Port of C `m32_callback` (src/m32_callback.c:283): the host function that calls the guest one.
///
/// # Safety
///
/// The notations null or C strings.
pub unsafe fn m32_callback(guest_fn: u32, guest_sig: *const c_char, host_sig: *const c_char) -> *mut c_void {
    let none = core::ptr::null_mut();
    // a system function passed back as a callback is its own host function
    let off = u64::from(guest_fn).wrapping_sub(crate::dyldapi::DYLDAPI_LO);
    if off < crate::dyldapi::DYLDAPI_HI - crate::dyldapi::DYLDAPI_LO {
        // SAFETY: published exports are immortal.
        let e = unsafe { crate::m32_bridge::m32_export_by_id(off as u32).as_ref() };
        return e.filter(|e| e.kind == M32_EX_FN as i32).map_or(none, |e| e.host_fn);
    }
    if guest_sig.is_null() || host_sig.is_null() {
        return none;
    }
    // SAFETY: per the contract.
    let (gs, hs) = unsafe { (cstr_bytes(guest_sig), cstr_bytes(host_sig)) };
    let mut known = G_KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let key = (guest_fn, gs.to_vec(), hs.to_vec());
    if let Some(&addr) = known.get(&key) {
        return addr as *mut c_void;
    }
    // SAFETY: C strings.
    unsafe {
        let g = crate::m32_cross::m32_sig_parse(guest_sig, 1);
        let h = crate::m32_cross::m32_sig_parse(host_sig, 0);
        let mut slot = 0;
        let addr = if !g.is_null() && !h.is_null() && (*g).nargs == (*h).nargs {
            crate::abi::abi_callback_reserve(Some(dispatch), &raw mut slot)
        } else {
            none
        };
        if addr.is_null() {
            let why = if g.is_null() {
                "guest does not parse"
            } else if h.is_null() {
                "host does not parse"
            } else if (*g).nargs != (*h).nargs {
                "argument counts differ"
            } else {
                "no callback slot"
            };
            let why = format!(
                "{} / {} ({why})",
                String::from_utf8_lossy(gs),
                String::from_utf8_lossy(hs)
            );
            let why = CString::new(why).unwrap_or_default();
            crate::m32_bridge::m32_log_once(c"a callback could not be made:".as_ptr(), why.as_ptr());
        } else {
            let gnote = CString::new(gs).unwrap_or_default();
            G_CBS[slot as usize].store(
                Box::into_raw(Box::new(M32Cb {
                    fn_: guest_fn,
                    g,
                    h,
                    gnote,
                })),
                Release,
            );
            known.insert(key, addr as usize);
        }
        addr
    }
}
