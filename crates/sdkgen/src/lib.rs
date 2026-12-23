//! The parts of sdkgen, and the libclang bindings it shares with steamgen.

pub mod cl;
pub mod classify;
pub mod config;
pub mod exports;
pub mod host;
pub mod layout;
pub mod notation;
pub mod output;
pub mod overrides;
pub mod parse;
pub mod tbd;

/// Prints `<tool>: <message>` to standard error and exits with status 1, as the C `die` of each tool did.
pub fn die_with(tool: &str, args: std::fmt::Arguments<'_>) -> ! {
    eprint!("{tool}: {args}");
    std::process::exit(1)
}

/// sdkgen's `die`: the message gets a newline of its own.
#[macro_export]
macro_rules! die {
    ($($arg:tt)*) => {
        $crate::die_with("sdkgen", format_args!("{}\n", format_args!($($arg)*)))
    };
}

/// C `atoi`: optional leading white space, an optional sign, then decimal digits; anything else is 0.
pub fn atoi(s: &str) -> i32 {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() && matches!(b[i], b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r') {
        i += 1;
    }
    let mut neg = false;
    if i < b.len() && (b[i] == b'-' || b[i] == b'+') {
        neg = b[i] == b'-';
        i += 1;
    }
    let mut v: i32 = 0;
    while i < b.len() && b[i].is_ascii_digit() {
        v = v.wrapping_mul(10).wrapping_add(i32::from(b[i] - b'0'));
        i += 1;
    }
    if neg { v.wrapping_neg() } else { v }
}
