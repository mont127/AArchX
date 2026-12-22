//! IOKit's registry calls that name a plane, a class or a path with an io_name_t or io_string_t (include/ocerz/m32.h).
//!
//! Those are char arrays, which the i386 database cannot describe: it marked the calls unsupported-type, and they
//! answered 0 - success - writing nothing.  Wine's Mac driver finds a display's GPU by climbing from its registry entry
//! to the IOPCIDevice above it with IORegistryEntryGetParentEntry until the call fails at the root, and given success and
//! no parent it climbed forever (explorer.exe /desktop at 100% CPU).  The arrays are the guest's own bytes either way,
//! and an io_object_t is a 32-bit Mach port name on both sides, so each call is made as it stands with its names and its
//! out-words in guest memory.  Only the CFTypeRefs cross: a key or an allocator in, a property or a path out.  The
//! notification calls, whose callbacks would need the guest's, are not here.

use crate::cpu::Cpu;
use crate::m32::{M32SpecialEntry, m32_arg, m32_h, m32_ok};
use crate::m32_handle::{m32_handle, m32_host};
use crate::{m32_handlers, m32_table};
use core::ffi::{CStr, c_void};
use std::sync::LazyLock;

type P = *mut c_void;
type EntryPlaneOut = unsafe extern "C" fn(u32, P, P) -> i32;
type EntryOut = unsafe extern "C" fn(u32, P) -> i32;
type EntryPlaneOptsOut = unsafe extern "C" fn(u32, P, u32, P) -> i32;
type EntryName = unsafe extern "C" fn(u32, P) -> i32;
type PortPath = unsafe extern "C" fn(u32, P) -> u32;
type EntryPlaneCf = unsafe extern "C" fn(u32, P) -> P;
type SearchCf = unsafe extern "C" fn(u32, P, P, P, u32) -> P;

const PARENT: usize = 0;
const CHILD: usize = 1;
const PARENT_ITER: usize = 2;
const CHILD_ITER: usize = 3;
const NAME_IN_PLANE: usize = 4;
const LOCATION: usize = 5;
const PATH: usize = 6;
const CREATE_ITER: usize = 7;
const REGISTRY_ITER: usize = 8;
const NAME: usize = 9;
const CLASS: usize = 10;
const IN_PLANE: usize = 11;
const CONFORMS: usize = 12;
const FROM_PATH: usize = 13;
const COPY_PATH: usize = 14;
const SEARCH: usize = 15;

const NAMES: [&CStr; 16] = [
    c"IORegistryEntryGetParentEntry",
    c"IORegistryEntryGetChildEntry",
    c"IORegistryEntryGetParentIterator",
    c"IORegistryEntryGetChildIterator",
    c"IORegistryEntryGetNameInPlane",
    c"IORegistryEntryGetLocationInPlane",
    c"IORegistryEntryGetPath",
    c"IORegistryEntryCreateIterator",
    c"IORegistryCreateIterator",
    c"IORegistryEntryGetName",
    c"IOObjectGetClass",
    c"IORegistryEntryInPlane",
    c"IOObjectConformsTo",
    c"IORegistryEntryFromPath",
    c"IORegistryEntryCopyPath",
    c"IORegistryEntrySearchCFProperty",
];

static FNS: LazyLock<[usize; 16]> = LazyLock::new(|| {
    // SAFETY: a fixed path and C strings.
    unsafe {
        let io = libc::dlopen(
            c"/System/Library/Frameworks/IOKit.framework/IOKit".as_ptr(),
            libc::RTLD_LAZY | libc::RTLD_LOCAL,
        );
        NAMES.map(|n| {
            if io.is_null() {
                0
            } else {
                libc::dlsym(io, n.as_ptr()) as usize
            }
        })
    }
});

/// # Safety
///
/// `F` the function's pointer type.
unsafe fn func<F: Copy>(which: usize) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    let f = FNS[which];
    // SAFETY: per the contract.
    (f != 0).then(|| unsafe { core::mem::transmute_copy(&f) })
}

const KERN_FAILURE: u32 = 5;

/// A guest name or out-word, as a pointer the host writes.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn g(cpu: *const Cpu, n: i32) -> P {
    // SAFETY: per the contract.
    let a = unsafe { m32_arg(cpu, n) };
    if a != 0 { m32_h(a) } else { core::ptr::null_mut() }
}

/// (entry, plane, out): the parent or child entry, an iterator over them, a name, a location or a path.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn entry_plane_out(cpu: *mut Cpu, which: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let r = match func::<EntryPlaneOut>(which) {
            Some(f) => f(m32_arg(cpu, 0), g(cpu, 1), g(cpu, 2)) as u32,
            None => KERN_FAILURE,
        };
        m32_ok(cpu, r)
    }
}

/// (entry or main port, plane, options, iterator out)
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn create_iterator(cpu: *mut Cpu, which: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let r = match func::<EntryPlaneOptsOut>(which) {
            Some(f) => f(m32_arg(cpu, 0), g(cpu, 1), m32_arg(cpu, 2), g(cpu, 3)) as u32,
            None => KERN_FAILURE,
        };
        m32_ok(cpu, r)
    }
}

/// (object, name out)
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn object_name(cpu: *mut Cpu, which: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let r = match func::<EntryOut>(which) {
            Some(f) => f(m32_arg(cpu, 0), g(cpu, 1)) as u32,
            None => KERN_FAILURE,
        };
        m32_ok(cpu, r)
    }
}

/// boolean_t (object, name): false when IOKit is not there.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn test_name(cpu: *mut Cpu, which: usize) -> i32 {
    // SAFETY: per the contract.
    unsafe {
        let r = func::<EntryName>(which).map_or(0, |f| f(m32_arg(cpu, 0), g(cpu, 1)) as u32);
        m32_ok(cpu, r)
    }
}

fn handle_of(p: P) -> u32 {
    // SAFETY: an object of the host's, or null.
    unsafe { m32_handle(p) }
}

m32_handlers! {
    fn sp_parent(_vm, cpu) {
        entry_plane_out(cpu, PARENT)
    }
    fn sp_child(_vm, cpu) {
        entry_plane_out(cpu, CHILD)
    }
    fn sp_parent_iter(_vm, cpu) {
        entry_plane_out(cpu, PARENT_ITER)
    }
    fn sp_child_iter(_vm, cpu) {
        entry_plane_out(cpu, CHILD_ITER)
    }
    fn sp_name_in_plane(_vm, cpu) {
        entry_plane_out(cpu, NAME_IN_PLANE)
    }
    fn sp_location(_vm, cpu) {
        entry_plane_out(cpu, LOCATION)
    }
    fn sp_path(_vm, cpu) {
        entry_plane_out(cpu, PATH)
    }
    fn sp_create_iter(_vm, cpu) {
        create_iterator(cpu, CREATE_ITER)
    }
    fn sp_registry_iter(_vm, cpu) {
        create_iterator(cpu, REGISTRY_ITER)
    }
    fn sp_name(_vm, cpu) {
        object_name(cpu, NAME)
    }
    fn sp_class(_vm, cpu) {
        object_name(cpu, CLASS)
    }
    fn sp_in_plane(_vm, cpu) {
        test_name(cpu, IN_PLANE)
    }
    fn sp_conforms(_vm, cpu) {
        test_name(cpu, CONFORMS)
    }
    // io_registry_entry_t (main port, path): MACH_PORT_NULL when there is no such entry
    fn sp_from_path(_vm, cpu) {
        let r = func::<PortPath>(FROM_PATH).map_or(0, |f| f(m32_arg(cpu, 0), g(cpu, 1)));
        m32_ok(cpu, r)
    }
    fn sp_copy_path(_vm, cpu) {
        let r = func::<EntryPlaneCf>(COPY_PATH).map_or(0, |f| handle_of(f(m32_arg(cpu, 0), g(cpu, 1))));
        m32_ok(cpu, r)
    }
    // (entry, plane, key, allocator, options): a property of the entry or of one above or below it in the plane
    fn sp_search(_vm, cpu) {
        let r = func::<SearchCf>(SEARCH).map_or(0, |f| {
            let (key, alloc) = (m32_host(m32_arg(cpu, 2)), m32_host(m32_arg(cpu, 3)));
            handle_of(f(m32_arg(cpu, 0), g(cpu, 1), key, alloc, m32_arg(cpu, 4)))
        });
        m32_ok(cpu, r)
    }
}

/// C `const M32SpecialEntry[] m32_iokit_specials`.
pub static M32_IOKIT_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_IORegistryEntryGetParentEntry" => sp_parent, c"_IORegistryEntryGetChildEntry" => sp_child,
    c"_IORegistryEntryGetParentIterator" => sp_parent_iter, c"_IORegistryEntryGetChildIterator" => sp_child_iter,
    c"_IORegistryEntryGetNameInPlane" => sp_name_in_plane, c"_IORegistryEntryGetLocationInPlane" => sp_location,
    c"_IORegistryEntryGetPath" => sp_path, c"_IORegistryEntryCreateIterator" => sp_create_iter,
    c"_IORegistryCreateIterator" => sp_registry_iter, c"_IORegistryEntryGetName" => sp_name,
    c"_IOObjectGetClass" => sp_class, c"_IORegistryEntryInPlane" => sp_in_plane,
    c"_IOObjectConformsTo" => sp_conforms, c"_IORegistryEntryFromPath" => sp_from_path,
    c"_IORegistryEntryCopyPath" => sp_copy_path, c"_IORegistryEntrySearchCFProperty" => sp_search,
};
