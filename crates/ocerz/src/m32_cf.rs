//! m32's CoreFoundation pieces (include/ocerz/m32.h): the guest's constant strings and the CF calls that
//! take arrays of object pointers.
//!
//! An i386 CFSTR("...") is a 16-byte structure in the image's __DATA,__cfstring {isa, flags, const char *str,
//! long length}.  Each one gets an immortal host CFString, and the guest address is aliased to it, so passing the
//! literal to any CF or Foundation function reaches a real string while the guest keeps its own pointer.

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

/// C `CF` (src/m32_cf.c:23).
const CF: &core::ffi::CStr = c"/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation";

/// C `kUTF8` (src/m32_cf.c).
const kUTF8: i64 = 134217984;

/// C `kUTF16LE` (src/m32_cf.c).
const kUTF16LE: i64 = 335544576;

/// Port of C `cf` (src/m32_cf.c:26).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cf(sym: *const c_char) -> *mut c_void {
    todo!("port cf")
}

/// Port of C `m32_cf_alias_strings` (src/m32_cf.c:34).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
pub unsafe fn m32_cf_alias_strings(img: *mut M32Image) {
    todo!("port m32_cf_alias_strings")
}

/// Port of C `host_array` (src/m32_cf.c:62).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn host_array(g: u32, n: u32) -> *mut *mut c_void {
    todo!("port host_array")
}

/// Port of C `sp_CFArrayCreate` (src/m32_cf.c:72).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfarray_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFArrayCreate")
}

/// Port of C `sp_CFDictionaryCreate` (src/m32_cf.c:87).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfdictionary_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFDictionaryCreate")
}

/// Port of C `sp_CFAllocatorCreate` (src/m32_cf.c:105).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfallocator_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFAllocatorCreate")
}

/// Port of C `system_allocator` (src/m32_cf.c:125).
fn system_allocator(g: u32) -> i32 {
    todo!("port system_allocator")
}

/// Port of C `sp_CFAllocatorAllocate` (src/m32_cf.c:139).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfallocator_allocate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFAllocatorAllocate")
}

/// Port of C `sp_CFAllocatorReallocate` (src/m32_cf.c:151).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfallocator_reallocate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFAllocatorReallocate")
}

/// Port of C `sp_CFAllocatorDeallocate` (src/m32_cf.c:168).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfallocator_deallocate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFAllocatorDeallocate")
}

/// Port of C `bundle_pointer` (src/m32_cf.c:184).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bundle_pointer(cpu: *mut Cpu, data: i32) -> i32 {
    todo!("port bundle_pointer")
}

/// Port of C `sp_CFBundleGetFunctionPointerForName` (src/m32_cf.c:202).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfbundle_get_function_pointer_for_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFBundleGetFunctionPointerForName")
}

/// Port of C `sp_CFBundleGetDataPointerForName` (src/m32_cf.c:203).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfbundle_get_data_pointer_for_name(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFBundleGetDataPointerForName")
}

/// Port of C `sp_CFDictionaryGetValueIfPresent` (src/m32_cf.c:206).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfdictionary_get_value_if_present(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFDictionaryGetValueIfPresent")
}

/// C `HostCtx` (m32_cf.c:220).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostCtx {
    pub version: i64,
    pub info: *mut c_void,
    pub retain: *mut c_void,
    pub release: *mut c_void,
    pub copy_desc: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(HostCtx, version) == 0);
    assert!(core::mem::offset_of!(HostCtx, info) == 8);
    assert!(core::mem::offset_of!(HostCtx, retain) == 16);
    assert!(core::mem::offset_of!(HostCtx, release) == 24);
    assert!(core::mem::offset_of!(HostCtx, copy_desc) == 32);
    assert!(core::mem::size_of::<HostCtx>() == 40);
    assert!(core::mem::align_of::<HostCtx>() == 8);
};

impl Default for HostCtx {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `host_ctx` (src/m32_cf.c:221).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn host_ctx(c: u32, h: *mut HostCtx) -> *mut HostCtx {
    todo!("port host_ctx")
}

/// Port of C `sp_CFRunLoopTimerCreate` (src/m32_cf.c:232).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfrun_loop_timer_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFRunLoopTimerCreate")
}

/// Port of C `sp_CFRunLoopObserverCreate` (src/m32_cf.c:250).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfrun_loop_observer_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFRunLoopObserverCreate")
}

/// C `HostSourceCtx` (m32_cf.c:264).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostSourceCtx {
    pub base: HostCtx,
    pub equal: *mut c_void,
    pub hash: *mut c_void,
    pub schedule: *mut c_void,
    pub cancel: *mut c_void,
    pub perform: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(HostSourceCtx, base) == 0);
    assert!(core::mem::offset_of!(HostSourceCtx, equal) == 40);
    assert!(core::mem::offset_of!(HostSourceCtx, hash) == 48);
    assert!(core::mem::offset_of!(HostSourceCtx, schedule) == 56);
    assert!(core::mem::offset_of!(HostSourceCtx, cancel) == 64);
    assert!(core::mem::offset_of!(HostSourceCtx, perform) == 72);
    assert!(core::mem::size_of::<HostSourceCtx>() == 80);
    assert!(core::mem::align_of::<HostSourceCtx>() == 8);
};

impl Default for HostSourceCtx {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `cb_or_null` (src/m32_cf.c:265).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cb_or_null(fn_: u32, g: *const c_char, h: *const c_char) -> *mut c_void {
    todo!("port cb_or_null")
}

/// Port of C `sp_CFRunLoopSourceCreate` (src/m32_cf.c:266).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfrun_loop_source_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFRunLoopSourceCreate")
}

/// Port of C `sc` (src/m32_cf.c:290).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sc(sym: *const c_char) -> *mut c_void {
    todo!("port sc")
}

/// Port of C `sp_SCDynamicStoreCreate` (src/m32_cf.c:295).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_scdynamic_store_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SCDynamicStoreCreate")
}

/// Port of C `sp_SCDynamicStoreCreateWithOptions` (src/m32_cf.c:306).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_scdynamic_store_create_with_options(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SCDynamicStoreCreateWithOptions")
}

/// Port of C `sp_SCNetworkReachabilitySetCallback` (src/m32_cf.c:317).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_scnetwork_reachability_set_callback(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SCNetworkReachabilitySetCallback")
}

/// Port of C `sp_CFRunLoopTimerGetContext` (src/m32_cf.c:332).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfrun_loop_timer_get_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFRunLoopTimerGetContext")
}

/// Port of C `stream_client` (src/m32_cf.c:350).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn stream_client(cpu: *mut Cpu, sym: *const c_char) -> i32 {
    todo!("port stream_client")
}

/// Port of C `sp_CFReadStreamSetClient` (src/m32_cf.c:361).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfread_stream_set_client(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFReadStreamSetClient")
}

/// Port of C `sp_CFWriteStreamSetClient` (src/m32_cf.c:362).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfwrite_stream_set_client(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFWriteStreamSetClient")
}

/// Port of C `sp_GetProcessBundleLocation` (src/m32_cf.c:367).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_process_bundle_location(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetProcessBundleLocation")
}

/// Port of C `sp_SecCodeCheckValidity` (src/m32_cf.c:384).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_sec_code_check_validity(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SecCodeCheckValidity")
}

// TODO(port): C function-like macro `MRET` at src/m32_cf.c:394

/// Port of C `os_err` (src/m32_cf.c:395).
fn os_err(g: u32, e: i16) {
    todo!("port os_err")
}

/// Port of C `sp_NewPtr` (src/m32_cf.c:400).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_new_ptr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NewPtr")
}

/// Port of C `sp_NewPtrClear` (src/m32_cf.c:401).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_new_ptr_clear(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NewPtrClear")
}

/// Port of C `sp_DisposePtr` (src/m32_cf.c:402).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_dispose_ptr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_DisposePtr")
}

/// Port of C `new_handle` (src/m32_cf.c:403).
fn new_handle(size: u32) -> u32 {
    todo!("port new_handle")
}

/// Port of C `sp_TempNewHandle` (src/m32_cf.c:416).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_temp_new_handle(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_TempNewHandle")
}

/// Port of C `sp_TempHLock` (src/m32_cf.c:422).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_temp_hlock(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_TempHLock")
}

/// Port of C `sp_TempDisposeHandle` (src/m32_cf.c:423).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_temp_dispose_handle(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_TempDisposeHandle")
}

/// Port of C `sp_MaxBlock` (src/m32_cf.c:433).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_max_block(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_MaxBlock")
}

/// Port of C `sp_MemError` (src/m32_cf.c:434).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_mem_error(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_MemError")
}

/// Port of C `sp_GetSharedLibrary` (src/m32_cf.c:437).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_shared_library(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetSharedLibrary")
}

/// Port of C `sp_FindSymbol` (src/m32_cf.c:438).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_find_symbol(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FindSymbol")
}

/// Port of C `sp_ActiveNonFloatingWindow` (src/m32_cf.c:443).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_active_non_floating_window(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_ActiveNonFloatingWindow")
}

/// Port of C `sp_UCKeyTranslate` (src/m32_cf.c:466).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_uckey_translate(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_UCKeyTranslate")
}

/// Port of C `bytes_to_guest` (src/m32_cf.c:486).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn bytes_to_guest(p: *const u8, n: i64) -> u32 {
    todo!("port bytes_to_guest")
}

/// Port of C `sp_CFDataGetBytePtr` (src/m32_cf.c:507).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfdata_get_byte_ptr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFDataGetBytePtr")
}

/// Port of C `sp_IOHIDValueGetBytePtr` (src/m32_cf.c:514).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_iohidvalue_get_byte_ptr(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_IOHIDValueGetBytePtr")
}

/// Port of C `guest_array_out` (src/m32_cf.c:528).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn guest_array_out(g: u32, h: *mut *mut c_void, n: i64) {
    todo!("port guest_array_out")
}

/// Port of C `sp_CFDictionaryGetKeysAndValues` (src/m32_cf.c:535).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfdictionary_get_keys_and_values(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFDictionaryGetKeysAndValues")
}

/// Port of C `get_values` (src/m32_cf.c:554).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn get_values(cpu: *mut Cpu, count_sym: *const c_char, sym: *const c_char) -> i32 {
    todo!("port get_values")
}

/// Port of C `sp_CFSetGetValues` (src/m32_cf.c:568).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfset_get_values(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFSetGetValues")
}

/// Port of C `sp_CFBagGetValues` (src/m32_cf.c:569).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfbag_get_values(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFBagGetValues")
}

/// Port of C `sp_CFArrayGetValues` (src/m32_cf.c:572).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfarray_get_values(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFArrayGetValues")
}

/// Port of C `cf_format` (src/m32_cf.c:589).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cf_format(cpu: *mut Cpu, ap: u32) -> i32 {
    todo!("port cf_format")
}

/// Port of C `sp_CFStringCreateWithFormat` (src/m32_cf.c:602).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfstring_create_with_format(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFStringCreateWithFormat")
}

/// Port of C `sp_CFStringCreateWithFormatAndArguments` (src/m32_cf.c:606).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfstring_create_with_format_and_arguments(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFStringCreateWithFormatAndArguments")
}

/// Port of C `uuid_bytes` (src/m32_cf.c:614).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn uuid_bytes(cpu: *mut Cpu, sym: *const c_char) -> i32 {
    todo!("port uuid_bytes")
}

/// Port of C `sp_CFUUIDGetConstantUUIDWithBytes` (src/m32_cf.c:627).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfuuidget_constant_uuidwith_bytes(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFUUIDGetConstantUUIDWithBytes")
}

/// Port of C `sp_CFUUIDCreateWithBytes` (src/m32_cf.c:631).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfuuidcreate_with_bytes(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFUUIDCreateWithBytes")
}

/// Port of C `sp_IOCreatePlugInInterfaceForService` (src/m32_cf.c:642).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_iocreate_plug_in_interface_for_service(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_IOCreatePlugInInterfaceForService")
}

/// Port of C `number_type` (src/m32_cf.c:656).
fn number_type(t: i64) -> i64 {
    todo!("port number_type")
}

/// Port of C `sp_CFNumberCreate` (src/m32_cf.c:660).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfnumber_create(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFNumberCreate")
}

/// Port of C `sp_CFNumberGetValue` (src/m32_cf.c:668).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cfnumber_get_value(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CFNumberGetValue")
}

/// C `CAT_PERM` (src/m32_cf.c).
const CAT_PERM: i64 = 56;

/// C `CAT_REST32` (src/m32_cf.c).
const CAT_REST32: i64 = 72;

/// C `CAT_REST64` (src/m32_cf.c).
const CAT_REST64: i64 = 76;

/// C `CAT_SIZE32` (src/m32_cf.c).
const CAT_SIZE32: i64 = 144;

/// C `CAT_SIZE64` (src/m32_cf.c).
const CAT_SIZE64: i64 = 148;

/// Port of C `cs` (src/m32_cf.c:682).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cs(sym: *const c_char) -> *mut c_void {
    todo!("port cs")
}

/// Port of C `cat_to_guest` (src/m32_cf.c:689).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cat_to_guest(h: *const u8, g: u32) {
    todo!("port cat_to_guest")
}

/// Port of C `cat_from_guest` (src/m32_cf.c:695).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cat_from_guest(g: u32, h: *mut u8) {
    todo!("port cat_from_guest")
}

/// Port of C `sp_FSGetCatalogInfo` (src/m32_cf.c:702).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fsget_catalog_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FSGetCatalogInfo")
}

/// Port of C `sp_FSGetCatalogInfoBulk` (src/m32_cf.c:719).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fsget_catalog_info_bulk(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FSGetCatalogInfoBulk")
}

/// C `FIO_COMPLETION` (src/m32_cf.c).
const FIO_COMPLETION: i64 = 12;

/// C `FIO_RESULT` (src/m32_cf.c).
const FIO_RESULT: i64 = 16;

/// C `FIO_REFNUM` (src/m32_cf.c).
const FIO_REFNUM: i64 = 24;

/// C `FIO_BUFFER` (src/m32_cf.c).
const FIO_BUFFER: i64 = 32;

/// C `FIO_REQUEST` (src/m32_cf.c).
const FIO_REQUEST: i64 = 36;

/// C `FIO_ACTUAL` (src/m32_cf.c).
const FIO_ACTUAL: i64 = 40;

/// C `FIO_MODE` (src/m32_cf.c).
const FIO_MODE: i64 = 44;

/// C `FIO_OFFSET` (src/m32_cf.c).
const FIO_OFFSET: i64 = 46;

/// Port of C `fork_read` (src/m32_cf.c:743).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn fork_read(ctx: *mut c_void) {
    todo!("port fork_read")
}

/// Port of C `sp_PBReadForkAsync` (src/m32_cf.c:761).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_pbread_fork_async(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_PBReadForkAsync")
}

/// Port of C `sp_FSSetCatalogInfo` (src/m32_cf.c:773).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_fsset_catalog_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FSSetCatalogInfo")
}

/// C `const M32SpecialEntry[52] m32_cf_specials`.
pub static M32_CF_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
