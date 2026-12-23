//! Every arm64 encoding the JIT emits, run on the host: the builders emit into a MAP_JIT page and the result is called.

#![allow(non_snake_case)]

use core::sync::atomic::{AtomicI32, Ordering::Relaxed};
use ocerz::a64emit::*;

const CAP: usize = 1 << 16;

static mut CODE: *mut u32 = core::ptr::null_mut();
static mut G_PAIR: Pair = Pair([0; 2]);
static mut G_SCRATCH: [u64; 16] = [0; 16];
static G_LAST_OK: AtomicI32 = AtomicI32::new(0);

#[repr(C, align(16))]
struct Pair([u64; 2]);

type Fn2 = unsafe extern "C" fn(u64, u64) -> u64;
type Builder = unsafe fn(*mut A64Buf);

fn jit_alloc() {
    let prot = libc::PROT_READ | libc::PROT_WRITE | libc::PROT_EXEC;
    let flags = libc::MAP_PRIVATE | libc::MAP_ANON | libc::MAP_JIT;
    // SAFETY: a fresh JIT mapping, owned by this one test.
    unsafe {
        let p = libc::mmap(core::ptr::null_mut(), CAP, prot, flags, -1, 0);
        assert!(p != libc::MAP_FAILED, "mmap MAP_JIT");
        CODE = p.cast();
    }
}

fn buffer(start: *mut u32, words: usize) -> A64Buf {
    // SAFETY: a record of pointers and integers, valid zeroed.
    let mut b: A64Buf = unsafe { core::mem::zeroed() };
    b.start = start;
    b.p = start;
    b.end = start.wrapping_add(words);
    b
}

fn emit_begin() -> A64Buf {
    // SAFETY: the single test thread.
    unsafe {
        libc::pthread_jit_write_protect_np(0);
        buffer(CODE, CAP / 4)
    }
}

fn emit_end(b: &mut A64Buf) -> *const u32 {
    // SAFETY: the words just emitted.
    unsafe {
        libc::pthread_jit_write_protect_np(1);
        icache_invalidate(CODE, b.p.offset_from(CODE) as usize * 4);
        assert_eq!(b.overflow, 0, "emitter overflow");
        CODE
    }
}

fn run2(build: Builder, a: u64, bb: u64) -> u64 {
    let mut buf = emit_begin();
    // SAFETY: the builders emit a function of two arguments into the buffer.
    unsafe {
        build(&mut buf);
        let f: Fn2 = core::mem::transmute(emit_end(&mut buf));
        f(a, bb)
    }
}

fn pair() -> [u64; 2] {
    // SAFETY: the single test thread.
    unsafe { (&raw const G_PAIR).read().0 }
}

fn set_pair(v: [u64; 2]) {
    // SAFETY: the single test thread.
    unsafe { (&raw mut G_PAIR).write(Pair(v)) }
}

fn scratch_fill(i: usize) {
    // SAFETY: the single test thread.
    unsafe { (&raw mut G_SCRATCH).cast::<u64>().add(i).write(0x5a5a_5a5a_5a5a_5a5a) }
}

fn run_br(reg: i32) -> u64 {
    let mut b = emit_begin();
    // SAFETY: a stub that branches through `reg` to the second half.
    unsafe {
        let entry = a64_label(&mut b);
        a64_mov_reg(&mut b, 1, reg, 0);
        a64_br(&mut b, reg);
        let stub = a64_label(&mut b);
        a64_mov_imm64(&mut b, 0, 222);
        a64_ret(&mut b);
        emit_end(&mut b);
        let f: Fn2 = core::mem::transmute(entry);
        f(stub as u64, 0)
    }
}

fn test_try_patch_b_range() {
    let mut w = 0u32;
    let at = &raw mut w;
    const MAXP: isize = (1 << 25) - 1;
    // (offset, accepted, the patched field)
    for (off, ok) in [
        (MAXP, true),
        (MAXP + 1, false),
        (-(1 << 25), true),
        (-(1 << 25) - 1, false),
    ] {
        // SAFETY: only `w` is written; the target is never read.
        unsafe {
            at.write(0x1400_0000);
            assert_eq!(
                a64_try_patch_b(at, at.wrapping_offset(off)),
                i32::from(ok),
                "try_patch_b {off}"
            );
            if ok {
                assert_eq!(
                    at.read() & 0x03ff_ffff,
                    off as u32 & 0x03ff_ffff,
                    "try_patch_b {off} field"
                );
            } else {
                assert_eq!(at.read(), 0x1400_0000, "try_patch_b {off} leaves word untouched");
            }
        }
    }
}

fn low_mask(bits: u32) -> u64 {
    if bits == 64 { u64::MAX } else { (1 << bits) - 1 }
}

fn ror_element(v: u64, rot: u32, bits: u32) -> u64 {
    let mask = low_mask(bits);
    let rot = rot & (bits - 1);
    if rot == 0 {
        v & mask
    } else {
        (v >> rot | v << (bits - rot)) & mask
    }
}

fn decode_logical_imm_word(sf: i32, word: u32) -> u64 {
    let n = word >> 22 & 1;
    let immr = word >> 16 & 0x3f;
    let imms = word >> 10 & 0x3f;
    let marker = n << 6 | (!imms & 0x3f);
    let len = (1..=6).filter(|&bit| marker & (1 << bit) != 0).last().unwrap_or(0);
    let esize = 1u32 << len;
    let levels = esize - 1;
    let mut value = ror_element(low_mask((imms & levels) + 1), immr & levels, esize);
    let width = if sf != 0 { 64 } else { 32 };
    let mut shift = esize;
    while shift < width {
        value |= value << shift;
        shift <<= 1;
    }
    value & low_mask(width)
}

fn test_all_logical_immediates() {
    let mut word = 0u32;
    let (mut accepted, mut decoded, mut cases) = (true, true, 0u32);
    for sf in 0..=1 {
        let width: u32 = if sf != 0 { 64 } else { 32 };
        let mut esize = 2;
        while esize <= width {
            for ones in 1..esize {
                for rot in 0..esize {
                    let mut value = ror_element(low_mask(ones), rot, esize);
                    let mut shift = esize;
                    while shift < width {
                        value |= value << shift;
                        shift <<= 1;
                    }
                    let at = &raw mut word;
                    let mut b = buffer(at, 1);
                    // SAFETY: a one-word buffer.
                    unsafe {
                        if a64_try_orr_imm(&mut b, sf, 0, A64_ZR as i32, value) == 0 {
                            accepted = false;
                        } else if decode_logical_imm_word(sf, at.read()) != value {
                            decoded = false;
                        }
                    }
                    cases += 1;
                }
            }
            esize <<= 1;
        }
    }
    assert_eq!(cases, 6636, "logical immediate property case count");
    assert!(accepted, "all architectural logical immediates accepted");
    assert!(decoded, "all emitted logical immediate fields decode correctly");
}

fn test_logical_imm_encodings() {
    let mut words = [0u32; 8];
    let start = words.as_mut_ptr();
    let mut b = buffer(start, 8);
    let zr = A64_ZR as i32;
    // SAFETY: an eight-word buffer, read back through its own pointer.
    unsafe {
        let word = |i: usize| start.add(i).read();
        assert_eq!(a64_try_and_imm(&mut b, 1, 3, 4, 0x1ffff), 1, "and immediate accepted");
        assert_eq!(word(0), 0x9240_4083, "and x3,x4,#0x1ffff encoding");
        assert_eq!(
            a64_try_and_imm(&mut b, 0, 5, 6, 0xff00_ff00),
            1,
            "and w immediate accepted"
        );
        assert_eq!(word(1), 0x1208_9cc5, "and w5,w6,#0xff00ff00 encoding");
        assert_eq!(
            a64_try_ands_imm(&mut b, 1, 7, 8, 0x8000_0000_0000_0001),
            1,
            "ands rotated immediate accepted"
        );
        assert_eq!(word(2), 0xf241_0507, "ands x7,x8,#0x8000000000000001 encoding");
        assert_eq!(a64_try_orr_imm(&mut b, 1, 9, zr, 0x1fffe), 1, "orr immediate accepted");
        assert_eq!(word(3), 0xb27f_3fe9, "orr x9,xzr,#0x1fffe encoding");
        assert_eq!(
            a64_try_eor_imm(&mut b, 1, 10, 11, 0xaaaa_aaaa_aaaa_aaaa),
            1,
            "eor repeated immediate accepted"
        );
        assert_eq!(word(4), 0xd201_f16a, "eor x10,x11,#0xaaaaaaaaaaaaaaaa encoding");

        let before = b.p;
        assert_eq!(a64_try_orr_imm(&mut b, 1, 0, 0, 0), 0, "logical immediate rejects zero");
        assert_eq!(
            a64_try_orr_imm(&mut b, 1, 0, 0, u64::MAX),
            0,
            "logical immediate rejects all ones"
        );
        assert_eq!(
            a64_try_orr_imm(&mut b, 1, 0, 0, 0x0123_4567_89ab_cdef),
            0,
            "rejects irregular pattern"
        );
        assert_eq!(b.p, before, "rejected logical immediates emit nothing");

        b.p = start;
        a64_mov_imm64(&mut b, 0, 0x1fffe);
        assert_eq!(b.p, start.add(1), "mov logical immediate uses one word");
        assert_eq!(word(0), 0xb27f_3fe0, "mov logical immediate encoding");
        b.p = start;
        a64_mov_imm64(&mut b, 0, 0xffff);
        assert_eq!(b.p, start.add(1), "one-word movz stays one word");
        assert_eq!(word(0), 0xd29f_ffe0, "one-word movz remains preferred");
    }
}

fn test_ldapurs() {
    let cells = [0x80a1_b2c3_d4e5_f607u64, 0x0102_0304_0506_0708];
    let a = cells.as_ptr() as u64;
    assert_eq!(run2(b_ldapursb64, 0, a), 0xffff_ffff_ffff_ff80, "ldapursb x");
    assert_eq!(run2(b_ldapursb32, 0, a), 0xffff_ff80, "ldapursb w");
    assert_eq!(run2(b_ldapursh64, 0, a), 0xffff_ffff_ffff_80a1, "ldapursh x");
    assert_eq!(run2(b_ldapursh32, 0, a), 0xffff_80a1, "ldapursh w");
    assert_eq!(run2(b_ldapursw, 0, a), 0xffff_ffff_80a1_b2c3, "ldapursw");
    assert_eq!(run2(b_ldapursw_neg, 0, a + 8), 0xffff_ffff_80a1_b2c3, "ldapursw at -4");
}

fn test_ldapr() {
    let cell = 0x1122_3344_5566_7788u64;
    let a = &raw const cell as u64;
    assert_eq!(run2(b_ldapr64, 0, a), 0x1122_3344_5566_7788, "ldapr 64");
    assert_eq!(run2(b_ldapr32, 0, a), 0x5566_7788, "ldapr 32");
    assert_eq!(run2(b_ldapr16, 0, a), 0x7788, "ldapr 16");
    assert_eq!(run2(b_ldapr8, 0, a), 0x88, "ldapr 8");
    assert_eq!(
        run2(b_ldapr64, 0, a),
        run2(b_ldar64, 0, a),
        "ldapr != ldar on an aligned cell"
    );
}

unsafe fn b_movimm(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 0, 0x123456789abcdef0);
        a64_ret(b);
    }
}
unsafe fn b_movimm2(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 0, 0xffffffffffff0000);
        a64_ret(b);
    }
}
unsafe fn b_movimm3(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 0, 0x000000000000ffff);
        a64_ret(b);
    }
}
unsafe fn b_movimm4(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 0, 0xffffffffffffffff);
        a64_ret(b);
    }
}
unsafe fn b_movimm_logical(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 0, 0x1fffe);
        a64_ret(b);
    }
}
unsafe fn b_ldapr64(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ldapr(b, 8, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_ldapr32(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ldapr(b, 4, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_ldapr16(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ldapr(b, 2, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_ldapr8(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ldapr(b, 1, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_ldar64(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ldar(b, 8, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_add(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_add_reg(b, 1, 0, 0, 1, 0);
        a64_ret(b);
    }
}
unsafe fn b_add32(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_add_reg(b, 0, 0, 0, 1, 0);
        a64_ret(b);
    }
}
unsafe fn b_sub(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_sub_reg(b, 1, 0, 0, 1, 0);
        a64_ret(b);
    }
}
unsafe fn b_addimm(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_add_imm(b, 1, 0, 0, 0x111);
        a64_ret(b);
    }
}
unsafe fn b_subimm(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_sub_imm(b, 1, 0, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_orr(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_orr_reg(b, 1, 0, 0, 1, 0);
        a64_ret(b);
    }
}
unsafe fn b_and(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_and_reg(b, 1, 0, 0, 1, 0);
        a64_ret(b);
    }
}
unsafe fn b_eor(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_eor_reg(b, 1, 0, 0, 1, 0);
        a64_ret(b);
    }
}
unsafe fn b_bic(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_bic_reg(b, 1, 0, 0, 1, 0);
        a64_ret(b);
    }
}
unsafe fn b_orn(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_orn_reg(b, 1, 0, 0, 1, 0);
        a64_ret(b);
    }
}
unsafe fn b_andimm(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_try_and_imm(b, 1, 0, 0, 0x1ffff);
        a64_ret(b);
    }
}
unsafe fn b_andimm32(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_try_and_imm(b, 0, 0, 0, 0xff00ff00);
        a64_ret(b);
    }
}
unsafe fn b_orrimm(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_try_orr_imm(b, 1, 0, 0, 0x8000000000000001);
        a64_ret(b);
    }
}
unsafe fn b_eorimm(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_try_eor_imm(b, 1, 0, 0, 0xaaaaaaaaaaaaaaaa);
        a64_ret(b);
    }
}
unsafe fn b_andsimm_z(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_try_ands_imm(b, 1, 0, 0, 0xff);
        a64_cset(b, 0, A64_EQ as i32);
        a64_ret(b);
    }
}
unsafe fn b_lslv(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_lslv(b, 1, 0, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_lsrv(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_lsrv(b, 1, 0, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_asrv(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_asrv(b, 1, 0, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_lslimm(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_lsl_imm(b, 1, 0, 0, 4);
        a64_ret(b);
    }
}
unsafe fn b_lsrimm(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_lsr_imm(b, 1, 0, 0, 4);
        a64_ret(b);
    }
}
unsafe fn b_asrimm(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_asr_imm(b, 1, 0, 0, 4);
        a64_ret(b);
    }
}
unsafe fn b_uxtb(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_uxtb(b, 0, 0);
        a64_ret(b);
    }
}
unsafe fn b_uxth(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_uxth(b, 0, 0);
        a64_ret(b);
    }
}
unsafe fn b_sxtb(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_sxtb(b, 1, 0, 0);
        a64_ret(b);
    }
}
unsafe fn b_sxth(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_sxth(b, 1, 0, 0);
        a64_ret(b);
    }
}
unsafe fn b_sxtw(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_sxtw(b, 0, 0);
        a64_ret(b);
    }
}
unsafe fn b_ubfx(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ubfx(b, 1, 0, 0, 8, 8);
        a64_ret(b);
    }
}
unsafe fn b_sbfx(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_sbfx(b, 1, 0, 0, 8, 8);
        a64_ret(b);
    }
}
unsafe fn b_bfi(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_bfi(b, 1, 0, 1, 8, 8);
        a64_ret(b);
    }
}
unsafe fn b_mul(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mul(b, 1, 0, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_umulh(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_umulh(b, 0, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_smulh(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_smulh(b, 0, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_csel(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 0, 1, 0);
        a64_csel(b, 1, 0, 0, 1, A64_LT as i32);
        a64_ret(b);
    }
}
unsafe fn b_csinc_t(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 0, 1, 0);
        a64_csinc(b, 1, 0, 0, 1, A64_LT as i32);
        a64_ret(b);
    }
}
unsafe fn b_csinc_f(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 0, 1, 0);
        a64_csinc(b, 1, 0, 0, 1, A64_GE as i32);
        a64_ret(b);
    }
}
unsafe fn b_csinc_w(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 0, 0, 0);
        a64_csinc(b, 0, 0, 0, 0, A64_NE as i32);
        a64_ret(b);
    }
}
unsafe fn b_ccmn_vc(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 1, 1, 0);
        a64_ccmn_imm(b, 1, 0, 1, 1, A64_VC as i32);
        a64_cset(b, 0, A64_VS as i32);
        a64_ret(b);
    }
}
unsafe fn b_ccmn_else(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_adds_reg(b, 1, A64_ZR as i32, 1, 1, 0);
        a64_ccmn_imm(b, 1, 0, 1, 1, A64_VC as i32);
        a64_cset(b, 0, A64_VS as i32);
        a64_ret(b);
    }
}
unsafe fn b_ccmp_w(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 1, 1, 0);
        a64_ccmp_imm(b, 0, 0, 7, 0, A64_EQ as i32);
        a64_cset(b, 0, A64_EQ as i32);
        a64_ret(b);
    }
}
unsafe fn b_ccmp_reg(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 0, 0, 0);
        a64_ccmp_reg(b, 1, 0, 1, 0, A64_EQ as i32);
        a64_cset(b, 0, A64_EQ as i32);
        a64_ret(b);
    }
}
unsafe fn b_ccmp_reg_else(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_imm(b, 1, A64_ZR as i32, 0, 1);
        a64_ccmp_reg(b, 1, 0, 1, 4, A64_EQ as i32);
        a64_cset(b, 0, A64_EQ as i32);
        a64_ret(b);
    }
}
unsafe fn b_caspal(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_PAIR).cast::<u64>()) as u64));
        a64_mov_reg(b, 1, 4, 0);
        a64_mov_reg(b, 1, 5, 1);
        a64_mov_imm64(b, 6, 0x11);
        a64_mov_imm64(b, 7, 0x22);
        a64_caspal(b, 4, 6, 2);
        a64_add_reg(b, 1, 0, 4, 5, 0);
        a64_ret(b);
    }
}
unsafe fn b_rev64(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_rev(b, 1, 0, 0);
        a64_ret(b);
    }
}
unsafe fn b_rev32(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_rev(b, 0, 0, 0);
        a64_ret(b);
    }
}
unsafe fn b_cset(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 0, 1, 0);
        a64_cset(b, 0, A64_EQ as i32);
        a64_ret(b);
    }
}
unsafe fn b_adcs(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_adds_reg(b, 1, A64_ZR as i32, A64_ZR as i32, A64_ZR as i32, 0);
        a64_subs_imm(b, 1, A64_ZR as i32, A64_ZR as i32, 0);
        a64_adcs_reg(b, 1, 0, 0, 1);
        a64_ret(b);
    }
}
unsafe fn b_ldrsw(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 0, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_str(b, 4, 1, 0, 0);
        a64_ldrsw(b, 0, 0, 0);
        a64_ret(b);
    }
}
unsafe fn b_ldsb(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 0, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_str(b, 1, 1, 0, 0);
        a64_ldrsb(b, 1, 0, 0, 0);
        a64_ret(b);
    }
}
unsafe fn b_ldrh(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 0, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_str(b, 2, 1, 0, 2);
        a64_ldr(b, 2, 0, 0, 2);
        a64_ret(b);
    }
}
unsafe fn b_ldr_regoff(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_str(b, 8, 1, 2, 8 * 5);
        a64_mov_imm64(b, 3, 5);
        a64_ldr_regoff(b, 8, 0, 2, 3, 1);
        a64_ret(b);
    }
}
unsafe fn b_str_regoff(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_mov_imm64(b, 3, 5);
        a64_str_regoff(b, 8, 0, 2, 3, 1);
        a64_ldr(b, 8, 0, 2, 8 * 5);
        a64_ret(b);
    }
}
unsafe fn b_add_ext_uxtw(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_add_ext_uxtw(b, 0, 0, 1, 0);
        a64_ret(b);
    }
}
unsafe fn b_add_ext_uxtw_sh3(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_add_ext_uxtw(b, 0, 0, 1, 3);
        a64_ret(b);
    }
}
unsafe fn b_ldr_regoff_uxtw(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_str(b, 8, 1, 2, 8 * 5);
        a64_mov_imm64(b, 3, 0xdead000000000028);
        a64_ldr_regoff_uxtw(b, 8, 0, 2, 3);
        a64_ret(b);
    }
}
unsafe fn b_ldr4_regoff_uxtw(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_str(b, 8, 1, 2, 8 * 5);
        a64_mov_imm64(b, 3, 0xdead000000000028);
        a64_ldr_regoff_uxtw(b, 4, 0, 2, 3);
        a64_ret(b);
    }
}
unsafe fn b_str_regoff_uxtw(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_mov_imm64(b, 3, 0xdead000000000030);
        a64_str_regoff_uxtw(b, 8, 0, 2, 3);
        a64_ldr(b, 8, 0, 2, 8 * 6);
        a64_ret(b);
    }
}
unsafe fn b_str4_regoff_uxtw(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_mov_imm64(b, 1, 0);
        a64_str(b, 8, 1, 2, 8 * 6);
        a64_mov_imm64(b, 3, 0xdead000000000030);
        a64_str_regoff_uxtw(b, 4, 0, 2, 3);
        a64_ldr(b, 8, 0, 2, 8 * 6);
        a64_ret(b);
    }
}
unsafe fn b_ldrsw_off(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_str(b, 4, 1, 2, 8 * 5);
        a64_ldrsw(b, 0, 2, 8 * 5);
        a64_ret(b);
    }
}
unsafe fn b_ldrsb_off(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_str(b, 1, 1, 2, 8 * 5);
        a64_ldrsb(b, 1, 0, 2, 8 * 5);
        a64_ret(b);
    }
}
unsafe fn b_ldrsh_off(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_str(b, 2, 1, 2, 8 * 5);
        a64_ldrsh(b, 1, 0, 2, 8 * 5);
        a64_ret(b);
    }
}
unsafe fn b_cset_cc_subborrow(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 0, 1, 0);
        a64_cset(b, 0, A64_CC as i32);
        a64_ret(b);
    }
}
unsafe fn b_cset_cs_addcarry(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_adds_reg(b, 1, A64_ZR as i32, 0, 1, 0);
        a64_cset(b, 0, A64_CS as i32);
        a64_ret(b);
    }
}
unsafe fn b_cset_vs_sub(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 0, 1, 0);
        a64_cset(b, 0, A64_VS as i32);
        a64_ret(b);
    }
}
unsafe fn b_cset_vs_add(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_adds_reg(b, 1, A64_ZR as i32, 0, 1, 0);
        a64_cset(b, 0, A64_VS as i32);
        a64_ret(b);
    }
}
unsafe fn b_cset_mi(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 0, 1, 0);
        a64_cset(b, 0, A64_MI as i32);
        a64_ret(b);
    }
}
unsafe fn b_parity_fold(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_uxtb(b, 13, 0);
        a64_lsr_imm(b, 0, 14, 13, 4);
        a64_eor_reg(b, 0, 13, 13, 14, 0);
        a64_lsr_imm(b, 0, 14, 13, 2);
        a64_eor_reg(b, 0, 13, 13, 14, 0);
        a64_lsr_imm(b, 0, 14, 13, 1);
        a64_eor_reg(b, 0, 13, 13, 14, 0);
        a64_mov_imm64(b, 14, 1);
        a64_bic_reg(b, 0, 13, 14, 13, 0);
        a64_lsl_imm(b, 0, 13, 13, 2);
        a64_mov_reg(b, 1, 0, 13);
        a64_ret(b);
    }
}
unsafe fn b_str8_off(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_str(b, 8, 1, 2, 8 * 5);
        a64_ldr(b, 8, 0, 2, 8 * 5);
        a64_ret(b);
    }
}
unsafe fn b_str4_zx(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_mov_imm64(b, 2, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_mov_imm64(b, 1, 0);
        a64_str(b, 8, 1, 2, 0);
        a64_add_reg(b, 0, 1, 0, A64_ZR as i32, 0);
        a64_str(b, 8, 1, 2, 0);
        a64_ldr(b, 8, 0, 2, 0);
        a64_ret(b);
    }
}
unsafe fn b_bpatch(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        let j = a64_label(b);
        a64_b(b, 0);
        a64_mov_imm64(b, 0, 111);
        a64_ret(b);
        let tgt = a64_label(b);
        G_LAST_OK.store(a64_try_patch_b(j, tgt), Relaxed);
        a64_mov_imm64(b, 0, 222);
        a64_ret(b);
    }
}
unsafe fn b_stp_ldp_off_x20(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_stp_pre(b, 20, 21, 31, -16);
        a64_mov_imm64(b, 20, (((&raw mut G_SCRATCH).cast::<u64>()) as u64));
        a64_stp_off(b, 0, 1, 20, 16);
        a64_ldp_off(b, 2, 3, 20, 16);
        a64_ldp_post(b, 20, 21, 31, 16);
        a64_add_reg(b, 1, 0, 2, 3, 0);
        a64_ret(b);
    }
}
unsafe fn b_wform_x21(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_stp_pre(b, 21, 22, 31, -16);
        a64_add_reg(b, 0, 21, 0, 1, 0);
        a64_mov_reg(b, 1, 0, 21);
        a64_ldp_post(b, 21, 22, 31, 16);
        a64_ret(b);
    }
}
unsafe fn b_branch(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_subs_reg(b, 1, A64_ZR as i32, 0, 1, 0);
        let j = a64_label(b);
        a64_bcond(b, A64_NE as i32, 0);
        a64_mov_imm64(b, 0, 111);
        a64_ret(b);
        let tgt = a64_label(b);
        a64_patch_bcond(j, tgt);
        a64_mov_imm64(b, 0, 222);
        a64_ret(b);
    }
}
unsafe fn b_cbz(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        let j = a64_label(b);
        a64_cbz(b, 1, 0, 0);
        a64_mov_imm64(b, 0, 1);
        a64_ret(b);
        let tgt = a64_label(b);
        a64_patch_cbz(j, tgt);
        a64_mov_imm64(b, 0, 2);
        a64_ret(b);
    }
}
unsafe fn b_tbz(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        let j = a64_label(b);
        a64_tbz(b, 0, 5, 0);
        a64_mov_imm64(b, 0, 1);
        a64_ret(b);
        let tgt = a64_label(b);
        a64_patch_tbz(j, tgt);
        a64_mov_imm64(b, 0, 2);
        a64_ret(b);
    }
}
unsafe fn b_tbnz(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        let j = a64_label(b);
        a64_tbnz(b, 0, 37, 0);
        a64_mov_imm64(b, 0, 1);
        a64_ret(b);
        let tgt = a64_label(b);
        a64_patch_tbz(j, tgt);
        a64_mov_imm64(b, 0, 2);
        a64_ret(b);
    }
}
unsafe fn b_ldapursb64(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ldapurs(b, 1, 1, 0, 1, 7);
        a64_ret(b);
    }
}
unsafe fn b_ldapursb32(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ldapurs(b, 1, 0, 0, 1, 7);
        a64_ret(b);
    }
}
unsafe fn b_ldapursh64(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ldapurs(b, 2, 1, 0, 1, 6);
        a64_ret(b);
    }
}
unsafe fn b_ldapursh32(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ldapurs(b, 2, 0, 0, 1, 6);
        a64_ret(b);
    }
}
unsafe fn b_ldapursw(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ldapurs(b, 4, 1, 0, 1, 4);
        a64_ret(b);
    }
}
unsafe fn b_ldapursw_neg(b: *mut A64Buf) {
    // SAFETY: `b` is the harness buffer.
    unsafe {
        a64_ldapurs(b, 4, 1, 0, 1, -4);
        a64_ret(b);
    }
}

#[test]
fn encodings() {
    jit_alloc();

    assert!(run2(b_movimm, 0, 0) == 0x123456789abcdef0, "mov_imm64 general");
    assert!(run2(b_movimm2, 0, 0) == 0xffffffffffff0000, "mov_imm64 movn-friendly");
    assert!(run2(b_movimm3, 0, 0) == 0x000000000000ffff, "mov_imm64 single lane");
    assert!(run2(b_movimm4, 0, 0) == 0xffffffffffffffff, "mov_imm64 all ones");
    assert!(run2(b_movimm_logical, 0, 0) == 0x1fffe, "mov_imm64 logical immediate");
    assert!(run2(b_add, 5, 7) == 12, "add64");
    assert!(run2(b_add32, 0xffffffff, 2) == 1, "add32 zero-extends");
    assert!(run2(b_sub, 20, 8) == 12, "sub64");
    assert!(run2(b_addimm, 1, 0) == 1 + 0x111, "add_imm");
    assert!(run2(b_subimm, 5, 0) == 4, "sub_imm");
    assert!(run2(b_orr, 0xf0, 0x0f) == 0xff, "orr");
    assert!(run2(b_and, 0xff, 0x0f) == 0x0f, "and");
    assert!(run2(b_eor, 0xff, 0x0f) == 0xf0, "eor");
    assert!(run2(b_bic, 0xff, 0x0f) == 0xf0, "bic");
    assert!(run2(b_orn, 0x0f, 0x00) == 0xffffffffffffffff, "orn");
    assert!(run2(b_andimm, 0x123456789abcdef0, 0) == 0xdef0, "and logical immediate");
    assert!(
        run2(b_andimm32, 0xffffffffffffffff, 0) == 0xff00ff00,
        "and logical immediate w-form zero-extends"
    );
    assert!(
        run2(b_orrimm, 0x20, 0) == 0x8000000000000021,
        "orr rotated logical immediate"
    );
    assert!(
        run2(b_eorimm, u64::MAX, 0) == 0x5555555555555555,
        "eor repeated logical immediate"
    );
    assert!(run2(b_andsimm_z, 0x100, 0) == 1, "ands immediate sets Z");
    assert!(run2(b_andsimm_z, 0x101, 0) == 0, "ands immediate clears Z");
    assert!(run2(b_lslv, 1, 4) == 16, "lslv");
    assert!(run2(b_lsrv, 0x100, 4) == 0x10, "lsrv");
    assert!(run2(b_asrv, ((-16i64) as u64), 2) == ((-4i64) as u64), "asrv");
    assert!(run2(b_lslimm, 1, 0) == 16, "lsl_imm");
    assert!(run2(b_lsrimm, 0x100, 0) == 0x10, "lsr_imm");
    assert!(run2(b_asrimm, ((-256i64) as u64), 0) == ((-16i64) as u64), "asr_imm");
    assert!(run2(b_uxtb, 0x1234, 0) == 0x34, "uxtb");
    assert!(run2(b_uxth, 0x123456, 0) == 0x3456, "uxth");
    assert!(run2(b_sxtb, 0x80, 0) == ((-128i64) as u64), "sxtb");
    assert!(run2(b_sxth, 0x8000, 0) == ((-32768i64) as u64), "sxth");
    assert!(
        run2(b_sxtw, 0x80000000, 0) == ((((0x80000000u32) as i32) as i64) as u64),
        "sxtw"
    );
    assert!(run2(b_ubfx, 0xab34, 0) == 0xab, "ubfx");
    assert!(run2(b_sbfx, 0x8034, 0) == ((-128i64) as u64), "sbfx");
    assert!(run2(b_bfi, 0x00, 0xaa) == 0xaa00, "bfi inserts byte");
    assert!(run2(b_mul, 6, 7) == 42, "mul");
    assert!(run2(b_umulh, 0xffffffffffffffff, 2) == 1, "umulh");
    assert!(run2(b_smulh, ((-1i64) as u64), 2) == ((-1i64) as u64), "smulh");
    assert!(run2(b_csel, 3, 9) == 3, "csel LT picks rn");
    assert!(run2(b_csinc_t, 3, 9) == 3, "csinc LT picks rn");
    assert!(run2(b_csinc_f, 3, 9) == 10, "csinc GE fails to rm + 1");
    assert!(
        run2(b_csinc_w, 0xffffffff, 0) == 0,
        "csinc w wraps and clears the upper half"
    );
    assert!(
        run2(b_ccmn_vc, 0x7fffffffffffffff, 0) == 1,
        "ccmn VC leg: INT64_MAX + 1 overflows"
    );
    assert!(run2(b_ccmn_vc, 5, 0) == 0, "ccmn VC leg: 5 + 1 does not");
    assert!(run2(b_ccmn_vc, 0, 0) == 0, "ccmn VC leg: 0 + 1 does not");
    assert!(
        run2(b_ccmn_else, 5, 0x7fffffffffffffff) == 1,
        "ccmn else leg: nzcv immediate forces V"
    );
    assert!(run2(b_ccmp_w, 7, 0) == 1, "ccmp w: equal");
    assert!(run2(b_ccmp_w, 8, 0) == 0, "ccmp w: not equal");
    assert!(run2(b_ccmp_reg, 9, 9) == 1, "ccmp reg: equal");
    assert!(run2(b_ccmp_reg, 9, 10) == 0, "ccmp reg: not equal");
    assert!(
        run2(b_ccmp_reg_else, 0, 0) == 1,
        "ccmp reg: the nzcv immediate when the condition fails"
    );
    set_pair([3, 4]);
    assert!(
        run2(b_caspal, 3, 4) == 7 && pair()[0] == 0x11 && pair()[1] == 0x22,
        "caspal: match stores the new pair"
    );
    assert!(
        run2(b_caspal, 3, 4) == 0x33 && pair()[0] == 0x11 && pair()[1] == 0x22,
        "caspal: mismatch returns the old pair"
    );
    assert!(run2(b_rev64, 0x0102030405060708, 0) == 0x0807060504030201, "rev64");
    assert!(run2(b_rev32, 0x01020304, 0) == 0x04030201, "rev32 zero-extends");
    assert!(run2(b_cset, 5, 5) == 1, "cset EQ");
    assert!(run2(b_adcs, 7, 0) == 8, "adcs with carry");
    assert!(
        run2(b_ldrsw, 0, 0xfffffff0) == ((((0xfffffff0u32) as i32) as i64) as u64),
        "ldrsw"
    );
    assert!(run2(b_ldsb, 0, 0x80) == ((-128i64) as u64), "ldrsb");

    (0..16).for_each(scratch_fill);
    assert!(
        run2(b_ldrsw_off, 0, 0xfffffff0) == ((((0xfffffff0u32) as i32) as i64) as u64),
        "ldrsw nonzero offset"
    );
    assert!(run2(b_ldrsb_off, 0, 0x80) == ((-128i64) as u64), "ldrsb nonzero offset");
    assert!(
        run2(b_ldrsh_off, 0, 0x8000) == ((-32768i64) as u64),
        "ldrsh nonzero offset"
    );
    assert!(run2(b_ldrh, 0, 0xbeef) == 0xbeef, "ldrh scaled offset");
    assert!(
        run2(b_add_ext_uxtw, 0x1000, 0xdeadbeef00000010) == 0x1010,
        "add x0, x0, w1, uxtw discards the high half"
    );
    assert!(
        run2(b_add_ext_uxtw_sh3, 0x1000, 0xdeadbeef00000010) == 0x1080,
        "add x0, x0, w1, uxtw #3 shifts the zero-extended half"
    );
    assert!(
        run2(b_ldr_regoff_uxtw, 0, 0x123456789abcdef0) == 0x123456789abcdef0,
        "ldr x, [x, w, uxtw]"
    );
    assert!(
        run2(b_ldr4_regoff_uxtw, 0, 0x123456789abcdef0) == 0x9abcdef0,
        "ldr w, [x, w, uxtw] zero-extends the loaded value"
    );
    assert!(
        run2(b_str_regoff_uxtw, 0x0f0e0d0c0b0a0908, 0) == 0x0f0e0d0c0b0a0908,
        "str x, [x, w, uxtw]"
    );
    assert!(
        run2(b_str4_regoff_uxtw, 0x0f0e0d0c0b0a0908, 0) == 0x0b0a0908,
        "str w, [x, w, uxtw] stores only the low word"
    );
    assert!(
        run2(b_ldr_regoff, 0, 0x123456789abcdef0) == 0x123456789abcdef0,
        "ldr register offset scaled"
    );
    assert!(
        run2(b_str_regoff, 0xfeedfacecafebeef, 0) == 0xfeedfacecafebeef,
        "str register offset scaled"
    );
    assert!(run2(b_branch, 1, 2) == 222, "bcond taken (NE)");
    assert!(run2(b_branch, 1, 1) == 111, "bcond not taken (EQ)");
    assert!(run2(b_cbz, 0, 0) == 2, "cbz taken");
    assert!(run2(b_cbz, 5, 0) == 1, "cbz not taken");
    assert!(run2(b_tbz, 0, 0) == 2, "tbz bit clear taken");
    assert!(run2(b_tbz, 1 << 5, 0) == 1, "tbz bit set not taken");
    assert!(run2(b_tbnz, 1 << 37, 0) == 2, "tbnz high bit set taken");
    assert!(run2(b_tbnz, 0, 0) == 1, "tbnz high bit clear not taken");

    assert!(run2(b_cset_cc_subborrow, 0, 1) == 1, "sub borrow -> A64_CC (x86 CF)");
    assert!(run2(b_cset_cc_subborrow, 5, 3) == 0, "sub no-borrow -> A64_CC clear");
    assert!(
        run2(b_cset_cs_addcarry, 0xffffffffffffffff, 1) == 1,
        "add carry -> A64_CS (x86 CF)"
    );
    assert!(run2(b_cset_cs_addcarry, 1, 1) == 0, "add no-carry -> A64_CS clear");
    assert!(
        run2(b_cset_vs_sub, 0x8000000000000000, 1) == 1,
        "sub signed overflow -> A64_VS"
    );
    assert!(run2(b_cset_vs_sub, 5, 3) == 0, "sub no overflow -> A64_VS clear");
    assert!(
        run2(b_cset_vs_add, 0x7fffffffffffffff, 1) == 1,
        "add signed overflow -> A64_VS"
    );
    assert!(run2(b_cset_mi, 1, 5) == 1, "sub negative result -> A64_MI (x86 SF)");
    assert!(run2(b_cset_mi, 5, 1) == 0, "sub positive result -> A64_MI clear");
    assert!(run2(b_parity_fold, 0x00, 0) == 4, "parity of 0x00 (even) -> PF set");
    assert!(run2(b_parity_fold, 0x01, 0) == 0, "parity of 0x01 (odd) -> PF clear");
    assert!(run2(b_parity_fold, 0xff, 0) == 4, "parity of 0xff (even) -> PF set");
    assert!(run2(b_parity_fold, 0x07, 0) == 0, "parity of 0x07 (odd) -> PF clear");
    assert!(
        run2(b_parity_fold, 0x1234, 0) == 0,
        "parity reads low byte only (0x34 odd)"
    );
    assert!(
        run2(b_str8_off, 0, 0xdeadbeefcafef00d) == 0xdeadbeefcafef00d,
        "str/ldr 8 scaled offset"
    );
    assert!(
        run2(b_str4_zx, 0xffffffff, 0) == 0xffffffff,
        "w-op zero-extends, full slot stored"
    );

    assert!(run2(b_bpatch, 0, 0) == 222, "a64_try_patch_b in-range patch executes");
    assert!(
        G_LAST_OK.load(Relaxed) == 1,
        "a64_try_patch_b in-range reported success"
    );
    test_try_patch_b_range();
    test_logical_imm_encodings();
    test_ldapr();
    test_ldapurs();
    test_all_logical_immediates();
    assert!(run_br(16) == 222, "a64_br x16");
    assert!(run_br(9) == 222, "a64_br x9");
    assert!(run2(b_stp_ldp_off_x20, 5, 7) == 12, "stp/ldp off x20");
    assert!(
        run2(b_wform_x21, 0xffffffff, 2) == 1,
        "w-form add writes x21, zero-extends"
    );
}
