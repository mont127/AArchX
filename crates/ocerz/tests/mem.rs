//! Guest arena allocation and reuse tests.
//!
//! One case is load-bearing rather than routine: activating a sibling slot must NOT zero-fill it.  The slot is physically
//! the shared file every process of the prefix maps, and Wine's syscall-dispatcher pointer lives there, so zeroing it for
//! one process's fresh mapping made every other process call NULL on its next syscall (2026-09-06).  The file keeps what
//! it had.

mod common;

use core::sync::atomic::{AtomicBool, Ordering::*};
use libc::{PROT_NONE, PROT_READ, PROT_WRITE};
use ocerz::mem::{
    GUEST_PAGE_SIZE as GP, HOST_PAGE_SIZE as HP, commit_fault_page, g2h, guest_vm_region, host_in_guest_reservation,
    host_in_guest_space, host_region_prot, ld, map_anywhere_aligned, map_claim_fixed, map_donate, map_fixed,
    map_shared_file_padded, ocerz_addr_committed, ocerz_addr_prot, ocerz_map_anywhere, ocerz_st, protect, unmap,
};
use ocerz::types::{ENOMEM, EUNSUP, OK};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::sync::Mutex;

const RW: i32 = PROT_READ | PROT_WRITE;
const WORKERS: usize = 8;
const ITERS: u32 = 200;

fn host_prot(at: u64) -> u32 {
    // SAFETY: null out-parameters.
    unsafe { host_region_prot(at, core::ptr::null_mut(), core::ptr::null_mut()) }
}

fn region(from: u64) -> (i32, u64, u64, u32) {
    let (mut addr, mut size, mut prot, mut max) = (from, 0, 0, 0);
    // SAFETY: four writable locals.
    let r = unsafe { guest_vm_region(&mut addr, &mut size, &mut prot, &mut max) };
    (r, addr, size, prot)
}

fn pwrite(fd: i32, v: u64, at: u64) {
    // SAFETY: 8 readable bytes.
    assert_eq!(
        // SAFETY: live descriptors, buffers and variables.
        unsafe { libc::pwrite(fd, (&raw const v).cast(), 8, at as i64) },
        8,
        "pwrite"
    );
}

fn pread(fd: i32, at: u64) -> u64 {
    let mut v = u64::MAX;
    // SAFETY: 8 writable bytes.
    assert_eq!(
        // SAFETY: live descriptors, buffers and variables.
        unsafe { libc::pread(fd, (&raw mut v).cast(), 8, at as i64) },
        8,
        "pread"
    );
    v
}

fn padded_shared_activation(base: u64) {
    let mut path = *b"/tmp/ocerz-padded-map-XXXXXX\0";
    // SAFETY: a writable template, then its path.
    let (file, ro) = unsafe {
        let fd = libc::mkstemp(path.as_mut_ptr().cast());
        assert!(fd >= 0, "mkstemp");
        assert_eq!(libc::ftruncate(fd, GP as i64), 0);
        let ro = libc::open(path.as_ptr().cast(), libc::O_RDONLY);
        assert!(ro >= 0, "open");
        libc::unlink(path.as_ptr().cast());
        (OwnedFd::from_raw_fd(fd), OwnedFd::from_raw_fd(ro))
    };
    let fd = file.as_raw_fd();
    let (clock_a, clock_b) = (0x1111_2222_3333_4444u64, 0x5555_6666_7777_8888u64);
    let (dirty, dispatch) = (0xa5a5_a5a5_dead_beefu64, 0xfedc_ba98_7654_3210u64);
    pwrite(fd, clock_a, 64);
    assert_eq!(map_fixed(base, HP, PROT_NONE), OK);
    assert_eq!(map_shared_file_padded(base, GP, PROT_READ, fd, 0), OK);
    // SAFETY: a stat record, valid zeroed.
    unsafe {
        let mut st: libc::stat = core::mem::zeroed();
        assert_eq!(libc::fstat(fd, &mut st), 0);
        assert!(st.st_size as u64 >= HP);
    }
    assert_eq!(ocerz_addr_prot(base), PROT_READ);
    assert_eq!(ld(base + 64, 8), clock_a);
    pwrite(fd, clock_b, 64);
    assert_eq!(ld(base + 64, 8), clock_b);

    let sibling = base + GP;
    pwrite(fd, dirty, GP + 32);
    assert_eq!(map_fixed(sibling, GP, RW), OK);
    assert_eq!(ocerz_addr_prot(sibling), RW);
    assert_eq!(pread(fd, GP + 32), dirty);
    assert_eq!(ld(base + 64, 8), clock_b);

    ocerz_st(sibling + 32, 8, dispatch);
    assert_eq!(pread(fd, GP + 32), dispatch);
    assert_eq!(map_fixed(base, GP, RW), EUNSUP);
    assert_eq!(map_fixed(sibling, GP, RW), EUNSUP);
    assert_eq!(ld(base + 64, 8), clock_b);
    assert_eq!(ld(sibling + 32, 8), dispatch);

    assert_eq!(unmap(sibling, GP), OK);
    pwrite(fd, clock_a, 64);
    assert_eq!(ld(base + 64, 8), clock_a);
    assert_eq!(map_fixed(sibling, GP, RW), OK);
    assert_eq!(ld(sibling + 32, 8), dispatch);
    assert_eq!(ld(base + 64, 8), clock_a);
    assert_eq!(unmap(base, HP), OK);
    assert_eq!(host_prot(base) & 0xff, 0);

    let rejected = base + HP;
    assert_eq!(map_fixed(rejected, GP, RW), OK);
    ocerz_st(rejected, 8, clock_b);
    assert_eq!(
        map_shared_file_padded(rejected, GP, PROT_READ, ro.as_raw_fd(), 0),
        EUNSUP
    );
    assert_eq!(ld(rejected, 8), clock_b);
    assert_eq!(unmap(rejected, GP), OK);
}

/// MAP_FIXED over exactly one earlier mapping takes a one-pass path (Wine maps its 8 GB reserve twice), and a fresh
/// mapping may start inside a host page whose guest pages before it are free.  Both must leave what the general path
/// leaves: zeroed contents, the new protection, nothing of the old mapping, the neighbours intact.
fn whole_owner_replace(base: u64) {
    let g = GP;
    let (lo, len) = (base + g, 1023 * g);
    assert_eq!(map_fixed(lo, len, RW), OK);
    assert_eq!(ocerz_addr_prot(base), -1);
    assert_eq!(ocerz_addr_prot(lo), RW);
    for off in (0..len).step_by(16 * g as usize) {
        ocerz_st(lo + off, 8, 0x5000 + off);
    }
    assert_eq!(ld(lo + 32 * g, 8), 0x5000 + 32 * g);
    assert_eq!(protect(lo + 64 * g, 64 * g, PROT_READ), OK);

    assert_eq!(map_fixed(lo, len, PROT_NONE), OK);
    assert_eq!(ocerz_addr_prot(base), -1);
    assert_eq!(ocerz_addr_prot(lo), 0);
    assert_eq!(ocerz_addr_prot(lo + 64 * g), 0);
    assert_eq!(host_prot(lo) & 0xff, 0);
    assert_eq!(map_fixed(lo, len, RW), OK);
    assert!(
        (0..len).step_by(16 * g as usize).all(|off| ld(lo + off, 8) == 0),
        "not zeroed"
    );
    let (r, addr, size, _) = region(lo);
    assert_eq!((r, addr, size), (1, lo, len));

    // part of one mapping: the general path, the rest keeps its contents
    ocerz_st(lo + 127 * g, 8, 0x77);
    ocerz_st(lo + 128 * g, 8, 0x88);
    ocerz_st(lo + 192 * g, 8, 0x99);
    assert_eq!(map_fixed(lo + 128 * g, 64 * g, RW), OK);
    assert_eq!(ld(lo + 127 * g, 8), 0x77);
    assert_eq!(ld(lo + 128 * g, 8), 0);
    assert_eq!(ld(lo + 192 * g, 8), 0x99);

    // one mapping with neighbours in its first and last host pages: they keep their contents
    assert_eq!(map_fixed(base, g, RW), OK);
    assert_eq!(map_fixed(lo, len - g, RW), OK);
    ocerz_st(base, 8, 0xaa);
    ocerz_st(lo + len - g, 8, 0xbb);
    ocerz_st(lo, 8, 0xcc);
    assert_eq!(map_fixed(lo, len - g, PROT_READ), OK);
    assert_eq!(ld(base, 8), 0xaa);
    assert_eq!(ld(lo + len - g, 8), 0xbb);
    assert_eq!(ld(lo, 8), 0);
    assert_eq!(ocerz_addr_prot(lo), PROT_READ);
    assert_eq!(ocerz_addr_prot(base), RW);
    assert_eq!(unmap(base, len + g), OK);
    assert_eq!(ocerz_addr_prot(lo), -1);
    assert_eq!(ocerz_addr_committed(lo), 0);
    assert_eq!(host_prot(lo) & 0xff, 0);

    // the old mapping's guard pages go with it
    let any = ocerz_map_anywhere(256 * g, RW);
    assert_ne!(any, 0);
    assert_eq!(map_claim_fixed(any + 256 * g, g, RW), ENOMEM);
    ocerz_st(any, 8, 0xdd);
    assert_eq!(map_fixed(any, 256 * g, RW), OK);
    assert_eq!(ld(any, 8), 0);
    assert_eq!(map_claim_fixed(any + 256 * g, g, RW), OK);
    assert_eq!(unmap(any, 257 * g), OK);
}

/// A thread keeps writing one slot while its sibling is remapped 10000 times, in a child that reports by its status.
fn sibling_protection(page: u64) {
    // SAFETY: the child maps, runs one thread and exits.
    unsafe {
        let child = libc::fork();
        assert!(child >= 0, "fork");
        if child == 0 {
            if map_fixed(page, HP, RW) != OK {
                libc::_exit(2);
            }
            static STOP: AtomicBool = AtomicBool::new(false);
            let writer = std::thread::spawn(move || {
                let mut value = 0;
                while !STOP.load(Acquire) {
                    value += 1;
                    ocerz_st(page, 8, value);
                }
            });
            for _ in 0..10000 {
                if map_fixed(page + GP, GP, PROT_NONE) != OK {
                    libc::_exit(4);
                }
            }
            STOP.store(true, Release);
            libc::_exit(if writer.join().is_ok() { 0 } else { 5 });
        }
        let mut status = 0;
        assert_eq!(libc::waitpid(child, &mut status, 0), child);
        assert!(
            libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0,
            "sibling writer child: {status:#x}"
        );
    }
}

fn allocation_workers() {
    static ACTIVE: Mutex<[u64; WORKERS]> = Mutex::new([0; WORKERS]);
    let workers: Vec<_> = (0..WORKERS)
        .map(|index| {
            std::thread::spawn(move || {
                for iteration in 0..ITERS {
                    let addr = ocerz_map_anywhere(GP, RW);
                    assert_ne!(addr, 0);
                    {
                        let mut active = ACTIVE.lock().unwrap();
                        assert!(!active.contains(&addr), "{addr:#x} handed to two threads");
                        active[index] = addr;
                    }
                    let value = (index as u64) << 32 | u64::from(iteration);
                    ocerz_st(addr, 8, value);
                    assert_eq!(ld(addr, 8), value);
                    std::thread::yield_now();
                    ACTIVE.lock().unwrap()[index] = 0;
                    assert_eq!(unmap(addr, GP), OK);
                }
            })
        })
        .collect();
    for w in workers {
        w.join().unwrap();
    }
}

#[test]
fn arena() {
    let _serial = common::serial();
    let lo = 0x1_0000_0000u64;
    let chunk = 10 * 1024 * 1024u64;
    assert_eq!(ocerz::mem::mem_init(lo, lo + 32 * 1024 * 1024), OK);
    let host_lo = g2h(lo).cast::<u8>().cast_const();
    // SAFETY: address classification only.
    unsafe {
        assert_ne!(host_in_guest_space(host_lo.cast()), 0);
        assert_eq!(host_in_guest_reservation(host_lo.wrapping_sub(GP as usize).cast()), 0);
    }

    let first = ocerz_map_anywhere(chunk, RW);
    let second = ocerz_map_anywhere(chunk, RW);
    assert!(first != 0 && second != 0);
    assert!(second > first + chunk);
    assert_eq!(ocerz_map_anywhere(chunk, RW), 0);

    ocerz_st(first, 8, 0x1234_5678_9abc_def0);
    for off in (0..chunk).step_by(GP as usize) {
        assert_eq!(unmap(first + off, GP), OK);
        if off == 0 {
            assert_eq!(ocerz_addr_committed(first), 0);
            assert_eq!(ocerz_addr_committed(first + GP), 1);
        }
    }

    let reused = ocerz_map_anywhere(chunk, RW);
    assert_eq!(reused, first);
    assert_eq!(ld(reused, 8), 0);

    assert_eq!(unmap(reused, chunk), OK);
    let aligned = map_anywhere_aligned(2 << 20, RW, 1 << 20);
    assert!(aligned != 0 && aligned & ((1 << 20) - 1) == 0, "aligned {aligned:#x}");
    assert_eq!(unmap(second, chunk), OK);
    assert_eq!(unmap(aligned, 2 << 20), OK);

    let fixed = lo + 0x10000;
    assert_eq!(map_fixed(fixed, HP, RW), OK);
    assert_eq!(ocerz_addr_prot(fixed), RW);
    for off in (0..HP).step_by(GP as usize) {
        ocerz_st(fixed + off, 8, 0x100 + off);
    }
    assert_eq!(unmap(fixed + GP, GP), OK);
    assert_eq!(ocerz_addr_committed(fixed), 1);
    assert_eq!(ocerz_addr_committed(fixed + GP), 0);
    assert_eq!(ocerz_addr_committed(fixed + 2 * GP), 1);
    assert_eq!(ld(fixed, 8), 0x100);
    assert_eq!(ld(fixed + 2 * GP, 8), 0x100 + 2 * GP);

    let (r, addr, size, prot) = region(fixed + GP);
    assert_eq!((r, addr, size), (1, fixed + 2 * GP, 2 * GP));
    assert_eq!(prot & RW as u32, RW as u32);

    assert_eq!(map_fixed(fixed + GP, GP, RW), OK);
    assert_eq!(ld(fixed + GP, 8), 0);
    assert_eq!(ld(fixed, 8), 0x100);
    assert_eq!(ld(fixed + 2 * GP, 8), 0x100 + 2 * GP);

    assert_eq!(protect(fixed, GP, PROT_READ), OK);
    assert_eq!(ocerz_addr_prot(fixed), PROT_READ);
    assert_ne!(host_prot(fixed) & PROT_WRITE as u32, 0);
    assert_eq!(protect(fixed, GP, RW), OK);
    for off in (0..HP).step_by(GP as usize) {
        assert_eq!(unmap(fixed + off, GP), OK);
    }
    assert_eq!(host_prot(fixed) & 0xff, 0);
    assert_eq!(ocerz_addr_prot(fixed), -1);
    assert_eq!(commit_fault_page(fixed), 0);
    assert_eq!(host_prot(fixed) & 0xff, 0);

    sibling_protection(lo + 0x30000);
    padded_shared_activation(lo + 0x40000);

    let claim = lo + 9 * 1024 * 1024;
    assert_eq!(map_fixed(claim, HP, RW), OK);
    ocerz_st(claim + 2 * GP, 8, 0xfeed_face_cafe_beef);
    ocerz_st(claim + 3 * GP, 8, 0xdeca_fbad_0123_4567);
    assert_eq!(unmap(claim + 3 * GP, GP), OK);
    assert_eq!(map_claim_fixed(claim + 3 * GP, GP, RW), OK);
    assert_eq!(ld(claim + 3 * GP, 8), 0);
    assert_eq!(ld(claim + 2 * GP, 8), 0xfeed_face_cafe_beef);
    assert_eq!(unmap(claim, HP), OK);

    let guarded = ocerz_map_anywhere(GP, RW);
    assert_ne!(guarded, 0);
    assert_eq!(map_claim_fixed(guarded, GP, RW), ENOMEM);
    assert_eq!(map_claim_fixed(guarded + GP, GP, RW), ENOMEM);
    assert_eq!(commit_fault_page(guarded + GP), 0);
    assert_eq!(unmap(guarded + GP, GP), OK);
    assert_eq!(map_claim_fixed(guarded + GP, GP, RW), ENOMEM);
    assert_eq!(unmap(guarded, GP), OK);
    assert_eq!(map_claim_fixed(guarded, GP, RW), OK);
    assert_eq!(map_claim_fixed(guarded, GP, RW), ENOMEM);
    assert_eq!(unmap(guarded, GP), OK);

    let donated = map_donate(HP);
    assert_ne!(donated, 0);
    assert_eq!(ocerz_addr_committed(donated), 1);
    assert_eq!(map_claim_fixed(donated, HP, RW), ENOMEM);
    assert_eq!(unmap(donated, HP), OK);
    assert_eq!(map_claim_fixed(donated, HP, RW), OK);
    assert_eq!(unmap(donated, HP), OK);

    whole_owner_replace(lo + 24 * 1024 * 1024);

    assert_eq!(ocerz_map_anywhere(0, RW), 0);
    assert_eq!(ocerz_map_anywhere(u64::MAX, RW), 0);
    assert_eq!(map_anywhere_aligned(GP, RW, 0x18000), 0);

    allocation_workers();
}
