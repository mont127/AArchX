//! Unit tests for the guest syscall boundary.
//!
//! Two behaviours here are deliberate and easy to "fix" wrongly.  A machdep call hands the base back in rax, not a
//! selector (probed under Rosetta 2026-09-04).  And an unknown syscall fails the call rather than killing the thread:
//! aborting left Wine deadlocked when the thread died holding the loader lock.  OCERZ_STRICT_SYSCALL restores the abort.
//! An alternate signal stack smaller than MINSIGSTKSZ is refused with ENOMEM, as natively.
//!
//! posix_spawn and execve start the new program under ocerz, and ocerz here is this test binary, so the child they start
//! is this binary again, which knows it is one by the vector the parent put in its environment, or by the last argument
//! of the one child given no environment.  It compares the argument vector it was handed with the one it was told to
//! expect.  That pins the vector both calls build: -path and the image, then a -- so an argv[0] starting with a dash is
//! not taken for an option, then the guest's own argv.  A script starts as its #! line's interpreter on both paths.
//! sigreturn with a null context and UC_SET_ALT_STACK or UC_RESET_ALT_STACK is how an x86 longjmp tells the kernel the
//! thread left its alternate stack.
//!
//! The spawn tests set OCERZ_NO_NATIVE_CHILDREN: this binary has no x86_64 slice, and a real guest spawning such a
//! binary gets it run natively.  The mach_vm_remap test reads the untranslated address through mach_vm_read_overwrite,
//! because whatever the host has there is outside the test's control.
//!
//! `harness = false`: it forks, execs itself and takes arguments.

mod common;

use ocerz::cpu::{CF, R8, R9, R10, RAX, RDI, RDX, RSI, RSP};
use ocerz::interp::{STEP_EXIT, STEP_FATAL, STEP_OK};
use ocerz::mem::{
    ARENA_HI, ARENA_LO, LOW_BASE, LOW_LIMIT, addr_readable, g2h, ld, low_fill_host_holes, map_fixed,
    ocerz_addr_committed, ocerz_addr_prot, ocerz_map_anywhere, ocerz_st, protect, unmap,
};
use ocerz::syscall::{ocerz_handle_syscall, ocerz_signal_deliver};
use ocerz::types::{ENOMEM, OK};
use ocerz::vm::Vm;
use std::sync::atomic::{
    AtomicBool, AtomicPtr, AtomicU64,
    Ordering::{Acquire, Relaxed, Release},
};

static VM: AtomicPtr<Vm> = AtomicPtr::new(core::ptr::null_mut());
static SCRATCH: AtomicU64 = AtomicU64::new(0);

const RW: i32 = libc::PROT_READ | libc::PROT_WRITE;

mod mach {
    pub const SEND_MSG: u64 = 1;
    pub const RCV_MSG: u64 = 2;
    pub const MOVE_SEND_ONCE: u32 = 18;
    pub const COPY_SEND: u32 = 19;
    pub const MAKE_SEND: u32 = 20;
    pub const MAKE_SEND_ONCE: u32 = 21;
    pub const COMPLEX: u32 = 0x8000_0000;
    pub const RIGHT_RECEIVE: u32 = 1;
    pub const VM_FLAGS_FIXED: i32 = 0;
    pub const VM_FLAGS_ANYWHERE: i32 = 1;
    pub const PORT_DESCRIPTOR: u64 = 0;
    pub const OOL_DESCRIPTOR: u64 = 1;
    pub const VIRTUAL_COPY: u8 = 1;
    pub const REGION_BASIC_INFO_64: i32 = 9;
    pub const REGION_BASIC_INFO_COUNT_64: u32 = 9;
    pub const REGION_SUBMAP_INFO_COUNT_64: u64 = 19;
    pub const THREAD_IDENTIFIER_INFO: u64 = 4;
    pub const TASK_VM_INFO: u32 = 22;

    pub const fn bits(remote: u32, local: u32) -> u32 {
        remote | local << 8
    }

    #[repr(C)]
    #[derive(Default)]
    pub struct Header {
        pub bits: u32,
        pub size: u32,
        pub remote_port: u32,
        pub local_port: u32,
        pub voucher_port: u32,
        pub id: i32,
    }

    #[repr(C, packed(4))]
    pub struct OolDescriptor {
        pub address: u64,
        pub deallocate: u8,
        pub copy: u8,
        pub pad: u8,
        pub kind: u8,
        pub size: u32,
    }

    /// `mach_timespec_t`.
    #[repr(C)]
    pub struct Wait {
        pub sec: u32,
        pub nsec: i32,
    }

    unsafe extern "C" {
        pub static mach_task_self_: u32;
        pub static NDR_record: [u8; 8];
        pub fn mach_msg(msg: *mut Header, opt: u32, send: u32, rcv: u32, port: u32, timeout: u32, notify: u32) -> i32;
        pub fn mach_port_allocate(task: u32, right: u32, name: *mut u32) -> i32;
        pub fn mach_port_insert_right(task: u32, name: u32, poly: u32, disp: u32) -> i32;
        pub fn mach_port_destruct(task: u32, name: u32, srdelta: i32, guard: u64) -> i32;
        pub fn mach_port_deallocate(task: u32, name: u32) -> i32;
        pub fn mig_get_reply_port() -> u32;
        pub fn mig_put_reply_port(port: u32);
        pub fn mach_thread_self() -> u32;
        pub fn mach_vm_allocate(task: u32, address: *mut u64, size: u64, flags: i32) -> i32;
        pub fn mach_vm_deallocate(task: u32, address: u64, size: u64) -> i32;
        pub fn mach_vm_read_overwrite(task: u32, address: u64, size: u64, data: u64, out: *mut u64) -> i32;
        pub fn mach_vm_region(
            task: u32,
            address: *mut u64,
            size: *mut u64,
            flavor: i32,
            info: *mut i32,
            count: *mut u32,
            object: *mut u32,
        ) -> i32;
        pub fn task_info(task: u32, flavor: u32, info: *mut u64, count: *mut u32) -> i32;
        pub fn semaphore_create(task: u32, sem: *mut u32, policy: i32, value: i32) -> i32;
        pub fn semaphore_destroy(task: u32, sem: u32) -> i32;
        pub fn semaphore_timedwait(sem: u32, wait: Wait) -> i32;
        pub fn _NSGetExecutablePath(buf: *mut u8, size: *mut u32) -> i32;
    }
}

fn task() -> u32 {
    // SAFETY: set before main.
    unsafe { mach::mach_task_self_ }
}

fn vm() -> *mut Vm {
    VM.load(Relaxed)
}

fn cpu() -> &'static mut ocerz::cpu::Cpu {
    // SAFETY: the leaked VM; the main thread drives it.
    unsafe { &mut (*vm()).cpu }
}

fn scratch() -> u64 {
    SCRATCH.load(Relaxed)
}

fn reg(r: u32) -> u64 {
    cpu().gpr[r as usize]
}

fn set_reg(r: u32, v: u64) {
    cpu().gpr[r as usize] = v;
}

fn rax() -> u64 {
    reg(RAX)
}

/// Rax and up to six arguments, CF clear.
fn set_args(num: u64, a: &[u64]) {
    let mut v = [0u64; 6];
    v[..a.len()].copy_from_slice(a);
    set_reg(RAX, num);
    for (r, x) in [RDI, RSI, RDX, R10, R8, R9].into_iter().zip(v) {
        set_reg(r, x);
    }
    cpu().rflags &= !CF;
}

fn syscall() -> i32 {
    // SAFETY: the harness VM and its CPU.
    unsafe { ocerz_handle_syscall(vm(), cpu()) }
}

fn call(num: u64, a: &[u64]) -> i32 {
    set_args(num, a);
    syscall()
}

const OK_STEP: i32 = STEP_OK as i32;

/// The syscall steps with CF clear.
fn ok(num: u64, a: &[u64]) {
    let r = call(num, a);
    check!(
        r == OK_STEP && !cf(),
        "syscall {num:#x}: step {r}, CF {}, rax {:#x}",
        cf(),
        rax()
    );
}

fn bsd(n: u64) -> u64 {
    2 << 24 | n
}

fn mach_trap(n: u64) -> u64 {
    1 << 24 | n
}

fn machdep(n: u64) -> u64 {
    3 << 24 | n
}

fn cf() -> bool {
    cpu().rflags & CF != 0
}

fn in_arena(a: u64) -> bool {
    a >= ARENA_LO.load(Relaxed) && a < ARENA_HI.load(Relaxed)
}

fn put(at: u64, bytes: &[u8]) {
    common::put_guest(at, bytes);
}

fn fill(at: u64, byte: u8, len: usize) {
    // SAFETY: mapped guest memory.
    unsafe { core::ptr::write_bytes(g2h(at).cast::<u8>(), byte, len) };
}

fn guest_bytes(at: u64, len: usize) -> Vec<u8> {
    // SAFETY: mapped guest memory.
    unsafe { core::slice::from_raw_parts(g2h(at).cast::<u8>(), len) }.to_vec()
}

fn host(at: u64) -> u64 {
    g2h(at) as u64
}

fn errno() -> i32 {
    std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
}

fn test_getpid() {
    ok(bsd(20), &[]);
    check!(rax() as u32 == std::process::id());
}

fn new_pipe() -> (u64, u64) {
    ok(bsd(42), &[]);
    (rax(), reg(RDX))
}

fn test_pipe_and_io() {
    let (rfd, wfd) = new_pipe();
    check!(rfd != wfd);
    check!(rfd as i64 >= 0 && wfd as i64 >= 0);
    let (gbuf, gread) = (scratch(), scratch() + 256);
    put(gbuf, b"ocerz!\0");
    ok(bsd(4), &[wfd, gbuf, 6]);
    check!(rax() == 6);
    fill(gread, 0, 32);
    ok(bsd(3), &[rfd, gread, 6]);
    check!(rax() == 6);
    check!(guest_bytes(gread, 6) == b"ocerz!");
    check!(call(bsd(6), &[rfd]) == OK_STEP);
    check!(call(bsd(6), &[wfd]) == OK_STEP);
}

fn test_open_fstat_close() {
    let gpath = scratch() + 512;
    put(gpath, b"/dev/null\0");
    ok(bsd(5), &[gpath]);
    let fd = rax();
    check!(fd as i64 >= 0);
    let gst = scratch() + 1024;
    fill(gst, 0xaa, 256);
    ok(bsd(339), &[fd, gst]);
    check!(rax() == 0);
    ok(bsd(6), &[fd]);
    check!(rax() == 0);
}

fn test_open_bad_path() {
    let gpath = scratch() + 1536;
    put(gpath, b"/ocerz/definitely/not/here/xyzzy\0");
    check!(call(bsd(5), &[gpath]) == OK_STEP);
    check!(cf());
    check!(rax() == 2);
}

const ANON_PRIVATE: u64 = (libc::MAP_ANON | libc::MAP_PRIVATE) as u64;
const ANON_FIXED: u64 = (libc::MAP_ANON | libc::MAP_PRIVATE | libc::MAP_FIXED) as u64;

fn mmap(addr: u64, len: u64, prot: i32, flags: u64) -> i32 {
    call(bsd(197), &[addr, len, prot as u64, flags, u64::MAX, 0])
}

fn test_mmap_anon() {
    let len = 0x10000;
    check!(mmap(0, len, RW, ANON_PRIVATE) == OK_STEP);
    check!(!cf());
    let at = rax();
    check!(in_arena(at));
    ocerz_st(at, 8, 0xdead_beef_cafe_f00d);
    ocerz_st(at + 800, 8, 0x0123_4567_89ab_cdef);
    check!(ld(at, 8) == 0xdead_beef_cafe_f00d);
    check!(ld(at + 800, 8) == 0x0123_4567_89ab_cdef);
    ok(bsd(73), &[at, len]);
    check!(rax() == 0);
}

fn test_mmap_shared_requires_ordered() {
    // SAFETY: the harness VM.
    let v = unsafe { &mut *vm() };
    v.jit_plain_mem.store(1, Relaxed);
    v.jit_ordered_required.store(0, Relaxed);
    check!(mmap(0, 0x4000, RW, (libc::MAP_ANON | libc::MAP_SHARED) as u64) == OK_STEP);
    check!(!cf());
    let at = rax();
    check!(in_arena(at));
    check!(v.jit_ordered_required.load(Relaxed) == 1);
    check!(v.jit_plain_mem.load(Relaxed) == 0);
    check!(call(bsd(73), &[at, 0x4000]) == OK_STEP);
}

fn test_mmap_fixed() {
    let len = 0x8000;
    let target = ocerz_map_anywhere(len, RW);
    check!(target != 0);
    check!(mmap(target, len, RW, ANON_FIXED) == OK_STEP);
    check!(!cf());
    check!(rax() == target);
    ocerz_st(target, 8, 0x4242_4242_4242_4242);
    check!(ld(target, 8) == 0x4242_4242_4242_4242);
    ok(bsd(74), &[target, len, libc::PROT_READ as u64]);
    check!(rax() == 0);
}

fn test_mmap_fixed_prot_none_reservation() {
    let target = 0x7ff6_0000;
    let (reserve, active, active_len) = (0x80000, target + 0x78000, 0x8000);
    let fault = target + 0x7a030;
    check!(mmap(target, reserve, libc::PROT_NONE, ANON_FIXED) == OK_STEP);
    check!(!cf());
    check!(rax() == target);
    check!(ocerz_addr_committed(target) == 1);
    check!(ocerz_addr_committed(active) == 1);
    ok(bsd(74), &[active, active_len, RW as u64]);
    check!(rax() == 0);
    ocerz_st(fault, 8, 0x7ffd_a030_cafe_f00d);
    check!(ld(fault, 8) == 0x7ffd_a030_cafe_f00d);
    ok(bsd(73), &[target, reserve]);
    check!(ocerz_addr_committed(active) == 0);
    check!(protect(active, active_len, RW) == ENOMEM);
}

fn ldt_pack(base: u64, limit: u32, access: u8, big: u64, gran: u64) -> u64 {
    u64::from(limit) & 0xffff
        | (base & 0xff_ffff) << 16
        | u64::from(access) << 40
        | (u64::from(limit >> 16) & 0xf) << 48
        | (big & 1) << 54
        | (gran & 1) << 55
        | ((base >> 24) & 0xff) << 56
}

fn test_i386_ldt() {
    let gbuf = scratch() + 4096;
    let cs32 = ldt_pack(0, 0xfffff, 0x9b, 1, 1);
    let fs32 = ldt_pack(0x7ffd_f000, 0xfff, 0x93, 1, 0);
    ocerz_st(gbuf, 8, cs32);
    ocerz_st(gbuf + 8, 8, fs32);
    let any = u64::from(u32::MAX);
    ok(machdep(5), &[any, gbuf, 2]);
    let idx = rax();
    check!(idx >= 1);
    ocerz_st(gbuf + 16, 8, 0);
    ocerz_st(gbuf + 24, 8, 0);
    ok(machdep(6), &[idx, gbuf + 16, 2]);
    check!(ld(gbuf + 16, 8) == cs32);
    check!(ld(gbuf + 24, 8) == fs32);
    check!(call(machdep(5), &[any, gbuf, any]) == OK_STEP);
    check!(cf());
}

fn test_mmap_fixed_outside() {
    let bad = ARENA_HI.load(Relaxed) + 0x10000;
    let mut occ = bad;
    // SAFETY: a writable address.
    let kr = unsafe { mach::mach_vm_allocate(task(), &mut occ, 0x4000, mach::VM_FLAGS_FIXED) };
    check!(mmap(bad, 0x4000, RW, ANON_FIXED) == OK_STEP);
    check!(cf());
    check!(rax() == 12);
    if kr == 0 {
        vm_free(occ, 0x4000);
    }
}

fn vm_free(at: u64, len: u64) -> i32 {
    // SAFETY: a region of this test's.
    unsafe { mach::mach_vm_deallocate(task(), at, len) }
}

fn test_madvise() {
    ok(bsd(75), &[scratch(), 0x1000, 0]);
    check!(rax() == 0);
}

fn test_gettimeofday() {
    let gtv = scratch() + 2048;
    fill(gtv, 0, 16);
    ok(bsd(116), &[gtv]);
    check!(ld(gtv, 8) as i64 > 1_500_000_000);
}

fn test_getentropy() {
    let gbuf = scratch() + 2304;
    fill(gbuf, 0, 32);
    ok(bsd(500), &[gbuf, 16]);
    check!(rax() == 0);
}

fn test_writev() {
    let (rfd, wfd) = new_pipe();
    let (p0, p1, iov) = (scratch() + 2560, scratch() + 2576, scratch() + 2624);
    put(p0, b"foo");
    put(p1, b"barbaz");
    for (i, w) in [p0, 3, p1, 6].into_iter().enumerate() {
        ocerz_st(iov + 8 * i as u64, 8, w);
    }
    ok(bsd(121), &[wfd, iov, 2]);
    check!(rax() == 9);
    let gread = scratch() + 2688;
    fill(gread, 0, 16);
    check!(call(bsd(3), &[rfd, gread, 9]) == OK_STEP);
    check!(rax() == 9);
    check!(guest_bytes(gread, 9) == b"foobarbaz");
    call(bsd(6), &[rfd]);
    call(bsd(6), &[wfd]);
}

fn test_machdep_gs_base() {
    let tls = 0x2222_3333_4444_5555;
    ok(machdep(3), &[tls]);
    check!(cpu().gs_base == tls);
    check!(rax() == tls);
}

fn test_machdep_unknown() {
    check!(call(machdep(7), &[]) == STEP_FATAL as i32);
}

fn test_mach_task_self() {
    check!(call(mach_trap(28), &[]) == OK_STEP);
    check!(rax() == u64::from(task()));
}

fn test_mach_thread_self() {
    check!(call(mach_trap(27), &[]) == OK_STEP);
    check!(rax() != 0);
}

fn test_mach_vm_allocate() {
    let out = scratch() + 2944;
    ocerz_st(out, 8, 0);
    check!(call(mach_trap(10), &[task().into(), out, 0x8000, 1]) == OK_STEP);
    check!(rax() == 0);
    let got = ld(out, 8);
    check!(in_arena(got));
    ocerz_st(got, 8, 0x9999_8888_7777_6666);
    check!(ld(got, 8) == 0x9999_8888_7777_6666);
    check!(call(mach_trap(12), &[task().into(), got, 0x8000]) == OK_STEP);
    check!(rax() == 0);
}

/// The stack arguments of a mach_msg2 trap, then the trap: 0 when it succeeded.
fn msg2(args: &[u64; 6], stack1: u64) -> bool {
    set_args(mach_trap(47), args);
    ocerz_st(reg(RSP) + 8, 8, stack1);
    ocerz_st(reg(RSP) + 16, 8, 0); // MACH_MSG_TIMEOUT_NONE
    let step = syscall();
    check!(step == OK_STEP);
    check!(rax() == 0, "mach_msg2 returned {:#x}", rax());
    step == OK_STEP && rax() == 0
}

/// (remote | reply, voucher | id, descriptors | receive name) from a header in guest memory.
fn header_words(gmsg: u64, id: u64, descriptors: u64, reply: u32) -> [u64; 3] {
    [
        ld(gmsg + 8, 4) | u64::from(reply) << 32,
        ld(gmsg + 16, 4) | id << 32,
        descriptors | u64::from(reply) << 32,
    ]
}

fn raw_msg2(gmsg: u64, send_size: u64, id: u64, descriptors: u64, reply: u32) -> bool {
    let [a, b, c] = header_words(gmsg, id, descriptors, reply);
    let options = mach::SEND_MSG | mach::RCV_MSG | 0x2_0000_0000; // MACH64_SEND_KOBJECT_CALL
    msg2(&[gmsg, options, ld(gmsg, 4) | send_size << 32, a, b, c], 0x400)
}

fn raw_msg2_vector(gmsg: u64, send_size: u64, id: u64, descriptors: u64, reply: u32) -> bool {
    let (gvec, gaux) = (scratch() + 0x9000, scratch() + 0x9400);
    fill(gvec, 0, 48);
    fill(gaux, 0, 0x80);
    ocerz_st(gvec, 8, gmsg);
    ocerz_st(gvec + 0x10, 4, send_size);
    ocerz_st(gvec + 0x14, 4, 0x400);
    ocerz_st(gvec + 0x18, 8, gaux);
    ocerz_st(gvec + 0x2c, 4, 0x80);
    let [a, b, c] = header_words(gmsg, id, descriptors, reply);
    // MACH64_MSG_VECTOR | MACH64_SEND_MQ_CALL
    let options = mach::SEND_MSG | mach::RCV_MSG | 0x1_0000_0000 | 0x4_0000_0000;
    msg2(&[gvec, options, ld(gmsg, 4) | 2 << 32, a, b, c], 2)
}

fn reply_port() -> u32 {
    // SAFETY: the thread's reply port.
    let p = unsafe { mach::mig_get_reply_port() };
    check!(p != 0);
    p
}

fn put_reply_port(p: u32) {
    // SAFETY: the port mig_get_reply_port gave.
    unsafe { mach::mig_put_reply_port(p) };
}

/// A receive right with a send right under the same name.
fn server_port() -> Option<u32> {
    let mut port = 0;
    // SAFETY: a writable name.
    let kr = unsafe { mach::mach_port_allocate(task(), mach::RIGHT_RECEIVE, &mut port) };
    check!(kr == 0);
    if kr != 0 {
        return None;
    }
    // SAFETY: the right just made.
    let kr = unsafe { mach::mach_port_insert_right(task(), port, port, mach::MAKE_SEND) };
    check!(kr == 0);
    if kr != 0 {
        destroy_port(port);
        return None;
    }
    Some(port)
}

fn destroy_port(port: u32) {
    // SAFETY: a port of this test's.
    unsafe { mach::mach_port_destruct(task(), port, -1, 0) };
}

/// Starts a thread that receives one request on `port` and answers with a reply of `len` bytes built by `build`.
fn serve(
    port: u32,
    len: usize,
    id: i32,
    complex: bool,
    build: impl FnOnce(&mut [u8]) + Send + 'static,
) -> std::thread::JoinHandle<i32> {
    std::thread::spawn(move || {
        let mut request = [0u64; 32];
        let req = request.as_mut_ptr().cast::<mach::Header>();
        // SAFETY: a 0x100-byte receive buffer.
        let mr = unsafe { mach::mach_msg(req, mach::RCV_MSG as u32, 0, 0x100, port, 0, 0) };
        if mr != 0 {
            return mr;
        }
        let mut reply = [0u64; 8];
        // SAFETY: the received header.
        let remote = unsafe { (*req).remote_port };
        let bytes = reply.as_mut_ptr().cast::<u8>();
        let complex_bit = if complex { mach::COMPLEX } else { 0 };
        let header = mach::Header {
            bits: complex_bit | mach::bits(mach::MOVE_SEND_ONCE, 0),
            size: len as u32,
            remote_port: remote,
            id,
            ..Default::default()
        };
        // SAFETY: `len` <= 64 bytes of the reply buffer.
        unsafe {
            bytes.cast::<mach::Header>().write(header);
            build(core::slice::from_raw_parts_mut(bytes, len));
            mach::mach_msg(bytes.cast(), mach::SEND_MSG as u32, len as u32, 0, 0, 0, 0)
        }
    })
}

fn set_bytes(reply: &mut [u8], at: usize, v: &[u8]) {
    reply[at..at + v.len()].copy_from_slice(v);
}

fn ndr() -> [u8; 8] {
    // SAFETY: a constant record of libsystem's.
    unsafe { mach::NDR_record }
}

/// A request header in guest memory asking `port`.
fn request(gmsg: u64, bits: u32, size: u64, port: u32, reply: u32, id: u64) {
    fill(gmsg, 0, 0x400);
    ocerz_st(gmsg, 4, bits.into());
    ocerz_st(gmsg + 4, 4, size);
    ocerz_st(gmsg + 8, 4, port.into());
    ocerz_st(gmsg + 12, 4, reply.into());
    ocerz_st(gmsg + 0x14, 4, id);
}

const ASK: u32 = mach::bits(mach::COPY_SEND, mach::MAKE_SEND_ONCE);

fn run_received_ool_case(size: u64, expect_copy: bool, id: u64) {
    let (first, last) = (0x0123_4567_89ab_cdef_u64, 0xfedc_ba98_7654_3210_u64);
    let mut payload = 0;
    // SAFETY: a writable address.
    let kr = unsafe { mach::mach_vm_allocate(task(), &mut payload, size, mach::VM_FLAGS_ANYWHERE) };
    check!(kr == 0);
    if kr != 0 {
        return;
    }
    if expect_copy {
        // SAFETY: the pages just allocated.
        unsafe {
            (payload as *mut u64).write(first);
            ((payload + size - 8) as *mut u64).write(last);
        }
    }
    let reply_id = id + 100;
    if let Some(port) = server_port() {
        let reply = reply_port();
        if reply != 0 {
            let server = serve(port, 0x2c, reply_id as i32, true, move |r| {
                set_bytes(r, 0x18, &1u32.to_le_bytes());
                let d = mach::OolDescriptor {
                    address: payload,
                    deallocate: 0,
                    copy: mach::VIRTUAL_COPY,
                    pad: 0,
                    kind: mach::OOL_DESCRIPTOR as u8,
                    size: size as u32,
                };
                // SAFETY: 16 bytes at 0x1c of the 0x2c-byte reply.
                unsafe {
                    r.as_mut_ptr()
                        .add(0x1c)
                        .cast::<mach::OolDescriptor>()
                        .write_unaligned(d)
                };
            });
            let mut copy = 0;
            let gmsg = scratch() + 0x5c00;
            request(gmsg, ASK, 0x18, port, reply, id);
            if raw_msg2_vector(gmsg, 0x18, id, 0, reply) {
                check!(ld(gmsg + 0x14, 4) == reply_id);
                check!(ld(gmsg, 4) & u64::from(mach::COMPLEX) != 0);
                check!(ld(gmsg + 0x18, 4) == 1);
                check!(ld(gmsg + 0x27, 1) == mach::OOL_DESCRIPTOR);
                copy = ld(gmsg + 0x1c, 8);
                let delivered = ld(gmsg + 0x28, 4);
                if expect_copy {
                    check!(in_arena(copy));
                    check!(copy != payload);
                    check!(delivered == size);
                    check!(addr_readable(copy) != 0);
                    check!(addr_readable(copy + size - 1) != 0);
                    if in_arena(copy) && addr_readable(copy) != 0 && addr_readable(copy + size - 1) != 0 {
                        check!(ld(copy, 8) == first);
                        check!(ld(copy + size - 8, 8) == last);
                    }
                } else {
                    check!(copy == 0);
                    check!(delivered == 0);
                }
            }
            check!(server.join().is_ok_and(|r| r == 0));
            put_reply_port(reply);
            if expect_copy && in_arena(copy) {
                check!(unmap(copy, size) == OK);
            }
        }
        destroy_port(port);
    }
    vm_free(payload, size);
}

fn task_virtual_size() -> u64 {
    let mut info = [0u64; 64];
    let mut count = 93; // TASK_VM_INFO_COUNT
    // SAFETY: room for the info the count allows.
    let kr = unsafe { mach::task_info(task(), mach::TASK_VM_INFO, info.as_mut_ptr(), &mut count) };
    check!(kr == 0);
    if kr == 0 { info[0] } else { 0 }
}

fn test_received_large_ool_is_relocated() {
    let allowance = 8 << 20;
    run_received_ool_case(0x4000, true, 31900);
    let before = task_virtual_size();
    run_received_ool_case(0x100_0000 + 0x4000, true, 32000);
    let after = task_virtual_size();
    if before != 0 && after != 0 {
        check!(after <= before + allowance);
    }
    let before = after;
    run_received_ool_case(0x400_0000 + 0x4000, false, 32100);
    let after = task_virtual_size();
    if before != 0 && after != 0 {
        check!(after <= before + allowance);
    }
}

fn region_query(id: u64, query: u64, gmsg: u64) -> bool {
    let reply = reply_port();
    if reply == 0 {
        return false;
    }
    request(gmsg, ASK, 0x30, task(), reply, id);
    put(gmsg + 0x18, &ndr());
    ocerz_st(gmsg + 0x20, 8, query);
    if id == 4815 {
        ocerz_st(gmsg + 0x28, 4, 0);
        ocerz_st(gmsg + 0x2c, 4, mach::REGION_SUBMAP_INFO_COUNT_64);
    } else {
        ocerz_st(gmsg + 0x28, 4, mach::REGION_BASIC_INFO_64 as u64);
        ocerz_st(gmsg + 0x2c, 4, mach::REGION_BASIC_INFO_COUNT_64.into());
    }
    let done = raw_msg2(gmsg, 0x30, id, 0, reply);
    put_reply_port(reply);
    done
}

fn test_mach_vm_region_mig_translation() {
    let query = scratch() + 0x1000;
    let recurse = scratch() + 0x4000;
    if region_query(4815, query, recurse) {
        check!(ld(recurse + 0x14, 4) == 4915);
        check!(ld(recurse, 4) & 0x8000_0000 == 0);
        check!(ld(recurse + 0x20, 4) == 0);
        let (address, size) = (ld(recurse + 0x24, 8), ld(recurse + 0x2c, 8));
        check!(in_arena(address));
        check!(query >= address && query - address < size);
        check!(host(address) != address);
    }
    let region = scratch() + 0x4400;
    if region_query(4816, query, region) {
        check!(ld(region + 0x14, 4) == 4916);
        check!(ld(region, 4) & 0x8000_0000 != 0);
        check!(ld(region + 0x18, 4) == 1);
        check!(ld(region + 0x27, 1) == 0);
        let (address, size) = (ld(region + 0x30, 8), ld(region + 0x38, 8));
        check!(in_arena(address));
        check!(query >= address && query - address < size);
        check!(host(address) != address);
        let object = ld(region + 0x1c, 4) as u32;
        if object != 0 {
            // SAFETY: a send right this task was given.
            unsafe { mach::mach_port_deallocate(task(), object) };
        }
    }
}

fn test_mach_msg2_vector_in_place_reply() {
    let Some(port) = server_port() else { return };
    let query = scratch() + 0x1000;
    let host_address = host(query);
    let server = serve(port, 0x34, 4915, false, move |r| {
        set_bytes(r, 0x18, &ndr());
        set_bytes(r, 0x24, &host_address.to_le_bytes());
        set_bytes(r, 0x2c, &0x4000u64.to_le_bytes());
    });
    let reply = reply_port();
    let gmsg = scratch() + 0x4800;
    request(gmsg, ASK, 0x18, port, reply, 4815);
    if reply != 0 && raw_msg2_vector(gmsg, 0x18, 4815, 0, reply) {
        check!(ld(gmsg + 0x14, 4) == 4915);
        check!(ld(gmsg + 0x24, 8) == query);
        check!(ld(gmsg + 0x2c, 8) == 0x4000);
    }
    check!(server.join().is_ok_and(|r| r == 0));
    if reply != 0 {
        put_reply_port(reply);
    }
    destroy_port(port);
}

fn test_thread_info_rewrites_reserved_host_handle() {
    let reservation = 0x1_7000_0000_u64;
    let (handle, qaddr) = (reservation + 0xe0, reservation + 0x160);
    check!(map_fixed(reservation, 0x1000, libc::PROT_NONE) == OK);
    check!(ocerz_addr_committed(handle) == 1);
    if let Some(port) = server_port() {
        let server = serve(port, 0x40, 3712, false, move |r| {
            set_bytes(r, 0x18, &ndr());
            set_bytes(r, 0x24, &6u32.to_le_bytes());
            set_bytes(r, 0x30, &handle.to_le_bytes());
            set_bytes(r, 0x38, &qaddr.to_le_bytes());
        });
        let reply = reply_port();
        let gmsg = scratch() + 0x4c00;
        request(gmsg, ASK, 0x24, port, reply, 3612);
        put(gmsg + 0x18, &ndr());
        ocerz_st(gmsg + 0x20, 4, mach::THREAD_IDENTIFIER_INFO);
        let saved = cpu().gs_base;
        let guest_handle = scratch() + 0x2000;
        cpu().gs_base = guest_handle;
        if reply != 0 && raw_msg2_vector(gmsg, 0x24, 3612, 0, reply) {
            check!(ld(gmsg + 0x14, 4) == 3712);
            check!(ld(gmsg + 0x30, 8) == guest_handle);
            check!(ld(gmsg + 0x38, 8) == guest_handle + 0x80);
        }
        cpu().gs_base = saved;
        check!(server.join().is_ok_and(|r| r == 0));
        if reply != 0 {
            put_reply_port(reply);
        }
        destroy_port(port);
    }
    check!(unmap(reservation, 0x1000) == OK);
}

/// (protection, max protection, base, size) of the region at or above `at`.
fn region(at: u64) -> Option<(i32, i32, u64, u64)> {
    let (mut a, mut size, mut count, mut object) = (at, 0, mach::REGION_BASIC_INFO_COUNT_64, 0);
    let mut info = [0i32; 9];
    // SAFETY: an info buffer of that count.
    let kr = unsafe {
        mach::mach_vm_region(
            task(),
            &mut a,
            &mut size,
            mach::REGION_BASIC_INFO_64,
            info.as_mut_ptr(),
            &mut count,
            &mut object,
        )
    };
    if object != 0 {
        // SAFETY: a send right the call gave.
        unsafe { mach::mach_port_deallocate(task(), object) };
    }
    (kr == 0).then_some((info[0], info[1], a, size))
}

fn alloc_fixed(at: u64, len: u64) -> Option<u64> {
    let mut a = at;
    // SAFETY: a writable address.
    (unsafe { mach::mach_vm_allocate(task(), &mut a, len, mach::VM_FLAGS_FIXED) } == 0).then_some(a)
}

fn alloc_anywhere(len: u64) -> Option<u64> {
    let mut a = 0;
    // SAFETY: a writable address.
    (unsafe { mach::mach_vm_allocate(task(), &mut a, len, mach::VM_FLAGS_ANYWHERE) } == 0).then_some(a)
}

fn test_iokit_alias_replaces_prot_none_reservation() {
    let page = 0x4000;
    low_fill_host_holes();
    let anywhere = alloc_anywhere(page);
    check!(anywhere.is_some_and(|a| a >= LOW_LIMIT));
    if let Some(a) = anywhere {
        vm_free(a, page);
    }
    let raw = (0x11..=0x17u64).find_map(|i| {
        let raw = i << 28;
        // VM_PROT_NONE with a maximum of VM_PROT_ALL: a reservation to take over
        if region(raw)
            .is_some_and(|(p, max, base, size)| base <= raw && raw + page <= base + size && p == 0 && max == 7)
        {
            vm_free(raw, page);
        }
        alloc_fixed(raw, page)
    });
    check!(raw.is_some());
    let Some(raw) = raw else { return };
    let (raw_marker, guest_marker) = (0x0123_4567_89ab_cdef_u64, 0xfedc_ba98_7654_3210_u64);
    // SAFETY: the page just allocated.
    unsafe {
        core::ptr::copy_nonoverlapping(c"bplist00".as_ptr().cast(), raw as *mut u8, 9);
        ((raw + 0x100) as *mut u64).write(raw_marker);
    }
    check!(map_fixed(raw, page, libc::PROT_NONE) == OK);
    check!(ocerz_addr_committed(raw) == 1);
    check!(ocerz_addr_prot(raw) == libc::PROT_NONE);
    if let Some(port) = server_port() {
        let server = serve(port, 0x28, 2901, false, move |r| {
            set_bytes(r, 0x18, &ndr());
            set_bytes(r, 0x20, &raw.to_le_bytes());
        });
        let reply = reply_port();
        let gmsg = scratch() + 0x5800;
        request(gmsg, ASK, 0x18, port, reply, 2801);
        if reply != 0 && raw_msg2_vector(gmsg, 0x18, 2801, 0, reply) {
            check!(ld(gmsg + 0x14, 4) == 2901);
            check!(ld(gmsg + 0x20, 8) == raw);
            let readable = addr_readable(raw) != 0;
            check!(readable);
            if readable {
                check!(guest_bytes(raw, 9) == b"bplist00\0");
                check!(ld(raw + 0x100, 8) == raw_marker);
                ocerz_st(raw + 0x108, 8, guest_marker);
                // SAFETY: the identity alias of the page.
                check!(unsafe { ((raw + 0x108) as *const u64).read() } == guest_marker);
            }
        }
        check!(server.join().is_ok_and(|r| r == 0));
        if reply != 0 {
            put_reply_port(reply);
        }
        destroy_port(port);
    }
    check!(unmap(raw, page) == OK);
    vm_free(raw, page);
}

fn host_readable(address: u64, size: u64) -> bool {
    region(address).is_some_and(|(p, _, base, len)| {
        base <= address && address - base <= len && size <= len - (address - base) && p & libc::PROT_READ != 0
    })
}

fn read_word(at: u64) -> Option<u64> {
    let (mut v, mut got) = (0u64, 0);
    // SAFETY: the kernel reads `at` and writes 8 bytes at `v`.
    let kr = unsafe { mach::mach_vm_read_overwrite(task(), at, 8, (&raw mut v) as u64, &mut got) };
    (kr == 0).then_some(v)
}

fn test_mach_vm_remap_mig_relocation() {
    let page = 0x4000;
    let (first, last) = (0x0123_4567_89ab_cdef_u64, 0xfedc_ba98_7654_3210_u64);
    check!(LOW_BASE.load(Relaxed) != 0);
    let source = alloc_anywhere(page);
    check!(source.is_some());
    let Some(source) = source else { return };
    // SAFETY: the page just allocated.
    unsafe {
        (source as *mut u64).write(first);
        ((source + page - 8) as *mut u64).write(last);
    }
    let cage = [0x100_0000_0000, 0x1000_0000_0000, 0x6000_0000_0000]
        .into_iter()
        .find_map(|c| alloc_fixed(c, page * 5));
    check!(cage.is_some());
    let Some(cage) = cage else {
        vm_free(source, page);
        return;
    };
    let kr = vm_free(cage + page, page * 3);
    check!(kr == 0);
    if kr != 0 {
        vm_free(cage, page * 5);
        vm_free(source, page);
        return;
    }
    let target = cage + page * 2;
    let reply = reply_port();
    if reply == 0 {
        vm_free(cage, page);
        vm_free(cage + page * 4, page);
        vm_free(source, page);
        return;
    }
    let gmsg = scratch() + 0x5000;
    request(gmsg, mach::COMPLEX | ASK, 0x5c, task(), reply, 4813);
    ocerz_st(gmsg + 0x18, 4, 1);
    ocerz_st(gmsg + 0x1c, 4, task().into());
    ocerz_st(gmsg + 0x26, 1, mach::COPY_SEND.into());
    ocerz_st(gmsg + 0x27, 1, mach::PORT_DESCRIPTOR);
    put(gmsg + 0x28, &ndr());
    ocerz_st(gmsg + 0x30, 8, target);
    ocerz_st(gmsg + 0x38, 8, page);
    ocerz_st(gmsg + 0x40, 8, 0);
    ocerz_st(gmsg + 0x48, 4, mach::VM_FLAGS_FIXED as u64);
    ocerz_st(gmsg + 0x4c, 8, source);
    ocerz_st(gmsg + 0x54, 4, 0);
    ocerz_st(gmsg + 0x58, 4, 1); // VM_INHERIT_COPY, the default
    if raw_msg2(gmsg, 0x5c, 4813, 1, reply) {
        check!(ld(gmsg + 0x14, 4) == 4913);
        check!(ld(gmsg, 4) & u64::from(mach::COMPLEX) == 0);
        check!(ld(gmsg + 0x20, 4) == 0);
        let guest = ld(gmsg + 0x24, 8);
        let translated = host(guest);
        check!(in_arena(guest));
        check!(guest < LOW_LIMIT);
        check!(translated != guest);
        let readable = host_readable(translated, page);
        let raw_readable = host_readable(guest, page);
        check!(readable);
        if readable {
            // SAFETY: a readable page.
            let (a, b) = unsafe {
                (
                    (translated as *const u64).read(),
                    ((translated + page - 8) as *const u64).read(),
                )
            };
            check!(a == first);
            check!(b == last);
        }
        let raw_has_contents =
            raw_readable && read_word(guest) == Some(first) && read_word(guest + page - 8) == Some(last);
        check!(!raw_has_contents);
        if raw_has_contents {
            vm_free(guest, page);
        }
        unmap(guest, page);
    }
    put_reply_port(reply);
    vm_free(target, page);
    vm_free(cage, page);
    vm_free(cage + page * 4, page);
    vm_free(source, page);
}

fn test_mach_timebase() {
    let gtb = scratch() + 3072;
    ocerz_st(gtb, 8, 0);
    check!(call(mach_trap(89), &[gtb]) == OK_STEP);
    check!(rax() == 0);
    check!(ld(gtb, 4) != 0);
    check!(ld(gtb + 4, 4) != 0);
}

fn strict(num: u64) -> i32 {
    // SAFETY: the test's threads do not read the environment meanwhile.
    unsafe { std::env::set_var("OCERZ_STRICT_SYSCALL", "1") };
    let r = call(num, &[]);
    // SAFETY: as above.
    unsafe { std::env::remove_var("OCERZ_STRICT_SYSCALL") };
    r
}

fn test_mach_unknown() {
    check!(call(mach_trap(0x123456), &[]) == OK_STEP);
    check!(rax() == 4);
    check!(strict(mach_trap(0x123456)) == STEP_FATAL as i32);
}

fn test_sigaction() {
    let (act, old) = (scratch() + 3200, scratch() + 3264);
    ocerz_st(act, 8, 0x1111_2222_3333_4444);
    fill(old, 0xff, 16);
    ok(bsd(46), &[15, act, old]);
    check!(rax() == 0);
    check!(ld(old, 8) == 0);
    check!(ld(old + 8, 8) == 0);
}

fn install_handler(sig: i32, at: u64, flags: u64) {
    fill(at, 0, 24);
    ocerz_st(at, 8, scratch() + 0x100);
    ocerz_st(at + 8, 8, scratch() + 0x200);
    ocerz_st(at + 20, 4, flags);
    check!(call(bsd(46), &[sig as u64, at]) == OK_STEP);
}

fn deliver(sig: i32) -> i32 {
    // SAFETY: the harness CPU with a guest stack.
    unsafe { ocerz_signal_deliver(cpu(), sig, 0, 0, 0) }
}

fn sigreturn(uc: u64, style: u64) {
    check!(call(bsd(184), &[uc, style]) == OK_STEP);
}

fn test_sigreturn_keeps_handler_gs_restores_ocerz_fs() {
    install_handler(libc::SIGUSR1, scratch() + 0x5000, 0);
    let (gs, fs) = (0x70_0001_2300, 0x70_0004_5600);
    cpu().gs_base = gs;
    cpu().fs_base = fs;
    set_reg(RSP, scratch() + 0x8000);
    cpu().rip = scratch() + 0x300;
    check!(deliver(libc::SIGUSR1) == 1);
    let uc = reg(R8);
    cpu().gs_base = 0x1_7000_00e0;
    cpu().fs_base = 0x1_7000_0160;
    sigreturn(uc, 0);
    check!(cpu().gs_base == 0x1_7000_00e0);
    check!(cpu().gs_base != gs);
    check!(cpu().fs_base == fs);
    cpu().gs_base = 0x1_7000_0260;
    cpu().fs_base = 0x1_7000_02e0;
    sigreturn(uc, 0);
    check!(cpu().gs_base == 0x1_7000_0260);
    check!(cpu().fs_base == 0x1_7000_02e0);
}

fn test_nested_signal_altstack_state() {
    install_handler(libc::SIGUSR2, scratch() + 0x5200, 1); // SA_ONSTACK
    let gstack = scratch() + 0x5280;
    let alt = scratch() + 0x8000;
    ocerz_st(gstack, 8, alt);
    ocerz_st(gstack + 8, 8, 0x8000);
    ocerz_st(gstack + 16, 4, 0);
    check!(call(bsd(53), &[gstack]) == OK_STEP);
    set_reg(RSP, scratch() + 0x7000);
    cpu().rip = scratch() + 0x300;
    cpu().sig_on_stack = 0;
    check!(deliver(libc::SIGUSR2) == 1);
    let outer = reg(R8);
    check!(reg(RSP) >= alt);
    check!(reg(RSP) < alt + 0x8000);
    check!(ld(outer, 4) == 0);
    check!(cpu().sig_on_stack == 1);
    set_reg(RSP, scratch() + 0x6000);
    check!(deliver(libc::SIGUSR2) == 1);
    let inner = reg(R8);
    check!(reg(RSP) < alt);
    check!(ld(inner, 4) == 1);
    sigreturn(inner, 0);
    check!(cpu().sig_on_stack == 1);
    sigreturn(outer, 0);
    check!(cpu().sig_on_stack == 0);
}

fn test_sigaltstack_too_small() {
    let (gstack, gold) = (scratch() + 0x5280, scratch() + 0x52a0);
    cpu().sig_altstack_sp = 0;
    cpu().sig_altstack_size = 0;
    cpu().sig_on_stack = 0;
    ocerz_st(gstack, 8, scratch() + 0x8000);
    ocerz_st(gstack + 8, 8, 32767);
    ocerz_st(gstack + 16, 4, 0);
    fill(gold, 0xee, 24);
    check!(call(bsd(53), &[gstack, gold]) == OK_STEP);
    check!(cf());
    check!(rax() == libc::ENOMEM as u64);
    check!(cpu().sig_altstack_sp == 0);
    check!(cpu().sig_altstack_size == 0);
    check!(ld(gold, 8) == 0);
    check!(ld(gold + 8, 8) == 0);
    check!(ld(gold + 16, 4) == 4); // SS_DISABLE
    ocerz_st(gstack + 8, 8, 32768);
    ok(bsd(53), &[gstack]);
    check!(cpu().sig_altstack_sp == scratch() + 0x8000);
    check!(cpu().sig_altstack_size == 32768);
    ocerz_st(gstack + 8, 8, 0);
    ocerz_st(gstack + 16, 4, 4);
    ok(bsd(53), &[gstack]);
    check!(cpu().sig_altstack_sp == 0);
}

fn test_execve_bad_args() {
    check!(call(bsd(59), &[]) == OK_STEP);
    check!(cf());
    check!(rax() == 22);
}

fn test_sem_wait_nocancel_blocks() {
    let name = std::ffi::CString::new(format!("/ocerz-test-sem-{}", std::process::id())).unwrap();
    // SAFETY: C strings and the semaphore they name.
    let sem = unsafe {
        libc::sem_unlink(name.as_ptr());
        libc::sem_open(
            name.as_ptr(),
            libc::O_CREAT | libc::O_EXCL,
            0o600 as libc::c_uint,
            0 as libc::c_uint,
        )
    };
    check!(sem != libc::SEM_FAILED);
    if sem == libc::SEM_FAILED {
        return;
    }
    let ready = std::sync::Arc::new(AtomicBool::new(false));
    let (there, sem_addr) = (ready.clone(), sem as usize);
    let thread = std::thread::spawn(move || {
        there.store(true, Release);
        std::thread::sleep(std::time::Duration::from_millis(50));
        // SAFETY: the semaphore outlives this thread.
        unsafe { libc::sem_post(sem_addr as *mut libc::sem_t) };
    });
    while !ready.load(Acquire) {
        std::thread::yield_now();
    }
    let start = std::time::Instant::now();
    let r = call(bsd(420), &[sem as u64]);
    let elapsed = start.elapsed();
    check!(r == OK_STEP);
    check!(!cf());
    check!(rax() == 0);
    check!(elapsed.as_millis() >= 20);
    check!(thread.join().is_ok());
    // SAFETY: the semaphore opened above.
    unsafe {
        check!(libc::sem_close(sem) == 0);
        check!(libc::sem_unlink(name.as_ptr()) == 0);
    }
}

fn test_bsdthread_terminate_wakes_ulock() {
    let join_addr = scratch() + 0x3800;
    // SAFETY: a send right to this thread.
    let owner = unsafe { mach::mach_thread_self() };
    let address = g2h(join_addr) as u64;
    let ready = std::sync::Arc::new(AtomicBool::new(false));
    let there = ready.clone();
    ocerz_st(join_addr, 4, owner.into());
    let thread = std::thread::spawn(move || {
        // __ulock_wait(UL_COMPARE_AND_WAIT | ULF_NO_ERRNO, address, owner, 2 s)
        let a = [0x0100_0002, address, owner.into(), 2_000_000, 0, 0, 0, 0];
        let mut error = 0;
        there.store(true, Release);
        // SAFETY: a wait on a mapped word.
        let r = unsafe { ocerz::sys_raw::host_syscall(515, &a, core::ptr::null_mut(), &mut error) };
        (r, error)
    });
    while !ready.load(Acquire) {
        std::thread::yield_now();
    }
    std::thread::sleep(std::time::Duration::from_millis(20));
    cpu().terminated = 0;
    ok(bsd(361), &[0, 0, owner.into(), join_addr]);
    check!(cpu().terminated == 1);
    let (result, error) = thread.join().unwrap_or((u64::MAX, -1));
    check!(error == 0);
    check!(result == 0);
    check!(ld(join_addr, 4) == u64::from(owner & !3));
    cpu().terminated = 0;
    // SAFETY: the right taken above.
    unsafe { mach::mach_port_deallocate(task(), owner) };
}

fn test_bsdthread_terminate_signals_semaphore() {
    let mut sem = 0;
    // SAFETY: a writable name.
    let kr = unsafe { mach::semaphore_create(task(), &mut sem, 0, 0) };
    check!(kr == 0);
    if kr != 0 {
        return;
    }
    check!(sem & 3 == 3);
    cpu().terminated = 0;
    ok(bsd(361), &[0, 0, 0, sem.into()]);
    check!(cpu().terminated == 1);
    // SAFETY: the semaphore made above.
    unsafe {
        check!(mach::semaphore_timedwait(sem, mach::Wait { sec: 0, nsec: 0 }) == 0);
        cpu().terminated = 0;
        mach::semaphore_destroy(task(), sem);
    }
}

fn test_bsdthread_terminate_unmaps_stack() {
    let at = ocerz_map_anywhere(0x8000, RW);
    check!(at != 0);
    check!(ocerz_addr_committed(at) == 1);
    cpu().terminated = 0;
    ok(bsd(361), &[at, 0x8000, 0x1122_3344]);
    check!(cpu().terminated == 1);
    check!(ocerz_addr_committed(at) == 0);
    cpu().terminated = 0;
}

/// The exit status of a child that exited, 128 + the signal of one that did not.
fn wait_status(child: i32) -> i32 {
    let mut status = 0;
    // SAFETY: a child of this process.
    check!(
        // SAFETY: live descriptors, buffers and variables.
        child > 0 && unsafe { libc::waitpid(child, &mut status, 0) } == child,
        "waitpid: errno {}",
        errno()
    );
    if libc::WIFEXITED(status) {
        libc::WEXITSTATUS(status)
    } else {
        128 + libc::WTERMSIG(status)
    }
}

fn test_fork_dual_return() {
    let r = call(bsd(2), &[]);
    if r == OK_STEP && !cf() && reg(RDX) == 1 {
        // SAFETY: the child leaves at once.
        unsafe { libc::_exit(if rax() == 0 { 0 } else { 97 }) };
    }
    check!(r == OK_STEP);
    check!(!cf());
    check!(reg(RDX) == 0);
    let child = rax() as i32;
    check!(child > 0);
    if child > 0 {
        check!(wait_status(child) == 0);
    }
}

fn test_unknown_bsd() {
    check!(call(bsd(9999), &[]) == OK_STEP);
    check!(cf());
    check!(rax() == libc::ENOSYS as u64);
}

fn test_unknown_bsd_strict() {
    check!(strict(bsd(9998)) == STEP_FATAL as i32);
}

fn test_unknown_class() {
    check!(call(7 << 24 | 5, &[]) == STEP_FATAL as i32);
}

fn test_exit() {
    check!(call(bsd(1), &[42]) == STEP_EXIT as i32);
    // SAFETY: the harness VM.
    let v = unsafe { &*vm() };
    check!(v.exited == 1);
    check!(v.exit_code == 42);
}

const SEP: char = '\x1f';

fn child_check() -> i32 {
    let args: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).collect();
    match std::env::var("OCZT_ARGV") {
        Err(_) => {
            let nano = std::env::var("MallocNanoZone").is_ok_and(|n| n == "0");
            if nano && std::env::var_os("PATH").is_none() {
                0
            } else {
                4
            }
        }
        Ok(want) => {
            if args[1..].join(&SEP.to_string()) == want {
                0
            } else {
                3
            }
        }
    }
}

fn self_path() -> String {
    let mut buf = [0u8; 1024];
    let mut size = buf.len() as u32;
    // SAFETY: a buffer of that size.
    if unsafe { mach::_NSGetExecutablePath(buf.as_mut_ptr(), &mut size) } != 0 {
        return String::new();
    }
    let n = buf.iter().position(|&b| b == 0).unwrap_or(0);
    String::from_utf8_lossy(&buf[..n]).into_owned()
}

/// A pointer array at `at` with its strings from `strings` on: the next free address.
fn put_vector(at: u64, strings: u64, v: &[&str]) -> u64 {
    let mut p = strings;
    for (i, s) in v.iter().enumerate() {
        put(p, s.as_bytes());
        ocerz_st(p + s.len() as u64, 1, 0);
        ocerz_st(at + 8 * i as u64, 8, p);
        p += (s.len() as u64 + 8) & !7;
    }
    ocerz_st(at + 8 * v.len() as u64, 8, 0);
    p
}

fn put_cstr(at: u64, s: &str) {
    put(at, s.as_bytes());
    ocerz_st(at + s.len() as u64, 1, 0);
}

/// (path, argv, envp) in guest memory.
fn vectors(path: &str, argv: &[&str], envp: Option<&[&str]>) -> (u64, u64, u64) {
    let (gpath, gargv, genv) = (scratch() + 0x9010, scratch() + 0x9400, scratch() + 0x9500);
    put_cstr(gpath, path);
    let strings = put_vector(gargv, scratch() + 0x9600, argv);
    if let Some(envp) = envp {
        put_vector(genv, strings, envp);
    }
    (gpath, gargv, envp.map_or(0, |_| genv))
}

fn spawn_status(path: &str, argv: &[&str], envp: Option<&[&str]>) -> i32 {
    let gpid = scratch() + 0x9000;
    let (gpath, gargv, genv) = vectors(path, argv, envp);
    ocerz_st(gpid, 4, 0);
    let r = call(bsd(244), &[gpid, gpath, 0, gargv, genv, 0]);
    check!(r == OK_STEP);
    check!(!cf(), "posix_spawn failed: {}", rax());
    if r != OK_STEP || cf() {
        return -1;
    }
    wait_status(ld(gpid, 4) as i32)
}

fn expect_env(words: &[&str]) -> String {
    format!("OCZT_ARGV={}", words.join(&SEP.to_string()))
}

fn test_posix_spawn_keeps_argv0() {
    let me = self_path();
    let env = expect_env(&["-path", &me, "--", "-dash-argv0", "one"]);
    check!(spawn_status(&me, &["-dash-argv0", "one"], Some(&[&env])) == 0);
}

fn test_posix_spawn_script() {
    use std::os::unix::fs::PermissionsExt;
    let me = self_path();
    let script = std::env::temp_dir().join(format!("ocerz-test-syscall-{}.sh", std::process::id()));
    let made = std::fs::write(&script, format!("#!{me} script-arg\n"));
    check!(made.is_ok());
    if made.is_err() {
        return;
    }
    let _ = std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755));
    let path = script.to_string_lossy().into_owned();
    let env = expect_env(&["-path", &me, "--", &me, "script-arg", &path, "x"]);
    check!(spawn_status(&path, &["s0", "x"], Some(&[&env])) == 0);
    let _ = std::fs::remove_file(script);
}

fn test_posix_spawn_null_env() {
    check!(spawn_status(&self_path(), &["null-env", "null-env"], None) == 0);
}

fn test_execve_keeps_argv0() {
    let me = self_path();
    let env = expect_env(&["-path", &me, "--", "-exec-argv0", "two"]);
    let (gpath, gargv, genv) = vectors(&me, &["-exec-argv0", "two"], Some(&[&env]));
    // SAFETY: the child execs or exits.
    let child = unsafe {
        libc::fflush(core::ptr::null_mut());
        libc::fork()
    };
    if child == 0 {
        call(bsd(59), &[gpath, gargv, genv]);
        // SAFETY: the exec failed.
        unsafe { libc::_exit(96) };
    }
    check!(wait_status(child) == 0);
}

fn test_sigreturn_alt_stack_flags() {
    cpu().sig_on_stack = 0;
    ok(bsd(184), &[0, 0x4000_0000]);
    check!(cpu().sig_on_stack == 1);
    ok(bsd(184), &[0, 0x8000_0000]);
    check!(cpu().sig_on_stack == 0);
    check!(call(bsd(184), &[0, 30]) == OK_STEP);
    check!(cf());
    check!(rax() == 22);
}

fn main() {
    // SAFETY: before any thread.
    unsafe { std::env::set_var("OCERZ_NO_NATIVE_CHILDREN", "1") };
    let last_is_null_env = std::env::args_os().skip(1).last().is_some_and(|a| a == "null-env");
    if std::env::var_os("OCZT_ARGV").is_some() || last_is_null_env {
        std::process::exit(child_check());
    }
    assert_eq!(ocerz::mem::mem_init(0x1_0000_0000, 0x7_0000_0000), OK, "mem init");
    assert_eq!(ocerz::mem::ocerz_mem_init_low_shadow(), OK, "low shadow init");
    VM.store(Box::into_raw(common::new_vm()), Relaxed);
    let at = ocerz_map_anywhere(0x10000, RW);
    assert_ne!(at, 0, "scratch alloc failed");
    SCRATCH.store(at, Relaxed);
    set_reg(RSP, at + 0x8000);

    test_mach_vm_remap_mig_relocation();
    test_getpid();
    test_pipe_and_io();
    test_open_fstat_close();
    test_open_bad_path();
    test_mmap_anon();
    test_mmap_shared_requires_ordered();
    test_mmap_fixed();
    test_mmap_fixed_prot_none_reservation();
    test_mmap_fixed_outside();
    test_i386_ldt();
    test_madvise();
    test_gettimeofday();
    test_getentropy();
    test_writev();
    test_sigaction();
    test_sigreturn_keeps_handler_gs_restores_ocerz_fs();
    test_nested_signal_altstack_state();
    test_sigaltstack_too_small();
    test_machdep_gs_base();
    test_machdep_unknown();
    test_mach_task_self();
    test_mach_thread_self();
    test_mach_vm_allocate();
    test_received_large_ool_is_relocated();
    test_mach_msg2_vector_in_place_reply();
    test_thread_info_rewrites_reserved_host_handle();
    test_iokit_alias_replaces_prot_none_reservation();
    test_mach_vm_region_mig_translation();
    test_mach_timebase();
    test_mach_unknown();
    test_execve_bad_args();
    test_posix_spawn_keeps_argv0();
    test_posix_spawn_script();
    test_posix_spawn_null_env();
    test_execve_keeps_argv0();
    test_sigreturn_alt_stack_flags();
    test_sem_wait_nocancel_blocks();
    test_bsdthread_terminate_wakes_ulock();
    test_bsdthread_terminate_signals_semaphore();
    test_bsdthread_terminate_unmaps_stack();
    test_fork_dual_return();
    test_unknown_bsd();
    test_unknown_bsd_strict();
    test_unknown_class();
    test_exit();
    common::report("syscall");
}
