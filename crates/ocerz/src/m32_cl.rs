//! OpenCL for i386 guests, on the Mac's own arm64 OpenCL (include/ocerz/m32.h).
//!
//! Every OpenCL 1.2 call and the GL sharing calls cross by hand, because almost none has the same shape in the two
//! widths: objects are host pointers the guest holds as handles (m32_handle), sizes, offsets, origins and regions are
//! size_t, which is 4 bytes in the guest and 8 here, and cl_bitfield arguments (memory and map flags, device types,
//! queue properties) are 64-bit, taking two of the guest's argument words.  The framework is opened on the first call,
//! so a program that never uses OpenCL never loads it.
//!
//! Information queries are answered into a host buffer and converted by the parameter's type: size_t values and
//! arrays, object values and arrays, and property lists shrink to the guest's 4-byte words; everything else (cl_uint,
//! cl_ulong, bitfields, strings, image formats) has one layout and is answered in place.
//!
//! clSetKernelArg's 4-byte cl_mem is widened to the 8-byte host object when the argument's address qualifier says it
//! is a buffer or an image (global or constant; Apple answers clGetKernelArgInfo without -cl-kernel-arg-info), and a
//! 4-byte value that is a sampler or memory object this file handed out is widened too, for a sampler (private, like
//! an int) and for an implementation that answers no qualifier.  Apple accepts any size for an int argument, so a
//! retry on CL_INVALID_ARG_SIZE could not tell them apart.
//!
//! A mapping (clEnqueueMapBuffer, clEnqueueMapImage) outside the guest's window gets a shadow in the guest heap, filled
//! from the mapping unless the guest maps to invalidate it, and copied back at unmap when the map was for writing.
//! Maps are made blocking, so the shadow is filled before the call returns; the event the guest asked for is complete.
//!
//! Callbacks: a build's (clBuildProgram, clCompileProgram, clLinkProgram) runs on the guest's thread once the build,
//! made synchronous, is done, which the API allows; a context's, an event's and a memory object's destructor run as
//! m32_callback callbacks on whatever thread the host calls them.  The clLogMessagesTo*APPLE functions passed as a
//! context's callback are the host's own.  clEnqueueNativeKernel answers CL_INVALID_OPERATION, as Apple's GPU devices
//! do, and clGetExtensionFunctionAddress answers NULL: a host entry point is nothing a guest can call.
//!
//! OCERZ_NO_M32_OPENCL=1 leaves the framework closed: no platform, and contexts fail with CL_DEVICE_NOT_FOUND, as on a
//! Mac with no OpenCL device.
//!
//! ponytail: the shadow and object lists are linear under one lock; objects are remembered for the run.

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
use crate::vm::Vm;

/// C `CL_LIB` (src/m32_cl.c:50).
const CL_LIB: &core::ffi::CStr = c"/System/Library/Frameworks/OpenCL.framework/Versions/A/OpenCL";

// TODO(port): C function-like macro `RET` at src/m32_cl.c:51

// TODO(port): C function-like macro `A` at src/m32_cl.c:52

// TODO(port): C function-like macro `CL_FUNCS` at src/m32_cl.c:54

// TODO(port): C macro X = ( f ) __typeof__ ( & f ) f ; (src/m32_cl.c:80)

/// C `struct (unnamed at /Users/maitr/AArchX/src/m32_cl.c:79:8)` (m32_cl.c:79).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct ClT {
    pub clGetPlatformIDs: u64,
    pub clGetPlatformInfo: u64,
    pub clGetDeviceIDs: u64,
    pub clGetDeviceInfo: u64,
    pub clCreateSubDevices: u64,
    pub clRetainDevice: u64,
    pub clReleaseDevice: u64,
    pub clCreateContext: u64,
    pub clCreateContextFromType: u64,
    pub clRetainContext: u64,
    pub clReleaseContext: u64,
    pub clGetContextInfo: u64,
    pub clCreateCommandQueue: u64,
    pub clRetainCommandQueue: u64,
    pub clReleaseCommandQueue: u64,
    pub clGetCommandQueueInfo: u64,
    pub clCreateBuffer: u64,
    pub clCreateSubBuffer: u64,
    pub clCreateImage: u64,
    pub clCreateImage2D: u64,
    pub clCreateImage3D: u64,
    pub clRetainMemObject: u64,
    pub clReleaseMemObject: u64,
    pub clGetSupportedImageFormats: u64,
    pub clGetMemObjectInfo: u64,
    pub clGetImageInfo: u64,
    pub clSetMemObjectDestructorCallback: u64,
    pub clCreateSampler: u64,
    pub clRetainSampler: u64,
    pub clReleaseSampler: u64,
    pub clGetSamplerInfo: u64,
    pub clCreateProgramWithSource: u64,
    pub clCreateProgramWithBinary: u64,
    pub clCreateProgramWithBuiltInKernels: u64,
    pub clRetainProgram: u64,
    pub clReleaseProgram: u64,
    pub clBuildProgram: u64,
    pub clCompileProgram: u64,
    pub clLinkProgram: u64,
    pub clUnloadCompiler: u64,
    pub clUnloadPlatformCompiler: u64,
    pub clGetProgramInfo: u64,
    pub clGetProgramBuildInfo: u64,
    pub clCreateKernel: u64,
    pub clCreateKernelsInProgram: u64,
    pub clRetainKernel: u64,
    pub clReleaseKernel: u64,
    pub clSetKernelArg: u64,
    pub clGetKernelInfo: u64,
    pub clGetKernelArgInfo: u64,
    pub clGetKernelWorkGroupInfo: u64,
    pub clWaitForEvents: u64,
    pub clGetEventInfo: u64,
    pub clCreateUserEvent: u64,
    pub clRetainEvent: u64,
    pub clReleaseEvent: u64,
    pub clSetUserEventStatus: u64,
    pub clSetEventCallback: u64,
    pub clGetEventProfilingInfo: u64,
    pub clFlush: u64,
    pub clFinish: u64,
    pub clEnqueueReadBuffer: u64,
    pub clEnqueueReadBufferRect: u64,
    pub clEnqueueWriteBuffer: u64,
    pub clEnqueueWriteBufferRect: u64,
    pub clEnqueueFillBuffer: u64,
    pub clEnqueueCopyBuffer: u64,
    pub clEnqueueCopyBufferRect: u64,
    pub clEnqueueReadImage: u64,
    pub clEnqueueWriteImage: u64,
    pub clEnqueueFillImage: u64,
    pub clEnqueueCopyImage: u64,
    pub clEnqueueCopyImageToBuffer: u64,
    pub clEnqueueCopyBufferToImage: u64,
    pub clEnqueueMapBuffer: u64,
    pub clEnqueueMapImage: u64,
    pub clEnqueueUnmapMemObject: u64,
    pub clEnqueueMigrateMemObjects: u64,
    pub clEnqueueNDRangeKernel: u64,
    pub clEnqueueTask: u64,
    pub clEnqueueMarker: u64,
    pub clEnqueueWaitForEvents: u64,
    pub clEnqueueBarrier: u64,
    pub clEnqueueMarkerWithWaitList: u64,
    pub clEnqueueBarrierWithWaitList: u64,
    pub clCreateFromGLBuffer: u64,
    pub clCreateFromGLTexture: u64,
    pub clCreateFromGLTexture2D: u64,
    pub clCreateFromGLTexture3D: u64,
    pub clCreateFromGLRenderbuffer: u64,
    pub clGetGLObjectInfo: u64,
    pub clGetGLTextureInfo: u64,
    pub clEnqueueAcquireGLObjects: u64,
    pub clEnqueueReleaseGLObjects: u64,
    pub clLogMessagesToSystemLogAPPLE: u64,
    pub clLogMessagesToStdoutAPPLE: u64,
    pub clLogMessagesToStderrAPPLE: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(ClT, clGetPlatformIDs) == 0);
    assert!(core::mem::offset_of!(ClT, clGetPlatformInfo) == 8);
    assert!(core::mem::offset_of!(ClT, clGetDeviceIDs) == 16);
    assert!(core::mem::offset_of!(ClT, clGetDeviceInfo) == 24);
    assert!(core::mem::offset_of!(ClT, clCreateSubDevices) == 32);
    assert!(core::mem::offset_of!(ClT, clRetainDevice) == 40);
    assert!(core::mem::offset_of!(ClT, clReleaseDevice) == 48);
    assert!(core::mem::offset_of!(ClT, clCreateContext) == 56);
    assert!(core::mem::offset_of!(ClT, clCreateContextFromType) == 64);
    assert!(core::mem::offset_of!(ClT, clRetainContext) == 72);
    assert!(core::mem::offset_of!(ClT, clReleaseContext) == 80);
    assert!(core::mem::offset_of!(ClT, clGetContextInfo) == 88);
    assert!(core::mem::offset_of!(ClT, clCreateCommandQueue) == 96);
    assert!(core::mem::offset_of!(ClT, clRetainCommandQueue) == 104);
    assert!(core::mem::offset_of!(ClT, clReleaseCommandQueue) == 112);
    assert!(core::mem::offset_of!(ClT, clGetCommandQueueInfo) == 120);
    assert!(core::mem::offset_of!(ClT, clCreateBuffer) == 128);
    assert!(core::mem::offset_of!(ClT, clCreateSubBuffer) == 136);
    assert!(core::mem::offset_of!(ClT, clCreateImage) == 144);
    assert!(core::mem::offset_of!(ClT, clCreateImage2D) == 152);
    assert!(core::mem::offset_of!(ClT, clCreateImage3D) == 160);
    assert!(core::mem::offset_of!(ClT, clRetainMemObject) == 168);
    assert!(core::mem::offset_of!(ClT, clReleaseMemObject) == 176);
    assert!(core::mem::offset_of!(ClT, clGetSupportedImageFormats) == 184);
    assert!(core::mem::offset_of!(ClT, clGetMemObjectInfo) == 192);
    assert!(core::mem::offset_of!(ClT, clGetImageInfo) == 200);
    assert!(core::mem::offset_of!(ClT, clSetMemObjectDestructorCallback) == 208);
    assert!(core::mem::offset_of!(ClT, clCreateSampler) == 216);
    assert!(core::mem::offset_of!(ClT, clRetainSampler) == 224);
    assert!(core::mem::offset_of!(ClT, clReleaseSampler) == 232);
    assert!(core::mem::offset_of!(ClT, clGetSamplerInfo) == 240);
    assert!(core::mem::offset_of!(ClT, clCreateProgramWithSource) == 248);
    assert!(core::mem::offset_of!(ClT, clCreateProgramWithBinary) == 256);
    assert!(core::mem::offset_of!(ClT, clCreateProgramWithBuiltInKernels) == 264);
    assert!(core::mem::offset_of!(ClT, clRetainProgram) == 272);
    assert!(core::mem::offset_of!(ClT, clReleaseProgram) == 280);
    assert!(core::mem::offset_of!(ClT, clBuildProgram) == 288);
    assert!(core::mem::offset_of!(ClT, clCompileProgram) == 296);
    assert!(core::mem::offset_of!(ClT, clLinkProgram) == 304);
    assert!(core::mem::offset_of!(ClT, clUnloadCompiler) == 312);
    assert!(core::mem::offset_of!(ClT, clUnloadPlatformCompiler) == 320);
    assert!(core::mem::offset_of!(ClT, clGetProgramInfo) == 328);
    assert!(core::mem::offset_of!(ClT, clGetProgramBuildInfo) == 336);
    assert!(core::mem::offset_of!(ClT, clCreateKernel) == 344);
    assert!(core::mem::offset_of!(ClT, clCreateKernelsInProgram) == 352);
    assert!(core::mem::offset_of!(ClT, clRetainKernel) == 360);
    assert!(core::mem::offset_of!(ClT, clReleaseKernel) == 368);
    assert!(core::mem::offset_of!(ClT, clSetKernelArg) == 376);
    assert!(core::mem::offset_of!(ClT, clGetKernelInfo) == 384);
    assert!(core::mem::offset_of!(ClT, clGetKernelArgInfo) == 392);
    assert!(core::mem::offset_of!(ClT, clGetKernelWorkGroupInfo) == 400);
    assert!(core::mem::offset_of!(ClT, clWaitForEvents) == 408);
    assert!(core::mem::offset_of!(ClT, clGetEventInfo) == 416);
    assert!(core::mem::offset_of!(ClT, clCreateUserEvent) == 424);
    assert!(core::mem::offset_of!(ClT, clRetainEvent) == 432);
    assert!(core::mem::offset_of!(ClT, clReleaseEvent) == 440);
    assert!(core::mem::offset_of!(ClT, clSetUserEventStatus) == 448);
    assert!(core::mem::offset_of!(ClT, clSetEventCallback) == 456);
    assert!(core::mem::offset_of!(ClT, clGetEventProfilingInfo) == 464);
    assert!(core::mem::offset_of!(ClT, clFlush) == 472);
    assert!(core::mem::offset_of!(ClT, clFinish) == 480);
    assert!(core::mem::offset_of!(ClT, clEnqueueReadBuffer) == 488);
    assert!(core::mem::offset_of!(ClT, clEnqueueReadBufferRect) == 496);
    assert!(core::mem::offset_of!(ClT, clEnqueueWriteBuffer) == 504);
    assert!(core::mem::offset_of!(ClT, clEnqueueWriteBufferRect) == 512);
    assert!(core::mem::offset_of!(ClT, clEnqueueFillBuffer) == 520);
    assert!(core::mem::offset_of!(ClT, clEnqueueCopyBuffer) == 528);
    assert!(core::mem::offset_of!(ClT, clEnqueueCopyBufferRect) == 536);
    assert!(core::mem::offset_of!(ClT, clEnqueueReadImage) == 544);
    assert!(core::mem::offset_of!(ClT, clEnqueueWriteImage) == 552);
    assert!(core::mem::offset_of!(ClT, clEnqueueFillImage) == 560);
    assert!(core::mem::offset_of!(ClT, clEnqueueCopyImage) == 568);
    assert!(core::mem::offset_of!(ClT, clEnqueueCopyImageToBuffer) == 576);
    assert!(core::mem::offset_of!(ClT, clEnqueueCopyBufferToImage) == 584);
    assert!(core::mem::offset_of!(ClT, clEnqueueMapBuffer) == 592);
    assert!(core::mem::offset_of!(ClT, clEnqueueMapImage) == 600);
    assert!(core::mem::offset_of!(ClT, clEnqueueUnmapMemObject) == 608);
    assert!(core::mem::offset_of!(ClT, clEnqueueMigrateMemObjects) == 616);
    assert!(core::mem::offset_of!(ClT, clEnqueueNDRangeKernel) == 624);
    assert!(core::mem::offset_of!(ClT, clEnqueueTask) == 632);
    assert!(core::mem::offset_of!(ClT, clEnqueueMarker) == 640);
    assert!(core::mem::offset_of!(ClT, clEnqueueWaitForEvents) == 648);
    assert!(core::mem::offset_of!(ClT, clEnqueueBarrier) == 656);
    assert!(core::mem::offset_of!(ClT, clEnqueueMarkerWithWaitList) == 664);
    assert!(core::mem::offset_of!(ClT, clEnqueueBarrierWithWaitList) == 672);
    assert!(core::mem::offset_of!(ClT, clCreateFromGLBuffer) == 680);
    assert!(core::mem::offset_of!(ClT, clCreateFromGLTexture) == 688);
    assert!(core::mem::offset_of!(ClT, clCreateFromGLTexture2D) == 696);
    assert!(core::mem::offset_of!(ClT, clCreateFromGLTexture3D) == 704);
    assert!(core::mem::offset_of!(ClT, clCreateFromGLRenderbuffer) == 712);
    assert!(core::mem::offset_of!(ClT, clGetGLObjectInfo) == 720);
    assert!(core::mem::offset_of!(ClT, clGetGLTextureInfo) == 728);
    assert!(core::mem::offset_of!(ClT, clEnqueueAcquireGLObjects) == 736);
    assert!(core::mem::offset_of!(ClT, clEnqueueReleaseGLObjects) == 744);
    assert!(core::mem::offset_of!(ClT, clLogMessagesToSystemLogAPPLE) == 752);
    assert!(core::mem::offset_of!(ClT, clLogMessagesToStdoutAPPLE) == 760);
    assert!(core::mem::offset_of!(ClT, clLogMessagesToStderrAPPLE) == 768);
    assert!(core::mem::size_of::<ClT>() == 776);
    assert!(core::mem::align_of::<ClT>() == 8);
};

impl Default for ClT {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static struct (unnamed struct at /Users/maitr/AArchX/src/m32_cl.c:79:8) cl` (src/m32_cl.c:83).
static CL: crate::util::RacyCell<ClT> =
    // SAFETY: all-zero bytes are a valid `ClT`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_cl.c:84
/// C `static pthread_once_t g_once` (src/m32_cl.c:84).
static G_ONCE: crate::util::RacyCell<libc::pthread_once_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_once_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_loaded` (src/m32_cl.c:85).
static G_LOADED: AtomicI32 = AtomicI32::new(0);

/// Port of C `cl_load` (src/m32_cl.c:87).
fn cl_load() {
    todo!("port cl_load")
}

// TODO(port): C macro X = ( f ) cl . f = ( __typeof__ ( & f ) ) dlsym ( h , # f ) ; (src/m32_cl.c:98)

// TODO(port): C function-like macro `FN` at src/m32_cl.c:105

// TODO(port): C function-like macro `NEED` at src/m32_cl.c:107

// TODO(port): initializer at src/m32_cl.c:111
/// C `static pthread_mutex_t g_lock` (src/m32_cl.c:111).
static G_LOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static uint32_t * g_objs` (src/m32_cl.c:112).
static G_OBJS: core::sync::atomic::AtomicPtr<u32> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static uint8_t * g_obj_sampler` (src/m32_cl.c:113).
static G_OBJ_SAMPLER: core::sync::atomic::AtomicPtr<u8> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_nobjs` (src/m32_cl.c:114).
static G_NOBJS: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_capobjs` (src/m32_cl.c:114).
static G_CAPOBJS: AtomicUsize = AtomicUsize::new(0);

/// Port of C `remember` (src/m32_cl.c:116).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn remember(host: *mut c_void, sampler: i32) -> u32 {
    todo!("port remember")
}

/// Port of C `remembered` (src/m32_cl.c:140).
fn remembered(g: u32) -> i32 {
    todo!("port remembered")
}

/// Port of C `P` (src/m32_cl.c:157).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn p(g: u32) -> *mut c_void {
    todo!("port P")
}

/// Port of C `put` (src/m32_cl.c:158).
fn put(g: u32, v: u32) {
    todo!("port put")
}

/// Port of C `narrow` (src/m32_cl.c:159).
fn narrow(v: usize) -> u32 {
    todo!("port narrow")
}

/// C `Objs` (m32_cl.c:162).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Objs {
    pub p: *mut *mut c_void,
    pub in_: [*mut c_void; 16],
}

const _: () = {
    assert!(core::mem::offset_of!(Objs, p) == 0);
    assert!(core::mem::offset_of!(Objs, in_) == 8);
    assert!(core::mem::size_of::<Objs>() == 136);
    assert!(core::mem::align_of::<Objs>() == 8);
};

impl Default for Objs {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `objs_in` (src/m32_cl.c:163).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn objs_in(o: *mut Objs, g: u32, n: u32) -> *mut *mut c_void {
    todo!("port objs_in")
}

/// Port of C `objs_done` (src/m32_cl.c:173).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn objs_done(o: *mut Objs) {
    todo!("port objs_done")
}

/// Port of C `sizes_in` (src/m32_cl.c:176).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sizes_in(out: [usize; 3], g: u32, n: u32) -> *mut usize {
    todo!("port sizes_in")
}

/// Port of C `prop_is_object` (src/m32_cl.c:187).
fn prop_is_object(key: u32) -> i32 {
    todo!("port prop_is_object")
}

/// Port of C `props_in` (src/m32_cl.c:194).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn props_in(g: u32) -> *mut isize {
    todo!("port props_in")
}

/// Port of C `event_out` (src/m32_cl.c:210).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn event_out(g: u32, e: i32, ev: *mut c_void) {
    todo!("port event_out")
}

/// C `V_RAW` (src/m32_cl.c).
const V_RAW: i64 = 0;

/// C `V_SIZE` (src/m32_cl.c).
const V_SIZE: i64 = 1;

/// C `V_OBJ` (src/m32_cl.c).
const V_OBJ: i64 = 2;

/// C `V_PROPS` (src/m32_cl.c).
const V_PROPS: i64 = 3;

/// C `V_BINARIES` (src/m32_cl.c).
const V_BINARIES: i64 = 4;

/// Port of C `param_kind` (src/m32_cl.c:220).
fn param_kind(p: u32) -> i32 {
    todo!("port param_kind")
}

/// Port of C `info` (src/m32_cl.c:258).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn info(
    cpu: *mut Cpu,
    fn_: Option<unsafe extern "C" fn(*const *mut c_void, u32, u64, *mut c_void, *mut u64) -> i32>,
    a: *const *mut c_void,
    first: i32,
) -> i32 {
    todo!("port info")
}

/// Port of C `q_platform` (src/m32_cl.c:294).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_platform(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_platform")
}

/// Port of C `q_device` (src/m32_cl.c:295).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_device(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_device")
}

/// Port of C `q_context` (src/m32_cl.c:296).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_context(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_context")
}

/// Port of C `q_queue` (src/m32_cl.c:297).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_queue(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_queue")
}

/// Port of C `q_mem` (src/m32_cl.c:298).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_mem(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_mem")
}

/// Port of C `q_image` (src/m32_cl.c:299).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_image(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_image")
}

/// Port of C `q_sampler` (src/m32_cl.c:300).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_sampler(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_sampler")
}

/// Port of C `q_program` (src/m32_cl.c:301).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_program(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_program")
}

/// Port of C `q_build` (src/m32_cl.c:302).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_build(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_build")
}

/// Port of C `q_kernel` (src/m32_cl.c:303).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_kernel(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_kernel")
}

/// Port of C `q_arg` (src/m32_cl.c:304).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_arg(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_arg")
}

/// Port of C `q_group` (src/m32_cl.c:305).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_group(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_group")
}

/// Port of C `q_event` (src/m32_cl.c:306).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_event(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_event")
}

/// Port of C `q_profile` (src/m32_cl.c:307).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_profile(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_profile")
}

/// Port of C `q_texture` (src/m32_cl.c:308).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn q_texture(a: *const *mut c_void, p: u32, s: usize, v: *mut c_void, r: *mut usize) -> i32 {
    todo!("port q_texture")
}

// TODO(port): C function-like macro `INFO1` at src/m32_cl.c:310

// TODO(port): C function-like macro `INFO2` at src/m32_cl.c:313

/// Port of C `sp_clGetPlatformInfo` (src/m32_cl.c:316).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_platform_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetPlatformInfo")
}

/// Port of C `sp_clGetDeviceInfo` (src/m32_cl.c:317).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_device_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetDeviceInfo")
}

/// Port of C `sp_clGetContextInfo` (src/m32_cl.c:318).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_context_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetContextInfo")
}

/// Port of C `sp_clGetCommandQueueInfo` (src/m32_cl.c:319).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_command_queue_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetCommandQueueInfo")
}

/// Port of C `sp_clGetMemObjectInfo` (src/m32_cl.c:320).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_mem_object_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetMemObjectInfo")
}

/// Port of C `sp_clGetImageInfo` (src/m32_cl.c:321).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_image_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetImageInfo")
}

/// Port of C `sp_clGetSamplerInfo` (src/m32_cl.c:322).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_sampler_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetSamplerInfo")
}

/// Port of C `sp_clGetProgramInfo` (src/m32_cl.c:323).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_program_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetProgramInfo")
}

/// Port of C `sp_clGetProgramBuildInfo` (src/m32_cl.c:324).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_program_build_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetProgramBuildInfo")
}

/// Port of C `sp_clGetKernelInfo` (src/m32_cl.c:325).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_kernel_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetKernelInfo")
}

/// Port of C `sp_clGetKernelWorkGroupInfo` (src/m32_cl.c:326).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_kernel_work_group_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetKernelWorkGroupInfo")
}

/// Port of C `sp_clGetEventInfo` (src/m32_cl.c:327).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_event_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetEventInfo")
}

/// Port of C `sp_clGetEventProfilingInfo` (src/m32_cl.c:328).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_event_profiling_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetEventProfilingInfo")
}

/// Port of C `sp_clGetGLTextureInfo` (src/m32_cl.c:329).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_gltexture_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetGLTextureInfo")
}

/// Port of C `sp_clGetKernelArgInfo` (src/m32_cl.c:331).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_kernel_arg_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetKernelArgInfo")
}

// TODO(port): C function-like macro `ONE` at src/m32_cl.c:340

/// Port of C `sp_clRetainDevice` (src/m32_cl.c:342).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_retain_device(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clRetainDevice")
}

/// Port of C `sp_clReleaseDevice` (src/m32_cl.c:342).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_release_device(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clReleaseDevice")
}

/// Port of C `sp_clRetainContext` (src/m32_cl.c:343).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_retain_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clRetainContext")
}

/// Port of C `sp_clReleaseContext` (src/m32_cl.c:343).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_release_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clReleaseContext")
}

/// Port of C `sp_clRetainCommandQueue` (src/m32_cl.c:344).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_retain_command_queue(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clRetainCommandQueue")
}

/// Port of C `sp_clReleaseCommandQueue` (src/m32_cl.c:344).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_release_command_queue(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clReleaseCommandQueue")
}

/// Port of C `sp_clRetainMemObject` (src/m32_cl.c:345).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_retain_mem_object(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clRetainMemObject")
}

/// Port of C `sp_clReleaseMemObject` (src/m32_cl.c:345).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_release_mem_object(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clReleaseMemObject")
}

/// Port of C `sp_clRetainSampler` (src/m32_cl.c:346).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_retain_sampler(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clRetainSampler")
}

/// Port of C `sp_clReleaseSampler` (src/m32_cl.c:346).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_release_sampler(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clReleaseSampler")
}

/// Port of C `sp_clRetainProgram` (src/m32_cl.c:347).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_retain_program(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clRetainProgram")
}

/// Port of C `sp_clReleaseProgram` (src/m32_cl.c:347).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_release_program(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clReleaseProgram")
}

/// Port of C `sp_clRetainKernel` (src/m32_cl.c:348).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_retain_kernel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clRetainKernel")
}

/// Port of C `sp_clReleaseKernel` (src/m32_cl.c:348).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_release_kernel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clReleaseKernel")
}

/// Port of C `sp_clRetainEvent` (src/m32_cl.c:349).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_retain_event(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clRetainEvent")
}

/// Port of C `sp_clReleaseEvent` (src/m32_cl.c:349).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_release_event(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clReleaseEvent")
}

/// Port of C `sp_clFlush` (src/m32_cl.c:350).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_flush(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clFlush")
}

/// Port of C `sp_clFinish` (src/m32_cl.c:350).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_finish(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clFinish")
}

/// Port of C `sp_clEnqueueBarrier` (src/m32_cl.c:351).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_barrier(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueBarrier")
}

/// Port of C `sp_clUnloadPlatformCompiler` (src/m32_cl.c:351).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_unload_platform_compiler(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clUnloadPlatformCompiler")
}

/// Port of C `sp_clUnloadCompiler` (src/m32_cl.c:353).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_unload_compiler(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clUnloadCompiler")
}

/// Port of C `sp_clGetPlatformIDs` (src/m32_cl.c:361).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_platform_ids(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetPlatformIDs")
}

/// Port of C `sp_clGetDeviceIDs` (src/m32_cl.c:380).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_device_ids(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetDeviceIDs")
}

/// Port of C `sp_clCreateSubDevices` (src/m32_cl.c:396).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_sub_devices(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateSubDevices")
}

/// Port of C `context_notify` (src/m32_cl.c:417).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn context_notify(fn_: u32) -> *mut c_void {
    todo!("port context_notify")
}

/// Port of C `sp_clCreateContext` (src/m32_cl.c:436).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_context(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateContext")
}

/// Port of C `sp_clCreateContextFromType` (src/m32_cl.c:456).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_context_from_type(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateContextFromType")
}

/// Port of C `sp_clCreateCommandQueue` (src/m32_cl.c:473).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_command_queue(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateCommandQueue")
}

/// Port of C `sp_clCreateBuffer` (src/m32_cl.c:485).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateBuffer")
}

/// Port of C `sp_clCreateSubBuffer` (src/m32_cl.c:495).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_sub_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateSubBuffer")
}

/// Port of C `sp_clCreateImage` (src/m32_cl.c:508).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateImage")
}

/// Port of C `sp_clCreateImage2D` (src/m32_cl.c:532).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_image2_d(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateImage2D")
}

/// Port of C `sp_clCreateImage3D` (src/m32_cl.c:542).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_image3_d(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateImage3D")
}

/// Port of C `sp_clGetSupportedImageFormats` (src/m32_cl.c:554).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_supported_image_formats(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetSupportedImageFormats")
}

/// Port of C `sp_clSetMemObjectDestructorCallback` (src/m32_cl.c:566).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_set_mem_object_destructor_callback(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clSetMemObjectDestructorCallback")
}

/// Port of C `sp_clCreateSampler` (src/m32_cl.c:576).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_sampler(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateSampler")
}

/// Port of C `sp_clCreateProgramWithSource` (src/m32_cl.c:588).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_program_with_source(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateProgramWithSource")
}

/// Port of C `sp_clCreateProgramWithBinary` (src/m32_cl.c:608).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_program_with_binary(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateProgramWithBinary")
}

/// Port of C `sp_clCreateProgramWithBuiltInKernels` (src/m32_cl.c:631).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_program_with_built_in_kernels(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateProgramWithBuiltInKernels")
}

/// Port of C `build_done` (src/m32_cl.c:644).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn build_done(vm: *mut Vm, fn_: u32, program: u32, user_data: u32) {
    todo!("port build_done")
}

/// Port of C `sp_clBuildProgram` (src/m32_cl.c:651).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_build_program(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clBuildProgram")
}

/// Port of C `sp_clCompileProgram` (src/m32_cl.c:665).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_compile_program(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCompileProgram")
}

/// Port of C `sp_clLinkProgram` (src/m32_cl.c:687).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_link_program(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clLinkProgram")
}

/// Port of C `sp_clCreateKernel` (src/m32_cl.c:708).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_kernel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateKernel")
}

/// Port of C `sp_clCreateKernelsInProgram` (src/m32_cl.c:718).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_kernels_in_program(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateKernelsInProgram")
}

/// Port of C `sp_clSetKernelArg` (src/m32_cl.c:735).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_set_kernel_arg(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clSetKernelArg")
}

/// Port of C `sp_clWaitForEvents` (src/m32_cl.c:761).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_wait_for_events(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clWaitForEvents")
}

/// Port of C `sp_clCreateUserEvent` (src/m32_cl.c:772).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_user_event(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateUserEvent")
}

/// Port of C `sp_clSetUserEventStatus` (src/m32_cl.c:781).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_set_user_event_status(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clSetUserEventStatus")
}

/// Port of C `sp_clSetEventCallback` (src/m32_cl.c:788).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_set_event_callback(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clSetEventCallback")
}

/// C `Wait` (m32_cl.c:800).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Wait {
    pub w: Objs,
    pub n: u32,
    pub ev: *mut c_void,
    pub gev: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Wait, w) == 0);
    assert!(core::mem::offset_of!(Wait, n) == 136);
    assert!(core::mem::offset_of!(Wait, ev) == 144);
    assert!(core::mem::offset_of!(Wait, gev) == 152);
    assert!(core::mem::size_of::<Wait>() == 160);
    assert!(core::mem::align_of::<Wait>() == 8);
};

impl Default for Wait {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `wait_in` (src/m32_cl.c:801).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn wait_in(w: *mut Wait, cpu: *mut Cpu, first: i32) -> *const *mut c_void {
    todo!("port wait_in")
}

/// Port of C `wait_end` (src/m32_cl.c:808).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn wait_end(w: *mut Wait, e: i32) {
    todo!("port wait_end")
}

/// Port of C `wait_done` (src/m32_cl.c:814).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn wait_done(w: *mut Wait, cpu: *mut Cpu, e: i32) -> i32 {
    todo!("port wait_done")
}

// TODO(port): C function-like macro `WAIT` at src/m32_cl.c:819

/// Port of C `sp_clEnqueueReadBuffer` (src/m32_cl.c:822).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_read_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueReadBuffer")
}

/// Port of C `sp_clEnqueueWriteBuffer` (src/m32_cl.c:829).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_write_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueWriteBuffer")
}

/// Port of C `sp_clEnqueueReadBufferRect` (src/m32_cl.c:839).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_read_buffer_rect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueReadBufferRect")
}

/// Port of C `sp_clEnqueueWriteBufferRect` (src/m32_cl.c:849).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_write_buffer_rect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueWriteBufferRect")
}

/// Port of C `sp_clEnqueueFillBuffer` (src/m32_cl.c:861).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_fill_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueFillBuffer")
}

/// Port of C `sp_clEnqueueCopyBuffer` (src/m32_cl.c:870).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_copy_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueCopyBuffer")
}

/// Port of C `sp_clEnqueueCopyBufferRect` (src/m32_cl.c:881).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_copy_buffer_rect(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueCopyBufferRect")
}

/// Port of C `sp_clEnqueueReadImage` (src/m32_cl.c:893).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_read_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueReadImage")
}

/// Port of C `sp_clEnqueueWriteImage` (src/m32_cl.c:902).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_write_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueWriteImage")
}

/// Port of C `sp_clEnqueueFillImage` (src/m32_cl.c:913).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_fill_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueFillImage")
}

/// Port of C `sp_clEnqueueCopyImage` (src/m32_cl.c:924).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_copy_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueCopyImage")
}

/// Port of C `sp_clEnqueueCopyImageToBuffer` (src/m32_cl.c:935).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_copy_image_to_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueCopyImageToBuffer")
}

/// Port of C `sp_clEnqueueCopyBufferToImage` (src/m32_cl.c:946).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_copy_buffer_to_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueCopyBufferToImage")
}

/// Port of C `sp_clEnqueueNDRangeKernel` (src/m32_cl.c:957).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_ndrange_kernel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueNDRangeKernel")
}

/// Port of C `sp_clEnqueueTask` (src/m32_cl.c:971).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_task(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueTask")
}

/// Port of C `sp_clEnqueueNativeKernel` (src/m32_cl.c:979).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_native_kernel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueNativeKernel")
}

/// Port of C `sp_clEnqueueMarker` (src/m32_cl.c:986).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_marker(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueMarker")
}

/// Port of C `sp_clEnqueueWaitForEvents` (src/m32_cl.c:994).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_wait_for_events(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueWaitForEvents")
}

/// Port of C `sp_clEnqueueMarkerWithWaitList` (src/m32_cl.c:1005).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_marker_with_wait_list(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueMarkerWithWaitList")
}

/// Port of C `sp_clEnqueueBarrierWithWaitList` (src/m32_cl.c:1012).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_barrier_with_wait_list(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueBarrierWithWaitList")
}

/// Port of C `sp_clEnqueueMigrateMemObjects` (src/m32_cl.c:1021).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_migrate_mem_objects(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueMigrateMemObjects")
}

/// Port of C `sp_clEnqueueAcquireGLObjects` (src/m32_cl.c:1034).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_acquire_globjects(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueAcquireGLObjects")
}

/// Port of C `sp_clEnqueueReleaseGLObjects` (src/m32_cl.c:1045).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_release_globjects(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueReleaseGLObjects")
}

/// C `Shadow` (m32_cl.c:1059).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Shadow {
    pub guest: u32,
    pub host: *mut c_void,
    pub size: usize,
    pub flags: u64,
}

const _: () = {
    assert!(core::mem::offset_of!(Shadow, guest) == 0);
    assert!(core::mem::offset_of!(Shadow, host) == 8);
    assert!(core::mem::offset_of!(Shadow, size) == 16);
    assert!(core::mem::offset_of!(Shadow, flags) == 24);
    assert!(core::mem::size_of::<Shadow>() == 32);
    assert!(core::mem::align_of::<Shadow>() == 8);
};

impl Default for Shadow {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static Shadow * g_shadows` (src/m32_cl.c:1060).
static G_SHADOWS: core::sync::atomic::AtomicPtr<Shadow> = core::sync::atomic::AtomicPtr::new(core::ptr::null_mut());

/// C `static size_t g_nshadows` (src/m32_cl.c:1061).
static G_NSHADOWS: AtomicUsize = AtomicUsize::new(0);

/// C `static size_t g_capshadows` (src/m32_cl.c:1061).
static G_CAPSHADOWS: AtomicUsize = AtomicUsize::new(0);

/// Port of C `map_out` (src/m32_cl.c:1064).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn map_out(host: *mut c_void, size: usize, flags: u64) -> u32 {
    todo!("port map_out")
}

/// Port of C `sp_clEnqueueMapBuffer` (src/m32_cl.c:1086).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_map_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueMapBuffer")
}

/// Port of C `sp_clEnqueueMapImage` (src/m32_cl.c:1108).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_map_image(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueMapImage")
}

/// Port of C `sp_clEnqueueUnmapMemObject` (src/m32_cl.c:1140).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_enqueue_unmap_mem_object(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clEnqueueUnmapMemObject")
}

/// Port of C `sp_clCreateFromGLBuffer` (src/m32_cl.c:1167).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_from_glbuffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateFromGLBuffer")
}

// TODO(port): C function-like macro `FROM_TEXTURE` at src/m32_cl.c:1177

/// Port of C `sp_clCreateFromGLTexture` (src/m32_cl.c:1186).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_from_gltexture(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateFromGLTexture")
}

/// Port of C `sp_clCreateFromGLTexture2D` (src/m32_cl.c:1187).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_from_gltexture2_d(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateFromGLTexture2D")
}

/// Port of C `sp_clCreateFromGLTexture3D` (src/m32_cl.c:1188).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_from_gltexture3_d(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateFromGLTexture3D")
}

/// Port of C `sp_clCreateFromGLRenderbuffer` (src/m32_cl.c:1191).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_create_from_glrenderbuffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clCreateFromGLRenderbuffer")
}

/// Port of C `sp_clGetGLObjectInfo` (src/m32_cl.c:1201).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_globject_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetGLObjectInfo")
}

/// Port of C `sp_clGetExtensionFunctionAddress` (src/m32_cl.c:1210).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_get_extension_function_address(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clGetExtensionFunctionAddress")
}

// TODO(port): C function-like macro `LOGGER` at src/m32_cl.c:1213

/// Port of C `sp_clLogMessagesToSystemLogAPPLE` (src/m32_cl.c:1220).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_log_messages_to_system_log_apple(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clLogMessagesToSystemLogAPPLE")
}

/// Port of C `sp_clLogMessagesToStdoutAPPLE` (src/m32_cl.c:1221).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_log_messages_to_stdout_apple(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clLogMessagesToStdoutAPPLE")
}

/// Port of C `sp_clLogMessagesToStderrAPPLE` (src/m32_cl.c:1222).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_cl_log_messages_to_stderr_apple(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_clLogMessagesToStderrAPPLE")
}

// TODO(port): C function-like macro `E` at src/m32_cl.c:1224

/// C `const M32SpecialEntry[101] m32_cl_specials`.
pub static M32_CL_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
