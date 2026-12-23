//! Reading the SDK's text-based dylib stubs.
//!
//! The .tbd reader: version 4 text stubs, every document in a file.
//!
//! A .tbd file is the SDK's stand-in for a library: its install name, the libraries it re-exports and, per set of
//! targets, the symbols it exports.  It is written in a small, regular subset of YAML, and version 4 of that
//! format is the only one the macOS SDKs sdkgen targets carry, so the reader handles exactly that subset and
//! refuses anything else by name rather than guessing.
//!
//! One file may hold several documents.  libSystem.B.tbd carries the stub of every library it re-exports inline
//! after its own, so a reader that stopped at the first document would miss nearly all of libSystem.  Every
//! document is kept, in file order, as a [`TbdDoc`].
//!
//! Within a document the reader keeps only what the generator asks about: the install name, the top-level
//! targets, and the list sections exports, reexports, reexported-libraries and parent-umbrella, each a list of
//! items that carry their own targets.  An item's flow lists - symbols, weak-symbols, thread-local-symbols,
//! objc-classes, objc-eh-types, objc-ivars, libraries - are kept as arrays of strings with YAML's quoting
//! removed, since the quoting exists only because names like 'R8289209$_close' contain a dollar sign.  Any other
//! key is read past.  A flow list may run over as many lines as it likes, and a bracket inside quotes does not
//! close it.
//!
//! The format is line oriented in practice even though it is YAML in name.  A document opens with a line
//! starting --- and closes with a line of three dots.  A key at column zero either holds a scalar or a flow list,
//! like install-name and targets, or opens a section whose items follow, each item introduced by "- " and
//! continued by indented keys.  So a line is read as its indentation, an optional item marker, a key and a
//! value, and a value that opens a flow list without closing it swallows the lines after it until the bracket
//! closes outside quotes.  That is the whole grammar Apple's tapi tool writes, and a line that does not fit it
//! is reported with its number rather than skipped, because a silently dropped section would shrink the export
//! list the generator is supposed to account for in full.  The search for the closing bracket resumes where the
//! previous line left it instead of starting over, because Foundation's symbol list runs for tens of thousands
//! of lines and rescanning it from the opening bracket on every line took a minute and a half.
//!
//! Quoting is YAML's: single quotes double an embedded quote, double quotes take a backslash escape.  Both are
//! stripped so a symbol reads as the linker spells it.  Documents of any tbd-version other than 4 are refused.

pub type TbdList = Vec<String>;

#[derive(Default)]
pub struct TbdItem {
    pub targets: TbdList,
    pub symbols: TbdList,
    pub weak_symbols: TbdList,
    pub tlv_symbols: TbdList,
    pub objc_classes: TbdList,
    pub objc_eh_types: TbdList,
    pub objc_ivars: TbdList,
    pub libraries: TbdList,
    pub umbrella: Option<String>,
}

pub type TbdSection = Vec<TbdItem>;

#[derive(Default)]
pub struct TbdDoc {
    pub install_name: Option<String>,
    pub targets: TbdList,
    pub exports: TbdSection,
    pub reexports: TbdSection,
    pub reexported_libraries: TbdSection,
    pub parent_umbrella: TbdSection,
}

impl TbdDoc {
    /// The install name; `tbd_read` has already refused a document without one.
    pub fn install_name(&self) -> &str {
        self.install_name.as_deref().unwrap_or("")
    }
}

#[derive(Default)]
pub struct TbdFile {
    pub path: String,
    pub docs: Vec<TbdDoc>,
}

fn tbd_fail(path: &str, line: i32, msg: &str) -> String {
    format!("{path}:{line}: {msg}")
}

#[derive(Default)]
struct TbdScan {
    pos: usize,
    depth: i32,
    q: u8,
}

/// C `isspace` in the "C" locale.
fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn tbd_flow_scan(st: &mut TbdScan, s: &[u8]) -> bool {
    let len = s.len();
    let mut i = st.pos;
    while i < len {
        let c = s[i];
        if st.q != 0 {
            if c == st.q {
                if st.q == b'\'' && i + 1 >= len {
                    break;
                }
                if st.q == b'\'' && s[i + 1] == b'\'' {
                    i += 1;
                } else {
                    st.q = 0;
                }
            } else if st.q == b'"' && c == b'\\' {
                if i + 1 >= len {
                    break;
                }
                i += 1;
            }
            i += 1;
            continue;
        }
        if c == b'\'' || c == b'"' {
            st.q = c;
        } else if c == b'[' {
            st.depth += 1;
        } else if c == b']' {
            st.depth -= 1;
            if st.depth == 0 {
                st.pos = i + 1;
                return true;
            }
        }
        i += 1;
    }
    st.pos = i;
    false
}

fn tbd_flow_closed(s: &[u8]) -> bool {
    let mut st = TbdScan::default();
    tbd_flow_scan(&mut st, s)
}

fn tbd_unquote(mut s: &[u8]) -> String {
    while let [c, rest @ ..] = s {
        if is_space(*c) {
            s = rest;
        } else {
            break;
        }
    }
    while let [rest @ .., c] = s {
        if is_space(*c) {
            s = rest;
        } else {
            break;
        }
    }
    let len = s.len();
    if len >= 2 && (s[0] == b'\'' || s[0] == b'"') && s[len - 1] == s[0] {
        let q = s[0];
        let mut d = Vec::with_capacity(len);
        let mut i = 1;
        while i + 1 < len {
            // the first of two single quotes, or the backslash of an escape
            let escape = if q == b'"' {
                s[i] == b'\\'
            } else {
                s[i] == b'\'' && s[i + 1] == b'\''
            };
            if escape && i + 2 < len {
                i += 1;
            }
            d.push(s[i]);
            i += 1;
        }
        return String::from_utf8_lossy(&d).into_owned();
    }
    String::from_utf8_lossy(s).into_owned()
}

fn tbd_parse_flow(s: &[u8], out: &mut TbdList) -> Result<(), ()> {
    let len = s.len();
    let mut i = 0;
    while i < len && is_space(s[i]) {
        i += 1;
    }
    if i >= len || s[i] != b'[' {
        return Err(());
    }
    i += 1;
    loop {
        while i < len && is_space(s[i]) {
            i += 1;
        }
        if i >= len {
            return Err(());
        }
        if s[i] == b']' {
            return Ok(());
        }
        let start = i;
        if s[i] == b'\'' || s[i] == b'"' {
            let q = s[i];
            i += 1;
            while i < len {
                if s[i] == q {
                    if q == b'\'' && i + 1 < len && s[i + 1] == b'\'' {
                        i += 2;
                        continue;
                    }
                    break;
                }
                if q == b'"' && s[i] == b'\\' {
                    i += 1;
                }
                i += 1;
            }
            if i >= len {
                return Err(());
            }
            i += 1;
        } else {
            while i < len && s[i] != b',' && s[i] != b']' {
                i += 1;
            }
        }
        out.push(tbd_unquote(&s[start..i]));
        while i < len && is_space(s[i]) {
            i += 1;
        }
        if i < len && s[i] == b',' {
            i += 1;
        }
    }
}

#[derive(Clone, Copy)]
enum Section {
    Exports,
    Reexports,
    ReexportedLibraries,
    ParentUmbrella,
}

fn tbd_section(key: &[u8]) -> Option<Section> {
    match key {
        b"exports" => Some(Section::Exports),
        b"reexports" => Some(Section::Reexports),
        b"reexported-libraries" => Some(Section::ReexportedLibraries),
        b"parent-umbrella" => Some(Section::ParentUmbrella),
        _ => None,
    }
}

fn section_of(d: &mut TbdDoc, s: Section) -> &mut TbdSection {
    match s {
        Section::Exports => &mut d.exports,
        Section::Reexports => &mut d.reexports,
        Section::ReexportedLibraries => &mut d.reexported_libraries,
        Section::ParentUmbrella => &mut d.parent_umbrella,
    }
}

fn tbd_item_list<'a>(it: &'a mut TbdItem, key: &[u8]) -> Option<&'a mut TbdList> {
    match key {
        b"targets" => Some(&mut it.targets),
        b"symbols" => Some(&mut it.symbols),
        b"weak-symbols" => Some(&mut it.weak_symbols),
        b"thread-local-symbols" => Some(&mut it.tlv_symbols),
        b"objc-classes" => Some(&mut it.objc_classes),
        b"objc-eh-types" => Some(&mut it.objc_eh_types),
        b"objc-ivars" => Some(&mut it.objc_ivars),
        b"libraries" => Some(&mut it.libraries),
        _ => None,
    }
}

/// Reads every document of the .tbd at `path`.  The error is `path:line: message`.
pub fn tbd_read(path: &str) -> Result<TbdFile, String> {
    let mut out = TbdFile {
        path: path.to_string(),
        docs: Vec::new(),
    };
    let text = std::fs::read(path).map_err(|e| {
        let _ = e;
        tbd_fail(path, 0, "cannot open")
    })?;

    let mut doc: Option<usize> = None;
    let mut sec: Option<Section> = None;
    let mut item: Option<usize> = None;
    let mut lineno: i32 = 0;
    let mut acc: Vec<u8> = Vec::new();
    let mut p = 0usize;
    let size = text.len();

    while p < size {
        let eol = text[p..].iter().position(|&b| b == b'\n');
        let len = eol.unwrap_or(size - p);
        let line = &text[p..p + len];
        p = if eol.is_some() { p + len + 1 } else { p + len };
        lineno += 1;
        let startline = lineno;

        if len >= 3 && &line[..3] == b"---" {
            out.docs.push(TbdDoc::default());
            doc = Some(out.docs.len() - 1);
            sec = None;
            item = None;
            continue;
        }
        if len >= 3 && &line[..3] == b"..." {
            doc = None;
            continue;
        }

        let mut indent = 0usize;
        while indent < len && line[indent] == b' ' {
            indent += 1;
        }
        let mut c = &line[indent..];
        while let [rest @ .., last] = c {
            if is_space(*last) {
                c = rest;
            } else {
                break;
            }
        }
        if c.is_empty() || c[0] == b'#' {
            continue;
        }
        let Some(di) = doc else {
            return Err(tbd_fail(path, lineno, "content outside a document"));
        };

        let mut item_start = false;
        if c.len() >= 2 && c[0] == b'-' && c[1] == b' ' {
            item_start = true;
            c = &c[2..];
            indent += 2;
            while let [b' ', rest @ ..] = c {
                c = rest;
                indent += 1;
            }
        }

        let Some(colon) = c.iter().position(|&b| b == b':') else {
            return Err(tbd_fail(path, lineno, "expected key: value"));
        };
        let key = &c[..colon];
        let mut val = &c[colon + 1..];
        while let [first, rest @ ..] = val {
            if is_space(*first) {
                val = rest;
            } else {
                break;
            }
        }

        if !val.is_empty() && val[0] == b'[' && !tbd_flow_closed(val) {
            acc.clear();
            acc.extend_from_slice(val);
            let mut scan = TbdScan::default();
            while !tbd_flow_scan(&mut scan, &acc) {
                if p >= size {
                    return Err(tbd_fail(path, startline, "flow list never closes"));
                }
                let e2 = text[p..].iter().position(|&b| b == b'\n');
                let l2 = e2.unwrap_or(size - p);
                acc.push(b' ');
                acc.extend_from_slice(&text[p..p + l2]);
                p = if e2.is_some() { p + l2 + 1 } else { p + l2 };
                lineno += 1;
            }
            val = &acc;
        }

        if indent == 0 && !item_start {
            sec = tbd_section(key);
            item = None;
            if key == b"tbd-version" {
                if val != b"4" {
                    return Err(tbd_fail(
                        path,
                        startline,
                        &format!(
                            "tbd-version {} is not the version 4 this reader knows",
                            String::from_utf8_lossy(val)
                        ),
                    ));
                }
            } else if key == b"install-name" {
                out.docs[di].install_name = Some(tbd_unquote(val));
            } else if key == b"targets" && tbd_parse_flow(val, &mut out.docs[di].targets).is_err() {
                return Err(tbd_fail(path, startline, "malformed targets list"));
            }
            continue;
        }

        let Some(s) = sec else { continue };
        let items = section_of(&mut out.docs[di], s);
        if item_start {
            items.push(TbdItem::default());
            item = Some(items.len() - 1);
        }
        let Some(ii) = item else {
            return Err(tbd_fail(path, startline, "section key outside an item"));
        };
        let it = &mut items[ii];
        if key == b"umbrella" {
            it.umbrella = Some(tbd_unquote(val));
            continue;
        }
        let Some(list) = tbd_item_list(it, key) else { continue };
        if tbd_parse_flow(val, list).is_err() {
            return Err(tbd_fail(
                path,
                startline,
                &format!("malformed {} list", String::from_utf8_lossy(key)),
            ));
        }
    }

    for (i, d) in out.docs.iter().enumerate() {
        if d.install_name.is_none() {
            return Err(tbd_fail(path, 0, &format!("document {} has no install-name", i + 1)));
        }
    }
    Ok(out)
}

pub fn tbd_has_target(targets: &[String], target: &str) -> bool {
    targets.iter().any(|t| t == target)
}

pub fn tbd_find<'a>(file: &'a TbdFile, install_name: &str) -> Option<&'a TbdDoc> {
    file.docs.iter().find(|d| d.install_name() == install_name)
}
