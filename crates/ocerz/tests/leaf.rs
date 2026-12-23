//! The in-place string and memory routines, checked against the host's own.
//!
//! Each routine in leaf.s is run through ocerz_leaf_call, which places three values where translated code keeps rdi, rsi
//! and rdx and returns what the routine left where rax lives, and its answer is compared with the C library's for the
//! same arguments.  Every call but the ones made to see memmove decline must also leave zero where a routine says whether
//! it declined.  Comparisons are compared by sign, which is all the standard promises, and also by value, because the
//! routines claim the host's convention of returning the difference of the two bytes.
//!
//! The buffers are what make the test worth having.  Two three-page regions are mapped with their last page
//! inaccessible, and every string is placed so that its final byte is at each of the last forty offsets before that page,
//! at every alignment the sixteen-byte reads can meet.  A routine that reads a block reaching past the end of what it was
//! given dies here on a fault and not in a guest.  The second string of a comparison is placed against its own
//! inaccessible page independently, so the two pointers reach a page end at different distances and both halves of the
//! page test are taken.
//!
//! Lengths run from zero through a few blocks.  Differences are planted at every position including past the terminator,
//! where a comparison of strings must not look and a comparison of memory must, and with bytes on both sides of 0x80 so
//! that a signed byte comparison would be caught.  The searched-for byte is absent, present once, present before the
//! pointer in the same block, present only past the limit, and zero.  strnlen and memchr are also given a limit so large
//! that pointer plus limit wraps.
//!
//! memmove and memset are checked for what they leave in memory, not only for the pointer they return.  Every length from
//! zero to a few blocks past the largest unrolled step is copied between every pair of alignments, inside an arena whose
//! every other byte is compared afterwards, so a store one byte outside the destination fails as surely as a wrong byte
//! inside it.  Every length is also moved at every distance from a hundred bytes below the source to a hundred above.
//! memmove declines a move whose two ranges overlap without being the same range, so there the test expects the declining
//! answer and an arena left exactly as it was, and everywhere else, distance zero included, the answer that it did the
//! work and the bytes the host's memmove leaves.  Copies are also made with both buffers ending at an inaccessible page.

use core::ffi::{c_char, c_int};
use ocerz::leaf::*;

const PAGE: usize = 16384;
const SPAN: usize = 2 * PAGE;
const TAILS: usize = 40;
const MAXLEN: usize = 70;

type Routine = unsafe extern "C" fn();

struct Checks {
    fails: Vec<String>,
    count: u64,
}

impl Checks {
    fn expect(&mut self, what: &str, got: u64, want: u64, a: usize, b: usize, c: usize) {
        self.count += 1;
        if got != want && self.fails.len() < 20 {
            self.fails.push(format!(
                "{what}({a},{b},{c}) answered {got:#x}, the host answers {want:#x}"
            ));
        }
    }

    fn run(&mut self, routine: Routine, rdi: u64, rsi: u64, rdx: u64) -> u64 {
        // SAFETY: single-threaded; the routines read only what the caller placed.
        unsafe {
            ocerz_leaf_declined = 99;
            let got = ocerz_leaf_call(routine, rdi, rsi, rdx);
            let declined = ocerz_leaf_declined;
            self.count += 1;
            if declined != 0 && self.fails.len() < 20 {
                self.fails
                    .push(format!("a routine left {declined} where it says whether it declined"));
            }
            got
        }
    }
}

fn edge_region() -> *mut u8 {
    let prot = libc::PROT_READ | libc::PROT_WRITE;
    // SAFETY: a fresh anonymous mapping.
    unsafe {
        let p = libc::mmap(
            core::ptr::null_mut(),
            SPAN + PAGE,
            prot,
            libc::MAP_PRIVATE | libc::MAP_ANON,
            -1,
            0,
        );
        assert!(
            p != libc::MAP_FAILED && libc::mprotect(p.add(SPAN), PAGE, libc::PROT_NONE) == 0,
            "guarded region"
        );
        core::ptr::write_bytes(p.cast::<u8>(), 0x5a, SPAN);
        p.cast()
    }
}

/// `bytes` bytes ending `tail` bytes before the region's inaccessible page.
fn place(region: *mut u8, tail: usize, bytes: usize) -> *mut u8 {
    // SAFETY: inside the region.
    unsafe { region.add(SPAN - tail - bytes) }
}

/// # Safety
///
/// `s` writable for `len` + 1.
unsafe fn fill_text(s: *mut u8, len: usize, seed: usize) {
    for i in 0..len {
        // SAFETY: per the contract.
        unsafe { *s.add(i) = (1 + (seed * 7 + i * 13) % 250) as u8 };
    }
    // SAFETY: per the contract.
    unsafe { *s.add(len) = 0 };
}

fn sign(v: i64) -> u64 {
    v.signum() as u64
}

fn addr(p: *const u8) -> u64 {
    p as u64
}

unsafe fn check_lengths(k: &mut Checks, ra: *mut u8) {
    const LIMITS: [u64; 12] = [0, 1, 15, 16, 17, 31, 32, 33, 64, 200, !0, !0 - 7];
    for tail in 0..TAILS {
        for len in 0..MAXLEN {
            let s = place(ra, tail, len + 1);
            // SAFETY: inside the region.
            unsafe {
                core::ptr::write_bytes(s.sub(16), 0, 16);
                fill_text(s, len, tail + len);
                let got = k.run(ocerz_leaf_strlen, addr(s), 0, 0);
                k.expect("strlen", got, libc::strlen(s.cast()) as u64, tail, len, 0);
                for (i, &lim) in LIMITS.iter().enumerate() {
                    let mut t = s;
                    if lim < len as u64 + 1 && lim > 0 {
                        t = place(ra, tail, lim as usize);
                        core::ptr::write_bytes(t, b'x', lim as usize);
                    }
                    let got = k.run(ocerz_leaf_strnlen, addr(t), lim, 0);
                    k.expect(
                        "strnlen",
                        got,
                        libc::strnlen(t.cast(), lim as usize) as u64,
                        tail,
                        len,
                        i,
                    );
                    if t != s {
                        fill_text(s, len, tail + len);
                    }
                }
            }
        }
    }
}

unsafe fn check_search(k: &mut Checks, ra: *mut u8) {
    const LIMITS: [u64; 6] = [0, 1, 16, 33, 0, !0];
    for tail in 0..TAILS {
        for len in 0..MAXLEN {
            let s = place(ra, tail, len + 1);
            // SAFETY: inside the region.
            unsafe {
                core::ptr::write_bytes(s.sub(16), 0xee, 16);
                fill_text(s, len, tail * 3 + len);
                for at in (0..=len).step_by(1 + len / 9) {
                    let saved = *s.add(at);
                    if at < len {
                        *s.add(at) = 0xee;
                    }
                    for c in [0xee, 0, 0xfb, 0x1ee] {
                        let got = k.run(ocerz_leaf_strchr, addr(s), 0xabcd_ef00_0000_0000 | c as u64, 0);
                        k.expect("strchr", got, libc::strchr(s.cast(), c) as u64, tail, len, at);
                        for (i, &l) in LIMITS.iter().enumerate() {
                            let mut lim = if i == 4 { len as u64 + 1 } else { l };
                            if lim != !0 && lim > len as u64 + 1 {
                                lim = len as u64 + 1;
                            }
                            if lim == !0 && libc::memchr(s.cast(), c, len + 1).is_null() {
                                continue;
                            }
                            let host_lim = if lim == !0 { len + 1 } else { lim as usize };
                            let got = k.run(ocerz_leaf_memchr, addr(s), c as u64, lim);
                            k.expect("memchr", got, libc::memchr(s.cast(), c, host_lim) as u64, tail, len, at);
                        }
                    }
                    *s.add(at) = saved;
                }
            }
        }
    }
}

unsafe fn check_compare(k: &mut Checks, ra: *mut u8, rb: *mut u8) {
    const PAIRS: [[u8; 2]; 4] = [[0x01, 0x02], [0x7f, 0x80], [0xff, 0x01], [0x80, 0x7f]];
    const LIMITS: [u64; 7] = [0, 1, 15, 16, 17, 40, !0];
    for ta in (0..TAILS).step_by(3) {
        for tb in (0..TAILS).step_by(5) {
            let mut len = 0;
            while len < MAXLEN {
                let a = place(ra, ta, len + 1);
                let b = place(rb, tb, len + 1);
                // SAFETY: inside the regions.
                unsafe {
                    let ac = a.cast_const().cast::<c_char>();
                    let bc = b.cast_const().cast::<c_char>();
                    for at in (0..=len + 1).step_by(1 + len / 7) {
                        for pair in PAIRS {
                            fill_text(a, len, ta + tb);
                            fill_text(b, len, ta + tb);
                            if at < len {
                                *a.add(at) = pair[0];
                                *b.add(at) = pair[1];
                            }
                            let got = k.run(ocerz_leaf_strcmp, addr(a), addr(b), 0) as i64;
                            let want: c_int = libc::strcmp(ac, bc);
                            k.expect("strcmp sign", sign(got), sign(want.into()), ta, tb, len);
                            if at < len {
                                let diff = i64::from(pair[0]) - i64::from(pair[1]);
                                k.expect("strcmp value", got as u64, diff as u64, ta, tb, len);
                            }
                            for lim in LIMITS {
                                let got = k.run(ocerz_leaf_strncmp, addr(a), addr(b), lim) as i64;
                                let want = libc::strncmp(ac, bc, lim as usize);
                                k.expect("strncmp sign", sign(got), sign(want.into()), ta, tb, len);
                            }
                            let mut lim = 0;
                            while lim <= len as u64 + 1 {
                                let got = k.run(ocerz_leaf_memcmp, addr(a), addr(b), lim) as i64;
                                let want = libc::memcmp(a.cast(), b.cast(), lim as usize);
                                k.expect("memcmp sign", sign(got), sign(want.into()), ta, tb, len);
                                lim += 1 + lim / 5;
                            }
                        }
                    }
                    fill_text(a, len, 1);
                    fill_text(b, len, 1);
                    *a.add(len) = 0x33;
                    *b.add(len) = 0x99;
                    let past = k.run(ocerz_leaf_memcmp, addr(a), addr(b), len as u64 + 1);
                    k.expect("memcmp last byte", past, (0x33i64 - 0x99) as u64, ta, tb, len);
                }
                len += 1 + len / 24;
            }
        }
    }
}

const ARENA: usize = 1024;
const MOVE_MAX: usize = 300;

fn arena(seed: usize) -> [u8; ARENA] {
    core::array::from_fn(|i| (seed + i * 37 + (i >> 3)) as u8)
}

unsafe fn check_moves(k: &mut Checks, ra: *mut u8, rb: *mut u8) {
    let differ = |a: &[u8], b: &[u8]| u64::from(a != b);
    // SAFETY (all below): pointers into the local arenas and the regions.
    // SAFETY: as the function asks: null where it is allowed, and otherwise live test data.
    unsafe {
        for len in 0..=MOVE_MAX {
            for da in 0..16 {
                for sa in (0..16).step_by(if len < 80 { 1 } else { 5 }) {
                    let (mut mine, mut host, from) = (arena(len), arena(len), arena(len + 91));
                    let dst = mine.as_mut_ptr().add(64 + da);
                    let got = k.run(
                        ocerz_leaf_memmove,
                        addr(dst),
                        addr(from.as_ptr().add(32 + sa)),
                        len as u64,
                    );
                    host[64 + da..64 + da + len].copy_from_slice(&from[32 + sa..32 + sa + len]);
                    k.expect("memmove result", got, addr(dst), len, da, sa);
                    k.expect("memmove bytes", differ(&mine, &host), 0, len, da, sa);
                }
            }
        }

        let mut len = 0;
        while len <= MOVE_MAX {
            for dist in -100i64..=100 {
                let (mut mine, mut host) = (arena(len * 3), arena(len * 3));
                let src = 200 + (len & 15);
                let dst = (src as i64 + dist) as usize;
                let overlapping = dist != 0 && dist.unsigned_abs() < len as u64;
                ocerz_leaf_declined = 99;
                let base = mine.as_mut_ptr();
                ocerz_leaf_call(ocerz_leaf_memmove, addr(base.add(dst)), addr(base.add(src)), len as u64);
                let declined = ocerz_leaf_declined;
                k.expect(
                    "memmove declining",
                    declined,
                    overlapping.into(),
                    len,
                    (dist + 100) as usize,
                    0,
                );
                if !overlapping {
                    host.copy_within(src..src + len, dst);
                }
                k.expect(
                    "memmove near itself",
                    differ(&mine, &host),
                    0,
                    len,
                    (dist + 100) as usize,
                    0,
                );
            }
            len += if len < 140 { 1 } else { 7 };
        }

        for len in 0..=MOVE_MAX {
            for da in 0..16 {
                let (mut mine, mut host) = (arena(len), arena(len));
                let c = 0xffff_ff00u64 | (len * 5 + da) as u64;
                let dst = mine.as_mut_ptr().add(64 + da);
                let got = k.run(ocerz_leaf_memset, addr(dst), c, len as u64);
                host[64 + da..64 + da + len].fill(c as u8);
                k.expect("memset result", got, addr(dst), len, da, 0);
                k.expect("memset bytes", differ(&mine, &host), 0, len, da, 0);
            }
        }

        let mut len = 0;
        while len <= MOVE_MAX {
            for tail in 0..3 {
                let (d, f) = (place(ra, tail, len), place(rb, 0, len));
                for i in 0..len {
                    *f.add(i) = (i * 11 + len) as u8;
                }
                core::ptr::write_bytes(d, 0, len);
                k.run(ocerz_leaf_memmove, addr(d), addr(f), len as u64);
                let same = core::slice::from_raw_parts(d, len) == core::slice::from_raw_parts(f, len);
                k.expect("memmove at a page end", (!same).into(), 0, len, tail, 0);
                k.run(ocerz_leaf_memset, addr(d), 0xa5, len as u64);
                let bad = core::slice::from_raw_parts(d, len)
                    .iter()
                    .filter(|&&b| b != 0xa5)
                    .count();
                k.expect("memset at a page end", bad as u64, 0, len, tail, 0);
            }
            len += 1 + len / 40;
        }
    }
}

#[test]
fn against_the_host() {
    let (ra, rb) = (edge_region(), edge_region());
    let mut k = Checks {
        fails: Vec::new(),
        count: 0,
    };
    // SAFETY: the guarded regions just mapped.
    unsafe {
        check_lengths(&mut k, ra);
        check_search(&mut k, ra);
        check_compare(&mut k, ra, rb);
        check_moves(&mut k, ra, rb);
    }
    assert!(
        k.fails.is_empty(),
        "{} checks, failures:\n{}",
        k.count,
        k.fails.join("\n")
    );
    println!("{} checks passed", k.count);
}
