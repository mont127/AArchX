//! Which record each export gets: by the rules, then by the overrides.

use std::collections::HashMap;
use std::ffi::CString;
use std::sync::atomic::Ordering;

use crate::cl::*;
use crate::exports::Objc;
use crate::layout::{Waiver, holds_callback, layout_same, pair_checks};
use crate::notation::*;
use crate::overrides::{Override, ovr};
use crate::parse::Pass;
use crate::{atoi, die, host};

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    None,
    Fn,
    Data,
    Var,
    Special,
    Stub,
    Omit,
}

#[derive(Default)]
pub struct Rec {
    pub name: String,
    pub kind: Kind,
    /// The host symbol of a fn or data record.
    pub host: String,
    /// The notation of a fn: the guest's and the host's for i386.
    pub sig: String,
    /// Why a stub or an omitted export is one.
    pub reason: String,
    pub handler: String,
    pub filler: String,
    /// A var's size, or an i386 data record's sizes and kind.
    pub bytes: String,
    pub overridden: bool,
    pub functionish: bool,
    pub host_missing: bool,
    pub note: Option<String>,
}

impl Rec {
    fn stub(&mut self, reason: &str) {
        self.kind = Kind::Stub;
        self.reason = reason.to_string();
        self.functionish = true;
    }

    fn omit(&mut self, reason: &str) {
        self.kind = Kind::Omit;
        self.reason = reason.to_string();
        self.functionish = false;
    }

    /// Makes a fn or data record of `host`, noting whether this machine has it.
    fn cross(&mut self, kind: Kind, host: String) {
        self.kind = kind;
        self.host_missing = !host::has(&host);
        self.host = host;
    }
}

fn host_name(mangled: &str) -> String {
    mangled.strip_prefix('_').unwrap_or(mangled).to_string()
}

/// Whether two notations differ only between i and u, l and L, or by b on the guest where arm64 has B.
fn same_but_signedness(x: &str, a: &str) -> bool {
    let fold = |c: u8| match c {
        b'u' => b'i',
        b'L' => b'l',
        c => c,
    };
    x.len() == a.len()
        && x.bytes()
            .zip(a.bytes())
            .all(|(x, a)| fold(x) == fold(a) || (x == b'b' && a == b'B'))
}

/// Classifies one export of the library.
pub fn classify(name: &str, objc: Option<Objc>, passes: &[Pass]) -> Rec {
    let mut r = Rec {
        name: name.to_string(),
        ..Rec::default()
    };
    if guest32() {
        classify32(&mut r, objc, passes);
        return r;
    }
    match objc {
        Some(Objc::Data) => {
            r.cross(Kind::Data, host_name(name));
            return r;
        }
        Some(Objc::Ivar) => {
            r.omit("objc-ivar");
            return r;
        }
        None => {}
    }
    match passes.iter().find_map(|p| p.declaration(name)) {
        None => classify_undeclared(&mut r),
        Some((x, a)) => {
            let is_fn = x.kind == ck().function_decl;
            match a.filter(|a| a.kind == x.kind) {
                Some(a) if is_fn => classify_fn(&mut r, x, a),
                Some(a) => classify_var(&mut r, x, a),
                None if is_fn => r.stub("no-arm64-declaration"),
                None => r.omit("no-arm64-declaration"),
            }
        }
    }
    r
}

fn classify_undeclared(r: &mut Rec) {
    let Some((host, addr)) = r.name.strip_prefix('_').and_then(|h| Some((h, host::symbol(h)?))) else {
        r.omit("no-declaration-missing");
        return;
    };
    if host::is_code(addr) {
        r.stub("no-declaration");
    } else if r.name.starts_with("_$s") || r.name.starts_with("_$S") {
        r.omit("swift");
    } else {
        r.host = host.to_string();
        r.kind = Kind::Data;
    }
}

fn classify_var(r: &mut Rec, x: CXCursor, a: CXCursor) {
    if clang_getCursorTLSKind(x) != CXTLS_NONE {
        r.omit("thread-local");
        return;
    }
    let (tx, ta) = (clang_getCursorType(x), clang_getCursorType(a));
    if !layout_same(canon(tx), canon(ta), tx) {
        r.omit("layout");
        return;
    }
    r.cross(Kind::Data, host_name(&cx(clang_Cursor_getMangling(a))));
    if clang_isConstQualifiedType(canon(tx)) == 0 && holds_callback(canon(tx), 0) {
        r.note = Some("writable variable holding a function pointer".to_string());
    }
}

/// The struct and inplace records naming an export, which waive the callback-struct refusal for an argument.
fn waivers(name: &str) -> Vec<Waiver> {
    let mut w = Vec::new();
    for o in ovr().iter() {
        if matches!(o.kind.as_str(), "struct" | "inplace") && o.f[1] == name {
            if w.len() == 8 {
                die!("overrides:{}: too many struct and inplace records for {name}", o.line);
            }
            w.push(Waiver {
                argpos: atoi(&o.f[2]),
                shape: (o.kind == "struct").then(|| o.f[3].clone()),
                line: o.line,
            });
        }
    }
    w
}

/// Holds a waiver to the function's declaration: a pointer argument, to the structure the record names.
fn check_waiver(w: &Waiver, name: &str, tx: CXType) {
    let tk = tk();
    let (line, argpos) = (w.line, w.argpos);
    if argpos < 0 || argpos >= clang_getNumArgTypes(canon(tx)) {
        die!("overrides:{line}: {name} has no argument {argpos}");
    }
    let at = clang_getArgType(desugar_to(tx, tk.functionproto, tk.functionnoproto), argpos as u32);
    if canon(at).kind != tk.pointer {
        die!("overrides:{line}: argument {argpos} of {name} is not a pointer");
    }
    if let Some(shape) = &w.shape {
        if !typedef_chain_has(clang_getPointeeType(desugar_to(at, tk.pointer, tk.pointer)), shape) {
            die!("overrides:{line}: argument {argpos} of {name} does not point at a {shape}");
        }
        if !ovr().iter().any(|o| o.kind == "shape" && o.f[1] == *shape) {
            die!("overrides:{line}: no shape {shape}");
        }
    }
}

fn classify_fn(r: &mut Rec, x: CXCursor, a: CXCursor) {
    let w = waivers(&r.name);
    match fn_record(r, x, a, &w) {
        Err(reason) => r.stub(reason),
        Ok(sig) => {
            r.cross(Kind::Fn, host_name(&cx(clang_Cursor_getMangling(a))));
            r.functionish = true;
            if !sig_valid(&sig, true) {
                die!("generated notation {sig} for {} does not parse", r.name);
            }
            r.sig = sig;
        }
    }
    if r.kind != Kind::Fn
        && let Some(w) = w.first()
    {
        die!(
            "overrides:{}: struct record for {}, which comes out stub {}",
            w.line,
            r.name,
            r.reason
        );
    }
}

/// The notation a function crosses with, or the reason it does not.
fn fn_record(r: &mut Rec, x: CXCursor, a: CXCursor, w: &[Waiver]) -> Result<String, &'static str> {
    let tk = tk();
    let (tx, ta) = (clang_getCursorType(x), clang_getCursorType(a));
    let notation = |t: CXType| {
        let mut s = String::new();
        match fn_notation(desugar_to(t, tk.functionproto, tk.functionnoproto), 0, &mut s) {
            Some(reason) => Err(reason),
            None => Ok(s),
        }
    };
    let sx = notation(tx)?;
    match notation(ta) {
        Ok(sa) if sa == sx => {}
        Ok(sa) if same_but_signedness(&sx, &sa) => {
            r.note = Some(format!(
                "only the signedness of a class differs: x86_64 {sx}, arm64 {sa}"
            ));
        }
        Ok(other) => {
            r.note = Some(format!("x86_64 {sx}, arm64 {other}"));
            return Err("arch-mismatch");
        }
        Err(other) => {
            r.note = Some(format!("x86_64 {sx}, arm64 {other}"));
            return Err("arch-mismatch");
        }
    }
    for w in w {
        check_waiver(w, &r.name, tx);
    }
    if let Some(reason) = pair_checks(tx, ta, 0, w) {
        return Err(reason);
    }
    if sx.starts_with('k') && !returns_retained(x) {
        return Err("block-result");
    }
    Ok(sx)
}

/// `type_class` for one side of an i386 record.
fn sided_class(t: CXType, is_result: bool, out: &mut String, host: bool) -> Reason {
    GUEST_SIDE.store(!host, Ordering::Relaxed);
    let r = type_class(t, 0, is_result, out);
    GUEST_SIDE.store(false, Ordering::Relaxed);
    r
}

/// The class of a pointer to data beside its arm64 twin, or `None` for one the ordinary rules write.
fn pointer32(tx: CXType, x: CXType, a: CXType, is_result: bool, host: bool) -> Option<String> {
    let tk = tk();
    let (pxs, pas) = (clang_getPointeeType(x), clang_getPointeeType(a));
    let (px, pa) = (canon(pxs), canon(pas));
    let k = px.kind;
    if is_fn_kind(k) || is_va_list_tag(px) {
        return None;
    }
    let side = |guest: &str| Some(if host { "p" } else { guest }.to_string());
    if k == tk.char_s || k == tk.char_u || k == tk.schar || k == tk.uchar {
        return side("s");
    }
    let is_const = clang_isConstQualifiedType(pxs) != 0;
    if [
        tk.pointer,
        tk.objcobjectpointer,
        tk.objcid,
        tk.objcclass,
        tk.objcsel,
        tk.blockpointer,
    ]
    .contains(&k)
    {
        // char **endptr, void **out, CFStringRef *outName: one pointer written back.  const void **values is an
        // array: an unnamed pointer to const data, where a CF out-parameter is a named ...Ref
        let mut sugar = tx; // the written type keeps the typedef the canonical one lost
        for _ in 0..8 {
            sugar = if sugar.kind == tk.attributed {
                clang_Type_getModifiedType(sugar)
            } else if sugar.kind == tk.elaborated {
                clang_Type_getNamedType(sugar)
            } else {
                break;
            };
        }
        let written = if sugar.kind == tk.pointer {
            clang_getPointeeType(sugar)
        } else {
            pxs
        };
        let named_ref = cx(clang_getTypeSpelling(written)).contains("Ref"); // "CFStringRef _Nullable"
        let inner_const = k == tk.pointer && !named_ref && clang_isConstQualifiedType(clang_getPointeeType(px)) != 0;
        return side(if is_const || inner_const || is_result { "Q" } else { "P" });
    }
    // a pointer straight at one scalar of the same size is the same to both sides: alignment only matters inside
    // structures (long long and double are 4-aligned there on i386)
    let integer = is_integer_kind(k);
    let same_scalar =
        (integer.is_some() || k == tk.float || k == tk.double) && clang_Type_getSizeOf(px) == clang_Type_getSizeOf(pa);
    if same_scalar || layout_same(px, pa, pxs) {
        return Some("p".to_string());
    }
    if let Some(signed) = integer
        && !is_const
        && !is_result
    {
        // FSIORefNum *: 16 bits on i386, 32 on the host
        return side(if clang_Type_getSizeOf(px) == 2 {
            "S"
        } else if signed {
            "W"
        } else {
            "V"
        });
    }
    if px.kind == tk.record && !is_result {
        // a structure read, or written back, through a pointer
        let mut s = String::new();
        let refused = sided_class(if host { pas } else { pxs }, false, &mut s, host);
        if refused.is_none() && s.starts_with('{') {
            return Some(format!("{}{s}", if is_const { 'r' } else { 'R' }));
        }
    }
    side("Q")
}

/// The class of one argument or result on one side, given the arm64 type beside the i386 one.
fn class32(tx: CXType, ta: CXType, is_result: bool, out: &mut String, host: bool) -> Reason {
    // GLhandleARB is void * on the Mac but holds an object name, a small integer: it crosses as one, 32 bits in i386
    // code and zero-extended on the host (as a pointer it became an m32 handle, and glUseProgram got 0xe0001030)
    if matches!(
        cx(clang_getTypeSpelling(tx)).as_str(),
        "GLhandleARB" | "const GLhandleARB"
    ) {
        out.push(if host { 'L' } else { 'u' });
        return None;
    }
    let (x, a) = (canon(tx), canon(ta));
    let pointer = tk().pointer;
    if x.kind == pointer
        && a.kind == pointer
        && !imp(tx)
        && let Some(class) = pointer32(tx, x, a, is_result, host)
    {
        out.push_str(&class);
        return None;
    }
    sided_class(if host { ta } else { tx }, is_result, out, host)
}

fn classify32(r: &mut Rec, objc: Option<Objc>, passes: &[Pass]) {
    if objc.is_some() {
        r.omit("objc");
        return;
    }
    let Some((x, a)) = passes.iter().find_map(|p| p.declaration(&r.name)) else {
        r.stub("no-declaration");
        return;
    };
    let Some(a) = a.filter(|a| a.kind == x.kind) else {
        r.stub("no-arm64-declaration");
        return;
    };
    let host = host_name(&cx(clang_Cursor_getMangling(a)));
    let (tx, ta) = (clang_getCursorType(x), clang_getCursorType(a));
    if x.kind != ck().function_decl {
        if clang_getCursorTLSKind(x) != CXTLS_NONE {
            r.stub("thread-local");
            return;
        }
        let sizes = (clang_Type_getSizeOf(canon(tx)), clang_Type_getSizeOf(canon(ta)));
        match data_kind32(tx, ta, sizes) {
            Some(kind) => {
                r.bytes = format!("{} {} {kind}", sizes.0, sizes.1);
                r.cross(Kind::Data, host);
            }
            None => r.stub("layout"),
        }
        return;
    }
    match notations32(tx, ta) {
        Ok(sig) => {
            r.sig = sig;
            r.cross(Kind::Fn, host);
        }
        Err(reason) => r.stub(reason),
    }
}

/// How m32 shows a variable to the guest.
fn data_kind32(tx: CXType, ta: CXType, (guest, host): (i64, i64)) -> Option<&'static str> {
    let tk = tk();
    let (x, a) = (canon(tx), canon(ta));
    let k = x.kind;
    if guest <= 0 || host <= 0 {
        Some("opaque") // an incomplete type: only its address is ever used (&_dispatch_main_q)
    } else if k == tk.objcobjectpointer || k == tk.objcid {
        Some("obj") // NSApp: the guest sees its twin or a handle
    } else if k == tk.pointer || k == tk.blockpointer || k == tk.objcclass {
        Some("ptr")
    } else if is_integer_kind(k).is_some() || k == tk.enum_ || k == tk.bool {
        Some("int")
    } else if ((k == tk.double || k == tk.float) && k == a.kind) || layout_same(x, a, tx) {
        Some("blob") // NSAppKitVersionNumber: the same bytes, only aligned to 4 on i386
    } else {
        None
    }
}

/// A function's i386 and arm64 notations, each side writing its own layouts.
fn notations32(tx: CXType, ta: CXType) -> Result<String, &'static str> {
    let tk = tk();
    let fx = desugar_to(tx, tk.functionproto, tk.functionnoproto);
    let (fxc, fa) = (canon(fx), canon(ta));
    if fxc.kind != tk.functionproto || fa.kind != tk.functionproto {
        return Err("no-prototype");
    }
    if clang_isFunctionTypeVariadic(fxc) != 0 {
        return Err("variadic");
    }
    let n = clang_getNumArgTypes(fxc);
    if n != clang_getNumArgTypes(fa) {
        return Err("arch-mismatch");
    }
    let side = |host: bool| {
        let mut s = String::new();
        let one = |x, a, is_result, s: &mut String| class32(x, a, is_result, s, host).map_or(Ok(()), Err);
        one(clang_getResultType(fx), clang_getResultType(fa), true, &mut s)?;
        s.push('(');
        for i in 0..n as u32 {
            one(clang_getArgType(fx, i), clang_getArgType(fa, i), false, &mut s)?;
        }
        s.push(')');
        Ok(s)
    };
    Ok(format!("{} {}", side(false)?, side(true)?))
}

/// The overrides by the exports they name.
pub struct OverrideIndex {
    exact: HashMap<String, usize>,
    /// The second override naming an export exactly, which is an error if the library has it.
    duplicate: HashMap<String, usize>,
    /// The first stub override of a name, which covers its $-suffixed variants.
    stub: HashMap<String, usize>,
    globs: Vec<(usize, CString)>,
}

impl OverrideIndex {
    pub fn new() -> Self {
        let mut ix = OverrideIndex {
            exact: HashMap::new(),
            duplicate: HashMap::new(),
            stub: HashMap::new(),
            globs: Vec::new(),
        };
        for (i, o) in ovr().iter().enumerate() {
            if matches!(o.kind.as_str(), "shape" | "struct" | "inplace" | "opaque") {
                continue;
            }
            let name = &o.f[1];
            if o.glob {
                ix.globs.push((i, CString::new(name.as_str()).unwrap_or_default()));
                continue;
            }
            if ix.exact.contains_key(name) {
                ix.duplicate.entry(name.clone()).or_insert(i);
            } else {
                ix.exact.insert(name.clone(), i);
            }
            if o.kind == "stub" {
                ix.stub.entry(name.clone()).or_insert(i);
            }
        }
        ix
    }

    /// Replaces a record by the override naming it: an exact name, then a variant's stub, then a pattern.
    pub fn apply(&self, r: &mut Rec) {
        let all = ovr();
        let exact = self.exact.get(&r.name).copied();
        if let (Some(e), Some(&d)) = (exact, self.duplicate.get(&r.name)) {
            die!(
                "overrides:{} and overrides:{} both name {}",
                all[e].line,
                all[d].line,
                r.name
            );
        }
        let variant = || {
            let ends = r.name.match_indices('$').map(|(at, _)| at);
            ends.filter_map(|at| self.stub.get(&r.name[..at]).copied()).min()
        };
        let glob = || {
            let name = CString::new(r.name.as_str()).unwrap_or_default();
            let hit = self.globs.iter().find(|(i, pattern)| {
                // SAFETY: two NUL-terminated strings.
                (all[*i].kind == "var") != r.functionish
                    && unsafe { libc::fnmatch(pattern.as_ptr(), name.as_ptr(), 0) } == 0
            });
            hit.map(|&(i, _)| i)
        };
        if let Some(i) = exact.or_else(variant).or_else(glob) {
            apply_override(r, &all[i]);
        }
    }
}

impl Default for OverrideIndex {
    fn default() -> Self {
        Self::new()
    }
}

fn apply_override(r: &mut Rec, o: &Override) {
    r.host.clear();
    r.sig.clear();
    r.note = None;
    r.overridden = true;
    r.host_missing = false;
    o.used.set(true);
    match o.kind.as_str() {
        "fn" => {
            r.cross(Kind::Fn, o.f[2].clone());
            r.sig = o.f[3].clone();
        }
        "omit" => {
            r.kind = Kind::Omit;
            r.reason = "override".to_string();
        }
        "data" => r.cross(Kind::Data, o.f[2].clone()),
        "var" => {
            r.kind = Kind::Var;
            r.bytes = o.f[2].clone();
            r.filler = o.f[3].clone();
        }
        "special" => {
            r.kind = Kind::Special;
            r.handler = o.f[2].clone();
        }
        _ => {
            r.kind = Kind::Stub;
            r.reason = o.f[2].clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::same_but_signedness;

    #[test]
    fn signedness() {
        assert!(same_but_signedness("i(uL)", "u(il)"));
        assert!(same_but_signedness("b(p)", "B(p)"));
        assert!(!same_but_signedness("B(p)", "b(p)"));
        assert!(!same_but_signedness("i(p)", "i(pp)"));
        assert!(!same_but_signedness("i(f)", "i(d)"));
    }
}
