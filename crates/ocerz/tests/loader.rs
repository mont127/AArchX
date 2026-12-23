//! Unit tests for the Mach-O loader and the exec stack builder.

mod common;

use core::ffi::{CStr, c_char};
use ocerz::cpu::{RBP, RSP};
use ocerz::loader::{Image, load_image};
use ocerz::mem::{g2h, ld};
use ocerz::types::OK;
use ocerz::vm::Vm;

const TEXT_VMADDR: u64 = 0x1_0000_0000;
const TEXT_VMSIZE: u64 = 0x1000;
const MH_MAGIC_64: u32 = 0xfeed_facf;
const CODE: [u8; 8] = [0x90, 0x90, 0xb8, 0x2a, 0x00, 0x00, 0x00, 0xc3];

fn words(v: &mut Vec<u8>, w: &[u32]) {
    w.iter().for_each(|w| v.extend_from_slice(&w.to_le_bytes()));
}

fn longs(v: &mut Vec<u8>, l: &[u64]) {
    l.iter().for_each(|l| v.extend_from_slice(&l.to_le_bytes()));
}

/// A MH_EXECUTE with one __TEXT segment and an LC_UNIXTHREAD: (image, entry).
fn thin_image() -> (Vec<u8>, u64) {
    const SEGMENT: u32 = 72;
    const COUNT: u32 = 42; // x86_THREAD_STATE64_COUNT
    let thread = 8 + 8 + COUNT * 4;
    let sizeofcmds = SEGMENT + thread;
    let code_off = 32 + sizeofcmds as usize;
    let total = code_off + CODE.len();
    let entry = TEXT_VMADDR + code_off as u64;

    let mut b = Vec::new();
    // mach_header_64: magic, CPU_TYPE_X86_64, subtype, MH_EXECUTE, ncmds, sizeofcmds, MH_NOUNDEFS, reserved
    words(&mut b, &[MH_MAGIC_64, 0x0100_0007, 3, 2, 2, sizeofcmds, 1, 0]);
    // segment_command_64
    words(&mut b, &[0x19, SEGMENT]);
    b.extend_from_slice(b"__TEXT\0\0\0\0\0\0\0\0\0\0");
    longs(&mut b, &[TEXT_VMADDR, TEXT_VMSIZE, 0, total as u64]);
    words(&mut b, &[5, 5, 0, 0]); // maxprot and initprot read|execute, nsects, flags
    // thread_command: LC_UNIXTHREAD, x86_THREAD_STATE64 (flavor 4), rip is register 16
    words(&mut b, &[5, thread, 4, COUNT]);
    let mut regs = [0u64; 21];
    regs[16] = entry;
    longs(&mut b, &regs);
    b.extend_from_slice(&CODE);
    assert_eq!(b.len(), total);
    (b, entry)
}

fn fat_wrapper(thin: &[u8]) -> Vec<u8> {
    let slice_off = 0x1000usize;
    let mut b = Vec::new();
    // fat_header and one fat_arch, big-endian: cafebabe, 1, x86_64, subtype, offset, size, align
    for w in [
        0xcafe_babeu32,
        1,
        0x0100_0007,
        3,
        slice_off as u32,
        thin.len() as u32,
        12,
    ] {
        b.extend_from_slice(&w.to_be_bytes());
    }
    b.resize(slice_off, 0);
    b.extend_from_slice(thin);
    b
}

fn load(path: &std::path::Path) -> Image {
    let path = std::ffi::CString::new(path.to_str().unwrap()).unwrap();
    // SAFETY: an image of integers and arrays, valid zeroed.
    let mut img: Image = unsafe { core::mem::zeroed() };
    // SAFETY: a C string and a writable image.
    assert_eq!(unsafe { load_image(path.as_ptr(), &mut img) }, OK, "load {path:?}");
    img
}

fn verify_loaded(img: &Image, entry: u64, tag: &str) {
    assert_eq!(img.entry, entry, "[{tag}] entry");
    assert_eq!(img.entry_is_unixthread, 1, "[{tag}] entry_is_unixthread");
    assert_eq!(img.mh_gaddr, TEXT_VMADDR, "[{tag}] mh_gaddr");
    assert_eq!(img.vmaddr_lo, TEXT_VMADDR, "[{tag}] vmaddr_lo");
    assert_eq!(img.vmaddr_hi, TEXT_VMADDR + TEXT_VMSIZE, "[{tag}] vmaddr_hi");
    assert_eq!(img.slide, 0, "[{tag}] slide");
    assert_eq!(
        ld(TEXT_VMADDR, 4),
        u64::from(MH_MAGIC_64),
        "[{tag}] mapped header magic"
    );
    let mapped: Vec<u8> = (0..CODE.len() as u64).map(|i| ld(entry + i, 1) as u8).collect();
    assert_eq!(mapped, CODE, "[{tag}] mapped code bytes");
}

fn guest_str(g: u64) -> &'static [u8] {
    // SAFETY: a NUL-terminated string on the guest stack.
    unsafe { CStr::from_ptr(g2h(g).cast()).to_bytes() }
}

fn verify_stack(vm: &Vm, argv: &[&str], envp: &[&str]) {
    let rsp = vm.cpu.gpr[RSP as usize];
    assert_eq!(rsp & 0xf, 0, "rsp is 16-byte aligned");
    assert_eq!(vm.cpu.gpr[RBP as usize], 0, "rbp zeroed");
    assert!(rsp >= vm.stack_lo && rsp < vm.stack_hi, "rsp inside stack range");
    let mut w = rsp;
    let mut next = || {
        w += 8;
        ld(w - 8, 8)
    };
    assert_eq!(next(), argv.len() as u64, "argc");
    for a in argv {
        assert_eq!(guest_str(next()), a.as_bytes(), "argv");
    }
    assert_eq!(next(), 0, "argv NULL terminator");
    for e in envp {
        assert_eq!(guest_str(next()), e.as_bytes(), "envp");
    }
    assert_eq!(next(), 0, "envp NULL terminator");
    let apple = guest_str(next());
    assert!(apple.starts_with(b"executable_path="), "apple[0]");
    assert!(apple.contains(&b'/') || apple.len() > 16, "apple[0] carries a path");
    assert_eq!(next(), 0, "apple NULL terminator");
}

fn check(path: &std::path::Path, entry: u64, tag: &str) {
    let img = load(path);
    verify_loaded(&img, entry, tag);
    let argv = ["/tmp/prog", "a", "bb"];
    let envp = ["X=1"];
    let owned = |v: &[&str]| -> Vec<*mut c_char> {
        let mut p: Vec<*mut c_char> = v
            .iter()
            .map(|s| std::ffi::CString::new(*s).unwrap().into_raw())
            .collect();
        p.push(core::ptr::null_mut());
        p
    };
    let (mut a, mut e) = (owned(&argv), owned(&envp));
    let mut vm = common::new_vm();
    vm.image = img;
    let image = &raw const vm.image;
    // SAFETY: an initialized VM, its image, and NULL-terminated vectors.
    let r = unsafe { ocerz::stack::setup_stack(&mut *vm, image, 3, a.as_mut_ptr(), e.as_mut_ptr()) };
    assert_eq!(r, OK, "[{tag}] stack built");
    verify_stack(&vm, &argv, &envp);
}

#[test]
fn thin_and_fat_images() {
    let _serial = common::serial();
    assert_eq!(ocerz::mem::mem_init(0x1_0000_0000, 0x9_0000_0000), OK, "mem init");
    let dir = std::env::temp_dir();
    let thin_path = dir.join(format!("ocerz_test_thin.{}", std::process::id()));
    let fat_path = dir.join(format!("ocerz_test_fat.{}", std::process::id()));
    let (thin, entry) = thin_image();
    std::fs::write(&thin_path, &thin).unwrap();
    check(&thin_path, entry, "thin");
    std::fs::write(&fat_path, fat_wrapper(&thin)).unwrap();
    check(&fat_path, entry, "fat");
    let _ = std::fs::remove_file(thin_path);
    let _ = std::fs::remove_file(fat_path);
}
