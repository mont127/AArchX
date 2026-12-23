//! What a path is, from the headers of its file: which architectures a Mach-O carries, whether a file starts the
//! way a Windows program does, and so which kind of program AArchX takes it for.

use std::io::Read;

use objc2_foundation::NSBundle;

use crate::ns::{exists_dir, ns, path_ext};

pub const ARCH_X86_64: i32 = 1;
pub const ARCH_I386: i32 = 2;
pub const ARCH_ARM64: i32 = 4;

const CPU_TYPE_X86_64: i32 = 0x0100_0007;
const CPU_TYPE_I386: i32 = 7;
const CPU_TYPE_ARM64: i32 = 0x0100_000c;
const FAT_CIGAM: u32 = 0xbebafeca;
const FAT_CIGAM_64: u32 = 0xbfbafeca;
const MH_MAGIC: u32 = 0xfeedface;
const MH_MAGIC_64: u32 = 0xfeedfacf;
const FAT_ARCH_SIZE: usize = 20;
const FAT_ARCH_64_SIZE: usize = 32;

fn be32(v: u32) -> u32 {
    v.swap_bytes()
}

fn arch_of(cpu: i32) -> i32 {
    let mut arches = 0;
    if cpu == CPU_TYPE_X86_64 {
        arches |= ARCH_X86_64;
    }
    if cpu == CPU_TYPE_I386 {
        arches |= ARCH_I386;
    }
    if cpu == CPU_TYPE_ARM64 {
        arches |= ARCH_ARM64;
    }
    arches
}

fn u32_at(p: &[u8], at: usize) -> u32 {
    u32::from_ne_bytes([p[at], p[at + 1], p[at + 2], p[at + 3]])
}

/// The first `n` bytes of a file, as many as there are.
fn read_head(path: &str, n: u64) -> Option<Vec<u8>> {
    let f = std::fs::File::open(path).ok()?;
    let mut d = Vec::new();
    // A read that fails (a directory, say) is a short read, as it was for NSFileHandle.
    let _ = f.take(n).read_to_end(&mut d);
    Some(d)
}

/// Which architectures a Mach-O file carries, from its header alone.
pub fn macho_arches(path: &str) -> i32 {
    let Some(d) = read_head(path, 4096) else { return 0 };
    if d.len() < 8 {
        return 0;
    }
    let magic = u32_at(&d, 0);
    let mut arches = 0;
    if magic == FAT_CIGAM || magic == FAT_CIGAM_64 {
        let n = be32(u32_at(&d, 4)) as usize;
        let each = if magic == FAT_CIGAM_64 {
            FAT_ARCH_64_SIZE
        } else {
            FAT_ARCH_SIZE
        };
        let mut i = 0;
        while i < n && 8 + (i + 1) * each <= d.len() {
            let cpu = be32(u32_at(&d, 8 + i * each)) as i32;
            arches |= arch_of(cpu);
            i += 1;
        }
    } else if magic == MH_MAGIC_64 || magic == MH_MAGIC {
        arches |= arch_of(u32_at(&d, 4) as i32);
    }
    arches
}

/// The executable a path stands for: an app bundle's, or the file itself.
pub fn executable_of(path: &str) -> Option<String> {
    let (there, dir) = exists_dir(path);
    if !there {
        return None;
    }
    if !dir {
        return Some(path.to_string());
    }
    NSBundle::bundleWithPath(&ns(path))?
        .executablePath()
        .map(|s| s.to_string())
}

/// An .msi, or anything that starts the way a DOS or Windows executable does.
pub fn is_windows_program(path: &str) -> bool {
    let (there, dir) = exists_dir(path);
    if !there || dir {
        return false;
    }
    if path_ext(path).to_lowercase() == "msi" {
        return true;
    }
    matches!(read_head(path, 2), Some(d) if d == b"MZ")
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Intel,
    I386,
    Windows,
}

/// What a path is to AArchX, or the reason it cannot run it.
pub fn program_kind(path: &str) -> Result<Kind, &'static str> {
    if is_windows_program(path) {
        return Ok(Kind::Windows);
    }
    let arches = executable_of(path).map_or(0, |exe| macho_arches(&exe));
    if arches == 0 {
        return Err("AArchX runs Intel macOS apps and command-line programs, and Windows programs through Wine.");
    }
    if arches & (ARCH_X86_64 | ARCH_I386) == 0 {
        return Err("It is already an Apple silicon program and runs on this Mac by itself.");
    }
    Ok(if arches & ARCH_X86_64 != 0 {
        Kind::Intel
    } else {
        Kind::I386
    })
}
