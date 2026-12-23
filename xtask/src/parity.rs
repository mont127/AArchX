//! `cargo xtask parity <C tree>`: what the C AArchX has that the Rust one lost.
//!
//! It reads both sources as text and asks three things: every C function another file could call has a Rust one of
//! the same name (or the one crates/ocerz/port-map.tsv gives), every `OCERZ_*` name in a C string is in a Rust
//! string, and so is every piece of every message between its conversions.  What is missing on purpose is in
//! `EXPECTED`, with the reason.  Text is all it compares: that the two behave alike is for the gates.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

/// Parts of C messages the Rust tree has no counterpart of, or puts together from pieces, and why.
const EXPECTED: &[(&str, &str)] = &[
    ("no memory", "an allocation that fails ends a Rust program by itself"),
    ("out of memory", "the same"),
    ("cannot order %d guest classes", "only for want of memory"),
    ("no generic crossing yet", "C could not reach it either"),
    (
        "(make FEX=<dir> builds it in)",
        "cargo builds it in now, and the message says so",
    ),
    (
        "inplace names",
        "apidb.rs has one message for inplace and struct records",
    ),
    ("inplace binds argument", "the same"),
    ("struct binds argument", "the same"),
    ("_AudioUnitSetProperty", "bridge.rs puts the function's name in"),
    ("_AudioComponentRegister has no", "the same"),
    ("_dyld_lazy_load(", "the same"),
    ("): tried:", "dyld/part2.rs puts the call it is about in"),
    ("reprieve page=", "jit/part6.rs puts the kind of reprieve in"),
    ("Method cannot cross:", "objcbridge.rs puts the function's name in"),
    ("setImplementation cannot cross:", "the same"),
    ("OBJCLOG[%d] define", "the objclog macro puts the front in"),
    ("|fopen|fdopen|", "m32_bridge.rs has a list of names"),
    ("HIViewConvertPoint", "C loads it and never calls it"),
    ("  desc[", "syscall/part2.rs puts the indent in"),
];

fn sources(dir: &Path, kinds: &[&str], out: &mut Vec<PathBuf>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            sources(&p, kinds, out);
        } else if p.extension().is_some_and(|x| kinds.iter().any(|k| x == *k)) {
            out.push(p);
        }
    }
    out.sort();
}

/// A source file without its comments, and its string literals without their escapes.
#[derive(Default)]
struct Text {
    code: String,
    strings: Vec<String>,
}

fn escape(c: &[u8], i: &mut usize, s: &mut Vec<u8>) {
    *i += 1;
    let e = c.get(*i).copied().unwrap_or(b'\\');
    *i += 1;
    match e {
        b'n' => s.push(b'\n'),
        b't' => s.push(b'\t'),
        b'r' => s.push(b'\r'),
        b'\n' => {
            while c.get(*i).is_some_and(u8::is_ascii_whitespace) {
                *i += 1;
            }
        }
        b'x' | b'0'..=b'7' => {
            while c.get(*i).is_some_and(u8::is_ascii_hexdigit) {
                *i += 1;
            }
            s.push(1);
        }
        e => s.push(e),
    }
}

/// Splits `src` into code and strings.  In C, neighbouring literals are one, and so are those with only a macro
/// such as PRIx64 between them.
fn read(src: &str, rust: bool) -> Text {
    let c = src.as_bytes();
    let (mut i, mut t) = (0, Text::default());
    let mut code = Vec::with_capacity(c.len());
    let mut since: Option<usize> = None; // where the code after the last string began
    while i < c.len() {
        if c[i..].starts_with(b"//") {
            while i < c.len() && c[i] != b'\n' {
                i += 1;
            }
        } else if c[i..].starts_with(b"/*") {
            i += 2;
            while i < c.len() && !c[i..].starts_with(b"*/") {
                i += 1;
            }
            i += 2;
        } else if c[i] == b'\'' {
            // a character, or in Rust a lifetime
            let end = if c.get(i + 1) == Some(&b'\\') {
                c[i + 2..].iter().skip(1).position(|&b| b == b'\'').map(|n| i + 4 + n)
            } else {
                (1..=4).find(|n| c.get(i + 1 + n) == Some(&b'\'')).map(|n| i + 2 + n)
            };
            code.push(b'\'');
            i = end.unwrap_or(i + 1);
        } else if rust && c[i] == b'r' && c.get(i + 1).is_some_and(|b| b"\"#".contains(b)) && raw(c, i).is_some() {
            let (from, to, next) = raw(c, i).unwrap_or_default();
            t.strings.push(String::from_utf8_lossy(&c[from..to]).into_owned());
            i = next;
        } else if c[i] == b'"' {
            i += 1;
            let mut s = Vec::new();
            while i < c.len() && c[i] != b'"' {
                if c[i] == b'\\' {
                    escape(c, &mut i, &mut s);
                } else {
                    s.push(c[i]);
                    i += 1;
                }
            }
            i += 1;
            let s = String::from_utf8_lossy(&s).into_owned();
            let joins = !rust
                && since.is_some_and(|n: usize| {
                    code[n..]
                        .iter()
                        .all(|b| b.is_ascii_alphanumeric() || b.is_ascii_whitespace() || *b == b'_')
                });
            match t.strings.last_mut() {
                Some(last) if joins => last.push_str(&s),
                _ => t.strings.push(s),
            }
            // what a C compiler includes, checks or assembles is no message
            let line = String::from_utf8_lossy(&code[code.iter().rposition(|b| *b == b'\n').map_or(0, |n| n + 1)..]);
            let directive = ["#include", "#import", "#pragma"]
                .iter()
                .any(|d| line.trim_start().starts_with(d));
            let after = String::from_utf8_lossy(&code[code.iter().rposition(|b| b";{}".contains(b)).unwrap_or(0)..]);
            if !rust && (directive || ["_Static_assert", "__asm", "asm "].iter().any(|w| after.contains(w))) {
                t.strings.pop();
            }
            code.push(b' ');
            since = Some(code.len());
        } else {
            code.push(c[i]);
            i += 1;
        }
    }
    t.code = String::from_utf8_lossy(&code).into_owned();
    t
}

/// The bounds of the raw string at `i`, and where the code goes on.
fn raw(c: &[u8], i: usize) -> Option<(usize, usize, usize)> {
    let hashes = c[i + 1..].iter().take_while(|&&b| b == b'#').count();
    let from = i + 2 + hashes;
    if c.get(from - 1) != Some(&b'"') {
        return None;
    }
    let end = [b"\"".as_slice(), &b"################"[..hashes.min(16)]].concat();
    let n = c[from..].windows(end.len()).position(|w| w == end)?;
    Some((from, from + n, from + n + end.len()))
}

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// A declaration without its `__attribute__((...))`s.
fn without_attributes(head: &str) -> String {
    let mut parts = head.split("__attribute__");
    let mut out = parts.next().unwrap_or_default().to_string();
    for part in parts {
        let mut depth = 0;
        let end = part.find(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            c == ')' && depth == 0
        });
        out.push_str(end.map_or("", |e| &part[e + 1..]));
    }
    out
}

/// The functions a C file defines and does not keep to itself.
fn c_functions(code: &str) -> Vec<String> {
    let (mut out, mut depth, mut head) = (Vec::new(), 0usize, String::new());
    // one side of every #if, so that braces pair up
    let mut sides = Vec::new();
    let lines = code.lines().filter(|l| {
        let l = l.trim_start().strip_prefix('#').map(str::trim_start);
        match l {
            Some(d) if d.starts_with("if") => sides.push(true),
            Some(d) if d.starts_with("el") => sides.iter_mut().last().into_iter().for_each(|s| *s = false),
            Some(d) if d.starts_with("endif") => drop(sides.pop()),
            _ => {}
        }
        l.is_none() && sides.iter().all(|s| *s)
    });
    for ch in lines.flat_map(|l| l.chars().chain(['\n'])) {
        match ch {
            '{' => {
                let h = without_attributes(&head);
                let h = h.trim();
                let quiet = ["static", "typedef", "struct", "union", "enum"];
                let own = h.split_whitespace().next().is_some_and(|w| !quiet.contains(&w));
                if depth == 0
                    && own
                    && !h.contains('=')
                    && h.ends_with(')')
                    && let Some(name) = h
                        .split('(')
                        .next()
                        .and_then(|n| n.split(|c| !word(c)).rfind(|w| !w.is_empty()))
                    && name.contains(|c: char| c.is_ascii_lowercase())
                // not a macro that makes functions
                {
                    out.push(name.to_string());
                }
                depth += 1;
                head.clear();
            }
            '}' => {
                depth = depth.saturating_sub(1);
                head.clear();
            }
            ';' => head.clear(),
            _ if depth == 0 => head.push(ch),
            _ => {}
        }
    }
    out
}

/// The words of `text` that begin with `prefix`.
fn words<'a>(text: &'a str, prefix: &'a str) -> impl Iterator<Item = &'a str> {
    text.split(|c| !word(c))
        .filter(move |w| w.starts_with(prefix) && w.len() > prefix.len())
}

/// The literal pieces of a printf format: what is between the conversions, a line at a time.
fn c_pieces(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let (mut out, mut now, mut i) = (Vec::new(), String::new(), 0);
    while i < c.len() {
        if c[i] == '%' && c.get(i + 1) == Some(&'%') {
            now.push('%');
            i += 2;
        } else if c[i] == '%' {
            i += 1;
            while i < c.len() && "0123456789.*-+ #'hlzjtqL".contains(c[i]) {
                i += 1;
            }
            i += 1;
            out.push(std::mem::take(&mut now));
        } else if c[i].is_control() {
            i += 1;
            out.push(std::mem::take(&mut now));
        } else {
            now.push(c[i]);
            i += 1;
        }
    }
    out.push(now);
    out
}

/// A Rust format's literal text, with a control character for each placeholder.
fn rust_text(s: &str) -> String {
    let (mut out, mut it) = (String::new(), s.chars().peekable());
    while let Some(c) = it.next() {
        match c {
            '{' | '}' if it.peek() == Some(&c) => {
                it.next();
                out.push(c);
            }
            '{' if it.peek().is_some_and(|n| word(*n) || ":}".contains(*n)) => {
                for n in it.by_ref() {
                    if n == '}' {
                        break;
                    }
                }
                out.push('\u{1}');
            }
            c => out.push(c),
        }
    }
    out
}

/// A piece without what a helper of the Rust tree puts before it: `ocerz: `, the part speaking, a bracket closed.
fn body(piece: &str) -> &str {
    let mut s = piece.trim_start_matches(|c: char| "]):/\", ".contains(c));
    for _ in 0..3 {
        match s.split_once(": ") {
            Some((who, rest)) if !who.contains(' ') => s = rest,
            _ => break,
        }
    }
    s
}

pub fn parity(root: &Path, c_tree: &Path) -> bool {
    let (mut c_files, mut rust_files) = (Vec::new(), Vec::new());
    sources(&c_tree.join("src"), &["c", "m", "cpp"], &mut c_files);
    sources(&root.join("crates/ocerz/src"), &["rs"], &mut rust_files);
    if c_files.is_empty() || rust_files.is_empty() {
        eprintln!("xtask: parity: no C sources in {}", c_tree.join("src").display());
        return false;
    }
    // a C line that goes on with a backslash is one line
    let load = |p: &PathBuf, rust| {
        let text = fs::read_to_string(p).unwrap_or_default();
        read(&if rust { text } else { text.replace("\\\n", " ") }, rust)
    };

    let map = fs::read_to_string(root.join("crates/ocerz/port-map.tsv")).unwrap_or_default();
    let renamed: BTreeMap<&str, &str> = map
        .lines()
        .filter_map(|l| {
            let mut f = l.split('\t');
            Some((f.next()?, f.next()?.rsplit("::").next()?))
        })
        .collect();
    let (mut functions, mut names, mut messages) = (BTreeSet::new(), BTreeSet::new(), String::new());
    for f in &rust_files {
        let t = load(f, true);
        // a macro makes some of them, so any use of the name will do: without the function it would not compile
        functions.extend(t.code.split(|c| !word(c)).filter(|w| !w.is_empty()).map(String::from));
        for s in &t.strings {
            names.extend(words(s, "OCERZ_").map(String::from));
            // as a format, and as it stands: a signature's braces are no placeholders
            messages.push_str(&rust_text(s));
            messages.push('\u{2}');
            messages.push_str(s);
            messages.push('\u{2}');
        }
        names.extend(words(&t.code, "OCERZ_").map(String::from));
    }

    let mut lost: Vec<(String, String, String)> = Vec::new();
    let (mut n_functions, mut n_names, mut n_pieces, mut excused) = (0, BTreeSet::new(), 0, BTreeSet::new());
    for f in &c_files {
        let t = load(f, false);
        let file = f.file_name().unwrap_or_default().to_string_lossy().into_owned();
        for name in c_functions(&t.code) {
            n_functions += 1;
            let short = |p| name.strip_prefix(p).unwrap_or(&name);
            let there = [&name, short("ocerz_"), short("m32_"), short("m32_objc_")]
                .iter()
                .any(|n| functions.contains(*n))
                || renamed.get(name.as_str()).is_some_and(|n| functions.contains(*n));
            if !there {
                lost.push(("function".into(), file.clone(), name));
            }
        }
        for s in &t.strings {
            for name in words(s, "OCERZ_") {
                if n_names.insert(name.to_string()) && !names.contains(name) {
                    lost.push(("name".into(), file.clone(), name.to_string()));
                }
            }
            if let Some(i) = EXPECTED.iter().position(|(part, _)| s.contains(part)) {
                excused.insert(i);
                continue;
            }
            for piece in c_pieces(s) {
                let piece = piece.trim();
                if piece.chars().filter(char::is_ascii_alphabetic).count() >= 4 {
                    n_pieces += 1;
                    if !messages.contains(piece) && !messages.contains(body(piece)) {
                        lost.push(("message".into(), file.clone(), piece.to_string()));
                    }
                }
            }
        }
    }
    for (kind, file, what) in &lost {
        println!("{kind} missing from the Rust tree: {file}: {what}");
    }
    println!(
        "parity: {n_functions} functions, {} OCERZ_ names, {n_pieces} pieces of messages; {} missing",
        n_names.len(),
        lost.len()
    );
    for (i, (part, _)) in EXPECTED.iter().enumerate() {
        if !excused.contains(&i) {
            println!("parity: EXPECTED still lists \"{part}\", which the C tree no longer says");
        }
    }
    lost.is_empty()
}
