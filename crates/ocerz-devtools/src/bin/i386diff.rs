//! i386diff -- 32-bit (i386) decode conformance harness.
//!
//! Sibling of tools/decodiff.c, and deliberately the opposite kind of gate:
//! decodiff proves a decoder patch changed NOTHING in 64-bit mode, by
//! self-comparison of two trees with no external truth needed; i386diff
//! measures how much of 32-bit mode ocerz decodes CORRECTLY, against an
//! external oracle (capstone CS_MODE_32).  Like decodiff it is native arm64.
//!
//! This half only sweeps and records what ocerz's decoder says.  The oracle,
//! the comparison and the classified report live in tools/i386diff.py, and the
//! two halves are wired together by tools/i386diff.sh.  The sweep parameters
//! (opening widths, tails, EIP) are printed by `i386diff params` so python
//! reconstructs byte-for-byte the same probes from a single source of truth.
//!
//! ```text
//! i386diff params              -- sweep parameters, key=value, for python
//! i386diff names               -- "<id> <name>" for every operation
//! i386diff sweep 32 <out.bin>  -- sweep in 32-bit mode, write records
//!                                 (trailing "quick" = 2-byte openings only)
//! i386diff sweep 64 <out.bin>  -- ditto in 64-bit mode (oracle calibration)
//! i386diff probe <index>       -- print the 16 probe bytes for one index
//! i386diff line 32 <index>     -- decode one probe, human readable
//! i386diff bytes 32 <hex...>   -- decode an ad-hoc byte string
//! i386diff selftest            -- the documented 32-bit oracle answers
//! ```

use std::ffi::{CStr, c_char};
use std::process::ExitCode;

use ocerz::cpu::REG_NONE;
use ocerz::decode::{OP_COUNT, OPK_MEM, OPK_REG, X86Insn, format_insn};
use ocerz_devtools::{OPENINGS, PROBE_LEN, TAIL, decode, name_of, number, opening};

/// Two-byte openings, with a tail of their own, come after the three-byte ones.
const PAIRS: u32 = 1 << 16;
const PROBES: u32 = OPENINGS + PAIRS;
const PAIR_TAIL: [u8; 14] = [
    0x37, 0xf1, 0x2a, 0x5c, 0xd3, 0x08, 0xe6, 0x9b, 0x4f, 0xa7, 0x60, 0x13, 0xbe, 0xc5,
];
const EIP32: u64 = 0x0040_1000;
const RIP64: u64 = 0x1_4000_1000;
const ENTRY: &str = "ocerz_decode_mode(code, avail, rip, out, mode32)";
const REC_SIZE: usize = 8;
const NOP: u8 = 0x90;

fn probe(i: u32) -> [u8; PROBE_LEN] {
    let Some(pair) = i.checked_sub(OPENINGS) else {
        return opening(i);
    };
    let mut code = [0; PROBE_LEN];
    code[..2].copy_from_slice(&pair.to_le_bytes()[..2]);
    code[2..].copy_from_slice(&PAIR_TAIL);
    code
}

const RIP_RELATIVE: u8 = 1;
const ADDR16: u8 = 2;
const WIDE: u8 = 4;
const HIGH8: u8 = 8;
const MEMORY: u8 = 16;

/// What the oracle's answer is compared by, besides the length and the operation.
fn shape(insn: &X86Insn) -> u8 {
    let mut f = 0;
    for o in insn.ops.iter().take(usize::from(insn.nops)) {
        if o.high8 != 0 {
            f |= HIGH8;
        }
        if u32::from(o.kind) == OPK_REG && o.size == 8 {
            f |= WIDE;
        }
        if u32::from(o.kind) != OPK_MEM {
            continue;
        }
        f |= MEMORY;
        if o.riprel != 0 {
            f |= RIP_RELATIVE;
        } else if u32::from(o.base) != REG_NONE || u32::from(o.index) != REG_NONE {
            f |= match insn.addrsize {
                2 => ADDR16,
                8 => WIDE,
                _ => 0,
            };
        }
    }
    f
}

/// One record: status, length, shape, a pad byte, the operation (or the error code, negated) and a pad word.
fn record(code: &[u8; PROBE_LEN], ip: u64, mode32: bool) -> [u8; REC_SIZE] {
    let (status, len, shape, op) = match decode(code, ip, mode32) {
        Ok(insn) => (1, insn.len, shape(&insn), insn.op),
        Err(rc) => (0, 0, 0, rc.wrapping_neg() as u16),
    };
    let op = op.to_le_bytes();
    [status, len, shape, 0, op[0], op[1], 0, 0]
}

fn sweep(mode32: bool, path: &str, quick: bool) -> ExitCode {
    let ip = if mode32 { EIP32 } else { RIP64 };
    let skipped = if quick { OPENINGS } else { 0 };
    let mut out = vec![0; skipped as usize * REC_SIZE];
    out.extend((skipped..PROBES).flat_map(|i| record(&probe(i), ip, mode32)));
    if let Err(e) = std::fs::write(path, out) {
        eprintln!("{path}: {e}");
        return ExitCode::FAILURE;
    }
    let bits = if mode32 { 32 } else { 64 };
    eprintln!("i386diff: wrote {PROBES} {bits}-bit records to {path}");
    ExitCode::SUCCESS
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn show(code: &[u8; PROBE_LEN], ip: u64, mode32: bool) {
    let insn = match decode(code, ip, mode32) {
        Err(rc) => return println!("{} : rc={rc}", hex(code)),
        Ok(insn) => insn,
    };
    let mut text = [0 as c_char; 256];
    // SAFETY: a decoded instruction and a buffer of the length given, which the call terminates.
    let text = unsafe {
        format_insn(&insn, text.as_mut_ptr(), text.len());
        CStr::from_ptr(text.as_ptr())
    };
    println!(
        "{} : len={} op={} opsize={} addrsize={} seg={} rep={} lock={} shape={} : {}",
        hex(code),
        insn.len,
        name_of(u32::from(insn.op)),
        insn.opsize,
        insn.addrsize,
        insn.seg,
        insn.rep,
        insn.lock,
        shape(&insn),
        text.to_string_lossy()
    );
}

/// The bytes of a hexadecimal string, whatever separates them, padded with NOPs; None if it has none.
fn hex_bytes(s: &str) -> Option<[u8; PROBE_LEN]> {
    let digits: Vec<u8> = s.chars().filter_map(|c| c.to_digit(16)).map(|d| d as u8).collect();
    let mut code = [NOP; PROBE_LEN];
    let pairs = digits.as_chunks::<2>().0.iter().map(|d| d[0] << 4 | d[1]);
    let n = code.iter_mut().zip(pairs).map(|(c, b)| *c = b).count();
    (n > 0).then_some(code)
}

const SELF: [(&str, &str); 14] = [
    ("60", "pushal, len 1"),
    ("61", "popal, len 1"),
    ("37", "aaa, len 1"),
    ("40", "inc eax, len 1"),
    ("a118000000", "mov eax,[0x18], len 5"),
    ("64a118000000", "mov eax,fs:[0x18], len 6 -- the TEB read"),
    ("ff20", "jmp dword ptr [eax], len 2"),
    ("66ffe0", "jmp ax, len 3"),
    ("e800000000", "call rel32, len 5"),
    ("66e80000", "call rel16, len 4"),
    ("9a1122334455", "lcall far ptr, len 7"),
    ("62c0", "bound, len 2"),
    ("c400", "les, len 2"),
    ("d40a", "aam 0xa, len 2"),
];

fn params() {
    println!("sweep3_bits={}", OPENINGS.ilog2());
    println!("sweep2_bits={}", PAIRS.ilog2());
    println!("probe_n={PROBES}");
    println!("probe_len={PROBE_LEN}");
    println!("tail_a={}", hex(&TAIL));
    println!("tail_b={}", hex(&PAIR_TAIL));
    println!("eip32={EIP32:x}");
    println!("rip64={RIP64:x}");
    println!("entry={ENTRY}");
    println!("entry_is_real=1");
    println!("rec_size={REC_SIZE}");
}

/// The probe an index on the command line names.
fn indexed(index: &str) -> Result<[u8; PROBE_LEN], ExitCode> {
    match number(index) {
        Some(i) if i < PROBES => Ok(probe(i)),
        _ => {
            eprintln!("index out of range");
            Err(ExitCode::from(2))
        }
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let ip_of = |mode: &str| if mode == "32" { (EIP32, true) } else { (RIP64, false) };
    match args[..] {
        ["params", ..] => params(),
        ["names", ..] => (0..OP_COUNT).for_each(|i| println!("{i} {}", name_of(i))),
        ["sweep", mode, path, ref rest @ ..] => return sweep(mode == "32", path, rest.first() == Some(&"quick")),
        ["probe", index, ..] => match indexed(index) {
            Ok(code) => println!("{}", hex(&code)),
            Err(code) => return code,
        },
        ["line", mode, index, ..] => match indexed(index) {
            Ok(code) => {
                let (ip, mode32) = ip_of(mode);
                show(&code, ip, mode32);
            }
            Err(code) => return code,
        },
        ["bytes", mode, bytes, ..] => {
            let Some(code) = hex_bytes(bytes) else {
                eprintln!("no hex bytes");
                return ExitCode::from(2);
            };
            let (ip, mode32) = ip_of(mode);
            show(&code, ip, mode32);
        }
        ["selftest", ..] => {
            println!("entry: {ENTRY}");
            for (bytes, want) in SELF {
                print!("  want {want:<42} got ");
                show(&hex_bytes(bytes).unwrap_or([NOP; PROBE_LEN]), EIP32, true);
            }
        }
        _ => {
            eprintln!(
                "usage: i386diff params | names | sweep <32|64> <out.bin> [quick]\n\
                 \x20      i386diff probe <index> | line <32|64> <index>\n\
                 \x20      i386diff bytes <32|64> <hex> | selftest"
            );
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
