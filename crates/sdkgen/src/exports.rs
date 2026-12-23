//! What a library exports: its .tbd's symbols for x86_64-macos, with those of the libraries folded into it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use crate::config::Config;
use crate::die;
use crate::tbd::{TbdDoc, TbdFile, TbdSection, tbd_has_target, tbd_read};

const TARGET: &str = "x86_64-macos";

/// How the .tbd lists an Objective-C export.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Objc {
    Data,
    Ivar,
}

#[derive(Default)]
pub struct Exports {
    /// Every export's name, in strcmp order.
    pub names: Vec<String>,
    pub index: HashMap<String, usize>,
    pub ld_pseudo: usize,
    pub classes: HashSet<String>,
    pub eh_types: HashSet<String>,
    pub ivars: HashSet<String>,
    pub objc: HashMap<String, Objc>,
}

impl Exports {
    fn add(&mut self, name: &str) {
        if name.starts_with("$ld$") {
            self.ld_pseudo += 1;
        } else if !self.index.contains_key(name) {
            self.index.insert(name.to_string(), self.names.len());
            self.names.push(name.to_string());
        }
    }

    fn add_objc(&mut self, name: String, kind: Objc) {
        self.add(&name);
        self.objc.insert(name, kind);
    }

    fn collect(&mut self, section: &TbdSection) {
        for it in section.iter().filter(|it| tbd_has_target(&it.targets, TARGET)) {
            for name in it.symbols.iter().chain(&it.weak_symbols).chain(&it.tlv_symbols) {
                self.add(name);
            }
            for c in &it.objc_classes {
                self.classes.insert(c.clone());
                self.add_objc(format!("_OBJC_CLASS_$_{c}"), Objc::Data);
                self.add_objc(format!("_OBJC_METACLASS_$_{c}"), Objc::Data);
            }
            for c in &it.objc_eh_types {
                self.eh_types.insert(c.clone());
                self.add_objc(format!("_OBJC_EHTYPE_$_{c}"), Objc::Data);
            }
            for v in &it.objc_ivars {
                self.ivars.insert(v.clone());
                self.add_objc(format!("_OBJC_IVAR_$_{v}"), Objc::Ivar);
            }
        }
    }
}

/// A document of a .tbd file already read.
#[derive(Clone)]
struct DocRef(Rc<TbdFile>, usize);

impl DocRef {
    fn find(file: &Rc<TbdFile>, install: &str) -> Option<DocRef> {
        let i = file.docs.iter().position(|d| d.install_name() == install)?;
        Some(DocRef(Rc::clone(file), i))
    }

    fn doc(&self) -> &TbdDoc {
        &self.0.docs[self.1]
    }
}

/// Whether the linker links a re-exported library directly: in /usr/lib, or a top-level framework's binary.
fn public_location(install: &str) -> bool {
    if let Some(rest) = install.strip_prefix("/usr/lib/") {
        return !rest.contains('/');
    }
    let Some((name, rest)) = install
        .strip_prefix("/System/Library/Frameworks/")
        .and_then(|r| r.split_once('.'))
    else {
        return false;
    };
    rest.starts_with("framework/") && install.strip_suffix(name).is_some_and(|dir| dir.ends_with('/'))
}

struct Collector<'a> {
    cfg: &'a Config,
    /// The library's own file, then each one a re-export needed.
    files: Vec<Rc<TbdFile>>,
    seen: HashSet<String>,
    out: Exports,
}

impl Collector<'_> {
    fn find(&mut self, install: &str) -> DocRef {
        if let Some(d) = self.files.iter().find_map(|f| DocRef::find(f, install)) {
            return d;
        }
        let rel = install.strip_prefix('/').unwrap_or(install);
        let stem = match rel.strip_suffix(".dylib") {
            Some(s) if !s.is_empty() => s,
            _ => rel,
        };
        let path = format!("{}/{stem}.tbd", self.cfg.sdk);
        let file = match tbd_read(&path) {
            Ok(f) => Rc::new(f),
            Err(e) => die!("re-exported {install}: {e}"),
        };
        self.files.push(Rc::clone(&file));
        match DocRef::find(&file, install) {
            Some(d) => d,
            None => die!("{path} does not describe {install}"),
        }
    }

    fn collect(&mut self, at: &DocRef, top: bool) {
        let doc = at.doc();
        let install = doc.install_name();
        if !self.seen.insert(install.to_string()) {
            return;
        }
        // libcharset is public, but x86 binaries built against older SDKs import locale_charset by libiconv's
        // ordinal, so it is folded in all the same.
        if !top
            && doc.parent_umbrella.is_empty()
            && public_location(install)
            && install != "/usr/lib/libcharset.1.dylib"
        {
            return;
        }
        self.out.collect(&doc.exports);
        self.out.collect(&doc.reexports);
        for it in &doc.reexported_libraries {
            if tbd_has_target(&it.targets, TARGET) {
                for lib in &it.libraries {
                    let sub = self.find(lib);
                    self.collect(&sub, false);
                }
            }
        }
    }
}

/// Every export of the library, sorted.
pub fn collect(cfg: &Config) -> Exports {
    // A .tbd path under tools/sdkgen is the generator's own file, for a library the SDK carries no .tbd for.
    let path = match cfg.tbd.strip_prefix("tools/sdkgen/") {
        Some(own) => format!("{}/{own}", cfg.tooldir),
        None => format!("{}/{}", cfg.sdk, cfg.tbd),
    };
    let file = match tbd_read(&path) {
        Ok(f) => Rc::new(f),
        Err(e) => die!("{e}"),
    };
    let Some(top) = DocRef::find(&file, &cfg.install) else {
        die!("{path} does not describe {}", cfg.install)
    };
    let mut c = Collector {
        cfg,
        files: vec![file],
        seen: HashSet::new(),
        out: Exports::default(),
    };
    c.collect(&top, true);
    let mut out = c.out;
    out.names.sort_unstable();
    out.index = out.names.iter().enumerate().map(|(i, n)| (n.clone(), i)).collect();
    out
}

#[cfg(test)]
mod tests {
    use super::public_location;

    #[test]
    fn public_locations() {
        assert!(public_location("/usr/lib/libobjc.A.dylib"));
        assert!(!public_location("/usr/lib/system/libdispatch.dylib"));
        assert!(public_location(
            "/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit"
        ));
        assert!(!public_location(
            "/System/Library/Frameworks/Quartz.framework/Versions/A/Frameworks/PDFKit.framework/Versions/A/PDFKit"
        ));
        assert!(!public_location(
            "/System/Library/PrivateFrameworks/UIFoundation.framework/Versions/A/UIFoundation"
        ));
    }
}
