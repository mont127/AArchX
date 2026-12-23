//! Decoder length cross-validation against the host toolchain: every row of tests/corpus/corpus.inc is decoded and its
//! reported length checked against what the host x86_64 assembler actually emitted.

use ocerz::decode::{X86Insn, decode};

const CORPUS: &str = include_str!("../../../tests/corpus/corpus.inc");

fn number(s: &str) -> usize {
    match s.strip_prefix("0x") {
        Some(hex) => usize::from_str_radix(hex, 16).unwrap(),
        None => s.parse().unwrap(),
    }
}

#[test]
fn lengths() {
    let mut failures = Vec::new();
    let mut count = 0;
    for line in CORPUS.lines().filter(|l| l.starts_with("X(\"")) {
        let body = &line[3..line.rfind(')').unwrap()];
        let (mnem, rest) = body.split_once('"').unwrap();
        let mut fields = rest.split(',').map(str::trim).filter(|f| !f.is_empty()).map(number);
        let len = fields.next().unwrap();
        let bytes: Vec<u8> = fields.map(|b| b as u8).collect();
        let mut buf = [0u8; 15];
        buf[..bytes.len()].copy_from_slice(&bytes);
        count += 1;
        // SAFETY: an instruction record of integers, valid zeroed; a 15-byte buffer.
        let mut out: X86Insn = unsafe { core::mem::zeroed() };
        // SAFETY: as above.
        let rc = unsafe { decode(buf.as_ptr(), buf.len(), 0x1_4000_0000, &mut out) };
        if rc != ocerz::types::OK {
            failures.push(format!("{mnem} {bytes:02x?}: decode rc={rc}, expected len {len}"));
        } else if usize::from(out.len) != len {
            failures.push(format!("{mnem} {bytes:02x?}: len got={} expected={len}", out.len));
        }
    }
    assert!(count > 500, "only {count} corpus rows parsed");
    assert!(
        failures.is_empty(),
        "{}/{count} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
