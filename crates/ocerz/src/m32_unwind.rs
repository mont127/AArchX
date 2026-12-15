//! C++ exception unwinding for i386 guests (include/ocerz/m32.h).
//!
//! The guest's libstdc++ (runtime/guest32) imports the _Unwind_* calls from libSystem, so they land here: the Itanium
//! ABI's two-phase unwinder (search, then cleanup, as LLVM libunwind does it) over the guest images' __TEXT,__eh_frame,
//! calling each frame's own personality routine (the guest's __gxx_personality_v0) in the guest.  A frame is the
//! registers at its call site; Darwin's i386 eh_frame numbers them eax 0, ecx 1, edx 2, ebx 3, ebp 4, esp 5, esi 6,
//! edi 7, eip 8 (ebp and esp swapped from the SysV numbering).  The context the personality is handed is a Frame in
//! the guest heap that it only passes back to the calls below; a landing pad is entered by loading the guest CPU.
//!
//! ponytail: __eh_frame only (a function with nothing but a compact __unwind_info entry ends the stack, logged); no
//! forced unwinding (_Unwind_ForcedUnwind); DWARF expressions in CFI end the stack too.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

use crate::cpu::Cpu;
use crate::m32_image::M32Image;
use crate::vm::Vm;

/// C `R_EAX` (src/m32_unwind.c).
const R_EAX: i64 = 0;

/// C `R_ECX` (src/m32_unwind.c).
const R_ECX: i64 = 1;

/// C `R_EDX` (src/m32_unwind.c).
const R_EDX: i64 = 2;

/// C `R_EBX` (src/m32_unwind.c).
const R_EBX: i64 = 3;

/// C `R_EBP` (src/m32_unwind.c).
const R_EBP: i64 = 4;

/// C `R_ESP` (src/m32_unwind.c).
const R_ESP: i64 = 5;

/// C `R_ESI` (src/m32_unwind.c).
const R_ESI: i64 = 6;

/// C `R_EDI` (src/m32_unwind.c).
const R_EDI: i64 = 7;

/// C `R_EIP` (src/m32_unwind.c).
const R_EIP: i64 = 8;

/// C `NREG` (src/m32_unwind.c).
const NREG: i64 = 9;

/// C `URC_FATAL_PHASE2` (src/m32_unwind.c).
const URC_FATAL_PHASE2: i64 = 2;

/// C `URC_FATAL_PHASE1` (src/m32_unwind.c).
const URC_FATAL_PHASE1: i64 = 3;

/// C `URC_END_OF_STACK` (src/m32_unwind.c).
const URC_END_OF_STACK: i64 = 5;

/// C `URC_HANDLER_FOUND` (src/m32_unwind.c).
const URC_HANDLER_FOUND: i64 = 6;

/// C `URC_INSTALL_CONTEXT` (src/m32_unwind.c).
const URC_INSTALL_CONTEXT: i64 = 7;

/// C `URC_CONTINUE_UNWIND` (src/m32_unwind.c).
const URC_CONTINUE_UNWIND: i64 = 8;

/// C `INSTALLED` (src/m32_unwind.c).
const INSTALLED: i64 = -1;

/// C `UA_SEARCH` (src/m32_unwind.c).
const UA_SEARCH: i64 = 1;

/// C `UA_CLEANUP` (src/m32_unwind.c).
const UA_CLEANUP: i64 = 2;

/// C `UA_HANDLER` (src/m32_unwind.c).
const UA_HANDLER: i64 = 4;

/// C `Frame` (m32_unwind.c:28).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub reg: [u32; 9],
    pub func: u32,
    pub lsda: u32,
    pub personality: u32,
    pub args_size: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Frame, reg) == 0);
    assert!(core::mem::offset_of!(Frame, func) == 36);
    assert!(core::mem::offset_of!(Frame, lsda) == 40);
    assert!(core::mem::offset_of!(Frame, personality) == 44);
    assert!(core::mem::offset_of!(Frame, args_size) == 48);
    assert!(core::mem::size_of::<Frame>() == 52);
    assert!(core::mem::align_of::<Frame>() == 4);
};

impl Default for Frame {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

// TODO(port): C function-like macro `RET` at src/m32_unwind.c:33

/// Port of C `rd8` (src/m32_unwind.c:37).
fn rd8(g: u32) -> u32 {
    todo!("port rd8")
}

/// Port of C `rd16` (src/m32_unwind.c:38).
fn rd16(g: u32) -> u32 {
    todo!("port rd16")
}

/// Port of C `uleb` (src/m32_unwind.c:39).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn uleb(p: *mut u32) -> u32 {
    todo!("port uleb")
}

/// Port of C `sleb` (src/m32_unwind.c:51).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sleb(p: *mut u32) -> i32 {
    todo!("port sleb")
}

/// Port of C `enc_ptr` (src/m32_unwind.c:66).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn enc_ptr(p: *mut u32, enc: u32) -> u32 {
    todo!("port enc_ptr")
}

/// C `Cie` (m32_unwind.c:85).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Cie {
    pub code_align: u32,
    pub ra: u32,
    pub renc: u32,
    pub lenc: u32,
    pub personality: u32,
    pub insns: u32,
    pub end: u32,
    pub data_align: i32,
    pub z: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(Cie, code_align) == 0);
    assert!(core::mem::offset_of!(Cie, ra) == 4);
    assert!(core::mem::offset_of!(Cie, renc) == 8);
    assert!(core::mem::offset_of!(Cie, lenc) == 12);
    assert!(core::mem::offset_of!(Cie, personality) == 16);
    assert!(core::mem::offset_of!(Cie, insns) == 20);
    assert!(core::mem::offset_of!(Cie, end) == 24);
    assert!(core::mem::offset_of!(Cie, data_align) == 28);
    assert!(core::mem::offset_of!(Cie, z) == 32);
    assert!(core::mem::size_of::<Cie>() == 36);
    assert!(core::mem::align_of::<Cie>() == 4);
};

impl Default for Cie {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `parse_cie` (src/m32_unwind.c:91).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn parse_cie(c: u32, cie: *mut Cie) -> i32 {
    todo!("port parse_cie")
}

/// C `Fde` (m32_unwind.c:126).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Fde {
    pub start: u32,
    pub end: u32,
    pub at: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Fde, start) == 0);
    assert!(core::mem::offset_of!(Fde, end) == 4);
    assert!(core::mem::offset_of!(Fde, at) == 8);
    assert!(core::mem::size_of::<Fde>() == 12);
    assert!(core::mem::align_of::<Fde>() == 4);
};

impl Default for Fde {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `EhIndex` (m32_unwind.c:127).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct EhIndex {
    pub built: i32,
    pub f: *mut Fde,
    pub n: i32,
}

const _: () = {
    assert!(core::mem::offset_of!(EhIndex, built) == 0);
    assert!(core::mem::offset_of!(EhIndex, f) == 8);
    assert!(core::mem::offset_of!(EhIndex, n) == 16);
    assert!(core::mem::size_of::<EhIndex>() == 24);
    assert!(core::mem::align_of::<EhIndex>() == 8);
};

impl Default for EhIndex {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static EhIndex[256] g_index` (src/m32_unwind.c:128).
static G_INDEX: crate::util::RacyCell<[EhIndex; 256]> =
    // SAFETY: all-zero bytes are a valid `[EhIndex; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_unwind.c:129
/// C `static pthread_mutex_t g_lock` (src/m32_unwind.c:129).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `fde_cmp` (src/m32_unwind.c:131).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fde_cmp(a: *const c_void, b: *const c_void) -> i32 {
    todo!("port fde_cmp")
}

/// Port of C `build_index` (src/m32_unwind.c:137).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn build_index(x: *mut EhIndex, img: *const M32Image) {
    todo!("port build_index")
}

/// Port of C `find_fde` (src/m32_unwind.c:169).
fn find_fde(pc: u32) -> u32 {
    todo!("port find_fde")
}

/// C `RULE_SAME` (src/m32_unwind.c).
const RULE_SAME: i64 = 0;

/// C `RULE_OFFSET` (src/m32_unwind.c).
const RULE_OFFSET: i64 = 1;

/// C `RULE_VAL` (src/m32_unwind.c).
const RULE_VAL: i64 = 2;

/// C `RULE_REG` (src/m32_unwind.c).
const RULE_REG: i64 = 3;

/// C `Row` (m32_unwind.c:199).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub cfa_reg: u32,
    pub args_size: u32,
    pub cfa_off: i32,
    pub kind: [u8; 9],
    pub off: [i32; 9],
}

const _: () = {
    assert!(core::mem::offset_of!(Row, cfa_reg) == 0);
    assert!(core::mem::offset_of!(Row, args_size) == 4);
    assert!(core::mem::offset_of!(Row, cfa_off) == 8);
    assert!(core::mem::offset_of!(Row, kind) == 12);
    assert!(core::mem::offset_of!(Row, off) == 24);
    assert!(core::mem::size_of::<Row>() == 60);
    assert!(core::mem::align_of::<Row>() == 4);
};

impl Default for Row {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `set_rule` (src/m32_unwind.c:206).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn set_rule(row: *mut Row, reg: u32, kind: i32, off: i32) {
    todo!("port set_rule")
}

/// Port of C `run_cfi` (src/m32_unwind.c:215).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn run_cfi(p: u32, end: u32, cie: *const Cie, loc: u32, target: u32, row: *mut Row, init: *const Row) -> i32 {
    todo!("port run_cfi")
}

/// Port of C `frame_info` (src/m32_unwind.c:261).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn frame_info(f: *mut Frame, row: *mut Row) -> i32 {
    todo!("port frame_info")
}

/// Port of C `step` (src/m32_unwind.c:291).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn step(f: *mut Frame, row: *const Row) -> i32 {
    todo!("port step")
}

/// Port of C `personality` (src/m32_unwind.c:311).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn personality(vm: *mut Vm, f: *const Frame, actions: u32, exc: u32, ctx: u32) -> u32 {
    todo!("port personality")
}

/// Port of C `search` (src/m32_unwind.c:319).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn search(vm: *mut Vm, f: Frame, exc: u32, ctx: u32, catcher: *mut u32) -> i32 {
    todo!("port search")
}

/// Port of C `cleanup` (src/m32_unwind.c:340).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cleanup(vm: *mut Vm, cpu: *mut Cpu, f: Frame, exc: u32, ctx: u32) -> i32 {
    todo!("port cleanup")
}

/// Port of C `caller` (src/m32_unwind.c:368).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn caller(cpu: *const Cpu) -> Frame {
    todo!("port caller")
}

/// Port of C `print_thrown` (src/m32_unwind.c:381).
fn print_thrown(ue: u32) {
    todo!("port print_thrown")
}

/// Port of C `sp_raise` (src/m32_unwind.c:404).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_raise(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_raise")
}

/// Port of C `sp_resume` (src/m32_unwind.c:430).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_resume(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_resume")
}

/// Port of C `sp_delete` (src/m32_unwind.c:441).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_delete(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_delete")
}

/// Port of C `ctx` (src/m32_unwind.c:453).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ctx(cpu: *const Cpu) -> *mut Frame {
    todo!("port ctx")
}

/// Port of C `sp_get_gr` (src/m32_unwind.c:454).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_gr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_get_gr")
}

/// Port of C `sp_set_gr` (src/m32_unwind.c:455).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_gr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_set_gr")
}

/// Port of C `sp_get_ip` (src/m32_unwind.c:462).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_ip(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_get_ip")
}

/// Port of C `sp_get_ip_info` (src/m32_unwind.c:463).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_ip_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_get_ip_info")
}

/// Port of C `sp_set_ip` (src/m32_unwind.c:470).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_set_ip(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_set_ip")
}

/// Port of C `sp_get_lsda` (src/m32_unwind.c:478).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_lsda(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_get_lsda")
}

/// Port of C `sp_get_region_start` (src/m32_unwind.c:479).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_region_start(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_get_region_start")
}

/// Port of C `sp_get_cfa` (src/m32_unwind.c:480).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_cfa(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_get_cfa")
}

/// Port of C `sp_zero` (src/m32_unwind.c:481).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_zero(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_zero")
}

/// Port of C `sp_enclosing` (src/m32_unwind.c:482).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_enclosing(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_enclosing")
}

/// C `const M32SpecialEntry[16] m32_unwind_specials`.
pub static M32_UNWIND_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
