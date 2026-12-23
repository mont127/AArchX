//! Writing the notation of include/ocerz/abi.h for a type: what becomes a fn, a structure by value, a callback or
//! a block, and the refusals (the stub reasons) when a type cannot be written.  See the header comment of the
//! sdkgen binary for the rules this implements.

use crate::cl::*;
use crate::die;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};

pub const ARCH_X86: usize = 0;
pub const ARCH_ARM: usize = 1;
pub const SIG_MAX_ARGS: i32 = 16;
pub const SIG_CB_MAX: usize = 48;
pub const SIG_STRUCT_MEMBERS: i32 = 16;
pub const SIG_STRUCT_DEPTH: i32 = 8;
pub const MAX_FIELDS: usize = 4096;

/// --guest i386 generates m32's database (runtime/apis32): the first parse is i386 instead of x86_64, each
/// function keeps both notations, and the guest side adds s (a C string), P (one pointer written through a
/// pointer), W/V (one signed/unsigned long written through a pointer) and Q (a pointer to data whose i386 and
/// arm64 layouts differ).  `GUEST_SIDE` is set while the i386 notation is being written.
pub static GUEST32: AtomicBool = AtomicBool::new(false);
pub static GUEST_SIDE: AtomicBool = AtomicBool::new(false);
static SMALL_ALIGN_ONLY: AtomicBool = AtomicBool::new(false);

pub fn guest32() -> bool {
    GUEST32.load(Ordering::Relaxed)
}

pub fn guest_side() -> bool {
    GUEST_SIDE.load(Ordering::Relaxed)
}

/// The C reason strings: `None` is success.
pub type Reason = Option<&'static str>;

thread_local! {
    static TU_MEMO: RefCell<HashMap<String, bool>> = RefCell::new(HashMap::new());
}

pub fn is_fn_kind(k: i32) -> bool {
    k == tk().functionproto || k == tk().functionnoproto
}

pub fn canon(t: CXType) -> CXType {
    clang_getCanonicalType(t)
}

fn desugar_step(t: CXType) -> Option<CXType> {
    let tk = tk();
    if t.kind == tk.elaborated {
        Some(clang_Type_getNamedType(t))
    } else if t.kind == tk.attributed {
        Some(clang_Type_getModifiedType(t))
    } else if t.kind == tk.typedef {
        Some(clang_getTypedefDeclUnderlyingType(clang_getTypeDeclaration(t)))
    } else {
        None
    }
}

pub fn desugar_to(mut t: CXType, kind_a: i32, kind_b: i32) -> CXType {
    for _ in 0..64 {
        if t.kind == kind_a || t.kind == kind_b {
            return t;
        }
        match desugar_step(t) {
            Some(n) => t = n,
            None => break,
        }
    }
    canon(t)
}

pub fn typedef_chain_has(mut t: CXType, name: &str) -> bool {
    for _ in 0..64 {
        if t.kind == tk().typedef && cx(clang_getTypedefName(t)) == name {
            return true;
        }
        match desugar_step(t) {
            Some(n) => t = n,
            None => return false,
        }
    }
    false
}

pub fn innermost_typedef(mut t: CXType) -> Option<String> {
    let mut name = None;
    for _ in 0..64 {
        if t.kind == tk().typedef {
            name = Some(cx(clang_getTypedefName(t)));
        }
        match desugar_step(t) {
            Some(n) => t = n,
            None => break,
        }
    }
    name
}

pub fn record_key(c: CXType) -> String {
    cx(clang_getTypeSpelling(clang_getUnqualifiedType(c)))
}

pub fn is_va_list_tag(c: CXType) -> bool {
    if c.kind != tk().record {
        return false;
    }
    record_key(c) == "struct __va_list_tag"
}

/// The signedness of an integer kind, or `None` for any other.
pub fn is_integer_kind(k: i32) -> Option<bool> {
    let tk = tk();
    if k == tk.char_s
        || k == tk.schar
        || k == tk.short
        || k == tk.int
        || k == tk.long
        || k == tk.longlong
        || k == tk.wchar
    {
        return Some(true);
    }
    if k == tk.char_u
        || k == tk.uchar
        || k == tk.ushort
        || k == tk.uint
        || k == tk.ulong
        || k == tk.ulonglong
        || k == tk.char16
        || k == tk.char32
    {
        return Some(false);
    }
    None
}

pub fn returns_retained(decl: CXCursor) -> bool {
    let policy = clang_getCursorPrintingPolicy(decl);
    let text = cx(clang_getCursorPrettyPrinted(decl, policy));
    clang_PrintingPolicy_dispose(policy);
    text.contains("ns_returns_retained")
}

pub fn transparent_union(c: CXType) -> bool {
    let decl = clang_getTypeDeclaration(c);
    if decl.kind != ck().union_decl || clang_Type_getSizeOf(c) < 0 {
        return false;
    }
    let key = record_key(c);
    if let Some(v) = TU_MEMO.with(|m| m.borrow().get(&key).copied()) {
        return v;
    }
    let policy = clang_getCursorPrintingPolicy(decl);
    let text = cx(clang_getCursorPrettyPrinted(decl, policy));
    clang_PrintingPolicy_dispose(policy);
    let head = match text.find('{') {
        Some(b) => &text[..b],
        None => &text[..],
    };
    let hit = head.contains("transparent_union");
    TU_MEMO.with(|m| m.borrow_mut().insert(key, hit));
    hit
}

extern "C" fn first_field_visit(c: CXCursor, d: CXClientData) -> i32 {
    // SAFETY: `d` is the `&mut CXCursor` that `first_field_type` passed to `visit_fields`.
    unsafe { *d.cast::<CXCursor>() = c };
    CXVISIT_BREAK
}

pub fn first_field_type(rec: CXType) -> CXType {
    let mut f = clang_getNullCursor();
    visit_fields(rec, first_field_visit, std::ptr::from_mut(&mut f).cast::<c_void>());
    clang_getCursorType(f)
}

struct FieldList {
    v: Vec<CXCursor>,
}

extern "C" fn field_visit(c: CXCursor, d: CXClientData) -> i32 {
    // SAFETY: `d` is the `&mut FieldList` that `fields_of` passed to `visit_fields`.
    let fl = unsafe { &mut *d.cast::<FieldList>() };
    if fl.v.len() < MAX_FIELDS {
        fl.v.push(c);
    }
    CXVISIT_CONTINUE
}

/// The fields of a record, in declaration order.
pub fn fields_of(rec: CXType) -> Vec<CXCursor> {
    let mut fl = FieldList { v: Vec::new() };
    visit_fields(rec, field_visit, std::ptr::from_mut(&mut fl).cast::<c_void>());
    if fl.v.len() >= MAX_FIELDS {
        die!("a record has more than {} fields", MAX_FIELDS);
    }
    fl.v
}

#[derive(Clone, Copy, Default)]
struct Flat {
    members: i32,
    layout_bad: i32,
    align_only: i32,
}

fn align_up(n: i64, align: i64) -> i64 {
    (n + align - 1) / align * align
}

fn is_imp(t: CXType) -> bool {
    typedef_chain_has(t, "IMP")
}

fn is_dispatch_time(t: CXType) -> bool {
    typedef_chain_has(t, "dispatch_time_t")
}

pub fn keeps_typedef(t: CXType) -> bool {
    is_imp(t) || is_dispatch_time(t)
}

pub fn imp(t: CXType) -> bool {
    is_imp(t)
}

fn first_byte(s: &str) -> u8 {
    s.as_bytes().first().copied().unwrap_or(0)
}

fn flat_type(
    f: &mut Flat,
    out: &mut String,
    t: CXType,
    depth: i32,
    level: i32,
    size: &mut i64,
    align: &mut i64,
) -> Reason {
    let tk = tk();
    let c = canon(t);
    if c.kind == tk.record {
        if is_va_list_tag(c) {
            return Some("va-list");
        }
        return flat_record(f, out, c, depth, level + 1, size, align);
    }
    if c.kind == tk.constantarray {
        let n = clang_getArraySize(c);
        if n <= 0 {
            return Some("struct-flexible-array");
        }
        let mut one = String::new();
        let mut g = Flat::default();
        let mut esize = 0i64;
        let mut ealign = 1i64;
        let mut r = flat_type(
            &mut g,
            &mut one,
            clang_getArrayElementType(c),
            depth,
            level,
            &mut esize,
            &mut ealign,
        );
        if r.is_none()
            && (n > i64::from(SIG_STRUCT_MEMBERS)
                || i64::from(f.members) + i64::from(g.members) * n > i64::from(SIG_STRUCT_MEMBERS))
        {
            r = Some("struct-too-many-members");
        }
        if r.is_none() {
            for _ in 0..n {
                out.push_str(&one);
            }
            f.members += (i64::from(g.members) * n) as i32;
            f.layout_bad |= g.layout_bad;
            f.align_only |= g.align_only;
            *size = esize * n;
            *align = ealign;
        }
        return r;
    }
    if c.kind == tk.incompletearray || c.kind == tk.variablearray {
        return Some("struct-flexible-array");
    }
    if c.kind == tk.pointer && is_fn_kind(canon(clang_getPointeeType(c)).kind) && !is_imp(t) {
        return Some("struct-callback");
    }
    if c.kind == tk.blockpointer {
        return Some("block");
    }
    if c.kind == tk.longdouble {
        return Some("long-double");
    }
    let mut one = String::new();
    let mut r = type_class(t, depth, false, &mut one);
    if r.is_none() {
        f.members += 1;
        if f.members > SIG_STRUCT_MEMBERS {
            r = Some("struct-too-many-members");
        } else {
            let k = first_byte(&one);
            *size = if b"bB".contains(&k) {
                1
            } else if b"hH".contains(&k) {
                2
            } else if b"iuf".contains(&k) {
                4
            } else {
                8
            };
            if guest_side() && b"psPQWV@#:".contains(&k) {
                *size = 4;
            }
            // I386 aligns 8-byte members to 4
            *align = if guest_side() { clang_Type_getAlignOf(c) } else { *size };
            if clang_Type_getSizeOf(c) != *size {
                f.layout_bad = 1;
            }
            out.push_str(if k == b'T' { "L" } else { &one });
        }
    }
    r
}

/// One structure's members.  cap, when not 0, is the most any member is aligned to: a structure declared under
/// #pragma pack(2) (Carbon's ProcessInfoRec, AEDesc) has its arm64 pointers at offsets natural alignment would not
/// give, and its notation says so with the digit after its brace, "{2up}" (m32 only: --guest i386).
fn flat_members(
    f: &mut Flat,
    out: &mut String,
    fl: &[CXCursor],
    depth: i32,
    level: i32,
    cap: i64,
    off: &mut i64,
    al: &mut i64,
) -> Reason {
    for field in fl {
        if clang_Cursor_isBitField(*field) != 0 {
            return Some("struct-bitfield");
        }
        let mut msize = 0i64;
        let mut malign = 1i64;
        let r = flat_type(
            f,
            out,
            clang_getCursorType(*field),
            depth,
            level,
            &mut msize,
            &mut malign,
        );
        if r.is_some() {
            return r;
        }
        if cap != 0 && malign > cap {
            malign = cap;
        }
        *off = align_up(*off, malign);
        if clang_Cursor_getOffsetOfField(*field) != *off * 8 {
            f.layout_bad = 1;
        }
        *off += msize;
        if malign > *al {
            *al = malign;
        }
    }
    None
}

fn flat_record(
    f: &mut Flat,
    out: &mut String,
    rec: CXType,
    depth: i32,
    level: i32,
    size: &mut i64,
    align: &mut i64,
) -> Reason {
    if level > SIG_STRUCT_DEPTH {
        return Some("struct-too-deep");
    }
    if clang_getTypeDeclaration(rec).kind == ck().union_decl {
        return Some("union-value");
    }
    let real_size = clang_Type_getSizeOf(rec);
    let real_align = clang_Type_getAlignOf(rec);
    if real_size < 0 || real_align < 0 {
        return Some("struct-incomplete");
    }
    let fl = fields_of(rec);
    let mut r: Reason = if fl.is_empty() { Some("struct-empty") } else { None };
    let mut off = 0i64;
    let mut al = 1i64;
    let start = out.len();
    let before = *f;
    out.push('{');
    if r.is_none() {
        r = flat_members(f, out, &fl, depth, level, 0, &mut off, &mut al);
    }
    if r.is_none()
        && super::notation::guest32()
        && (f.layout_bad > before.layout_bad || align_up(off, al) != real_size)
        && real_align < al
        && (real_align == 1 || real_align == 2 || real_align == 4)
    {
        // packed: again, no member aligned past the structure
        out.truncate(start);
        *f = before;
        out.push('{');
        out.push((b'0' + real_align as u8) as char);
        off = 0;
        al = 1;
        r = flat_members(f, out, &fl, depth, level, real_align, &mut off, &mut al);
    }
    if r.is_some() {
        return r;
    }
    out.push('}');
    *size = align_up(off, al);
    *align = al;
    if *size != real_size {
        f.layout_bad = 1;
    } else if *align != real_align {
        f.align_only = 1;
    }
    None
}

pub fn type_class(t: CXType, depth: i32, is_result: bool, out: &mut String) -> Reason {
    let tk = tk();
    let c = canon(t);
    let k = c.kind;
    if k == tk.pointer && is_imp(t) {
        out.push('p');
        return None;
    }
    if k == tk.void {
        if !is_result {
            return Some("void-argument");
        }
        out.push('v');
        return None;
    }
    if k == tk.bool {
        out.push('B');
        return None;
    }
    if is_dispatch_time(t) {
        out.push('T');
        return None;
    }
    if let Some(sign) = is_integer_kind(k) {
        return match clang_Type_getSizeOf(c) {
            1 => {
                out.push(if sign { 'b' } else { 'B' });
                None
            }
            2 => {
                out.push(if sign { 'h' } else { 'H' });
                None
            }
            4 => {
                out.push(if sign { 'i' } else { 'u' });
                None
            }
            8 => {
                out.push(if sign { 'l' } else { 'L' });
                None
            }
            _ => Some("integer-width"),
        };
    }
    if k == tk.int128 || k == tk.uint128 {
        return Some("int128");
    }
    if k == tk.float {
        out.push('f');
        return None;
    }
    if k == tk.double {
        out.push('d');
        return None;
    }
    if k == tk.longdouble {
        if depth > 0 {
            return Some("long-double");
        }
        out.push('D');
        return None;
    }
    if k == tk.half || k == tk.float16 || k == tk.float128 {
        return Some("float-width");
    }
    if k == tk.enum_ {
        let it = clang_getEnumDeclIntegerType(clang_getTypeDeclaration(c));
        if it.kind == tk.invalid {
            return Some("unsupported-type");
        }
        return type_class(it, depth, is_result, out);
    }
    if k == tk.pointer {
        let pc = canon(clang_getPointeeType(c));
        if is_fn_kind(pc.kind) {
            if depth > 0 {
                return Some(if is_result {
                    "callback-result"
                } else {
                    "nested-callback"
                });
            }
            let mut cb = String::new();
            let mut r = fn_notation(pc, depth + 1, &mut cb);
            if r.is_none() && cb.len() >= SIG_CB_MAX {
                r = Some("callback-too-long");
            }
            if r.is_none() {
                out.push_str("c{");
                out.push_str(&cb);
                out.push('}');
            }
            return r;
        }
        if is_va_list_tag(pc) {
            return Some("va-list");
        }
        if guest_side() && (pc.kind == tk.char_s || pc.kind == tk.char_u || pc.kind == tk.schar || pc.kind == tk.uchar)
        {
            out.push('s');
            return None;
        }
        let mut q = pc;
        let mut guard = 0;
        while guard < 16 && q.kind == tk.pointer {
            q = canon(clang_getPointeeType(q));
            if is_fn_kind(q.kind) {
                return Some("callback-pointer");
            }
            guard += 1;
        }
        out.push('p');
        return None;
    }
    if k == tk.blockpointer {
        let mut bb = String::new();
        let mut r = fn_notation(canon(clang_getPointeeType(c)), depth + 1, &mut bb);
        if r.is_none() && bb.len() >= SIG_CB_MAX {
            r = Some("block-too-long");
        }
        if r.is_none() {
            out.push_str("k{");
            out.push_str(&bb);
            out.push('}');
        }
        return r;
    }
    if k == tk.objcobjectpointer || k == tk.objcid || k == tk.objcclass || k == tk.objcsel {
        // M32 converts objects, classes and selectors each their own way
        out.push(if !guest32() {
            'p'
        } else if k == tk.objcclass {
            '#'
        } else if k == tk.objcsel {
            ':'
        } else {
            '@'
        });
        return None;
    }
    if k == tk.record {
        if is_va_list_tag(c) {
            return Some("va-list");
        }
        if !is_result && transparent_union(c) {
            return type_class(first_field_type(c), depth, is_result, out);
        }
        let mut sb = String::new();
        let mut f = Flat::default();
        let mut size = 0i64;
        let mut align = 1i64;
        let mut r = flat_record(&mut f, &mut sb, c, depth, 1, &mut size, &mut align);
        if r.is_none() && (f.layout_bad != 0 || (f.align_only != 0 && size <= 16 && align > 8)) {
            r = Some("struct-layout");
        }
        if r.is_none() && f.align_only != 0 && size <= 16 {
            SMALL_ALIGN_ONLY.store(true, Ordering::Relaxed);
        }
        if r.is_none() {
            out.push_str(&sb);
        }
        return r;
    }
    if k == tk.complex {
        return Some("complex");
    }
    if k == tk.vector {
        return Some("vector");
    }
    if k == tk.atomic {
        return Some("atomic");
    }
    if k == tk.unexposed {
        return Some("unexposed-type");
    }
    Some("unsupported-type")
}

pub fn fn_notation(fnc: CXType, depth: i32, out: &mut String) -> Reason {
    let tk = tk();
    let fc = canon(fnc);
    if fc.kind == tk.functionnoproto {
        return Some("no-prototype");
    }
    if fc.kind != tk.functionproto {
        return Some("unsupported-type");
    }
    if clang_isFunctionTypeVariadic(fc) != 0 {
        return Some("variadic");
    }
    let n = clang_getNumArgTypes(fc);
    if n < 0 {
        return Some("no-prototype");
    }
    if n > SIG_MAX_ARGS {
        return Some("too-many-args");
    }
    let outer_small = SMALL_ALIGN_ONLY.load(Ordering::Relaxed);
    SMALL_ALIGN_ONLY.store(false, Ordering::Relaxed);
    let rs = clang_getResultType(fnc);
    let mut r = type_class(
        if keeps_typedef(rs) { rs } else { clang_getResultType(fc) },
        depth,
        true,
        out,
    );
    let mut gprs = 0i32;
    let mut fprs = 0i32;
    out.push('(');
    let mut i = 0;
    while r.is_none() && i < n {
        let as_ = if fnc.kind == tk.functionproto {
            clang_getArgType(fnc, i as u32)
        } else {
            fc
        };
        let at = out.len();
        r = type_class(
            if keeps_typedef(as_) {
                as_
            } else {
                clang_getArgType(fc, i as u32)
            },
            depth,
            false,
            out,
        );
        if r.is_some() {
            break;
        }
        let note = out.as_bytes()[at..].to_vec();
        if note[0] != b'{' {
            if b"fdD".contains(&note[0]) {
                fprs += 1;
            } else {
                gprs += 1;
            }
            i += 1;
            continue;
        }
        let mut same = true;
        let mut members = 0i32;
        for &c in &note[1..] {
            if c == b'}' {
                break;
            }
            same &= c == note[1] && b"fd".contains(&c);
            members += 1;
        }
        let size = clang_Type_getSizeOf(canon(clang_getArgType(fc, i as u32)));
        if same && members <= 4 {
            fprs += members;
        } else {
            gprs += if size > 16 { 1 } else { ((size + 7) / 8) as i32 };
        }
        i += 1;
    }
    if r.is_none() && SMALL_ALIGN_ONLY.load(Ordering::Relaxed) && (gprs > 8 || fprs > 8) {
        r = Some("struct-layout");
    }
    SMALL_ALIGN_ONLY.store(
        outer_small || SMALL_ALIGN_ONLY.load(Ordering::Relaxed),
        Ordering::Relaxed,
    );
    if r.is_some() {
        return r;
    }
    out.push(')');
    None
}

fn at(s: &[u8], i: usize) -> u8 {
    s.get(i).copied().unwrap_or(0)
}

fn sig_struct_valid(s: &[u8], sp: &mut usize, level: i32, members: &mut i32) -> bool {
    let mut p = *sp + 1;
    let mut count = 0;
    if level > SIG_STRUCT_DEPTH {
        return false;
    }
    while at(s, p) != b'}' {
        if at(s, p) == b'{' {
            if !sig_struct_valid(s, &mut p, level + 1, members) {
                return false;
            }
        } else if at(s, p) != 0 && b"bBhHiulLpfd".contains(&at(s, p)) {
            *members += 1;
            if *members > SIG_STRUCT_MEMBERS {
                return false;
            }
            p += 1;
        } else {
            return false;
        }
        count += 1;
    }
    if count == 0 {
        return false;
    }
    *sp = p + 1;
    true
}

fn find_close(s: &[u8], open: usize) -> usize {
    let mut close = open;
    let mut level = 0;
    while close < s.len() && s[close] != 0 {
        if s[close] == b'{' {
            level += 1;
        } else if s[close] == b'}' {
            let l = level;
            level -= 1;
            if l == 0 {
                break;
            }
        }
        close += 1;
    }
    close
}

fn sig_block_valid(s: &[u8], sp: &mut usize) -> bool {
    let open = *sp + 2;
    let close = find_close(s, open);
    if at(s, close) != b'}' {
        return false;
    }
    let len = close - open;
    if len >= SIG_CB_MAX || s[open..close].contains(&b'c') {
        return false;
    }
    if len > 0 && !sig_valid_bytes(&s[open..close], false) {
        return false;
    }
    *sp = close + 1;
    true
}

fn sig_class_valid(s: &[u8], sp: &mut usize, allow_cb: bool, is_result: bool) -> bool {
    let c = at(s, *sp);
    if c == b'k' {
        if at(s, *sp + 1) != b'{' {
            return false;
        }
        return sig_block_valid(s, sp);
    }
    if c == b'{' {
        let mut members = 0;
        let mut p = *sp;
        if !sig_struct_valid(s, &mut p, 1, &mut members) {
            return false;
        }
        *sp = p;
        return true;
    }
    if c == b'c' {
        if !allow_cb || at(s, *sp + 1) != b'{' {
            return false;
        }
        let open = *sp + 2;
        let close = find_close(s, open);
        if at(s, close) != b'}' {
            return false;
        }
        let len = close - open;
        if len >= SIG_CB_MAX || s[open..close].contains(&b'c') {
            return false;
        }
        if !sig_valid_bytes(&s[open..close], false) {
            return false;
        }
        *sp = close + 1;
        return true;
    }
    let set: &[u8] = if is_result { b"vbBhHiulLTpfdD" } else { b"bBhHiulLTpfdD" };
    if c == 0 || !set.contains(&c) {
        return false;
    }
    *sp += 1;
    true
}

fn sig_valid_bytes(s: &[u8], allow_cb: bool) -> bool {
    let mut p = 0usize;
    if !sig_class_valid(s, &mut p, allow_cb, true) {
        return false;
    }
    if at(s, p) != b'(' {
        return false;
    }
    p += 1;
    let mut n = 0;
    while at(s, p) != 0 && at(s, p) != b')' {
        if !sig_class_valid(s, &mut p, allow_cb, false) {
            return false;
        }
        n += 1;
        if n > SIG_MAX_ARGS {
            return false;
        }
    }
    at(s, p) == b')' && at(s, p + 1) == 0
}

/// Whether `s` is a well-formed function notation (a result class and parenthesised argument classes).
pub fn sig_valid(s: &str, allow_cb: bool) -> bool {
    sig_valid_bytes(s.as_bytes(), allow_cb)
}

pub fn nameable(spelling: &str) -> bool {
    !spelling.contains('(')
}

pub fn set_small_align_only(v: bool) {
    SMALL_ALIGN_ONLY.store(v, Ordering::Relaxed);
}
