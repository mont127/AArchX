//! Shared mappings across the guest 4K / host 16K page-size boundary.
//!
//! A read-only MAP_SHARED view that is not 16 KB-aligned maps the whole host page from the file, so the reader sees
//! another process's writes - which is what Steam's UI ring buffer needs.  The price is the 4 KB siblings of that host
//! page: a later mapping into one of them is refused, never silently turned into a private slot, because a private 4K
//! sibling cannot coexist with a physical 16K shared backing and failing the MAP_FIXED is what preserves the requested
//! shared semantics.

mod common;

use libc::{MAP_ANON, MAP_FIXED, MAP_PRIVATE, MAP_SHARED, PROT_NONE, PROT_READ, PROT_WRITE};
use ocerz::cpu::{CF, R8, R9, R10, RAX, RDI, RDX, RSI};
use ocerz::interp::STEP_OK;
use ocerz::mem::{
    GUEST_PAGE_SIZE as GP, HOST_PAGE_SIZE as HP, ld, map_fixed, map_shared_file, ocerz_addr_committed, ocerz_addr_prot,
    ocerz_map_anywhere, ocerz_st, unmap,
};
use ocerz::types::OK;
use ocerz::vm::Vm;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};

const RW: i32 = PROT_READ | PROT_WRITE;

/// An unlinked temporary file.
fn temp_file(tag: &str) -> OwnedFd {
    let mut path = format!("/tmp/ocerz-{tag}-XXXXXX\0").into_bytes();
    // SAFETY: a writable template.
    unsafe {
        let fd = libc::mkstemp(path.as_mut_ptr().cast());
        assert!(fd >= 0, "mkstemp");
        libc::unlink(path.as_ptr().cast());
        OwnedFd::from_raw_fd(fd)
    }
}

fn pwrite(fd: i32, data: &[u8], at: u64) {
    // SAFETY: a live buffer.
    let n = unsafe { libc::pwrite(fd, data.as_ptr().cast(), data.len(), at as i64) };
    assert_eq!(n, data.len() as isize, "pwrite");
}

fn pread64(fd: i32, at: u64) -> u64 {
    let mut v = 0u64;
    // SAFETY: 8 writable bytes.
    let n = unsafe { libc::pread(fd, (&raw mut v).cast(), 8, at as i64) };
    assert_eq!(n, 8, "pread");
    v
}

/// The BSD mmap syscall (197) of a guest thread: (carry, rax).
fn mmap(vm: &mut Vm, addr: u64, len: u64, prot: i32, flags: i32, fd: i32) -> (bool, u64) {
    let cpu = &mut vm.cpu;
    let args = [
        (RAX, (2 << 24) | 197),
        (RDI, addr),
        (RSI, len),
        (RDX, prot as u64),
        (R10, flags as u64),
        (R8, i64::from(fd) as u64),
        (R9, 0),
    ];
    for (r, v) in args {
        cpu.gpr[r as usize] = v;
    }
    cpu.rflags &= !CF;
    let cpu = &raw mut vm.cpu;
    // SAFETY: an initialized VM and its cpu.
    assert_eq!(
        // SAFETY: as the function asks: null where it is allowed, and otherwise live test data.
        unsafe { ocerz::syscall::ocerz_handle_syscall(vm, cpu) },
        STEP_OK as i32,
        "mmap step"
    );
    (vm.cpu.rflags & CF != 0, vm.cpu.gpr[RAX as usize])
}

fn anywhere(len: u64) -> u64 {
    let a = ocerz_map_anywhere(len, RW);
    assert!(a != 0 && a & (HP - 1) == 0, "map_anywhere gave {a:#x}");
    a
}

fn shared(at: u64, len: u64, fd: i32, off: u64) {
    assert_eq!(map_shared_file(at, len, RW, fd, off), OK, "map_shared_file");
}

fn drop_map(at: u64, len: u64) {
    assert_eq!(unmap(at, len), OK, "unmap {at:#x}");
}

fn writable_4k_coherence(fd: i32) {
    let (first, alias) = (anywhere(GP), anywhere(GP));
    shared(first, GP, fd, 0);
    shared(alias, GP, fd, 0);
    ocerz_st(first + 8, 8, 0x1122_3344_5566_7788);
    assert_eq!(ld(alias + 8, 8), 0x1122_3344_5566_7788);
    assert_eq!(pread64(fd, 8), 0x1122_3344_5566_7788);
    let value = 0x8877_6655_4433_2211u64;
    pwrite(fd, &value.to_le_bytes(), 16);
    assert_eq!(ld(first + 16, 8), value);
    assert_eq!(ld(alias + 16, 8), value);
    drop_map(first, GP);
    ocerz_st(alias + 24, 8, 0xfeed_face_cafe_beef);
    assert_eq!(pread64(fd, 24), 0xfeed_face_cafe_beef);
    drop_map(alias, GP);
}

fn partial_unmap_keeps_shared_survivors(fd: i32) {
    let (first, alias) = (anywhere(HP), anywhere(HP));
    shared(first, HP, fd, HP);
    shared(alias, HP, fd, HP);
    drop_map(first + GP, GP);
    assert_eq!(ocerz_addr_committed(first), 1);
    assert_eq!(ocerz_addr_committed(first + GP), 0);
    assert_eq!(ocerz_addr_committed(first + 2 * GP), 1);
    ocerz_st(first + 2 * GP + 32, 8, 0x1234_abcd_dcba_4321);
    assert_eq!(ld(alias + 2 * GP + 32, 8), 0x1234_abcd_dcba_4321);
    drop_map(first, HP);
    ocerz_st(alias + 40, 8, 0xa5a5_5a5a_f0f0_0f0f);
    assert_eq!(pread64(fd, HP + 40), 0xa5a5_5a5a_f0f0_0f0f);
    drop_map(alias, HP);
}

fn private_replaces_only_shared_slice(vm: &mut Vm, fd: i32) {
    let (first, alias) = (anywhere(GP), anywhere(GP));
    shared(first, GP, fd, 0);
    shared(alias, GP, fd, 0);
    let shared_value = 0x1020_3040_5060_7080;
    ocerz_st(first + 32, 8, shared_value);
    assert_eq!(ld(alias + 32, 8), shared_value);

    assert_eq!(
        mmap(vm, first, GP, RW, MAP_FIXED | MAP_PRIVATE | MAP_ANON, -1),
        (false, first)
    );
    assert_eq!(ld(first + 32, 8), 0);
    assert_eq!(ld(alias + 32, 8), shared_value);

    let private_value = 0xfedc_ba98_7654_3210;
    ocerz_st(first + 32, 8, private_value);
    assert_eq!(ld(alias + 32, 8), shared_value);
    assert_eq!(pread64(fd, 32), shared_value);

    let alias_value = 0x8877_6655_4433_2211;
    ocerz_st(alias + 32, 8, alias_value);
    assert_eq!(ld(first + 32, 8), private_value);
    assert_eq!(pread64(fd, 32), alias_value);
    drop_map(first, GP);
    drop_map(alias, GP);
}

fn readonly_copy_and_writable_rejection(vm: &mut Vm, fd: i32, base: u64) {
    assert_eq!(map_fixed(base, HP, RW), OK);
    ocerz_st(base, 8, 0x1111_1111_2222_2222);
    ocerz_st(base + 2 * GP, 8, 0x3333_3333_4444_4444);
    let target = base + GP;
    assert_eq!(
        mmap(vm, target, GP, PROT_READ, MAP_FIXED | MAP_SHARED, fd),
        (false, target)
    );
    assert_eq!(ld(target, 1), 0x10);
    assert_eq!(ld(target + GP - 1, 1), 0x10);
    let survivors = || {
        assert_eq!(ld(base, 8), 0x1111_1111_2222_2222);
        assert_eq!(ld(base + 2 * GP, 8), 0x3333_3333_4444_4444);
    };
    survivors();
    assert!(
        mmap(vm, target, GP, RW, MAP_FIXED | MAP_SHARED, fd).0,
        "writable view must be refused"
    );
    survivors();
}

fn readonly_subpage_shared_refuses_sibling(vm: &mut Vm, fd: i32, base: u64) {
    let before = 0x0bad_f00d_c001_d00du64;
    pwrite(fd, &before.to_le_bytes(), 64);
    assert_eq!(map_fixed(base, HP, PROT_NONE), OK);
    assert!(!mmap(vm, base, GP, PROT_READ, MAP_FIXED | MAP_SHARED, fd).0);
    assert_eq!(ld(base + 64, 8), before);
    let after = 0x1234_5678_9abc_def0u64;
    pwrite(fd, &after.to_le_bytes(), 64);
    assert_eq!(ld(base + 64, 8), after);
    assert!(mmap(vm, base + GP, GP, RW, MAP_FIXED | MAP_PRIVATE | MAP_ANON, -1).0);
    assert_eq!(ld(base + 64, 8), after);
}

fn shared_anon_stays_shared(vm: &mut Vm, base: u64) {
    assert_eq!(map_fixed(base, HP, PROT_NONE), OK);
    assert_eq!(
        mmap(vm, base, GP, RW, MAP_FIXED | MAP_SHARED | MAP_ANON, -1),
        (false, base)
    );
    // SAFETY: the child only stores to the shared page and exits.
    unsafe {
        let child = libc::fork();
        assert!(child >= 0, "fork");
        if child == 0 {
            ocerz_st(base, 8, 0x55aa_55aa_1122_3344);
            libc::_exit(0);
        }
        let mut status = 0;
        assert_eq!(libc::waitpid(child, &mut status, 0), child);
        assert!(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0);
    }
    assert_eq!(ld(base, 8), 0x55aa_55aa_1122_3344);
    assert!(mmap(vm, base + GP, GP, RW, MAP_FIXED | MAP_PRIVATE | MAP_ANON, -1).0);
    assert_eq!(ld(base, 8), 0x55aa_55aa_1122_3344);
}

fn wine_kuser_padded_mapping(vm: &mut Vm) {
    let kuser = 0x7ffe_0000u64;
    let dispatcher = kuser + GP;
    let (initial, updated) = (0x1122_3344_5566_7788u64, 0x8877_6655_4433_2211u64);
    let file = temp_file("kuser-map");
    let fd = file.as_raw_fd();
    // SAFETY: an open descriptor.
    assert_eq!(unsafe { libc::ftruncate(fd, GP as i64) }, 0);
    pwrite(fd, &initial.to_le_bytes(), 64);

    assert_eq!(
        mmap(vm, kuser, GP, PROT_READ, MAP_FIXED | MAP_SHARED, fd),
        (false, kuser)
    );
    assert_eq!(ocerz_addr_prot(kuser), PROT_READ);
    assert_eq!(ld(kuser + 64, 8), initial);
    // SAFETY: a stat record, valid zeroed, of an open descriptor.
    unsafe {
        let mut st: libc::stat = core::mem::zeroed();
        assert_eq!(libc::fstat(fd, &mut st), 0);
        assert_eq!(st.st_size as u64, HP);
    }
    pwrite(fd, &updated.to_le_bytes(), 64);
    assert_eq!(ld(kuser + 64, 8), updated);

    assert_eq!(
        mmap(vm, dispatcher, GP, RW, MAP_FIXED | MAP_PRIVATE | MAP_ANON, -1),
        (false, dispatcher)
    );
    assert_eq!(ocerz_addr_prot(kuser), PROT_READ);
    assert_eq!(ocerz_addr_prot(dispatcher), RW);
    assert_eq!(ld(kuser + 64, 8), updated);
    ocerz_st(dispatcher, 8, 0xcafe_f00d_0bad_c0de);
    assert_eq!(pread64(fd, GP), 0xcafe_f00d_0bad_c0de);
    assert_eq!(ld(kuser + 64, 8), updated);
}

#[test]
fn guest_and_host_pages() {
    let _serial = common::serial();
    let lo = 0x1_0000_0000u64;
    assert_eq!(ocerz::mem::mem_init(lo, lo + 64 * 1024 * 1024), OK);
    assert_eq!(ocerz::mem::ocerz_mem_init_low_shadow(), OK);
    let mut vm = common::new_vm();
    let file = temp_file("shared-map");
    let fd = file.as_raw_fd();
    // SAFETY: an open descriptor.
    assert_eq!(unsafe { libc::ftruncate(fd, 4 * HP as i64) }, 0);
    for i in 0..16u8 {
        pwrite(fd, &[0x10 + i; 0x1000], u64::from(i) * GP);
    }

    writable_4k_coherence(fd);
    partial_unmap_keeps_shared_survivors(fd);
    private_replaces_only_shared_slice(&mut vm, fd);
    readonly_copy_and_writable_rejection(&mut vm, fd, lo + 0x10000);
    readonly_subpage_shared_refuses_sibling(&mut vm, fd, lo + 0x20000);
    shared_anon_stays_shared(&mut vm, lo + 0x30000);
    wine_kuser_padded_mapping(&mut vm);
}
