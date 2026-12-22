//! C++ exception unwinding for i386 guests (include/ocerz/m32.h).
//!
//! The guest's libstdc++ (runtime/guest32) imports the _Unwind_* calls from libSystem, so they land here: the Itanium
//! ABI's two-phase unwinder (search, then cleanup, as LLVM libunwind does it) over the guest images' __TEXT,__eh_frame,
//! calling each frame's own personality routine (the guest's __gxx_personality_v0) in the guest.  A frame is the
//! registers at its call site; Darwin's i386 eh_frame numbers them eax 0, ecx 1, edx 2, ebx 3, ebp 4, esp 5, esi 6,
//! edi 7, eip 8 (ebp and esp swapped from the SysV numbering).  The context the personality is handed is a Frame in
//! the guest heap that it only passes back to the calls below; a landing pad is entered by loading the guest CPU.
//!
//! ponytail: __eh_frame only (a function with nothing but a compact __unwind_info entry ends the stack, logged); no
//! forced unwinding (_Unwind_ForcedUnwind); DWARF expressions in CFI end the stack too.

use crate::cpu::{Cpu, RAX, RBP, RBX, RCX, RDI, RDX, RSI, RSP};
use crate::diag;
use crate::interp::STEP_OK;
use crate::m32::{M32_HANDLE_LO, M32SpecialEntry, m32_arg, m32_h, m32_ok, m32_rd, m32_wr};
use crate::m32_dyld::m32_images;
use crate::m32_image::M32Image;
use crate::m32_mem::{m32_free, m32_malloc};
use crate::types::diag_write;
use crate::util::{cstr_bytes, getenv};
use crate::vm::Vm;
use crate::{cached, m32_handlers, m32_table};
use std::collections::HashMap;
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

const R_ESP: usize = 5;
const R_EIP: usize = 8;
const NREG: usize = 9;

const URC_FATAL_PHASE2: u32 = 2;
const URC_FATAL_PHASE1: u32 = 3;
const URC_END_OF_STACK: u32 = 5;
const URC_HANDLER_FOUND: u32 = 6;
const URC_INSTALL_CONTEXT: u32 = 7;
const URC_CONTINUE_UNWIND: u32 = 8;

const UA_SEARCH: u32 = 1;
const UA_CLEANUP: u32 = 2;
const UA_HANDLER: u32 = 4;

/// Eax, ecx, edx, ebx, ebp, esp, esi, edi as the frame numbers them.
const GPR: [u32; 8] = [RAX, RCX, RDX, RBX, RBP, RSP, RSI, RDI];

/// A frame, also the guest's _Unwind_Context.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Frame {
    /// At the frame's call site: eip is the return address.
    reg: [u32; NREG],
    /// From the FDE covering eip - 1.
    func: u32,
    lsda: u32,
    personality: u32,
    args_size: u32,
}

// ---- reading eh_frame in guest memory ----

fn rd8(g: u32) -> u32 {
    // SAFETY: a byte of a guest image or stack.
    unsafe { m32_h(g).cast::<u8>().read().into() }
}

fn rd16(g: u32) -> u32 {
    rd8(g) | rd8(g + 1) << 8
}

fn next(p: &mut u32) -> u32 {
    let b = rd8(*p);
    *p += 1;
    b
}

fn uleb(p: &mut u32) -> u32 {
    let (mut r, mut s) = (0, 0);
    loop {
        let b = next(p);
        if s < 32 {
            r |= (b & 0x7f) << s;
        }
        s += 7;
        if b & 0x80 == 0 {
            return r;
        }
    }
}

fn sleb(p: &mut u32) -> i32 {
    let (mut r, mut s, mut b): (u32, u32, u32);
    (r, s) = (0, 0);
    loop {
        b = next(p);
        if s < 32 {
            r |= (b & 0x7f) << s;
        }
        s += 7;
        if b & 0x80 == 0 {
            break;
        }
    }
    if s < 32 && b & 0x40 != 0 {
        r |= !0u32 << s;
    }
    r as i32
}

/// A DW_EH_PE-encoded pointer at *p.
fn enc_ptr(p: &mut u32, enc: u32) -> u32 {
    let at = *p;
    let mut v = match enc & 0x0f {
        0x00 | 0x03 | 0x0b => {
            *p += 4;
            m32_rd(at) // absptr, udata4, sdata4
        }
        0x04 | 0x0c => {
            *p += 8;
            m32_rd(at)
        }
        0x02 => {
            *p += 2;
            rd16(at)
        }
        0x0a => {
            *p += 2;
            rd16(at) as i16 as u32
        }
        0x01 => uleb(p),
        0x09 => sleb(p) as u32,
        _ => return 0,
    };
    if enc & 0x70 == 0x10 {
        v = v.wrapping_add(at); // pcrel
    }
    if enc & 0x80 != 0 {
        v = m32_rd(v); // indirect
    }
    v
}

#[derive(Clone, Copy, Default)]
struct Cie {
    code_align: u32,
    ra: u32,
    renc: u32,
    lenc: u32,
    personality: u32,
    insns: u32,
    end: u32,
    data_align: i32,
    z: bool,
}

fn parse_cie(c: u32) -> Option<Cie> {
    let len = m32_rd(c);
    if len == 0 || len == u32::MAX {
        return None;
    }
    let mut p = c + 8; // length, CIE id 0, then the version
    let mut cie = Cie {
        lenc: 0xff,
        end: c.wrapping_add(4 + len),
        ..Cie::default()
    };
    let version = next(&mut p);
    // SAFETY: the augmentation string.
    let aug = unsafe { cstr_bytes(m32_h(p).cast()) };
    p += aug.len() as u32 + 1;
    cie.code_align = uleb(&mut p);
    cie.data_align = sleb(&mut p);
    cie.ra = if version == 1 { next(&mut p) } else { uleb(&mut p) };
    if aug.first() == Some(&b'z') {
        let alen = uleb(&mut p);
        let aend = p + alen;
        for &a in &aug[1..] {
            match a {
                b'P' => {
                    let e = next(&mut p);
                    cie.personality = enc_ptr(&mut p, e);
                }
                b'L' => cie.lenc = next(&mut p),
                b'R' => cie.renc = next(&mut p),
                _ => {}
            }
        }
        p = aend;
        cie.z = true;
    }
    cie.insns = p;
    (cie.ra == R_EIP as u32).then_some(cie)
}

// ---- finding a pc's FDE: each image's FDEs sorted by start, indexed at its first throw ----

#[derive(Clone, Copy)]
struct Fde {
    start: u32,
    end: u32,
    at: u32,
}

/// Each image's index by its address.
static G_INDEX: LazyLock<Mutex<HashMap<usize, Arc<Vec<Fde>>>>> = LazyLock::new(Mutex::default);

fn build_index(img: &M32Image) -> Vec<Fde> {
    let (mut eh, mut size) = (0, 0);
    for s in &img.sect[..img.nsect as usize] {
        // SAFETY: NUL-terminated names.
        let (seg, name) = unsafe { (cstr_bytes(s.seg.as_ptr()), cstr_bytes(s.name.as_ptr())) };
        if seg == b"__TEXT" && name == b"__eh_frame" {
            eh = s.addr.wrapping_add(img.slide as u32);
            size = s.size;
        }
    }
    let mut fdes = Vec::new();
    let mut cie_at = 0;
    let mut cie = Cie::default();
    let mut p = eh;
    while eh != 0 && u64::from(p) + 8 <= u64::from(eh) + u64::from(size) {
        let (len, id) = (m32_rd(p), m32_rd(p + 4));
        if len == 0 || len == u32::MAX {
            break;
        }
        if id != 0 {
            // an FDE: its CIE is id bytes back from this field
            let c = (p + 4).wrapping_sub(id);
            let mut q = p + 8;
            if c != cie_at {
                if let Some(parsed) = parse_cie(c) {
                    (cie, cie_at) = (parsed, c);
                }
            }
            if c == cie_at {
                let start = enc_ptr(&mut q, cie.renc);
                let range = enc_ptr(&mut q, cie.renc & 0x0f);
                fdes.push(Fde {
                    start,
                    end: start.wrapping_add(range),
                    at: p,
                });
            }
        }
        p = p.wrapping_add(4 + len);
    }
    fdes.sort_by_key(|f| f.start);
    fdes
}

/// The FDE covering `pc`, 0 outside the guest images: a host crossing or the thread's start, the end of the stack.
fn find_fde(pc: u32) -> u32 {
    let at = u64::from(pc);
    let Some(img) = m32_images().find(|i| at >= u64::from(i.lo) && at < u64::from(i.hi)) else {
        return 0;
    };
    let index = {
        let mut all = G_INDEX.lock().unwrap_or_else(PoisonError::into_inner);
        all.entry(core::ptr::from_ref(img) as usize)
            .or_insert_with(|| Arc::new(build_index(img)))
            .clone()
    };
    let i = index.partition_point(|f| f.start <= pc);
    match index[..i].last() {
        Some(f) if pc < f.end => f.at,
        _ => {
            // SAFETY: the image's path.
            let path = unsafe { cstr_bytes(img.path.as_ptr()) };
            diag!(
                "ocerz: m32: no eh_frame unwind information for {pc:#x} ({})\n",
                String::from_utf8_lossy(path)
            );
            0
        }
    }
}

// ---- running a frame's CFI up to its call site ----

const RULE_SAME: u8 = 0;
const RULE_OFFSET: u8 = 1;
const RULE_VAL: u8 = 2;
const RULE_REG: u8 = 3;

#[derive(Clone, Copy, Default)]
struct Row {
    cfa_reg: u32,
    args_size: u32,
    cfa_off: i32,
    kind: [u8; NREG],
    off: [i32; NREG],
}

impl Row {
    fn set(&mut self, reg: u32, kind: u8, off: i32) {
        if let Some(k) = self.kind.get_mut(reg as usize) {
            *k = kind;
            self.off[reg as usize] = off;
        }
    }

    fn restore(&mut self, init: Option<&Row>, reg: u32) {
        if let Some(init) = init.filter(|_| (reg as usize) < NREG) {
            self.set(reg, init.kind[reg as usize], init.off[reg as usize]);
        }
    }
}

/// The rows of [p, end) whose location is at most `target`; `init` is the CIE's row (for DW_CFA_restore).
fn run_cfi(
    mut p: u32,
    end: u32,
    cie: &Cie,
    mut loc: u32,
    target: u32,
    row: &mut Row,
    init: Option<&Row>,
) -> Option<()> {
    let mut saved: Vec<Row> = Vec::new();
    let da = cie.data_align;
    let factored = |v: u32| (v as i32).wrapping_mul(da);
    while p < end {
        let op = next(&mut p);
        let advance = |loc: &mut u32, by: u32| *loc = loc.wrapping_add(by.wrapping_mul(cie.code_align));
        match op >> 6 {
            1 => {
                advance(&mut loc, op & 0x3f);
                if loc > target {
                    return Some(());
                }
                continue;
            }
            2 => {
                let v = uleb(&mut p);
                row.set(op & 0x3f, RULE_OFFSET, factored(v));
                continue;
            }
            3 => {
                row.restore(init, op & 0x3f);
                continue;
            }
            _ => {}
        }
        match op {
            0x00 => {}
            0x01..=0x04 => {
                match op {
                    0x01 => loc = enc_ptr(&mut p, cie.renc),
                    0x02 => {
                        advance(&mut loc, rd8(p));
                        p += 1;
                    }
                    0x03 => {
                        advance(&mut loc, rd16(p));
                        p += 2;
                    }
                    _ => {
                        advance(&mut loc, m32_rd(p));
                        p += 4;
                    }
                }
                if loc > target {
                    return Some(());
                }
            }
            0x05 => {
                let reg = uleb(&mut p);
                let v = uleb(&mut p);
                row.set(reg, RULE_OFFSET, factored(v));
            }
            0x06 => {
                let reg = uleb(&mut p);
                row.restore(init, reg);
            }
            0x07 | 0x08 => row.set(uleb(&mut p), RULE_SAME, 0), // undefined, same value
            0x09 => {
                let reg = uleb(&mut p);
                let v = uleb(&mut p);
                row.set(reg, RULE_REG, v as i32);
            }
            0x0a => {
                if saved.len() == 8 {
                    return None;
                }
                saved.push(*row);
            }
            0x0b => *row = saved.pop()?,
            0x0c => {
                row.cfa_reg = uleb(&mut p);
                row.cfa_off = uleb(&mut p) as i32;
            }
            0x0d => row.cfa_reg = uleb(&mut p),
            0x0e => row.cfa_off = uleb(&mut p) as i32,
            0x11 => {
                let reg = uleb(&mut p);
                let v = sleb(&mut p);
                row.set(reg, RULE_OFFSET, v.wrapping_mul(da));
            }
            0x12 => {
                row.cfa_reg = uleb(&mut p);
                row.cfa_off = sleb(&mut p).wrapping_mul(da);
            }
            0x13 => row.cfa_off = sleb(&mut p).wrapping_mul(da),
            0x14 => {
                let reg = uleb(&mut p);
                let v = uleb(&mut p);
                row.set(reg, RULE_VAL, factored(v));
            }
            0x15 => {
                let reg = uleb(&mut p);
                let v = sleb(&mut p);
                row.set(reg, RULE_VAL, v.wrapping_mul(da));
            }
            0x2e => row.args_size = uleb(&mut p), // DW_CFA_GNU_args_size
            0x2f => {
                let reg = uleb(&mut p);
                let v = uleb(&mut p);
                row.set(reg, RULE_OFFSET, factored(v).wrapping_neg());
            }
            _ => {
                diag!("ocerz: m32: unwinding: DW_CFA {op:#x} not handled\n");
                return None;
            }
        }
    }
    Some(())
}

/// `f`'s FDE fields and the CFI row at its call site; `None` when it cannot be unwound.
fn frame_info(f: &mut Frame) -> Option<Row> {
    let pc = f.reg[R_EIP].wrapping_sub(1);
    let fde = find_fde(pc);
    if fde == 0 {
        return None;
    }
    let cie = parse_cie((fde + 4).wrapping_sub(m32_rd(fde + 4)))?;
    let mut p = fde + 8;
    f.func = enc_ptr(&mut p, cie.renc);
    enc_ptr(&mut p, cie.renc & 0x0f);
    f.lsda = 0;
    if cie.z {
        let alen = uleb(&mut p);
        let aend = p + alen;
        let mut q = p;
        // a zero field is no LSDA, whatever its encoding
        if cie.lenc != 0xff && enc_ptr(&mut q, cie.lenc & 0x0f) != 0 {
            q = p;
            f.lsda = enc_ptr(&mut q, cie.lenc);
        }
        p = aend;
    }
    f.personality = cie.personality;
    let mut row = Row::default();
    run_cfi(cie.insns, cie.end, &cie, f.func, !0, &mut row, None)?;
    let init = row;
    run_cfi(
        p,
        fde.wrapping_add(4 + m32_rd(fde)),
        &cie,
        f.func,
        pc,
        &mut row,
        Some(&init),
    )?;
    f.args_size = row.args_size;
    Some(row)
}

/// `f` becomes its caller's frame.
fn step(f: &mut Frame, row: &Row) -> bool {
    if row.cfa_reg as usize >= NREG {
        return false;
    }
    let cfa = f.reg[row.cfa_reg as usize].wrapping_add(row.cfa_off as u32);
    let old = f.reg;
    for r in 0..NREG {
        let at = cfa.wrapping_add(row.off[r] as u32);
        match row.kind[r] {
            RULE_OFFSET => f.reg[r] = m32_rd(at),
            RULE_VAL => f.reg[r] = at,
            RULE_REG if (row.off[r] as u32 as usize) < NREG => f.reg[r] = old[row.off[r] as usize],
            _ => {}
        }
    }
    f.reg[R_ESP] = cfa;
    f.reg[R_EIP] != 0
}

// ---- the two phases ----

/// The guest's copy of `f`, at `ctx`.
fn put(ctx: u32, f: &Frame) {
    // SAFETY: a guest block of a Frame's size.
    unsafe { m32_h(ctx).cast::<Frame>().write_unaligned(*f) };
}

fn get(ctx: u32) -> Frame {
    // SAFETY: a guest block of a Frame's size.
    unsafe { m32_h(ctx).cast::<Frame>().read_unaligned() }
}

/// # Safety
///
/// `vm` this thread's.
unsafe fn personality(vm: *mut Vm, f: &Frame, actions: u32, exc: u32, ctx: u32) -> u32 {
    put(ctx, f);
    let args = [1, actions, m32_rd(exc), m32_rd(exc + 4), exc, ctx];
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe { crate::m32_callback::m32_call(vm, f.personality, args.as_ptr(), 6, none, core::ptr::null_mut()) }
}

/// The frame (its esp) whose handler will catch `exc`.
///
/// # Safety
///
/// `vm` this thread's.
unsafe fn search(vm: *mut Vm, mut f: Frame, exc: u32, ctx: u32) -> Result<u32, u32> {
    loop {
        let Some(row) = frame_info(&mut f) else {
            return Err(URC_END_OF_STACK);
        };
        if f.personality != 0 {
            // SAFETY: per the contract.
            let r = unsafe { personality(vm, &f, UA_SEARCH, exc, ctx) };
            if r == URC_HANDLER_FOUND {
                return Ok(f.reg[R_ESP]);
            }
            if r != URC_CONTINUE_UNWIND {
                return Err(URC_FATAL_PHASE1);
            }
        }
        if !step(&mut f, &row) {
            return Err(URC_END_OF_STACK);
        }
    }
}

/// Runs the cleanups up to the catching frame (exc's private_2), entering the first landing pad there is: `Ok`.
///
/// # Safety
///
/// `vm`, `cpu` this thread's.
unsafe fn cleanup(vm: *mut Vm, cpu: *mut Cpu, mut f: Frame, exc: u32, ctx: u32) -> Result<(), u32> {
    let catcher = m32_rd(exc + 16);
    loop {
        let Some(row) = frame_info(&mut f) else {
            return Err(URC_FATAL_PHASE2);
        };
        if f.personality != 0 {
            let handler = f.reg[R_ESP] == catcher;
            let actions = UA_CLEANUP | if handler { UA_HANDLER } else { 0 };
            // SAFETY: per the contract.
            let r = unsafe { personality(vm, &f, actions, exc, ctx) };
            if r == URC_INSTALL_CONTEXT {
                let f = get(ctx);
                // SAFETY: per the contract.
                let c = unsafe { &mut *cpu };
                for (i, &r) in GPR.iter().enumerate() {
                    c.gpr[r as usize] = f.reg[i].into();
                }
                c.rip = f.reg[R_EIP].into();
                return Ok(());
            }
            if r != URC_CONTINUE_UNWIND || handler {
                return Err(URC_FATAL_PHASE2);
            }
        }
        if !step(&mut f, &row) {
            return Err(URC_FATAL_PHASE2);
        }
    }
}

/// The frame that called the _Unwind function now running.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn caller(cpu: *const Cpu) -> Frame {
    let mut f = Frame::default();
    // SAFETY: per the contract.
    let c = unsafe { &*cpu };
    for (i, &r) in GPR.iter().enumerate() {
        f.reg[i] = c.gpr[r as usize] as u32;
    }
    f.reg[R_EIP] = m32_rd(f.reg[R_ESP]);
    f.reg[R_ESP] += 4;
    f
}

/// What was thrown, when it is a string (Unreal throws its error message as a UTF-16 TCHAR *).
fn print_thrown(ue: u32) {
    let readable = |g: u32| crate::mem::addr_readable(g.into()) != 0;
    // the thrown object follows the header
    for off in (16..=64).step_by(4) {
        let p = m32_rd(ue + off);
        if p < 0x1000 || u64::from(p) >= M32_HANDLE_LO {
            continue;
        }
        let mut out = String::new();
        // only words that point at readable memory: SuperTuxKart's do not all
        let mut n = 0;
        while n < 255 && readable(p + 2 * n) && readable(p + 2 * n + 1) {
            let c = rd16(p + 2 * n);
            if c == 0 || c > 0x7e || (c < 0x20 && c != u32::from(b'\n')) {
                break;
            }
            out.push(c as u8 as char);
            n += 1;
        }
        if n >= 4 {
            diag!("ocerz: m32: guest threw: \"{out}\"\n");
            return;
        }
    }
}

/// A guest block for a context.
fn context_block() -> u32 {
    m32_malloc(size_of::<Frame>() as u32)
}

/// _Unwind_RaiseException(exc), and _Unwind_Resume_or_Rethrow(exc) (never a forced unwind here)
///
/// # Safety
///
/// `vm`, `cpu` at the call.
unsafe fn raise(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    let log = cached!(
        bool,
        getenv(c"OCERZ_M32LOG").is_some_and(|v| v.to_bytes().windows(6).any(|w| w == b"throws"))
    );
    // SAFETY: per the contract.
    unsafe {
        let exc = m32_arg(cpu, 0);
        let ctx = context_block();
        let f = caller(cpu);
        if log {
            print_thrown(exc);
        }
        let r = match search(vm, f, exc, ctx) {
            Ok(catcher) => {
                m32_wr(exc + 12, 0); // private_1: no forced-unwind stop function
                m32_wr(exc + 16, catcher);
                cleanup(vm, cpu, f, exc, ctx)
            }
            Err(r) => {
                if !log {
                    print_thrown(exc);
                }
                diag!(
                    "ocerz: m32: C++ exception not caught ({r}), thrown from {:#x}\n",
                    f.reg[R_EIP]
                );
                Err(r)
            }
        };
        m32_free(ctx);
        match r {
            Ok(()) => STEP_OK as i32,
            Err(r) => m32_ok(cpu, r),
        }
    }
}

m32_handlers! {
    fn sp_raise(vm, cpu) {
        raise(vm, cpu)
    }

    // _Unwind_Resume(exc): a cleanup landing pad is done, go on to the catching frame
    fn sp_resume(vm, cpu) {
        let exc = m32_arg(cpu, 0);
        let ctx = context_block();
        let r = cleanup(vm, cpu, caller(cpu), exc, ctx);
        m32_free(ctx);
        if r.is_ok() {
            return STEP_OK as i32;
        }
        diag!("ocerz: m32: _Unwind_Resume could not reach the catching frame\n");
        libc::abort()
    }

    fn sp_delete(vm, cpu) {
        let exc = m32_arg(cpu, 0);
        let f = m32_rd(exc + 8);
        if f != 0 {
            let args = [1, exc]; // _URC_FOREIGN_EXCEPTION_CAUGHT
            let none = core::ptr::null_mut();
            crate::m32_callback::m32_call(vm, f, args.as_ptr(), 2, none, core::ptr::null_mut());
        }
        m32_ok(cpu, 0)
    }

    // ---- what the personality asks of its context ----
    fn sp_get_gr(_vm, cpu) {
        let i = m32_arg(cpu, 1) as usize;
        let v = get(m32_arg(cpu, 0)).reg.get(i).copied().unwrap_or(0);
        m32_ok(cpu, v)
    }
    fn sp_set_gr(_vm, cpu) {
        let ctx = m32_arg(cpu, 0);
        let mut f = get(ctx);
        if let Some(r) = f.reg.get_mut(m32_arg(cpu, 1) as usize) {
            *r = m32_arg(cpu, 2);
            put(ctx, &f);
        }
        m32_ok(cpu, 0)
    }
    fn sp_get_ip(_vm, cpu) {
        let v = get(m32_arg(cpu, 0)).reg[R_EIP];
        m32_ok(cpu, v)
    }
    fn sp_get_ip_info(_vm, cpu) {
        if m32_arg(cpu, 1) != 0 {
            m32_wr(m32_arg(cpu, 1), 0); // a return address, not the faulting instruction
        }
        let v = get(m32_arg(cpu, 0)).reg[R_EIP];
        m32_ok(cpu, v)
    }
    // a landing pad expects the call's pushed arguments gone (DW_CFA_GNU_args_size), as libunwind adjusts here
    fn sp_set_ip(_vm, cpu) {
        let ctx = m32_arg(cpu, 0);
        let mut f = get(ctx);
        f.reg[R_EIP] = m32_arg(cpu, 1);
        f.reg[R_ESP] = f.reg[R_ESP].wrapping_add(f.args_size);
        f.args_size = 0;
        put(ctx, &f);
        m32_ok(cpu, 0)
    }
    fn sp_get_lsda(_vm, cpu) {
        let v = get(m32_arg(cpu, 0)).lsda;
        m32_ok(cpu, v)
    }
    fn sp_get_region_start(_vm, cpu) {
        let v = get(m32_arg(cpu, 0)).func;
        m32_ok(cpu, v)
    }
    fn sp_get_cfa(_vm, cpu) {
        let v = get(m32_arg(cpu, 0)).reg[R_ESP];
        m32_ok(cpu, v)
    }
    // data/text-relative bases: none on Darwin
    fn sp_zero(_vm, cpu) {
        m32_ok(cpu, 0)
    }
    fn sp_enclosing(_vm, cpu) {
        let mut f = Frame::default();
        f.reg[R_EIP] = m32_arg(cpu, 0).wrapping_add(1);
        let v = if frame_info(&mut f).is_some() { f.func } else { 0 };
        m32_ok(cpu, v)
    }
}

/// C `const M32SpecialEntry[] m32_unwind_specials`.
pub static M32_UNWIND_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"__Unwind_RaiseException" => sp_raise, c"__Unwind_Resume_or_Rethrow" => sp_raise,
    c"__Unwind_Resume" => sp_resume, c"__Unwind_DeleteException" => sp_delete,
    c"__Unwind_GetGR" => sp_get_gr, c"__Unwind_SetGR" => sp_set_gr,
    c"__Unwind_GetIP" => sp_get_ip, c"__Unwind_GetIPInfo" => sp_get_ip_info, c"__Unwind_SetIP" => sp_set_ip,
    c"__Unwind_GetLanguageSpecificData" => sp_get_lsda, c"__Unwind_GetRegionStart" => sp_get_region_start,
    c"__Unwind_GetCFA" => sp_get_cfa, c"__Unwind_GetDataRelBase" => sp_zero, c"__Unwind_GetTextRelBase" => sp_zero,
    c"__Unwind_FindEnclosingFunction" => sp_enclosing,
};
