//! What the decoder tools share: decoding a byte string, and writing the result in full.

use std::ffi::CStr;
use std::fmt::Write;

use ocerz::decode::{X86Insn, decode_mode, op_name};
use ocerz::types::OK;

/// The decoder's longest instruction, and so how many bytes every probe has.
pub const PROBE_LEN: usize = 16;

/// What follows the three bytes a sweep counts through, so that every probe has all the bytes it may need.
pub const TAIL: [u8; 13] = [
    0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd,
];

/// The number of three-byte openings.
pub const OPENINGS: u32 = 1 << 24;

/// Opening number `i`: its three bytes, lowest first, then the tail.
pub fn opening(i: u32) -> [u8; PROBE_LEN] {
    let mut code = [0; PROBE_LEN];
    code[..3].copy_from_slice(&i.to_le_bytes()[..3]);
    code[3..].copy_from_slice(&TAIL);
    code
}

/// Decodes a probe, or answers the decoder's error code.
pub fn decode(code: &[u8; PROBE_LEN], ip: u64, mode32: bool) -> Result<X86Insn, i32> {
    let mut insn = X86Insn::default();
    // SAFETY: the bytes and the instruction are live locals, and the length is the bytes' own.
    match unsafe { decode_mode(code.as_ptr(), code.len(), ip, &mut insn, i32::from(mode32)) } {
        OK => Ok(insn),
        rc => Err(rc),
    }
}

/// The name of an operation number.
pub fn name_of(op: u32) -> &'static str {
    // SAFETY: the names are static NUL-terminated strings.
    unsafe { CStr::from_ptr(op_name(op)) }.to_str().unwrap_or("?")
}

/// Appends every field of a decoded instruction, the operation by name.
pub fn write_fields(out: &mut String, insn: &X86Insn) {
    let _ = write!(
        out,
        "len={} opsize={} addrsize={} rep={} lock={} seg={} cc={} nops={}",
        insn.len, insn.opsize, insn.addrsize, insn.rep, insn.lock, insn.seg, insn.cc, insn.nops
    );
    for (i, o) in insn.ops.iter().take(usize::from(insn.nops)).enumerate() {
        let _ = write!(
            out,
            " |{i} k={} r={} sz={} h8={} b={} ix={} sc={} rip={} d={} imm={}",
            o.kind, o.reg, o.size, o.high8, o.base, o.index, o.scale, o.riprel, o.disp, o.imm
        );
    }
}

/// C `strtoul`'s reading of a number given as an argument: decimal, 0x hexadecimal or 0 octal.
pub fn number(s: &str) -> Option<u32> {
    let s = s.trim_start();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u32::from_str_radix(hex, 16).ok();
    }
    match s.strip_prefix('0') {
        Some(octal) if !octal.is_empty() => u32::from_str_radix(octal, 8).ok(),
        _ => s.parse().ok(),
    }
}
