//! tsearch, tfind, tdelete and twalk for i386 guests (include/ocerz/m32.h).  libc's trees are made of nodes it
//! allocates, whose first word is the key a caller reads straight out of the node tsearch hands back: on arm64 that
//! word is 8 bytes and the node host memory, and the root the caller passes is a 4-byte guest cell libc would read 8
//! bytes from (VLC 1.1's tfind faulted in libc).  So the tree is kept in guest memory instead, an AVL tree of 16-byte
//! nodes {key, left, right, height} from the guest heap, with the caller's comparison and action functions called as
//! guest code.  tdelete answers the deleted node's parent, or 1 for the root, as BSD's does.

use crate::m32::{M32SpecialEntry, m32_arg, m32_ok, m32_rd, m32_wr};
use crate::m32_mem::{m32_free, m32_malloc};
use crate::vm::Vm;
use crate::{m32_handlers, m32_table};

const KEY: u32 = 0;
const LEFT: u32 = 4;
const RIGHT: u32 = 8;
const HEIGHT: u32 = 12;
const NODE_BYTES: u32 = 16;

struct Tree {
    vm: *mut Vm,
    compar: u32,
    key: u32,
}

fn at(n: u32, f: u32) -> u32 {
    m32_rd(n + f)
}

fn set(n: u32, f: u32, v: u32) {
    m32_wr(n + f, v);
}

fn height(n: u32) -> u32 {
    if n != 0 { at(n, HEIGHT) } else { 0 }
}

/// Calls guest function `f` with `args`.
///
/// # Safety
///
/// `vm` this thread's.
unsafe fn call(vm: *mut Vm, f: u32, args: &[u32]) -> u32 {
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe { crate::m32_callback::m32_call(vm, f, args.as_ptr(), args.len() as i32, none, core::ptr::null_mut()) }
}

impl Tree {
    /// # Safety
    ///
    /// `vm` this thread's, `node` a node.
    unsafe fn compare(&self, node: u32) -> i32 {
        // SAFETY: per the contract.
        unsafe { call(self.vm, self.compar, &[self.key, at(node, KEY)]) as i32 }
    }
}

fn fix(n: u32) {
    set(n, HEIGHT, 1 + height(at(n, LEFT)).max(height(at(n, RIGHT))));
}

fn rotate_right(n: u32) -> u32 {
    let l = at(n, LEFT);
    set(n, LEFT, at(l, RIGHT));
    set(l, RIGHT, n);
    fix(n);
    fix(l);
    l
}

fn rotate_left(n: u32) -> u32 {
    let r = at(n, RIGHT);
    set(n, RIGHT, at(r, LEFT));
    set(r, LEFT, n);
    fix(n);
    fix(r);
    r
}

fn balance(n: u32) -> u32 {
    fix(n);
    let b = height(at(n, LEFT)) as i32 - height(at(n, RIGHT)) as i32;
    if b > 1 {
        let l = at(n, LEFT);
        if height(at(l, LEFT)) < height(at(l, RIGHT)) {
            set(n, LEFT, rotate_left(l));
        }
        return rotate_right(n);
    }
    if b < -1 {
        let r = at(n, RIGHT);
        if height(at(r, RIGHT)) < height(at(r, LEFT)) {
            set(n, RIGHT, rotate_right(r));
        }
        return rotate_left(n);
    }
    n
}

/// The subtree `n` with the key in it; `node` is the key's node, new or found.
///
/// # Safety
///
/// `t.vm` this thread's.
unsafe fn insert(t: &Tree, mut n: u32, node: &mut u32) -> u32 {
    if n == 0 {
        n = m32_malloc(NODE_BYTES);
        if n != 0 {
            set(n, KEY, t.key);
            set(n, LEFT, 0);
            set(n, RIGHT, 0);
            set(n, HEIGHT, 1);
        }
        *node = n;
        return n;
    }
    // SAFETY: per the contract.
    unsafe {
        let c = t.compare(n);
        if c == 0 {
            *node = n;
            return n;
        }
        let side = if c < 0 { LEFT } else { RIGHT };
        set(n, side, insert(t, at(n, side), node));
    }
    balance(n)
}

fn remove_min(n: u32, min: &mut u32) -> u32 {
    if at(n, LEFT) == 0 {
        *min = n;
        return at(n, RIGHT);
    }
    set(n, LEFT, remove_min(at(n, LEFT), min));
    balance(n)
}

/// The subtree `n` without the key; `parent` the deleted node's parent, `gone` whether one was.
///
/// # Safety
///
/// `t.vm` this thread's.
unsafe fn remove_key(t: &Tree, n: u32, up: u32, parent: &mut u32, gone: &mut bool) -> u32 {
    if n == 0 {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let c = t.compare(n);
        if c < 0 {
            set(n, LEFT, remove_key(t, at(n, LEFT), n, parent, gone));
        } else if c > 0 {
            set(n, RIGHT, remove_key(t, at(n, RIGHT), n, parent, gone));
        } else {
            let (l, mut r) = (at(n, LEFT), at(n, RIGHT));
            *gone = true;
            *parent = up;
            m32_free(n);
            if r == 0 {
                return l;
            }
            let mut min = 0;
            r = remove_min(r, &mut min);
            set(min, LEFT, l);
            set(min, RIGHT, r);
            return balance(min);
        }
    }
    balance(n)
}

/// twalk(const void *root, void (*action)(const void *node, VISIT, int level)): preorder 0, postorder 1, endorder 2,
/// leaf 3.
///
/// # Safety
///
/// `vm` this thread's.
unsafe fn walk(vm: *mut Vm, action: u32, n: u32, level: u32) {
    let (l, r) = (at(n, LEFT), at(n, RIGHT));
    // SAFETY: per the contract.
    unsafe {
        if l == 0 && r == 0 {
            call(vm, action, &[n, 3, level]);
            return;
        }
        call(vm, action, &[n, 0, level]);
        if l != 0 {
            walk(vm, action, l, level + 1);
        }
        call(vm, action, &[n, 1, level]);
        if r != 0 {
            walk(vm, action, r, level + 1);
        }
        call(vm, action, &[n, 2, level]);
    }
}

m32_handlers! {
    // tsearch(const void *key, void **rootp, int (*compar)(const void *, const void *))
    fn sp_tsearch(vm, cpu) {
        let rootp = m32_arg(cpu, 1);
        let mut node = 0;
        if rootp == 0 {
            return m32_ok(cpu, 0);
        }
        let t = Tree { vm, compar: m32_arg(cpu, 2), key: m32_arg(cpu, 0) };
        let root = insert(&t, m32_rd(rootp), &mut node);
        m32_wr(rootp, root);
        m32_ok(cpu, node)
    }

    // tfind(const void *key, void *const *rootp, compar)
    fn sp_tfind(vm, cpu) {
        let rootp = m32_arg(cpu, 1);
        let t = Tree { vm, compar: m32_arg(cpu, 2), key: m32_arg(cpu, 0) };
        let mut n = if rootp != 0 { m32_rd(rootp) } else { 0 };
        while n != 0 {
            let c = t.compare(n);
            if c == 0 {
                break;
            }
            n = at(n, if c < 0 { LEFT } else { RIGHT });
        }
        m32_ok(cpu, n)
    }

    // tdelete(const void *key, void **rootp, compar)
    fn sp_tdelete(vm, cpu) {
        let rootp = m32_arg(cpu, 1);
        let (mut parent, mut gone) = (0, false);
        if rootp == 0 || m32_rd(rootp) == 0 {
            return m32_ok(cpu, 0);
        }
        let t = Tree { vm, compar: m32_arg(cpu, 2), key: m32_arg(cpu, 0) };
        let root = remove_key(&t, m32_rd(rootp), 0, &mut parent, &mut gone);
        m32_wr(rootp, root);
        let v = if !gone { 0 } else if parent != 0 { parent } else { 1 };
        m32_ok(cpu, v)
    }

    fn sp_twalk(vm, cpu) {
        if m32_arg(cpu, 0) != 0 && m32_arg(cpu, 1) != 0 {
            walk(vm, m32_arg(cpu, 1), m32_arg(cpu, 0), 0);
        }
        m32_ok(cpu, 0)
    }
}

/// C `const M32SpecialEntry[] m32_tsearch_specials`.
pub static M32_TSEARCH_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_tsearch" => sp_tsearch, c"_tfind" => sp_tfind, c"_tdelete" => sp_tdelete, c"_twalk" => sp_twalk,
};
