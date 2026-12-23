//! tools/sdkgen/libraries, which names each library's headers, and the reading of tools/sdkgen/overrides.

use std::cell::Cell;

use crate::cl::*;
use crate::layout::holds_callback;
use crate::notation::{canon, fields_of, fn_notation, is_fn_kind, sig_valid};
use crate::overrides::{Override, ovr, set_ovr};
use crate::parse::Pass;
use crate::{atoi, die};

const MAX_PASSES: usize = 8;
const MAX_DEFINES: usize = 8;

/// What the command line and tools/sdkgen/libraries say about the library to generate.
pub struct Config {
    pub sdk: String,
    pub version: String,
    pub tooldir: String,
    /// The guest's architecture and the host's, as clang names them.
    pub arch_name: [&'static str; 2],
    pub name: String,
    pub install: String,
    pub tbd: String,
    pub language: String,
}

impl Config {
    pub fn objc(&self) -> bool {
        self.language == "objective-c"
    }

    /// The last part of the install name, which names the output files.
    pub fn leaf(&self) -> &str {
        self.install.rsplit('/').next().unwrap_or(&self.install)
    }
}

fn words(line: &str) -> Vec<&str> {
    line.split([' ', '\t']).filter(|w| !w.is_empty()).collect()
}

fn read_text(path: &str) -> String {
    match std::fs::read(path) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(_) => die!("cannot open {path}"),
    }
}

/// Fills in the library `cfg.name` names and answers its passes.
pub fn load_config(cfg: &mut Config) -> Vec<Pass> {
    let path = format!("{}/libraries", cfg.tooldir);
    let text = read_text(&path);
    let name = cfg.name.clone();
    let mut passes: Vec<Pass> = Vec::new();
    let (mut inside, mut found, mut language) = (false, false, None);
    for line in text.split('\n').filter(|l| !l.is_empty() && !l.starts_with('#')) {
        let w = words(line);
        match w.first().copied() {
            None => {}
            Some("library") => {
                let &[_, lib, install, tbd] = w.as_slice() else {
                    die!("{path}: library wants a name, an install name and a .tbd path")
                };
                inside = lib == name;
                if inside {
                    if found {
                        die!("{path} names library {name} twice");
                    }
                    found = true;
                    cfg.install = install.to_string();
                    cfg.tbd = tbd.to_string();
                }
            }
            Some("language") => {
                if w.len() != 2 || !matches!(w[1], "c" | "objective-c") {
                    die!("{path}: language wants c or objective-c");
                }
                if inside && language.replace(w[1].to_string()).is_some() {
                    die!("{path} names a language for {name} twice");
                }
            }
            Some("pass") => {
                if !inside {
                    continue;
                }
                if w.len() < 2 || w.len() - 2 > MAX_DEFINES || passes.len() == MAX_PASSES {
                    die!("{path}: malformed pass for {name}");
                }
                let header = format!("{}/headers/{}", cfg.tooldir, w[1]);
                passes.push(Pass::new(header, w[2..].iter().map(|d| d.to_string()).collect()));
            }
            Some(other) => die!("{path}: unknown directive {other}"),
        }
    }
    if !found {
        die!("{path} has no library named {name}");
    }
    if passes.is_empty() {
        die!("{path} gives library {name} no pass");
    }
    cfg.language = language.unwrap_or_else(|| "c".to_string());
    passes
}

fn well_formed(w: &[&str]) -> bool {
    match (w[0], w.len()) {
        ("fn", 4) => sig_valid(w[3], true),
        ("data" | "special" | "stub", 3) | ("omit" | "opaque", 2) | ("struct", 4) => true,
        ("var", 4) => atoi(w[2]) > 0,
        ("inplace", 5) => sig_valid(w[4], false),
        ("shape", n) => n >= 4 && atoi(w[3]) > 0 && n as i32 == 4 + atoi(w[3]),
        _ => false,
    }
}

/// Reads tools/sdkgen/overrides, keeping the records for every library and for this one.
pub fn load_overrides(cfg: &Config) {
    let path = format!("{}/overrides", cfg.tooldir);
    let text = read_text(&path);
    let mut scope: Option<String> = None;
    let mut out = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        let lineno = i as i32 + 1;
        let w = words(line);
        if line.starts_with('#') || w.is_empty() {
            continue;
        }
        let k = w[0];
        if k == "library" {
            if w.len() != 2 {
                die!("{path}:{lineno}: library wants one install name");
            }
            scope = Some(w[1].to_string());
            continue;
        }
        if !well_formed(&w) {
            die!("{path}:{lineno}: malformed {k} record");
        }
        if k == "shape"
            && let Some(bad) = w[4..].iter().find(|s| **s != "-" && !sig_valid(s, false))
        {
            die!("{path}:{lineno}: shape word {bad} is not a notation");
        }
        let glob = !matches!(k, "shape" | "opaque") && w[1].contains(['*', '?', '[']);
        if glob && !matches!(k, "stub" | "var") {
            die!("{path}:{lineno}: only a stub or a var may name exports by pattern");
        }
        if scope.as_ref().is_some_and(|s| *s != cfg.install) {
            continue;
        }
        out.push(Override {
            line: lineno,
            scope: scope.clone(),
            kind: k.to_string(),
            f: w.iter().map(|s| s.to_string()).collect(),
            glob,
            used: Cell::new(false),
        });
    }
    set_ovr(out);
}

/// Holds every shape record to the structure the headers declare.
pub fn verify_shapes(passes: &[Pass]) {
    for o in ovr().iter().filter(|o| o.kind == "shape") {
        let (name, version) = (&o.f[1], &o.f[2]);
        let declared = |n: &str| passes.iter().find_map(|p| p.tdefs.get(n));
        let mut tname = if version == "0" {
            name.clone()
        } else {
            format!("{name}{version}")
        };
        if declared(&tname).is_none() {
            tname = name.clone();
        }
        let Some(&typedef) = declared(&tname) else {
            die!(
                "overrides:{}: no header declares {tname}, so shape {name} version {version} cannot be checked",
                o.line
            )
        };
        verify_shape(o, &tname, canon(clang_getTypedefDeclUnderlyingType(typedef)));
        o.used.set(true);
    }
}

fn verify_shape(o: &Override, tname: &str, rec: CXType) {
    let (tk, line) = (tk(), o.line);
    let (name, version) = (&o.f[1], &o.f[2]);
    if rec.kind != tk.record {
        die!("overrides:{line}: {tname} is not a structure");
    }
    let fields = fields_of(rec);
    let nwords = atoi(&o.f[3]);
    let size = clang_Type_getSizeOf(rec);
    if size != 8 * i64::from(nwords) || fields.len() as i32 != nwords {
        die!(
            "overrides:{line}: shape {name} version {version} has {nwords} words, but {tname} is {size} bytes in {} \
             fields",
            fields.len()
        );
    }
    for (i, &field) in fields.iter().enumerate() {
        let ft = canon(clang_getCursorType(field));
        if clang_Cursor_getOffsetOfField(field) != 64 * i as i64 {
            die!("overrides:{line}: field {i} of {tname} is not at word {i}");
        }
        let mut word = String::new();
        if ft.kind == tk.pointer && is_fn_kind(canon(clang_getPointeeType(ft)).kind) {
            if let Some(r) = fn_notation(canon(clang_getPointeeType(ft)), 1, &mut word) {
                die!("overrides:{line}: word {i} of {tname} is a function pointer that cannot cross ({r})");
            }
        } else if holds_callback(ft, 0) {
            die!("overrides:{line}: word {i} of {tname} holds a callback the shape cannot describe");
        } else {
            word.push('-');
        }
        if word != o.f[4 + i] {
            die!(
                "overrides:{line}: shape {name} version {version} says word {i} is {}, the header says {word}",
                o.f[4 + i]
            );
        }
    }
}
