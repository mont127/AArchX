//! Shared-cache mapper and symbol resolver against ground truth.  The raw cache reads here run without the VM's
//! lazy-fault handler installed, so they exercise the mapping itself rather than the fault path.
//!
//! The cache is looked for in macOS 27's Rosetta cryptex first and macOS 26's OS cryptex second, and the first directory
//! that holds one must be the one in use.  A machine that has a cache in either place must map it: this test used to
//! skip whenever mapping failed, which is how cache mode stopped working on macOS 26 without a single failure.

mod common;

use core::ffi::CStr;
use ocerz::cache::{Cache, cache_dir, cache_image_addr, cache_map, cache_resolve};

/// # Safety
///
/// `a` mapped for a `T`.
unsafe fn read<T>(a: u64) -> T {
    // SAFETY: per the contract.
    unsafe { core::ptr::read_unaligned(a as *const T) }
}

#[test]
fn map_and_resolve() {
    let _serial = common::serial();
    // SAFETY: the test holds the serial guard.
    unsafe { std::env::set_var("OCERZ_EAGER_SLIDE", "1") };
    let expect = [
        "/System/Volumes/Preboot/Cryptexes/Rosetta/System/Library/dyld/",
        "/System/Volumes/Preboot/Cryptexes/OS/System/Library/dyld/",
    ]
    .into_iter()
    .find(|d| std::fs::File::open(format!("{d}dyld_shared_cache_x86_64")).is_ok());
    // SAFETY: the cache functions' own state.
    unsafe {
        let dir = cache_dir();
        let dir = (!dir.is_null()).then(|| CStr::from_ptr(dir).to_str().unwrap());
        assert_eq!(dir, expect, "cache directory");

        let mut c = Cache::default();
        if cache_map(&mut c) != ocerz::types::OK {
            assert!(
                expect.is_none(),
                "a shared cache exists in {expect:?} but could not be mapped"
            );
            eprintln!("SKIP (no x86_64 shared cache on this machine)");
            return;
        }
        assert!(
            c.images_cnt > 1000,
            "expected thousands of images, got {}",
            c.images_cnt
        );
        let range = c.base..c.base + 0x100_0000_0000;
        let c = &mut c;
        let mut resolve = |s: &CStr| cache_resolve(c, s.as_ptr());

        for name in [c"_printf", c"_exit", c"_malloc"] {
            let a = resolve(name);
            assert!(range.contains(&a), "{name:?} resolved to {a:#x}");
            let code: [u8; 2] = read(a);
            let prologue =
                matches!(code[0], 0x55 | 0x48 | 0x41 | 0x53 | 0x40 | 0x89 | 0x31 | 0xe9) || code == [0xf3, 0x0f];
            assert!(
                prologue,
                "{name:?} @ {a:#x} first bytes {code:02x?} not a plausible prologue"
            );
        }
        let printf = resolve(c"_printf");
        assert!(
            (0x7ff8_0200_0000..0x7ff8_1000_0000).contains(&printf),
            "_printf {printf:#x} outside libsystem_c text region"
        );
        assert_eq!(
            resolve(c"_this_symbol_does_not_exist_xyzzy"),
            0,
            "bogus symbol unexpectedly resolved"
        );

        let libc_mh = (0..c.images_cnt).find_map(|i| {
            let mut path = core::ptr::null();
            let mh = cache_image_addr(c, i, &mut path);
            let found = !path.is_null()
                && CStr::from_ptr(path)
                    .to_bytes()
                    .windows(17)
                    .any(|w| w == b"libsystem_c.dylib");
            found.then_some(mh)
        });
        let libc_mh = libc_mh.expect("libsystem_c in the cache");
        let mut p = libc_mh + 32;
        for _ in 0..read::<u32>(libc_mh + 16) {
            let (cmd, size): (u32, u32) = (read(p), read(p + 4));
            if cmd == 0x19 && &read::<[u8; 12]>(p + 8) == b"__DATA_CONST" {
                let va: u64 = read(p + 24);
                let ptr: u64 = read(va);
                assert!(
                    range.contains(&ptr),
                    "rebased __DATA_CONST[0] = {ptr:#x} (slide rebasing failed)"
                );
                for s in 0..u64::from(read::<u32>(p + 64)) {
                    let sec = p + 72 + 80 * s;
                    let name: [u8; 16] = read(sec);
                    if name.starts_with(b"__got\0") || name.starts_with(b"__auth_got\0") {
                        let (addr, len): (u64, u64) = (read(sec + 32), read(sec + 40));
                        let bad = (0..len / 8)
                            .map(|k| read::<u64>(addr + 8 * k))
                            .filter(|&e| e != 0 && !range.contains(&e))
                            .count();
                        assert_eq!(
                            bad, 0,
                            "libsystem_c {:?} entries un-rebased (slide page_start scaling bug)",
                            name
                        );
                    }
                }
                break;
            }
            p += u64::from(size);
        }
    }
}
