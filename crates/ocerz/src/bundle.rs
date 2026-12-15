//! Application bundles (include/ocerz/bundle.h): a bundle's executable and the strings of its Info.plist, which is
//! XML or a binary property list.  main.c runs the executable of a bundle it is given; ocerz -report (report.c)
//! names the bundle's identifier and versions.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;

/// A big-endian unsigned integer of `p.len()` bytes, as binary property lists store them.
fn bplist_be(p: &[u8]) -> u64 {
    p.iter().fold(0, |v, &b| v << 8 | u64::from(b))
}

/// A binary property list being read: the file and its trailer's fields.
struct Bplist<'a> {
    buf: &'a [u8],
    off_size: usize,
    ref_size: usize,
    nobj: u64,
    table: u64,
}

impl Bplist<'_> {
    fn len(&self) -> usize {
        self.buf.len()
    }

    /// Where the object at index `i` starts, or 0 if the index or its offset is out of bounds.
    fn object(&self, i: u64) -> usize {
        if i >= self.nobj {
            return 0;
        }
        let Some(at) = i
            .checked_mul(self.off_size as u64)
            .and_then(|v| v.checked_add(self.table))
        else {
            return 0;
        };
        if at + self.off_size as u64 > (self.len() - 32) as u64 {
            return 0;
        }
        let at = at as usize;
        let off = bplist_be(&self.buf[at..at + self.off_size]);
        if off >= 8 && off < (self.len() - 32) as u64 {
            off as usize
        } else {
            0
        }
    }

    /// The count in a marker's low nibble, or the integer object after it when the nibble is 0xF; `pos` moves to
    /// where the payload starts.
    fn count(&self, pos: &mut usize) -> Option<u64> {
        let low = self.buf[*pos] & 0x0f;
        *pos += 1;
        if low != 0x0f {
            return Some(u64::from(low));
        }
        if *pos >= self.len() || (self.buf[*pos] & 0xf0) != 0x10 {
            return None;
        }
        let size = 1usize << (self.buf[*pos] & 0x0f);
        if size > 8 || *pos + 1 + size > self.len() {
            return None;
        }
        let count = bplist_be(&self.buf[*pos + 1..*pos + 1 + size]);
        *pos += 1 + size;
        Some(count)
    }

    /// An ASCII or UTF-16 string object holding only ASCII, of fewer than `n` characters.
    fn ascii(&self, mut pos: usize, n: usize) -> Option<Vec<u8>> {
        let ty = self.buf[pos] >> 4;
        if ty != 5 && ty != 6 {
            return None;
        }
        let count = self.count(&mut pos)?;
        if count >= n as u64 {
            return None;
        }
        let bytes = if ty == 5 { count } else { count * 2 };
        if pos as u64 + bytes > self.len() as u64 {
            return None;
        }
        (0..count as usize)
            .map(|k| {
                let c = if ty == 5 {
                    u64::from(self.buf[pos + k])
                } else {
                    bplist_be(&self.buf[pos + 2 * k..pos + 2 * k + 2])
                };
                (c != 0 && c <= 0x7e).then_some(c as u8)
            })
            .collect()
    }
}

/// The string the top-level dictionary of a binary property list ("bplist00") gives `key`, bounds-checked
/// against a file that may be anything.
fn bplist_string(buf: &[u8], key: &[u8], n: usize) -> Option<Vec<u8>> {
    let len = buf.len();
    if len < 40 || &buf[..8] != b"bplist00" {
        return None;
    }
    let t = &buf[len - 32..];
    let b = Bplist {
        buf,
        off_size: usize::from(t[6]),
        ref_size: usize::from(t[7]),
        nobj: bplist_be(&t[8..16]),
        table: bplist_be(&t[24..32]),
    };
    if b.off_size == 0 || b.off_size > 8 || b.ref_size == 0 || b.ref_size > 8 || b.table >= len as u64 {
        return None;
    }
    let mut pos = b.object(bplist_be(&t[16..24]));
    if pos == 0 || (buf[pos] >> 4) != 0xd {
        return None;
    }
    let count = b.count(&mut pos)?;
    if count > len as u64 || pos as u64 + 2 * count * b.ref_size as u64 > len as u64 {
        return None;
    }
    let rs = b.ref_size;
    let reff = |k: u64| {
        let at = pos + k as usize * rs;
        bplist_be(&buf[at..at + rs])
    };
    for k in 0..count {
        let kp = b.object(reff(k));
        if kp == 0 || b.ascii(kp, 256).as_deref() != Some(key) {
            continue;
        }
        let vp = b.object(reff(count + k));
        return if vp != 0 { b.ascii(vp, n) } else { None };
    }
    None
}

/// Port of C `ocerz_bundle_plist` (src/bundle.c:109): the string under `key` in a bundle's
/// Contents/Info.plist, XML or binary, when it is shorter than `n` bytes.
pub fn bundle_plist(dir: &[u8], key: &str, n: usize) -> Option<Vec<u8>> {
    let mut plist = dir.to_vec();
    plist.extend_from_slice(b"/Contents/Info.plist");
    let tag = format!("<key>{key}</key>");
    let mut buf = std::fs::read(OsStr::from_bytes(&plist)).ok()?;
    buf.truncate((1 << 20) - 1);
    // The C searches a NUL-terminated copy, so the XML scan stops at the first NUL.
    let text = &buf[..buf.iter().position(|&c| c == 0).unwrap_or(buf.len())];
    if let Some(k) = find(text, tag.as_bytes()) {
        if let Some(v) = find(&text[k..], b"<string>").map(|v| k + v) {
            if let Some(e) = find(&text[v..], b"</string>").map(|e| v + e) {
                if e - v - 8 < n {
                    return Some(text[v + 8..e].to_vec());
                }
            }
        }
    }
    bplist_string(&buf, key.as_bytes(), n)
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn is_dir(p: &[u8]) -> bool {
    std::fs::metadata(OsStr::from_bytes(p)).is_ok_and(|m| m.is_dir())
}

/// Port of C `ocerz_bundle_executable` (src/bundle.c:132): the path of a bundle's executable when `dir` is a
/// bundle whose executable exists, and the path is shorter than `n` bytes.
pub fn bundle_executable(dir: &[u8], n: usize) -> Option<Vec<u8>> {
    if !is_dir(dir) {
        return None;
    }
    let mut name = bundle_plist(dir, "CFBundleExecutable", libc::PATH_MAX as usize)
        .filter(|name| !name.contains(&b'/'))
        .unwrap_or_default();
    if name.is_empty() {
        let b = dir.iter().rposition(|&c| c == b'/').map_or(dir, |i| &dir[i + 1..]);
        let mut bl = b.len();
        while bl > 0 && b[bl - 1] == b'/' {
            bl -= 1;
        }
        if bl > 4 && &b[bl - 4..bl] == b".app" {
            bl -= 4;
        }
        if bl == 0 || bl >= libc::PATH_MAX as usize {
            return None;
        }
        name = b[..bl].to_vec();
    }
    let mut out = dir.to_vec();
    out.extend_from_slice(b"/Contents/MacOS/");
    out.extend_from_slice(&name);
    let is_file = std::fs::metadata(OsStr::from_bytes(&out)).is_ok_and(|m| m.is_file());
    (!out.is_empty() && out.len() < n && is_file).then_some(out)
}
