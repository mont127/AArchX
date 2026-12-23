//! A pass: one umbrella header parsed for the guest's architecture and for arm64, and the declarations each parse has.

use std::collections::HashMap;
use std::ffi::c_int;

use crate::cl::*;
use crate::config::Config;
use crate::notation::{ARCH_ARM, ARCH_X86, canon, guest32};
use crate::{die, host};

pub struct Pass {
    pub header: String,
    pub defines: Vec<String>,
    pub tu: [CXTranslationUnit; 2],
    /// Each architecture's functions and variables of external linkage.
    pub decl: [Vec<CXCursor>; 2],
    /// The linker's name of a guest declaration, to its index.
    pub mangled: HashMap<String, usize>,
    /// The USR of an arm64 declaration, to its index.
    pub usr: HashMap<String, usize>,
    /// The guest parse's first typedef of each name.
    pub tdefs: HashMap<String, CXCursor>,
}

struct Collect<'a> {
    pass: &'a mut Pass,
    arch: usize,
}

extern "C" fn collect_visit(c: CXCursor, _parent: CXCursor, d: CXClientData) -> c_int {
    // SAFETY: `d` is the `&mut Collect` that `Pass::parse` passed to `visit_children`.
    let Collect { pass, arch } = unsafe { &mut *d.cast::<Collect>() };
    let (ck, k, arch) = (ck(), c.kind, *arch);
    if k == ck.linkage_spec || k == ck.unexposed_decl {
        return CXCHILDVISIT_RECURSE;
    }
    if k == ck.typedef_decl && arch == ARCH_X86 {
        pass.tdefs.entry(cx(clang_getCursorSpelling(c))).or_insert(c);
        return CXCHILDVISIT_CONTINUE;
    }
    if (k != ck.function_decl && k != ck.var_decl) || clang_getCursorLinkage(c) != CXLINKAGE_EXTERNAL {
        return CXCHILDVISIT_CONTINUE;
    }
    let idx = pass.decl[arch].len();
    pass.decl[arch].push(c);
    let (key, map) = if arch == ARCH_X86 {
        let mut key = cx(clang_Cursor_getMangling(c));
        if guest32()
            && let Some(at) = key.find('$')
        {
            key.truncate(at); // _fopen$UNIX2003 declares the export _fopen
        }
        (key, &mut pass.mangled)
    } else {
        (cx(clang_getCursorUSR(c)), &mut pass.usr)
    };
    let has_proto = |c| canon(clang_getCursorType(c)).kind == tk().functionproto;
    let better = |old: usize| k == ck.function_decl && !has_proto(pass.decl[arch][old]) && has_proto(c);
    if map.get(&key).is_none_or(|&old| better(old)) {
        map.insert(key, idx);
    }
    CXCHILDVISIT_CONTINUE
}

struct Hidden<'a> {
    pass: &'a mut Pass,
    shim: &'static str,
    /// By line: whether the declaration on it did not compile.
    bad: Vec<bool>,
    added: usize,
}

extern "C" fn hidden_visit(c: CXCursor, _parent: CXCursor, d: CXClientData) -> c_int {
    // SAFETY: `d` is the `&mut Hidden` that `Pass::declare_hidden` passed to `visit_children`.
    let h = unsafe { &mut *d.cast::<Hidden>() };
    let ck = ck();
    if c.kind == ck.linkage_spec || c.kind == ck.unexposed_decl {
        return CXCHILDVISIT_RECURSE;
    }
    if c.kind != ck.function_decl {
        return CXCHILDVISIT_CONTINUE;
    }
    let (file, line) = spelling_location(clang_getCursorLocation(c));
    if cx(clang_getFileName(file)) != h.shim || h.bad.get(line as usize).copied().unwrap_or(true) {
        return CXCHILDVISIT_CONTINUE;
    }
    let decls = &mut h.pass.decl[ARCH_ARM];
    if let std::collections::hash_map::Entry::Vacant(e) = h.pass.usr.entry(cx(clang_getCursorUSR(c))) {
        e.insert(decls.len());
        decls.push(c);
        h.added += 1;
    }
    CXCHILDVISIT_CONTINUE
}

/// Calls `f` with each error a parse reported.
fn each_error(tu: CXTranslationUnit, mut f: impl FnMut(CXDiagnostic)) {
    for i in 0..clang_getNumDiagnostics(tu) {
        let dg = clang_getDiagnostic(tu, i);
        if clang_getDiagnosticSeverity(dg) >= CXDIAGNOSTIC_ERROR {
            f(dg);
        }
        clang_disposeDiagnostic(dg);
    }
}

impl Pass {
    pub fn new(header: String, defines: Vec<String>) -> Self {
        Pass {
            header,
            defines,
            tu: [std::ptr::null_mut(); 2],
            decl: [Vec::new(), Vec::new()],
            mangled: HashMap::new(),
            usr: HashMap::new(),
            tdefs: HashMap::new(),
        }
    }

    /// The compiler arguments of the parse for `arch`.
    fn args(&self, cfg: &Config, arch: usize) -> Vec<String> {
        // The last i386 macOS
        let version = if guest32() && arch == ARCH_X86 {
            "10.14"
        } else {
            &cfg.version
        };
        let target = format!("{}-apple-macos{version}", cfg.arch_name[arch]);
        let mut args: Vec<String> = [
            "-x",
            &cfg.language,
            "-target",
            &target,
            "-isysroot",
            &cfg.sdk,
            "-std=gnu17",
            "-w",
        ]
        .map(String::from)
        .to_vec();
        args.extend_from_slice(&self.defines);
        args
    }

    /// Parses the header for both architectures; any error in it ends the program.
    pub fn parse(&mut self, cfg: &Config, index: CXIndex) {
        let objc = cfg.objc();
        let file = if objc { "sdkgen-umbrella.m" } else { "sdkgen-umbrella.c" };
        for arch in [ARCH_X86, ARCH_ARM] {
            let args = self.args(cfg, arch);
            let arch_name = cfg.arch_name[arch];
            // Foundation keeps these 64-bit-only classes out of an i386 parse while AppKit, CoreImage and
            // UniformTypeIdentifiers still name them
            let prelude = if guest32() && arch == ARCH_X86 && objc {
                "#import <Foundation/NSObject.h>\n@interface NSExtensionContext : NSObject @end\n\
                 @interface NSItemProvider : NSObject @end\n@interface NSUserActivity : NSObject @end\n"
            } else {
                ""
            };
            let src = format!("{prelude}#include \"{}\"\n", self.header);
            let tu = match parse_translation_unit(index, file, &args, &src) {
                Ok(tu) => tu,
                Err(rc) => die!("libclang could not parse {} for {arch_name} (error {rc})", self.header),
            };
            let mut errors = 0;
            each_error(tu, |dg| {
                if errors < 25 {
                    let msg = cx(clang_formatDiagnostic(dg, clang_defaultDiagnosticDisplayOptions()));
                    eprintln!("sdkgen: {arch_name}: {msg}");
                }
                errors += 1;
            });
            if errors > 0 {
                let with = self.defines.first().map_or(String::new(), |d| format!(" with {d}"));
                die!(
                    "{} has {errors} error(s) for {arch_name}{with}; fix the umbrella header",
                    self.header
                );
            }
            self.tu[arch] = tu;
            let mut cc = Collect { pass: self, arch };
            visit_children(clang_getTranslationUnitCursor(tu), collect_visit, (&raw mut cc).cast());
        }
    }

    /// The guest function `x` declared again from its type spellings, if arm64 has it as code but not declared.
    fn hidden_declaration(&self, x: CXCursor) -> Option<String> {
        let tk = tk();
        if x.kind != ck().function_decl || self.usr.contains_key(&cx(clang_getCursorUSR(x))) {
            return None;
        }
        let ft = clang_getCursorType(x);
        if ft.kind != tk.functionproto {
            return None;
        }
        let rt = clang_getResultType(ft);
        let rc = canon(rt);
        if rc.kind == tk.pointer && canon(clang_getPointeeType(rc)).kind == tk.functionproto {
            return None;
        }
        let name = cx(clang_getCursorSpelling(x));
        if !host::symbol(&name).is_some_and(host::is_code) {
            return None;
        }
        let mut params: Vec<String> = (0..clang_getNumArgTypes(ft))
            .map(|i| cx(clang_getTypeSpelling(clang_getArgType(ft, i as u32))))
            .collect();
        if params.is_empty() {
            params.push("void".to_string());
        }
        if clang_isFunctionTypeVariadic(ft) != 0 {
            params.push("...".to_string());
        }
        let ret = cx(clang_getTypeSpelling(rt));
        Some(format!("extern {ret} {name}({});\n", params.join(", ")))
    }

    /// Declared for i386 only.
    ///
    /// Much of Carbon is declared for 32-bit code alone (#if !__LP64__ in HIToolbox's headers) yet still exported,
    /// and working, in the arm64 library: HIToolbox makes compositing windows, menus and the standard controls for
    /// arm64 callers.  With --guest i386, an export whose i386 declaration has no arm64 twin and whose host symbol
    /// is code is declared again in a second arm64 translation unit, after the same umbrella header, written from
    /// the i386 declaration's type spellings, so that each type takes its arm64 meaning (WindowRef a 64-bit
    /// pointer, SInt32 still an int).  A declaration whose types arm64 lacks (QuickDraw's GrafPtr) is an error on
    /// its own line and is dropped; the rest join the pass's arm64 declarations as if the header had made them, and
    /// get notations and layout checks like any other.  A function returning a function pointer cannot be written
    /// this way and is left out.  SDKGEN_NO_HIDDEN=1 leaves them all out.
    pub fn declare_hidden(&mut self, cfg: &Config, index: CXIndex) {
        let shim = if cfg.objc() {
            "sdkgen-hidden.m"
        } else {
            "sdkgen-hidden.c"
        };
        let lines: Vec<String> = self.decl[ARCH_X86]
            .iter()
            .filter_map(|&x| self.hidden_declaration(x))
            .collect();
        let wanted = lines.len();
        if wanted == 0 {
            return;
        }
        let src = format!("#include \"{}\"\n{}", self.header, lines.concat());
        // the translation unit stays: the pass keeps its cursors
        let Some(tu) = parse_or_none(index, shim, &self.args(cfg, ARCH_ARM), &src) else {
            eprintln!("sdkgen: the arm64 declarations of {wanted} i386-only functions did not parse");
            return;
        };
        // line 1 is the include, and the count goes one past the last declaration's
        let mut bad = vec![false; wanted + 3];
        each_error(tu, |dg| {
            let (file, line) = spelling_location(clang_getDiagnosticLocation(dg));
            if cx(clang_getFileName(file)) == shim
                && let Some(b) = bad.get_mut(line as usize)
            {
                *b = true;
            }
        });
        let mut h = Hidden {
            pass: self,
            shim,
            bad,
            added: 0,
        };
        visit_children(clang_getTranslationUnitCursor(tu), hidden_visit, (&raw mut h).cast());
        eprintln!(
            "sdkgen: {} of {wanted} functions declared for i386 only are crossed with an arm64 declaration made from \
             theirs",
            h.added
        );
    }

    /// The guest's declaration of an export and, by its USR, arm64's declaration of the same thing.
    pub fn declaration(&self, export: &str) -> Option<(CXCursor, Option<CXCursor>)> {
        let x = self.decl[ARCH_X86][*self.mangled.get(export)?];
        let arm = self.usr.get(&cx(clang_getCursorUSR(x)));
        Some((x, arm.map(|&i| self.decl[ARCH_ARM][i])))
    }
}
