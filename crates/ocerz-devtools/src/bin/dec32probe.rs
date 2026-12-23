//! dec32probe -- read hex instruction bytes, print one canonical decode record.
//!
//! The i386 counterpart of decodiff: where decodiff proves 64-bit decoding is
//! unchanged, this feeds a real disassembler (capstone CS_MODE_32, driven by
//! tools/dec32-oracle.py) the same byte strings and compares field by field.
//! Native arm64.
//!
//! ```text
//! dec32probe                    -- decode stdin lines in 32-bit mode
//! dec32probe 64                 -- ... in 64-bit mode (A/B on shared paths)
//! dec32probe sweep <M> <out>    -- exhaustive 2^24 length sweep, one byte
//!                                 per three-byte opening (0 == decode
//!                                 error), for dec32-oracle.py's sweep suite
//! ```
//!
//! Each stdin line is whitespace-separated hex bytes; output is one line per
//! input line, either "ERR rc=N" or a canonical field dump.  Inputs are padded
//! to 16 bytes with NOPs so a short test string is never a spurious ETRUNC --
//! the decoder must still report the true length.

use std::io::{BufRead, Write};
use std::process::ExitCode;

use ocerz_devtools::{OPENINGS, PROBE_LEN, decode, name_of, opening, write_fields};

const RIP: u64 = 0x0040_1000;
const NOP: u8 = 0x90;

fn sweep(mode32: bool, path: &str) -> ExitCode {
    let lengths: Vec<u8> = (0..OPENINGS)
        .map(|i| decode(&opening(i), RIP, mode32).map_or(0, |insn| insn.len))
        .collect();
    if let Err(e) = std::fs::write(path, lengths) {
        eprintln!("{path}: {e}");
        return ExitCode::FAILURE;
    }
    let bits = if mode32 { 32 } else { 64 };
    eprintln!("dec32probe: swept {OPENINGS} {bits}-bit openings");
    ExitCode::SUCCESS
}

/// The bytes a line gives, padded with NOPs; None for a line without any.
fn bytes_of(line: &str) -> Option<[u8; PROBE_LEN]> {
    let mut code = [NOP; PROBE_LEN];
    let given = line
        .split_whitespace()
        .map_while(|w| u8::from_str_radix(w.strip_prefix("0x").unwrap_or(w), 16).ok());
    let n = code.iter_mut().zip(given).map(|(c, b)| *c = b).count();
    (n > 0).then_some(code)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    if let ["sweep", mode, path, ..] = args[..] {
        return sweep(mode == "32", path);
    }
    let mode32 = args.first() != Some(&"64");
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines().map_while(Result::ok) {
        let Some(code) = bytes_of(&line) else { continue };
        let text = match decode(&code, RIP, mode32) {
            Err(rc) => format!("ERR rc={rc}"),
            Ok(insn) => {
                let mut fields = String::new();
                write_fields(&mut fields, &insn);
                // the length comes before the operation here
                let (len, rest) = fields.split_once(' ').unwrap_or((&fields, ""));
                format!("OK {len} op={} {rest}", name_of(u32::from(insn.op)))
            }
        };
        // the oracle reads each answer before it asks again
        if writeln!(out, "{text}").and_then(|()| out.flush()).is_err() {
            break;
        }
    }
    ExitCode::SUCCESS
}
