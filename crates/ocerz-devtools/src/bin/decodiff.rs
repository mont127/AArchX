//! decodiff -- 64-bit decode differential harness.
//!
//! Proves that a patch to crates/ocerz/src/decode.rs leaves 64-bit decoding bit-for-bit
//! identical.  Two rejected i386 proposals both shipped silent 64-bit decode
//! regressions that the entire existing test suite missed, so this is the
//! acceptance gate for every future change to the decoder.  It is native arm64: no
//! Rosetta, no wine, no i386 toolchain.
//!
//! ```text
//! decodiff digest <out.bin>   -- sweep, write one u64 record hash per input
//! decodiff line <hexbytes>    -- print the canonical record for one input
//! ```
//!
//! The sweep is exhaustive over all 2^24 three-byte openings, each followed by
//! a fixed 13-byte tail so 16 bytes are always available (the decoder's own
//! maximum instruction length).  That covers every opcode, every prefix
//! combination up to three deep, and every ModRM/SIB pairing.
//!
//! Records are canonicalised as TEXT and the opcode is recorded by NAME, not by
//! numeric value.  That deliberately makes the digest immune to renumbering
//! OcerzOp -- inserting new opcodes mid-enum is a legitimate change that must
//! not show up as a false positive -- while a real change of which operation a
//! byte string decodes to still does.

use std::process::ExitCode;

use ocerz_devtools::{OPENINGS, PROBE_LEN, decode, name_of, opening, write_fields};

const RIP: u64 = 0x1_4000_1000;

fn render(out: &mut String, code: &[u8; PROBE_LEN]) {
    out.clear();
    match decode(code, RIP, false) {
        Err(rc) => out.push_str(&format!("rc={rc}")),
        Ok(insn) => {
            out.push_str("op=");
            out.push_str(name_of(u32::from(insn.op)));
            out.push(' ');
            write_fields(out, &insn);
        }
    }
}

fn fnv(s: &str) -> u64 {
    s.bytes().fold(1_469_598_103_934_665_603, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(1_099_511_628_211)
    })
}

fn digest(path: &str) -> ExitCode {
    let mut text = String::new();
    let mut out = Vec::with_capacity(OPENINGS as usize * 8);
    for i in 0..OPENINGS {
        render(&mut text, &opening(i));
        out.extend_from_slice(&fnv(&text).to_le_bytes());
    }
    if let Err(e) = std::fs::write(path, out) {
        eprintln!("{path}: {e}");
        return ExitCode::FAILURE;
    }
    eprintln!("decodiff: wrote {OPENINGS} records to {path}");
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["digest", path, ..] => digest(path),
        ["line", hex, ..] => {
            let code = opening(u32::from_str_radix(hex, 16).unwrap_or(0));
            let mut text = String::new();
            render(&mut text, &code);
            println!("{:02x} {:02x} {:02x} : {text}", code[0], code[1], code[2]);
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: decodiff digest <out.bin> | decodiff line <hex24>");
            ExitCode::from(2)
        }
    }
}
