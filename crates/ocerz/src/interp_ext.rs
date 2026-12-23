//! Interpreter ops that are neither core integer nor SSE: string ops, CPUID,
//! CRC-32C and the rest of the long tail.
//!
//! String ops count in rCX and step rSI/rDI at the ADDRESS size - RCX/RSI/RDI at
//! 8, ECX/ESI/EDI at 4, CX/SI/DI at 2.  The 2 case is 32-bit mode with a 0x67
//! prefix and cannot arise in long mode, where addrsize is only ever 8 or 4.  A
//! 16-bit step writes back only the low half of the register, which is why it
//! goes through the register accessor rather than a direct store.
//!
//! rep movs and rep stos run forward at the host's own memmove and fill when
//! the range is one piece of host memory: wholly on one side of the low window's
//! edge and clear of the top strip and the commpage.  Wine's msvcrt memcpy is rep
//! movsb above a few hundred bytes, and an element at a time made it twenty times
//! Rosetta's time.  A movs whose destination starts inside its source copies a
//! pattern forward, which only the loop reproduces, and a backward one, a segment
//! override or a short count keeps the loop too.  Pages holding translated code
//! are disarmed and their translations dropped first, as a syscall does before
//! the kernel writes.  rsi, rdi and rcx move only once the whole range is done,
//! so a fault inside it - a guard page Wine commits on demand - reaches the guest
//! with the instruction not yet started, and running it again does the same work.
//!
//! CRC-32C is done bitwise: correctness over speed, since the JIT does not
//! translate it and hashing loops run interpreted anyway.  CPUID reports SSE3,
//! SSSE3, CX16, SSE4.1, SSE4.2 and POPCNT, all of which are implemented in full -
//! and Steam's bootstrapper refuses to start the client on a CPU without
//! SSE4.2.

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
use crate::cpu::{AF, CF, DF, OF, PF, RAX, RBX, RCX, RDI, RDX, RSI, SF, ZF};
use crate::decode::X86Insn;
use crate::decode::*;
use crate::flags::{flag_assign, flags_sub, mask, msb, sext, trunc};
use crate::interp::STEP_OK;
use crate::interp_common::{ea, read_gpr, read_op, write_gpr, write_op};
use crate::mem::{ld, ld128, ocerz_g2h, ocerz_st as st, st128};
use crate::types::EUNSUP;
use crate::vm::Vm;

/// Port of C `ext_rcx_read` (src/interp_ext.c:40).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_rcx_read(cpu: *const Cpu, insn: *const X86Insn) -> u64 {
    // SAFETY: per the contract.
    unsafe { ext_ptr_read(cpu, insn, RCX) }
}

/// Port of C `ext_rcx_write` (src/interp_ext.c:49).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_rcx_write(cpu: *mut Cpu, insn: *const X86Insn, v: u64) {
    // SAFETY: per the contract.
    unsafe { ext_ptr_write(cpu, insn, RCX, v) }
}

/// Port of C `ext_ptr_read` (src/interp_ext.c:59): a string op's register at the address size.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_ptr_read(cpu: *const Cpu, insn: *const X86Insn, reg: u32) -> u64 {
    // SAFETY: per the contract.
    unsafe {
        let v = (*cpu).gpr[reg as usize];
        match (*insn).addrsize {
            4 => u64::from(v as u32),
            2 => u64::from(v as u16),
            _ => v,
        }
    }
}

/// Port of C `ext_ptr_write` (src/interp_ext.c:68): a 16-bit step writes back only the low half.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_ptr_write(cpu: *mut Cpu, insn: *const X86Insn, reg: u32, v: u64) {
    // SAFETY: per the contract.
    unsafe {
        match (*insn).addrsize {
            4 => (*cpu).gpr[reg as usize] = u64::from(v as u32),
            2 => write_gpr(cpu, reg, 2, 0, v),
            _ => (*cpu).gpr[reg as usize] = v,
        }
    }
}

/// Port of C `ext_host_span` (src/interp_ext.c:79): the host bytes behind [g, g + len) when they are one span.
///
/// # Safety
///
/// Reads the guest memory layout.
unsafe fn ext_host_span(g: u64, len: u64) -> *mut u8 {
    use crate::mem::{COMMPAGE, COMMPAGE_HI, COMMPAGE_LO, LOW_BASE, LOW_LIMIT, PIN_MAP, TOP_LO};
    let null = core::ptr::null_mut();
    let end = g.wrapping_add(len);
    if len == 0 || end < g || !PIN_MAP.load(Relaxed).is_null() {
        return null;
    }
    if LOW_BASE.load(Relaxed) != 0 && !(end <= LOW_LIMIT || (g >= LOW_LIMIT && end <= TOP_LO)) {
        return null;
    }
    if !COMMPAGE.load(Relaxed).is_null() && g < COMMPAGE_HI && end > COMMPAGE_LO {
        return null;
    }
    // SAFETY: address arithmetic only.
    unsafe {
        let h0 = ocerz_g2h(g).cast::<u8>();
        let h1 = ocerz_g2h(end - 1).cast::<u8>();
        if (h1 as u64).wrapping_sub(h0 as u64) == len - 1 {
            h0
        } else {
            null
        }
    }
}

/// Port of C `ext_disarm` (src/interp_ext.c:92): pages holding translated code disarmed and their translations
/// dropped, before a bulk write.
///
/// # Safety
///
/// `cpu` valid.
unsafe fn ext_disarm(cpu: *mut Cpu, g: u64, len: u64) {
    use crate::mem::HOST_PAGE_SIZE;
    if crate::mem::mem_armed_any() == 0 {
        return;
    }
    let mut pages = [0u64; 64];
    // SAFETY: per the contract; `pages` holds 64.
    unsafe {
        loop {
            let n = crate::mem::mem_disarm_range(g, g + len, pages.as_mut_ptr(), 64);
            if n <= 0 {
                break;
            }
            for &p in &pages[..n as usize] {
                crate::jit::jit_invalidate_range((*cpu).vm, p, HOST_PAGE_SIZE);
            }
            if n < 64 {
                break;
            }
        }
    }
}

/// Port of C `ext_string_bulk` (src/interp_ext.c:106): rep movs/stos forward at the host's memmove and fill.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_string_bulk(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract; the spans are checked to be host memory.
    unsafe {
        let i = &*insn;
        let op = u32::from(i.op);
        let size = u64::from(i.opsize);
        if u32::from(i.rep) != REP_REP
            || (*cpu).rflags & DF != 0
            || u32::from(i.seg) != crate::cpu::SEG_NONE
            || (op != OP_MOVS && op != OP_STOS)
        {
            return 0;
        }
        let n = ext_rcx_read(cpu, insn);
        if !(32..=1u64 << 36).contains(&n) {
            return 0;
        }
        let len = n * size;
        let lim = if i.addrsize == 8 {
            0
        } else {
            1u64 << (u32::from(i.addrsize) * 8)
        };
        let d = ext_ptr_read(cpu, insn, RDI);
        let mut s = 0;
        if lim != 0 && d + len > lim {
            return 0;
        }
        let hd = ext_host_span(d, len);
        if hd.is_null() {
            return 0;
        }
        let mut hs = core::ptr::null_mut();
        if op == OP_MOVS {
            s = ext_ptr_read(cpu, insn, RSI);
            if (lim != 0 && s + len > lim) || (d > s && d < s + len) {
                return 0;
            }
            hs = ext_host_span(s, len);
            if hs.is_null() {
                return 0;
            }
        }
        ext_disarm(cpu, d, len);
        let len_us = len as usize;
        if op == OP_MOVS {
            core::ptr::copy(hs, hd, len_us);
            ext_ptr_write(cpu, insn, RSI, s + len);
        } else {
            let v = (*cpu).gpr[RAX as usize];
            match size {
                1 => core::ptr::write_bytes(hd, v as u8, len_us),
                2 => {
                    let p = u32::from(v as u16) * 0x10001;
                    memset_pattern4(hd.cast(), (&raw const p).cast(), len_us);
                }
                4 => {
                    let p = v as u32;
                    memset_pattern4(hd.cast(), (&raw const p).cast(), len_us);
                }
                _ => memset_pattern8(hd.cast(), (&raw const v).cast(), len_us),
            }
        }
        ext_ptr_write(cpu, insn, RDI, d + len);
        ext_rcx_write(cpu, insn, 0);
    }
    1
}

/// Port of C `ext_string` (src/interp_ext.c:153).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_string(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let i = &*insn;
        let size = i32::from(i.opsize);
        let step = if (*cpu).rflags & DF != 0 {
            (-size) as i64 as u64
        } else {
            size as u64
        };
        let rep = u32::from(i.rep);
        let op = u32::from(i.op);
        if rep != REP_NONE && ext_rcx_read(cpu, insn) == 0 {
            return OK;
        }
        if rep != REP_NONE && ext_string_bulk(cpu, insn) != 0 {
            return OK;
        }
        loop {
            let (mut a, mut b) = (0u64, 0u64);
            let mut did_cmp = false;
            match op {
                OP_MOVS => {
                    let s = ext_ptr_read(cpu, insn, RSI);
                    let d = ext_ptr_read(cpu, insn, RDI);
                    st(d, size, ld(s, size));
                    ext_ptr_write(cpu, insn, RSI, s.wrapping_add(step));
                    ext_ptr_write(cpu, insn, RDI, d.wrapping_add(step));
                }
                OP_STOS => {
                    let d = ext_ptr_read(cpu, insn, RDI);
                    st(d, size, trunc((*cpu).gpr[RAX as usize], size));
                    ext_ptr_write(cpu, insn, RDI, d.wrapping_add(step));
                }
                OP_LODS => {
                    let s = ext_ptr_read(cpu, insn, RSI);
                    write_gpr(cpu, RAX, size, 0, ld(s, size));
                    ext_ptr_write(cpu, insn, RSI, s.wrapping_add(step));
                }
                OP_SCAS => {
                    let d = ext_ptr_read(cpu, insn, RDI);
                    a = trunc((*cpu).gpr[RAX as usize], size);
                    b = ld(d, size);
                    ext_ptr_write(cpu, insn, RDI, d.wrapping_add(step));
                    did_cmp = true;
                }
                OP_CMPS => {
                    let s = ext_ptr_read(cpu, insn, RSI);
                    let d = ext_ptr_read(cpu, insn, RDI);
                    a = ld(s, size);
                    b = ld(d, size);
                    ext_ptr_write(cpu, insn, RSI, s.wrapping_add(step));
                    ext_ptr_write(cpu, insn, RDI, d.wrapping_add(step));
                    did_cmp = true;
                }
                _ => return EUNSUP,
            }
            if rep == REP_NONE {
                if did_cmp {
                    flags_sub(cpu, size, a, b, 0, a.wrapping_sub(b));
                }
                return OK;
            }
            let cnt = ext_rcx_read(cpu, insn).wrapping_sub(1);
            ext_rcx_write(cpu, insn, cnt);
            if did_cmp {
                flags_sub(cpu, size, a, b, 0, a.wrapping_sub(b));
                let zf = (*cpu).rflags & ZF != 0;
                if (rep == REP_REP && !zf) || (rep == REP_REPNE && zf) {
                    return OK;
                }
            }
            if cnt == 0 {
                return OK;
            }
        }
    }
}

/// Port of C `ext_bit` (src/interp_ext.c:235): bt/bts/btr/btc, a memory operand's bit offset reaching past the
/// operand, and lock's form atomic on the byte.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_bit(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let i = &*insn;
        let dst = &i.ops[0];
        let off = &i.ops[1];
        let size = i32::from(dst.size);
        let op = u32::from(i.op);
        if u32::from(dst.kind) == OPK_REG {
            let bit = (read_op(cpu, insn, off) & (size as u64 * 8 - 1)) as u32;
            let val = read_gpr(cpu, u32::from(dst.reg), size, i32::from(dst.high8));
            flag_assign(cpu, CF, ((val >> bit) & 1) as i32);
            if op != OP_BT {
                write_gpr(
                    cpu,
                    u32::from(dst.reg),
                    size,
                    i32::from(dst.high8),
                    bit_apply(op, val, 1u64 << bit),
                );
            }
            return OK;
        }
        let mut a = ea(cpu, insn, dst);
        let bit;
        if u32::from(off.kind) == OPK_IMM {
            let b = read_op(cpu, insn, off) & (size as u64 * 8 - 1);
            a = a.wrapping_add(b >> 3);
            bit = b & 7;
        } else {
            let sbit = sext(read_op(cpu, insn, off), i32::from(off.size));
            a = a.wrapping_add((sbit >> 3) as u64);
            bit = sbit as u64 & 7;
        }
        let m = 1u64 << bit;
        if op != OP_BT && i.lock != 0 {
            let hp = core::sync::atomic::AtomicU8::from_ptr(ocerz_g2h(a).cast());
            let cur = hp
                .try_update(SeqCst, SeqCst, |c| Some(bit_apply(op, u64::from(c), m) as u8))
                .unwrap_or_else(|c| c);
            flag_assign(cpu, CF, i32::from((cur >> bit) & 1));
            let wa = crate::vm::WATCH_ADDR.load(Relaxed);
            if wa != 0 && wa.wrapping_sub(a) < 1 {
                crate::vm::watch_hit(a, 1, u64::from(hp.load(SeqCst)), 0);
            }
            return OK;
        }
        let byte = ld(a, 1) as u8;
        flag_assign(cpu, CF, i32::from((byte >> bit) & 1));
        if op != OP_BT {
            st(a, 1, bit_apply(op, u64::from(byte), m) & 0xff);
        }
    }
    OK
}

/// Port of C `ext_crc32` (src/interp_ext.c:310): CRC-32C, bitwise.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_crc32(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let i = &*insn;
        let mut crc = (*cpu).gpr[usize::from(i.ops[0].reg)] as u32;
        let v = read_op(cpu, insn, &i.ops[1]);
        for b in 0..u32::from(i.ops[1].size) {
            crc ^= u32::from((v >> (8 * b)) as u8);
            for _ in 0..8 {
                crc = (crc >> 1) ^ (0x82f6_3b78 & (crc & 1).wrapping_neg());
            }
        }
        write_op(cpu, insn, &i.ops[0], u64::from(crc));
    }
    OK
}

/// Port of C `ext_scan` (src/interp_ext.c:323): bsf, bsr, popcnt, tzcnt, lzcnt.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_scan(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let i = &*insn;
        let dst = &i.ops[0];
        let size = i32::from(dst.size);
        let bits = size as u64 * 8;
        let s = trunc(read_op(cpu, insn, &i.ops[1]), size);
        match u32::from(i.op) {
            OP_BSF | OP_BSR => {
                if s == 0 {
                    flag_assign(cpu, ZF, 1);
                } else {
                    flag_assign(cpu, ZF, 0);
                    let r = if u32::from(i.op) == OP_BSF {
                        s.trailing_zeros()
                    } else {
                        63 - s.leading_zeros()
                    };
                    write_op(cpu, insn, dst, u64::from(r));
                }
            }
            OP_POPCNT => {
                let r = u64::from(s.count_ones());
                write_op(cpu, insn, dst, r);
                (*cpu).rflags &= !(CF | OF | AF | SF | PF);
                flag_assign(cpu, ZF, i32::from(r == 0));
            }
            OP_TZCNT | OP_LZCNT => {
                let r = if s == 0 {
                    bits
                } else if u32::from(i.op) == OP_TZCNT {
                    u64::from(s.trailing_zeros())
                } else {
                    bits - 1 - u64::from(63 - s.leading_zeros())
                };
                write_op(cpu, insn, dst, r);
                flag_assign(cpu, CF, i32::from(s == 0));
                flag_assign(cpu, ZF, i32::from(r == 0));
            }
            _ => return EUNSUP,
        }
    }
    OK
}

/// Port of C `bmi_pdep` (src/interp_ext.c:374).
fn bmi_pdep(v: u64, mut mask: u64) -> u64 {
    let mut r = 0;
    let mut bit = 1u64;
    while mask != 0 {
        if v & bit != 0 {
            r |= mask.isolate_lowest_one();
        }
        mask &= mask - 1;
        bit <<= 1;
    }
    r
}

/// Port of C `bmi_pext` (src/interp_ext.c:383).
fn bmi_pext(v: u64, mut mask: u64) -> u64 {
    let mut r = 0;
    let mut bit = 1u64;
    while mask != 0 {
        if v & mask & mask.wrapping_neg() != 0 {
            r |= bit;
        }
        mask &= mask - 1;
        bit <<= 1;
    }
    r
}

/// Port of C `ext_bmi` (src/interp_ext.c:392): BMI1/BMI2, movbe and rdrand.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_bmi(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let i = &*insn;
        let (o0, o1, o2) = (&i.ops[0], &i.ops[1], &i.ops[2]);
        let size = i32::from(o0.size);
        let bits = size as u32 * 8;
        let m = mask(size);
        let a = read_op(cpu, insn, o1) & m;
        let r;
        let mut cf = false;
        match u32::from(i.op) {
            OP_ANDN => r = !a & read_op(cpu, insn, o2) & m,
            OP_BLSR => {
                r = a & a.wrapping_sub(1);
                cf = a == 0;
            }
            OP_BLSMSK => {
                r = (a ^ a.wrapping_sub(1)) & m;
                cf = a == 0;
            }
            OP_BLSI => {
                r = a.isolate_lowest_one();
                cf = a != 0;
            }
            OP_BZHI => {
                let n = (read_op(cpu, insn, o2) & 0xff) as u32;
                r = if n < bits { a & ((1u64 << n) - 1) } else { a };
                cf = n > bits - 1;
            }
            OP_BEXTR => {
                let ctl = read_op(cpu, insn, o2);
                let (start, len) = ((ctl & 0xff) as u32, ((ctl >> 8) & 0xff) as u32);
                let mut r = if start < bits { a >> start } else { 0 };
                if len < bits {
                    r &= (1u64 << len) - 1;
                }
                write_op(cpu, insn, o0, r);
                flag_assign(cpu, ZF, i32::from(r == 0));
                flag_assign(cpu, CF, 0);
                flag_assign(cpu, OF, 0);
                return OK;
            }
            OP_PDEP => {
                write_op(cpu, insn, o0, bmi_pdep(a, read_op(cpu, insn, o2) & m));
                return OK;
            }
            OP_PEXT => {
                write_op(cpu, insn, o0, bmi_pext(a, read_op(cpu, insn, o2) & m));
                return OK;
            }
            OP_MULX => {
                let p = u128::from((*cpu).gpr[RDX as usize] & m) * u128::from(read_op(cpu, insn, o2) & m);
                write_op(cpu, insn, o1, p as u64 & m);
                write_op(cpu, insn, o0, (p >> bits) as u64 & m);
                return OK;
            }
            OP_RORX => {
                let c = (o2.imm & u64::from(bits - 1)) as u32;
                write_op(
                    cpu,
                    insn,
                    o0,
                    if c != 0 { ((a >> c) | (a << (bits - c))) & m } else { a },
                );
                return OK;
            }
            OP_SHLX | OP_SHRX | OP_SARX => {
                let c = (read_op(cpu, insn, o2) & u64::from(bits - 1)) as u32;
                let r = match u32::from(i.op) {
                    OP_SHLX => (a << c) & m,
                    OP_SHRX => a >> c,
                    _ => ((sext(a, size) >> c) as u64) & m,
                };
                write_op(cpu, insn, o0, r);
                return OK;
            }
            OP_MOVBE => {
                let r = match size {
                    2 => u64::from((a as u16).swap_bytes()),
                    4 => u64::from((a as u32).swap_bytes()),
                    _ => a.swap_bytes(),
                };
                write_op(cpu, insn, o0, r);
                return OK;
            }
            OP_RDRAND => {
                let mut r = 0u64;
                libc::arc4random_buf((&raw mut r).cast(), 8);
                write_op(cpu, insn, o0, r & m);
                (*cpu).rflags &= !(OF | SF | ZF | AF | PF);
                (*cpu).rflags |= CF;
                return OK;
            }
            _ => return EUNSUP,
        }
        write_op(cpu, insn, o0, r);
        flag_assign(cpu, CF, i32::from(cf));
        flag_assign(cpu, ZF, i32::from(r == 0));
        flag_assign(cpu, SF, msb(r, size));
        flag_assign(cpu, OF, 0);
    }
    OK
}

/// Port of C `cpuid_brand` (src/interp_ext.c:489).
///
/// # Safety
///
/// `regs` 4 words.
unsafe fn cpuid_brand(leaf: u32, regs: *mut u32) {
    const BRAND: &[u8] = b"Ocerz x86_64 Emulated CPU";
    let mut b = [0u8; 48];
    b[..BRAND.len()].copy_from_slice(BRAND);
    let idx = (leaf - 0x8000_0002) as usize;
    for k in 0..4 {
        let o = (idx * 4 + k) * 4;
        // SAFETY: per the contract.
        unsafe { *regs.add(k) = u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]) };
    }
}

/// Port of C `ext_cpuid` (src/interp_ext.c:501): SSE3, SSSE3, CX16, SSE4.1, SSE4.2 and POPCNT, and AVX's xsave.
///
/// # Safety
///
/// `cpu` valid.
unsafe fn ext_cpuid(cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        let leaf = c.gpr[RAX as usize] as u32;
        let mut r = [0u32; 4];
        match leaf {
            0 => r = [0xd, 0x756e_6547, 0x6c65_746e, 0x4965_6e69],
            1 => r = [0x0003_06a9, 0x0010_0800, 0x0098_2201, 0x078b_fbff],
            0xd => match c.gpr[RCX as usize] as u32 {
                0 => r = [7, 0x340, 0x340, 0],
                2 => r = [0x100, 0x240, 0, 0],
                _ => {}
            },
            0x8000_0000 => r[0] = 0x8000_0004,
            0x8000_0001 => r = [0, 0, 1, 0x2810_0800],
            0x8000_0002..=0x8000_0004 => cpuid_brand(leaf, r.as_mut_ptr()),
            _ => {}
        }
        c.gpr[RAX as usize] = u64::from(r[0]);
        c.gpr[RBX as usize] = u64::from(r[1]);
        c.gpr[RCX as usize] = u64::from(r[2]);
        c.gpr[RDX as usize] = u64::from(r[3]);
    }
    OK
}

/// Port of C `ext_rdtsc_ns` (src/interp_ext.c:542): the time stamp counter, in nanoseconds of mach time.
fn ext_rdtsc_ns() -> u64 {
    static TB: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
    let &(numer, denom) = TB.get_or_init(|| {
        let mut tb = mach2::mach_time::mach_timebase_info_data_t { numer: 0, denom: 0 };
        // SAFETY: mach_timebase_info(3) into a local.
        unsafe { mach2::mach_time::mach_timebase_info(&raw mut tb) };
        (tb.numer, tb.denom)
    });
    // SAFETY: mach_absolute_time(3).
    let t = unsafe { mach2::mach_time::mach_absolute_time() };
    t.wrapping_mul(u64::from(numer)) / u64::from(denom)
}

/// Port of C `ext_rdtsc` (src/interp_ext.c:554).
///
/// # Safety
///
/// `cpu` valid.
unsafe fn ext_rdtsc(cpu: *mut Cpu, rdtscp: i32) -> i32 {
    let ns = ext_rdtsc_ns();
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        c.gpr[RAX as usize] = u64::from(ns as u32);
        c.gpr[RDX as usize] = ns >> 32;
        if rdtscp != 0 {
            c.gpr[RCX as usize] = 0;
        }
    }
    OK
}

/// Port of C `ext_xgetbv` (src/interp_ext.c:564).
///
/// # Safety
///
/// `cpu` valid.
unsafe fn ext_xgetbv(cpu: *mut Cpu) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let c = &mut *cpu;
        if c.gpr[RCX as usize] as u32 != 0 {
            ocerz_fatal!("xgetbv with ecx={} is unsupported\n", c.gpr[RCX as usize] as u32);
            return crate::interp::STEP_FATAL as i32;
        }
        c.gpr[RAX as usize] = 7;
        c.gpr[RDX as usize] = 0;
    }
    OK
}

/// Port of C `ext_fxsave` (src/interp_ext.c:575).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_fxsave(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let a = ea(cpu, insn, &(*insn).ops[0]);
        crate::x87::x87_fxsave(cpu, a);
        st(a + 24, 4, u64::from((*cpu).mxcsr));
        st(a + 28, 4, 0x0000_ffff);
        for i in 0..16u64 {
            st128(a + 160 + i * 16, (*cpu).xmm.0[i as usize]);
        }
    }
    OK
}

/// Port of C `ext_fxrstor` (src/interp_ext.c:587).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_fxrstor(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let a = ea(cpu, insn, &(*insn).ops[0]);
        crate::x87::x87_fxrstor(cpu, a);
        (*cpu).mxcsr = ld(a + 24, 4) as u32;
        crate::cpu::apply_mxcsr_round((*cpu).mxcsr);
        for i in 0..16u64 {
            (*cpu).xmm.0[i as usize] = ld128(a + 160 + i * 16);
        }
    }
    OK
}

/// Port of C `ext_xsave` (src/interp_ext.c:598): the x87, SSE and AVX components the mask asks for.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_xsave(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let a = ea(cpu, insn, &(*insn).ops[0]);
        let rfbm = (*cpu).gpr[RAX as usize] & 7;
        if rfbm & 1 != 0 {
            crate::x87::x87_fxsave(cpu, a);
        }
        if rfbm & 6 != 0 {
            st(a + 24, 4, u64::from((*cpu).mxcsr));
            st(a + 28, 4, 0x0000_ffff);
        }
        for i in 0..16u64 {
            if rfbm & 2 != 0 {
                st128(a + 160 + i * 16, (*cpu).xmm.0[i as usize]);
            }
        }
        for i in 0..16u64 {
            if rfbm & 4 != 0 {
                st128(a + 576 + i * 16, (*cpu).ymmh.0[i as usize]);
            }
        }
        st(a + 512, 8, ((ld(a + 512, 8) & !rfbm) | rfbm) & 7);
    }
    OK
}

/// Port of C `ext_xrstor` (src/interp_ext.c:618): components the header marks as not saved are reset.
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_xrstor(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let a = ea(cpu, insn, &(*insn).ops[0]);
        let rfbm = (*cpu).gpr[RAX as usize] & 7;
        let bv = ld(a + 512, 8);
        if rfbm & 1 != 0 {
            if bv & 1 != 0 {
                crate::x87::x87_fxrstor(cpu, a);
            } else {
                crate::x87::x87_reset(cpu);
                (*cpu).fpr = [0.0; 8];
                (*cpu).fpr_x_ok = 0;
            }
        }
        if rfbm & 6 != 0 {
            (*cpu).mxcsr = ld(a + 24, 4) as u32;
            crate::cpu::apply_mxcsr_round((*cpu).mxcsr);
        }
        let c = &mut *cpu;
        for i in 0..16usize {
            if rfbm & 2 != 0 {
                c.xmm.0[i] = if bv & 2 != 0 {
                    ld128(a + 160 + i as u64 * 16)
                } else {
                    core::mem::zeroed()
                };
            }
            if rfbm & 4 != 0 {
                if bv & 4 != 0 {
                    c.ymmh.0[i] = ld128(a + 576 + i as u64 * 16);
                    c.ymmh_all_zero = 0;
                } else {
                    c.ymmh.0[i] = core::mem::zeroed();
                }
            }
        }
    }
    OK
}

/// Port of C `ext_misc` (src/interp_ext.c:654).
///
/// # Safety
///
/// `cpu` and `insn` valid.
unsafe fn ext_misc(cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let i = &*insn;
        match u32::from(i.op) {
            OP_CPUID => ext_cpuid(cpu),
            OP_RDTSC => ext_rdtsc(cpu, 0),
            OP_RDTSCP => ext_rdtsc(cpu, 1),
            OP_XGETBV => ext_xgetbv(cpu),
            OP_SGDT | OP_SIDT => {
                let a = ea(cpu, insn, &i.ops[0]);
                st(a, 2, u64::from(((*cpu).cpu_number & 0xfff) as u16));
                st(a + 2, 8, 0);
                OK
            }
            OP_LDMXCSR => {
                (*cpu).mxcsr = ld(ea(cpu, insn, &i.ops[0]), 4) as u32;
                crate::cpu::apply_mxcsr_round((*cpu).mxcsr);
                OK
            }
            OP_STMXCSR => {
                st(ea(cpu, insn, &i.ops[0]), 4, u64::from((*cpu).mxcsr));
                OK
            }
            OP_FXSAVE => ext_fxsave(cpu, insn),
            OP_FXRSTOR => ext_fxrstor(cpu, insn),
            OP_XSAVE => ext_xsave(cpu, insn),
            OP_XRSTOR => ext_xrstor(cpu, insn),
            OP_EMMS => {
                (*cpu).ftop = 0;
                (*cpu).ftw = 0;
                OK
            }
            _ => EUNSUP,
        }
    }
}

/// Port of C `ocerz_interp_ext` (src/interp_ext.c:696).
///
/// # Safety
///
/// `cpu` and `insn` valid.
pub unsafe fn interp_ext(_vm: *mut Vm, cpu: *mut Cpu, insn: *const X86Insn) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let op = u32::from((*insn).op);
        if op > OP_X87_FIRST && op < OP_SSE_FIRST {
            return crate::x87::x87_exec(cpu, insn);
        }
        match op {
            OP_MOVS | OP_STOS | OP_LODS | OP_SCAS | OP_CMPS => ext_string(cpu, insn),
            OP_BT | OP_BTS | OP_BTR | OP_BTC => ext_bit(cpu, insn),
            OP_CRC32 => ext_crc32(cpu, insn),
            OP_BSF | OP_BSR | OP_POPCNT | OP_TZCNT | OP_LZCNT => ext_scan(cpu, insn),
            OP_CPUID | OP_RDTSC | OP_RDTSCP | OP_XGETBV | OP_SGDT | OP_SIDT | OP_LDMXCSR | OP_STMXCSR | OP_FXSAVE
            | OP_FXRSTOR | OP_XSAVE | OP_XRSTOR | OP_EMMS => ext_misc(cpu, insn),
            OP_ANDN | OP_BLSR | OP_BLSMSK | OP_BLSI | OP_BZHI | OP_BEXTR | OP_PDEP | OP_PEXT | OP_MULX | OP_RORX
            | OP_SARX | OP_SHLX | OP_SHRX | OP_MOVBE | OP_RDRAND => ext_bmi(cpu, insn),
            _ => EUNSUP,
        }
    }
}

const OK: i32 = STEP_OK as i32;

unsafe extern "C" {
    fn memset_pattern4(b: *mut c_void, pattern4: *const c_void, len: usize);
    fn memset_pattern8(b: *mut c_void, pattern8: *const c_void, len: usize);
}

/// A bit test's change to the byte or word.
fn bit_apply(op: u32, v: u64, m: u64) -> u64 {
    match op {
        OP_BTS => v | m,
        OP_BTR => v & !m,
        _ => v ^ m,
    }
}
