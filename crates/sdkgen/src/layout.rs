//! Layout comparison of the two architectures' declarations: whether a record, a pointer's target or a
//! parameter has the same bytes on both sides, and whether a pointer leads native code to guest callbacks.

use crate::cl::*;
use crate::notation::*;
use crate::overrides::ovr;
use std::cell::RefCell;
use std::collections::HashMap;

/// A structure whose size, alignment and field offsets were measured on both architectures.
#[derive(Default)]
pub struct Meas {
    pub name: String,
    pub key: [String; 2],
    pub size: [i64; 2],
    pub align: [i64; 2],
    pub offs: [String; 2],
}

#[derive(Default)]
struct MeasStore {
    map: HashMap<String, usize>,
    v: Vec<Meas>,
}

#[derive(Default)]
struct LayState {
    memo: HashMap<String, usize>,
    state: Vec<i32>,
    depth_of: Vec<i32>,
    depth: i32,
    low: i32,
}

thread_local! {
    static MEAS: RefCell<MeasStore> = RefCell::new(MeasStore::default());
    static LAY: RefCell<LayState> = RefCell::new(LayState { low: i32::MAX, ..LayState::default() });
    static FNF: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
}

/// The measured records, in the order they were first measured.
pub fn with_measured<T>(f: impl FnOnce(&[Meas]) -> T) -> T {
    MEAS.with(|m| f(&m.borrow().v))
}

fn measure(name: &str, arch: usize, c: CXType, fl: &[CXCursor], key: &str) {
    MEAS.with(|ms| {
        let mut ms = ms.borrow_mut();
        let idx = match ms.map.get(name) {
            Some(&i) => i,
            None => {
                let i = ms.v.len();
                ms.v.push(Meas {
                    name: name.to_string(),
                    size: [-1, -1],
                    ..Meas::default()
                });
                ms.map.insert(name.to_string(), i);
                i
            }
        };
        let m = &mut ms.v[idx];
        if m.size[arch] >= 0 {
            return;
        }
        m.key[arch] = key.to_string();
        m.size[arch] = clang_Type_getSizeOf(c) * 8;
        m.align[arch] = clang_Type_getAlignOf(c) * 8;
        if fl.is_empty() {
            m.offs[arch].push('-');
        }
        for (i, f) in fl.iter().enumerate() {
            let t = format!("{}{}", if i > 0 { "," } else { "" }, clang_Cursor_getOffsetOfField(*f));
            m.offs[arch].push_str(&t);
        }
    });
}

fn record_same(x: CXType, a: CXType, xsugar: CXType) -> bool {
    let key = record_key(x);
    let idx = LAY.with(|l| {
        let mut l = l.borrow_mut();
        match l.memo.get(&key) {
            Some(&i) => i,
            None => {
                let i = l.memo.len();
                l.memo.insert(key.clone(), i);
                l.state.push(0);
                l.depth_of.push(0);
                l.state[i] = 0;
                i
            }
        }
    });
    let st = LAY.with(|l| l.borrow().state[idx]);
    if st == 2 || st == 3 {
        return st == 2;
    }
    if st == 1 {
        LAY.with(|l| {
            let mut l = l.borrow_mut();
            if l.depth_of[idx] < l.low {
                l.low = l.depth_of[idx];
            }
        });
        return true;
    }

    let sx = clang_Type_getSizeOf(x);
    let sa = clang_Type_getSizeOf(a);
    if sx < 0 || sa < 0 {
        let s = if sx < 0 && sa < 0 { 2 } else { 3 };
        LAY.with(|l| l.borrow_mut().state[idx] = s);
        return s == 2;
    }

    let (depth, saved_low) = LAY.with(|l| {
        let mut l = l.borrow_mut();
        l.depth += 1;
        let depth = l.depth;
        l.state[idx] = 1;
        l.depth_of[idx] = depth;
        let saved = l.low;
        l.low = i32::MAX;
        (depth, saved)
    });

    let name = if nameable(&key) {
        Some(key.clone())
    } else {
        innermost_typedef(xsugar)
    };

    let fx = fields_of(x);
    let fa = fields_of(a);
    if let Some(name) = &name {
        let akey = record_key(a);
        measure(name, ARCH_X86, x, &fx, &key);
        measure(name, ARCH_ARM, a, &fa, &akey);
    }

    let mut same = sx == sa && fx.len() == fa.len();
    for i in 0..fx.len().min(fa.len()) {
        if clang_Cursor_getOffsetOfField(fx[i]) != clang_Cursor_getOffsetOfField(fa[i]) {
            same = false;
        }
        let bx = if clang_Cursor_isBitField(fx[i]) != 0 {
            clang_getFieldDeclBitWidth(fx[i])
        } else {
            -1
        };
        let ba = if clang_Cursor_isBitField(fa[i]) != 0 {
            clang_getFieldDeclBitWidth(fa[i])
        } else {
            -1
        };
        if bx != ba {
            same = false;
        }
        let tx = clang_getCursorType(fx[i]);
        let ta = clang_getCursorType(fa[i]);
        if clang_Type_getSizeOf(canon(tx)) != clang_Type_getSizeOf(canon(ta)) {
            same = false;
        }
        if !layout_same(canon(tx), canon(ta), tx) {
            same = false;
        }
    }

    LAY.with(|l| {
        let mut l = l.borrow_mut();
        l.depth -= 1;
        let sub_low = l.low;
        l.state[idx] = if !same {
            3
        } else if sub_low >= depth {
            2
        } else {
            0
        };
        l.low = saved_low;
        if sub_low < depth && sub_low < l.low {
            l.low = sub_low;
        }
    });
    same
}

pub fn layout_same(x: CXType, a: CXType, xsugar: CXType) -> bool {
    let tk = tk();
    if is_fn_kind(x.kind) && is_fn_kind(a.kind) {
        return true;
    }
    if x.kind != a.kind {
        let aggregate =
            |k: i32| k == tk.record || k == tk.constantarray || k == tk.incompletearray || k == tk.variablearray;
        if aggregate(x.kind) || aggregate(a.kind) || is_fn_kind(x.kind) || is_fn_kind(a.kind) {
            return false;
        }
        return clang_Type_getSizeOf(x) == clang_Type_getSizeOf(a)
            && clang_Type_getAlignOf(x) == clang_Type_getAlignOf(a);
    }
    let k = x.kind;
    if k == tk.void {
        return true;
    }
    if k == tk.pointer || k == tk.blockpointer {
        let px = clang_getPointeeType(x);
        let pa = clang_getPointeeType(a);
        return layout_same(canon(px), canon(pa), px);
    }
    if k == tk.objcobjectpointer || k == tk.objcid || k == tk.objcclass || k == tk.objcsel {
        return true;
    }
    if k == tk.record {
        return record_same(x, a, xsugar);
    }
    if k == tk.constantarray {
        if clang_getArraySize(x) != clang_getArraySize(a) {
            return false;
        }
        let ex = clang_getArrayElementType(x);
        return layout_same(canon(ex), canon(clang_getArrayElementType(a)), ex);
    }
    if k == tk.incompletearray || k == tk.variablearray {
        let ex = clang_getArrayElementType(x);
        return layout_same(canon(ex), canon(clang_getArrayElementType(a)), ex);
    }
    clang_Type_getSizeOf(x) == clang_Type_getSizeOf(a) && clang_Type_getAlignOf(x) == clang_Type_getAlignOf(a)
}

pub fn holds_callback(c: CXType, depth: i32) -> bool {
    let tk = tk();
    if depth > 32 {
        return false;
    }
    if c.kind == tk.constantarray || c.kind == tk.incompletearray || c.kind == tk.variablearray {
        return holds_callback(canon(clang_getArrayElementType(c)), depth + 1);
    }
    if c.kind == tk.blockpointer {
        return true;
    }
    if c.kind == tk.pointer {
        let mut q = c;
        let mut guard = 0;
        while guard < 16 && q.kind == tk.pointer {
            q = canon(clang_getPointeeType(q));
            if is_fn_kind(q.kind) {
                return true;
            }
            guard += 1;
        }
        return false;
    }
    if c.kind != tk.record || clang_Type_getSizeOf(c) < 0 {
        return false;
    }
    let key = record_key(c);
    if let Some(v) = FNF.with(|m| m.borrow().get(&key).copied()) {
        return v;
    }
    FNF.with(|m| m.borrow_mut().insert(key.clone(), false));
    let fl = fields_of(c);
    let mut hit = false;
    for f in &fl {
        if hit {
            break;
        }
        hit = holds_callback(canon(clang_getCursorType(*f)), depth + 1);
    }
    FNF.with(|m| m.borrow_mut().insert(key, hit));
    hit
}

/// A pointer argument the overrides give a struct record: the argument's position, the shape (or `None` for an
/// in-place record) and the line it came from.
pub struct Waiver {
    pub argpos: i32,
    pub shape: Option<String>,
    pub line: i32,
}

fn opaque_record(c: CXType) -> bool {
    if c.kind != tk().record {
        return false;
    }
    let key = record_key(c);
    let bare = key
        .strip_prefix("struct ")
        .or_else(|| key.strip_prefix("union "))
        .unwrap_or(&key);
    let mut hit = false;
    for o in ovr().iter() {
        if o.kind == "opaque" && o.f[1] == bare {
            o.used.set(true);
            hit = true;
        }
    }
    hit
}

fn pointer_checks(tx: CXType, ta: CXType, waived: bool) -> Option<&'static str> {
    let tk = tk();
    let mut px = clang_getPointeeType(desugar_to(tx, tk.pointer, tk.pointer));
    let mut pa = clang_getPointeeType(canon(ta));
    let mut cpx = canon(px);
    let mut cpa = canon(pa);
    let mut guard = 0;
    while guard < 16 && cpx.kind == tk.pointer && cpa.kind == tk.pointer {
        px = clang_getPointeeType(cpx);
        pa = clang_getPointeeType(cpa);
        cpx = canon(px);
        cpa = canon(pa);
        guard += 1;
    }
    if !layout_same(cpx, cpa, px) {
        return Some("layout");
    }
    if !waived && holds_callback(cpx, 0) && !opaque_record(cpx) {
        return Some("callback-struct");
    }
    None
}

fn member_checks(tx: CXType, ta: CXType) -> Option<&'static str> {
    let tk = tk();
    let x = canon(tx);
    let a = canon(ta);
    if x.kind == tk.constantarray && a.kind == tk.constantarray {
        return member_checks(clang_getArrayElementType(x), clang_getArrayElementType(a));
    }
    if x.kind == tk.pointer && a.kind == tk.pointer {
        if imp(tx) {
            return None;
        }
        return pointer_checks(tx, ta, false);
    }
    if x.kind != tk.record || a.kind != tk.record {
        return None;
    }
    let fx = fields_of(x);
    let fa = fields_of(a);
    let mut r = if fx.len() == fa.len() { None } else { Some("layout") };
    let mut i = 0;
    while r.is_none() && i < fx.len() {
        r = member_checks(clang_getCursorType(fx[i]), clang_getCursorType(fa[i]));
        i += 1;
    }
    r
}

fn value_checks(tx: CXType, ta: CXType) -> Option<&'static str> {
    if !layout_same(canon(tx), canon(ta), tx) {
        return Some("layout");
    }
    member_checks(tx, ta)
}

pub fn pair_checks(fx: CXType, fa: CXType, depth: i32, w: &[Waiver]) -> Option<&'static str> {
    let tk = tk();
    let fx = desugar_to(fx, tk.functionproto, tk.functionnoproto);
    let fa = canon(fa);
    let n = clang_getNumArgTypes(fx);
    for i in -1..n {
        let mut tx = if i < 0 {
            clang_getResultType(fx)
        } else {
            clang_getArgType(fx, i as u32)
        };
        let ta = if i < 0 {
            clang_getResultType(fa)
        } else {
            clang_getArgType(fa, i as u32)
        };
        let kx = canon(tx).kind;
        if kx == tk.constantarray || kx == tk.incompletearray || kx == tk.variablearray {
            tx = clang_getArgType(canon(fx), i as u32);
        }
        if i >= 0 && canon(tx).kind == tk.record && transparent_union(canon(tx)) {
            let ux = fields_of(canon(tx));
            let ua = fields_of(canon(ta));
            let mut r = if ux.len() == ua.len() { None } else { Some("layout") };
            let mut j = 0;
            while r.is_none() && j < ux.len() {
                let mx = clang_getCursorType(ux[j]);
                let ma = clang_getCursorType(ua[j]);
                r = if canon(mx).kind != tk.pointer || canon(ma).kind != tk.pointer {
                    if layout_same(canon(mx), canon(ma), mx) {
                        None
                    } else {
                        Some("layout")
                    }
                } else if is_fn_kind(canon(clang_getPointeeType(canon(mx))).kind) {
                    Some("callback-pointer")
                } else {
                    pointer_checks(mx, ma, false)
                };
                j += 1;
            }
            if r.is_some() {
                return r;
            }
            continue;
        }
        if canon(tx).kind == tk.record && canon(ta).kind == tk.record {
            let r = value_checks(tx, ta);
            if r.is_some() {
                return r;
            }
            continue;
        }
        if canon(tx).kind == tk.blockpointer && canon(ta).kind == tk.blockpointer {
            let bxs = clang_getPointeeType(desugar_to(tx, tk.blockpointer, tk.blockpointer));
            let r = pair_checks(bxs, clang_getPointeeType(canon(ta)), depth + 1, &[]);
            if r.is_some() {
                return r;
            }
            continue;
        }
        if canon(tx).kind != tk.pointer || canon(ta).kind != tk.pointer || imp(tx) {
            continue;
        }
        let pxs = clang_getPointeeType(desugar_to(tx, tk.pointer, tk.pointer));
        if is_fn_kind(canon(pxs).kind) {
            let r = pair_checks(pxs, clang_getPointeeType(canon(ta)), depth + 1, &[]);
            if r.is_some() {
                return r;
            }
            continue;
        }
        let mut waived = false;
        if depth == 0 {
            for wj in w {
                if wj.argpos == i {
                    waived = true;
                }
            }
        }
        let r = pointer_checks(tx, ta, waived);
        if r.is_some() {
            return r;
        }
    }
    None
}
