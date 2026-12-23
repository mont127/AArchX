//! The canonical record and the row checks of the i386 decoder tests.

use core::ffi::CStr;
use ocerz::decode::{X86Insn, decode, decode_mode, op_name};
use ocerz::types::OK;

pub struct Case32 {
    pub mode32: i32,
    pub rip: u64,
    pub note: &'static str,
    pub capstone: &'static str,
    pub bytes: &'static [u8],
    pub want: &'static str,
}

/// Decodes `code` with `decode_mode`: (rc, record).
pub fn mode(code: &[u8], rip: u64, mode32: i32) -> (i32, X86Insn) {
    // SAFETY: a record of integers, valid zeroed; the slice's bytes.
    unsafe {
        let mut insn: X86Insn = core::mem::zeroed();
        let rc = decode_mode(code.as_ptr(), code.len(), rip, &mut insn, mode32);
        (rc, insn)
    }
}

pub fn name(op: u32) -> &'static str {
    // SAFETY: a static name.
    unsafe { CStr::from_ptr(op_name(op)).to_str().unwrap() }
}

/// The bytes of a plain record.
pub fn raw<T>(v: &T) -> &[u8] {
    // SAFETY: a record made from a zeroed one, its bytes all initialized.
    unsafe { core::slice::from_raw_parts(core::ptr::from_ref(v).cast(), size_of::<T>()) }
}

/// Every field the decoder fills in.
fn render(i: &X86Insn) -> String {
    let mut s = format!(
        "op={} len={} opsize={} addrsize={} seg={} rep={} lock={} cc={} nops={}",
        name(i.op.into()),
        i.len,
        i.opsize,
        i.addrsize,
        i.seg,
        i.rep,
        i.lock,
        i.cc,
        i.nops
    );
    for (n, o) in i.ops.iter().take(usize::from(i.nops.min(3))).enumerate() {
        s += &format!(
            " | op{n} kind={} reg={} size={} high8={} base={} index={} scale={} riprel={} disp={} imm={:#x}",
            o.kind, o.reg, o.size, o.high8, o.base, o.index, o.scale, o.riprel, o.disp, o.imm
        );
    }
    // C's %#llx prints zero without the prefix, the rows were made with a literal 0x
    s.replace("imm=0x0x", "imm=0x")
}

pub fn run_case(c: &Case32, fails: &mut Vec<String>) {
    let (rc, insn) = mode(c.bytes, c.rip, c.mode32);
    let tag = format!("[{}] {}", if c.mode32 != 0 { "32" } else { "64" }, c.note);
    let want_len = c
        .capstone
        .rsplit_once('(')
        .and_then(|(_, n)| n.trim_end_matches(')').parse::<i32>().ok());
    if rc != OK {
        fails.push(format!("{tag}: decode returned {rc}"));
    } else if i32::from(insn.mode32) != c.mode32 {
        fails.push(format!("{tag}: insn.mode32 = {}", insn.mode32));
    } else if want_len != Some(insn.len.into()) {
        fails.push(format!(
            "{tag}: len {}, capstone says {want_len:?} ({})",
            insn.len, c.capstone
        ));
    } else {
        let got = render(&insn);
        if got != c.want {
            fails.push(format!(
                "{tag}\n  capstone: {}\n  want: {}\n  got:  {got}",
                c.capstone, c.want
            ));
        }
    }
}

/// `decode` is `decode_mode` with mode32 0, over every two-byte start.
pub fn check_default_entry(fails: &mut Vec<String>) {
    let mut code = [
        0, 0, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa, 0xbb, 0xcc, 0xdd, 0xee,
    ];
    let mut bad = 0;
    for i in 0..=0xffffu32 {
        code[0] = i as u8;
        code[1] = (i >> 8) as u8;
        // SAFETY: a record of integers, valid zeroed; 16 readable bytes.
        let (ra, a) = unsafe {
            let mut a: X86Insn = core::mem::zeroed();
            (decode(code.as_ptr(), code.len(), 0x1_4000_1000, &mut a), a)
        };
        let (rb, b) = mode(&code, 0x1_4000_1000, 0);
        if ra != rb || raw(&a) != raw(&b) {
            fails.push(format!(
                "default entry: {:02x} {:02x} diverges from mode32=0",
                code[0], code[1]
            ));
            bad += 1;
        } else if ra == OK && a.mode32 != 0 {
            fails.push(format!(
                "default entry: {:02x} {:02x} reports mode32={}",
                code[0], code[1], a.mode32
            ));
            bad += 1;
        }
        if bad > 4 {
            break;
        }
    }
}
