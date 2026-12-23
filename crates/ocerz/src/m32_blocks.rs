//! i386 guest blocks and host blocks (include/ocerz/m32_objc.h).
//!
//! An i386 block is `{isa, flags, reserved, invoke, descriptor}`; its descriptor `{reserved, size, [copy, dispose],
//! [signature]}`.  A guest block crossing to the host becomes a global host block (never copied or freed by the host)
//! whose invoke is a callback slot into the guest invoke, aliased to the guest block so the invoke's first argument
//! converts back to it.  A guest stack block is first copied to the guest heap, as Block_copy would, because the host
//! may run it after the frame that made it is gone (dispatch_async).  _Block_copy and friends run here on the i386
//! layout, calling the block's own copy/dispose helpers in the guest.
//!
//! ponytail: heap copies and host wrappers are never freed; a program that makes blocks per frame leaks them.

use crate::cpu::Cpu;
use crate::m32::{M32SpecialEntry, m32_arg, m32_h, m32_ok, m32_rd, m32_wr};
use crate::m32_mem::{m32_malloc, m32_static_alloc};
use crate::m32_objc_types::encoding_notation;
use crate::m32_objcrt::{m32rt_sym, msgsend, sel};
use crate::util::cstr_bytes;
use crate::vm::Vm;
use crate::{cached, m32_handlers, m32_table};
use core::ffi::{CStr, c_char, c_void};
use std::ffi::CString;

const BLOCK_REFCOUNT_MASK: u32 = 0xfffe;
const BLOCK_NEEDS_FREE: u32 = 1 << 24;
const BLOCK_HAS_COPY_DISPOSE: u32 = 1 << 25;
const BLOCK_IS_GLOBAL: u32 = 1 << 28;
const BLOCK_HAS_SIGNATURE: u32 = 1 << 30;
const BLOCK_FIELD_IS_OBJECT: u32 = 3;
const BLOCK_FIELD_IS_BLOCK: u32 = 7;
const BLOCK_FIELD_IS_BYREF: u32 = 8;
const BLOCK_BYREF_CALLER: u32 = 128;

#[repr(C)]
struct HostDesc {
    reserved: u64,
    size: u64,
    copy: *const c_void,
    dispose: *const c_void,
    signature: *const c_char,
}

#[repr(C)]
struct HostBlock {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: *const c_void,
    desc: *const HostDesc,
}

fn isa_of(name: &CStr) -> u32 {
    // SAFETY: C strings.
    unsafe { crate::m32_bridge::m32_export(c"/usr/lib/libSystem.B.dylib".as_ptr(), name.as_ptr()) }
}

fn stack_isa() -> u32 {
    cached!(u32, isa_of(c"__NSConcreteStackBlock"))
}

fn global_isa() -> u32 {
    cached!(u32, isa_of(c"__NSConcreteGlobalBlock"))
}

fn malloc_isa() -> u32 {
    cached!(u32, m32_static_alloc(16, 4))
}

fn desc_signature(blk: u32) -> u32 {
    let (flags, d) = (m32_rd(blk + 4), m32_rd(blk + 16));
    if flags & BLOCK_HAS_SIGNATURE == 0 || d == 0 {
        return 0;
    }
    m32_rd(d + if flags & BLOCK_HAS_COPY_DISPOSE != 0 { 16 } else { 8 })
}

/// # Safety
///
/// `vm` null or a live one.
unsafe fn call2(vm: *mut Vm, f: u32, a: u32, b: u32) {
    let args = [a, b];
    let none = core::ptr::null_mut();
    // SAFETY: per the contract.
    unsafe { crate::m32_callback::m32_call(vm, f, args.as_ptr(), 2, none, core::ptr::null_mut()) };
}

fn copy_guest(to: u32, from: u32, n: u32) {
    // SAFETY: two guest blocks of `n` bytes.
    unsafe { core::ptr::copy(m32_h(from).cast::<u8>(), m32_h(to).cast::<u8>(), n as usize) };
}

/// The guest's Block_copy: a stack block moves to the guest heap, a heap block gains a reference.
///
/// # Safety
///
/// `blk` 0 or a guest block.
unsafe fn block_copy(blk: u32) -> u32 {
    if blk == 0 {
        return 0;
    }
    let (isa, flags) = (m32_rd(blk), m32_rd(blk + 4));
    if isa == global_isa() || flags & BLOCK_IS_GLOBAL != 0 {
        return blk;
    }
    let counted = |flags: u32| (flags & !BLOCK_REFCOUNT_MASK) | (flags.wrapping_add(2) & BLOCK_REFCOUNT_MASK);
    if flags & BLOCK_NEEDS_FREE != 0 {
        m32_wr(blk + 4, counted(flags));
        return blk;
    }
    let d = m32_rd(blk + 16);
    let size = if d != 0 { m32_rd(d + 4) } else { 20 };
    let heap = m32_malloc(size.max(20));
    copy_guest(heap, blk, size);
    m32_wr(heap, malloc_isa());
    m32_wr(heap + 4, (flags & !BLOCK_REFCOUNT_MASK) | BLOCK_NEEDS_FREE | 2);
    if flags & BLOCK_HAS_COPY_DISPOSE != 0 && d != 0 && m32_rd(d + 8) != 0 {
        // SAFETY: the block's own copy helper.
        unsafe { call2(crate::vm::vm_process(), m32_rd(d + 8), heap, blk) };
    }
    heap
}

/// Port of C `m32_is_guest_block` (src/m32_blocks.c:81).
pub fn m32_is_guest_block(g: u32) -> i32 {
    if g == 0 || crate::m32_handle::m32_is_handle(g) != 0 {
        return 0;
    }
    let isa = m32_rd(g);
    (isa == stack_isa() || isa == global_isa() || isa == malloc_isa()).into()
}

fn leak(s: &[u8]) -> *const c_char {
    CString::new(s).unwrap_or_default().into_raw()
}

/// Port of C `m32_block_to_host` (src/m32_blocks.c:89): the host block for a guest one.
///
/// # Safety
///
/// `blk` 0 or a guest block, the signatures null or C strings.
pub unsafe fn m32_block_to_host(mut blk: u32, guest_sig: *const c_char, host_sig: *const c_char) -> *mut c_void {
    use crate::m32_handle::{m32_alias, m32_host, m32_is_handle};
    if blk == 0 {
        return core::ptr::null_mut();
    }
    // SAFETY: a guest value, and per the contract.
    unsafe {
        if m32_is_handle(blk) != 0 || m32_host(blk) != m32_h(blk) {
            if m32_host(blk).is_null() {
                crate::m32_bridge::m32_log_once(
                    c"a guest block's alias is NULL:".as_ptr(),
                    c"m32_block_to_host".as_ptr(),
                );
            }
            return m32_host(blk); // a host block, or one already crossed
        }
        let isa = m32_rd(blk);
        if isa == stack_isa() {
            blk = block_copy(blk);
        } else if m32_host(blk) != m32_h(blk) {
            return m32_host(blk);
        }
        let sig = desc_signature(blk);
        let own = if sig != 0 {
            encoding_notation(crate::m32::m32_str(sig), 512)
        } else {
            None
        };
        let gnote = match own {
            Some(n) => n,
            None if !guest_sig.is_null() => cstr_bytes(guest_sig).to_vec(),
            None => b"v(k)".to_vec(),
        };
        if guest_sig.is_null() && sig == 0 {
            crate::m32_bridge::m32_log_once(
                c"a guest block with no signature crosses as void(^)(void):".as_ptr(),
                c"block".as_ptr(),
            );
        }
        // the same letters: the widths follow the side
        let hnote = if !host_sig.is_null() && sig == 0 {
            cstr_bytes(host_sig).to_vec()
        } else {
            gnote.clone()
        };
        let (gn, hn) = (
            CString::new(gnote).unwrap_or_default(),
            CString::new(hnote).unwrap_or_default(),
        );
        let invoke = crate::m32_callback::m32_callback(m32_rd(blk + 12), gn.as_ptr(), hn.as_ptr());
        if invoke.is_null() {
            let why = format!(
                "invoke {:#x} isa {:#x} flags {:#x} {} / {}",
                m32_rd(blk + 12),
                m32_rd(blk),
                m32_rd(blk + 4),
                gn.to_string_lossy(),
                hn.to_string_lossy()
            );
            let why = CString::new(why).unwrap_or_default();
            crate::m32_bridge::m32_log_once(c"a guest block has no callback:".as_ptr(), why.as_ptr());
            return core::ptr::null_mut();
        }
        let desc = Box::leak(Box::new(HostDesc {
            reserved: 0,
            size: size_of::<HostBlock>() as u64,
            copy: core::ptr::null(),
            dispose: core::ptr::null(),
            signature: if sig != 0 {
                leak(crate::m32::m32_str(sig))
            } else {
                core::ptr::null()
            },
        }));
        let isa = cached!(usize, m32rt_sym(c"_NSConcreteGlobalBlock".as_ptr()) as usize);
        let h = Box::leak(Box::new(HostBlock {
            isa: isa as *const c_void,
            flags: (BLOCK_IS_GLOBAL | if sig != 0 { BLOCK_HAS_SIGNATURE } else { 0 }) as i32,
            reserved: 0,
            invoke,
            desc,
        }));
        let h = core::ptr::from_mut(h).cast();
        m32_alias(blk, h);
        h
    }
}

/// Port of C `m32_block_to_guest` (src/m32_blocks.c:139): a host block handed to the guest: a window block whose invoke
/// calls the host block's.
///
/// # Safety
///
/// `hb` null or a host block.
pub unsafe fn m32_block_to_guest(hb: *mut c_void) -> u32 {
    if hb.is_null() {
        return 0;
    }
    // SAFETY: per the contract.
    unsafe {
        let g = crate::m32_handle::m32_handle_twin_lookup(hb);
        if g != 0 {
            return g;
        }
        let sigf = cached!(usize, m32rt_sym(c"_Block_signature".as_ptr()) as usize);
        let enc = if sigf != 0 {
            let f: unsafe extern "C" fn(*mut c_void) -> *const c_char = core::mem::transmute(sigf);
            f(hb)
        } else {
            core::ptr::null()
        };
        let note = if enc.is_null() {
            None
        } else {
            encoding_notation(cstr_bytes(enc), 512)
        };
        let note = note.unwrap_or_else(|| {
            crate::m32_bridge::m32_log_once(
                c"a host block with no usable signature reaches the guest as void(^)(void):".as_ptr(),
                c"block".as_ptr(),
            );
            b"v(k)".to_vec()
        });
        let note = CString::new(note).unwrap_or_default();
        let invoke = (*hb.cast::<HostBlock>()).invoke.cast_mut();
        let blk = m32_static_alloc(20, 4);
        m32_wr(blk, global_isa());
        m32_wr(blk + 4, BLOCK_IS_GLOBAL);
        m32_wr(
            blk + 12,
            crate::m32_bridge::m32_export_hostfn(invoke, note.as_ptr(), note.as_ptr()),
        );
        crate::m32_handle::m32_alias(blk, hb);
        blk
    }
}

/// Whether the guest's own block, not a host one.
///
/// # Safety
///
/// `b` a guest value.
unsafe fn own_block(b: u32) -> bool {
    // SAFETY: per the contract.
    b != 0 && crate::m32_handle::m32_is_handle(b) == 0 && unsafe { crate::m32_handle::m32_host(b) } == m32_h(b)
}

m32_handlers! {
    fn sp_block_copy(_vm, cpu) {
        let b = m32_arg(cpu, 0);
        let v = if b != 0 && !own_block(b) { b } else { block_copy(b) }; // a host block stays
        m32_ok(cpu, v)
    }

    fn sp_block_release(_vm, cpu) {
        let b = m32_arg(cpu, 0);
        if own_block(b) {
            let flags = m32_rd(b + 4);
            if flags & BLOCK_NEEDS_FREE != 0 && flags & BLOCK_REFCOUNT_MASK != 0 {
                m32_wr(b + 4, (flags & !BLOCK_REFCOUNT_MASK) | (flags.wrapping_sub(2) & BLOCK_REFCOUNT_MASK));
            }
        }
        m32_ok(cpu, 0)
    }

    // _Block_object_assign(dst, src, flags): what a block's copy helper does per captured variable
    fn sp_block_object_assign(vm, cpu) {
        let (dst, src, flags) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        if flags & BLOCK_BYREF_CALLER != 0 {
            // a __block variable's own copy helper: the value is assigned as is (libclosure)
            m32_wr(dst, src);
            return m32_ok(cpu, 0);
        }
        match flags & 0x1f {
            BLOCK_FIELD_IS_OBJECT => {
                let h = crate::m32_objc::m32_objc_to_host(src);
                if !h.is_null() {
                    let retain: unsafe extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
                        core::mem::transmute(msgsend());
                    retain(h, sel(c"retain"));
                }
                m32_wr(dst, src);
            }
            BLOCK_FIELD_IS_BLOCK => m32_wr(dst, block_copy(src)),
            BLOCK_FIELD_IS_BYREF => {
                // {isa, forwarding, flags, size, [keep, destroy], vars}
                let fwd = m32_rd(src + 4);
                if fwd != src {
                    m32_wr(dst, fwd); // already on the heap
                } else {
                    let (size, bflags) = (m32_rd(src + 12), m32_rd(src + 8));
                    let heap = m32_malloc(size.max(16));
                    copy_guest(heap, src, size);
                    m32_wr(heap + 4, heap);
                    m32_wr(src + 4, heap);
                    if bflags & BLOCK_HAS_COPY_DISPOSE != 0 && m32_rd(src + 16) != 0 {
                        call2(vm, m32_rd(src + 16), heap, src);
                    }
                    m32_wr(dst, heap);
                }
            }
            _ => m32_wr(dst, src),
        }
        m32_ok(cpu, 0)
    }

    // see the ponytail above
    fn sp_block_object_dispose(_vm, cpu) {
        m32_ok(cpu, 0)
    }
}

/// C `const M32SpecialEntry[5] m32_block_specials`.
pub static M32_BLOCK_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"__Block_copy" => sp_block_copy, c"__Block_release" => sp_block_release,
    c"__Block_object_assign" => sp_block_object_assign, c"__Block_object_dispose" => sp_block_object_dispose,
};
