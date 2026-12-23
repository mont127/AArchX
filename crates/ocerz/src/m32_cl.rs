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
#![allow(non_snake_case)] // the handlers and host functions keep their OpenCL names

use crate::cpu::Cpu;
use crate::m32::{M32SpecialEntry, m32_arg, m32_arg64, m32_g, m32_h, m32_in_window, m32_ok, m32_rd, m32_wr};
use crate::m32_bridge::{m32_export_by_id, m32_log_once};
use crate::m32_callback::m32_call;
use crate::m32_callback::m32_callback;
use crate::m32_handle::{m32_handle, m32_host, m32_is_handle};
use crate::m32_mem::{m32_free, m32_malloc};
use crate::util::{cstr_bytes, fn_ptr};
use crate::vm::Vm;
use crate::{env_set, m32_handlers, m32_table};
use core::ffi::{CStr, c_char, c_void};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};

type P = *mut c_void;

const CL_LIB: &CStr = c"/System/Library/Frameworks/OpenCL.framework/Versions/A/OpenCL";
const SUCCESS: i32 = 0;
const DEVICE_NOT_FOUND: i32 = -1;
const OUT_OF_HOST_MEMORY: i32 = -6;
const BUILD_PROGRAM_FAILURE: i32 = -11;
const COMPILE_PROGRAM_FAILURE: i32 = -15;
const INVALID_VALUE: i32 = -30;
const INVALID_PLATFORM: i32 = -32;
const INVALID_DEVICE: i32 = -33;
const INVALID_CONTEXT: i32 = -34;
const INVALID_COMMAND_QUEUE: i32 = -36;
const INVALID_MEM_OBJECT: i32 = -38;
const INVALID_SAMPLER: i32 = -41;
const INVALID_PROGRAM: i32 = -44;
const INVALID_KERNEL: i32 = -48;
const INVALID_WORK_DIMENSION: i32 = -53;
const INVALID_EVENT: i32 = -58;
const INVALID_OPERATION: i32 = -59;
/// What the ICD loader answers with no platform.
const PLATFORM_NOT_FOUND_KHR: i32 = -1001;
const MAP_WRITE: u64 = 2;
const MAP_WRITE_INVALIDATE: u64 = 4;
const CL_TRUE: u32 = 1;

#[repr(C)]
struct BufferRegion {
    origin: usize,
    size: usize,
}

#[repr(C)]
struct ImageDesc {
    image_type: u32,
    width: usize,
    height: usize,
    depth: usize,
    array_size: usize,
    row_pitch: usize,
    slice_pitch: usize,
    num_mip_levels: u32,
    num_samples: u32,
    buffer: P,
}

macro_rules! cl_functions {
    ($($name:ident($($a:ty),*) -> $r:ty;)*) => {
        /// The host's OpenCL functions, each `None` when the framework does not have it.
        struct Cl {
            $($name: Option<unsafe extern "C" fn($($a),*) -> $r>,)*
        }

        impl Cl {
            fn load(h: P) -> Self {
                Self {
                    // SAFETY: the named function has this prototype.
                    $($name: unsafe { fn_ptr(libc::dlsym(h, concat!(stringify!($name), "\0").as_ptr().cast())) },)*
                }
            }
        }
    };
}

// objects, callbacks and properties are pointers; cl_bitfield is u64, cl_int i32, cl_uint u32, size_t usize
cl_functions! {
    clGetPlatformIDs(u32, *mut P, *mut u32) -> i32;
    clGetPlatformInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clGetDeviceIDs(P, u64, u32, *mut P, *mut u32) -> i32;
    clGetDeviceInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clCreateSubDevices(P, *const isize, u32, *mut P, *mut u32) -> i32;
    clRetainDevice(P) -> i32;
    clReleaseDevice(P) -> i32;
    clCreateContext(*const isize, u32, *const P, P, P, *mut i32) -> P;
    clCreateContextFromType(*const isize, u64, P, P, *mut i32) -> P;
    clRetainContext(P) -> i32;
    clReleaseContext(P) -> i32;
    clGetContextInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clCreateCommandQueue(P, P, u64, *mut i32) -> P;
    clRetainCommandQueue(P) -> i32;
    clReleaseCommandQueue(P) -> i32;
    clGetCommandQueueInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clCreateBuffer(P, u64, usize, P, *mut i32) -> P;
    clCreateSubBuffer(P, u64, u32, *const BufferRegion, *mut i32) -> P;
    clCreateImage(P, u64, *const c_void, *const ImageDesc, P, *mut i32) -> P;
    clCreateImage2D(P, u64, *const c_void, usize, usize, usize, P, *mut i32) -> P;
    clCreateImage3D(P, u64, *const c_void, usize, usize, usize, usize, usize, P, *mut i32) -> P;
    clRetainMemObject(P) -> i32;
    clReleaseMemObject(P) -> i32;
    clGetSupportedImageFormats(P, u64, u32, u32, *mut c_void, *mut u32) -> i32;
    clGetMemObjectInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clGetImageInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clSetMemObjectDestructorCallback(P, P, P) -> i32;
    clCreateSampler(P, u32, u32, u32, *mut i32) -> P;
    clRetainSampler(P) -> i32;
    clReleaseSampler(P) -> i32;
    clGetSamplerInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clCreateProgramWithSource(P, u32, *const *const c_char, *const usize, *mut i32) -> P;
    clCreateProgramWithBinary(P, u32, *const P, *const usize, *const *const u8, *mut i32, *mut i32) -> P;
    clCreateProgramWithBuiltInKernels(P, u32, *const P, *const c_char, *mut i32) -> P;
    clRetainProgram(P) -> i32;
    clReleaseProgram(P) -> i32;
    clBuildProgram(P, u32, *const P, *const c_char, P, P) -> i32;
    clCompileProgram(P, u32, *const P, *const c_char, u32, *const P, *const *const c_char, P, P) -> i32;
    clLinkProgram(P, u32, *const P, *const c_char, u32, *const P, P, P, *mut i32) -> P;
    clUnloadCompiler() -> i32;
    clUnloadPlatformCompiler(P) -> i32;
    clGetProgramInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clGetProgramBuildInfo(P, P, u32, usize, *mut c_void, *mut usize) -> i32;
    clCreateKernel(P, *const c_char, *mut i32) -> P;
    clCreateKernelsInProgram(P, u32, *mut P, *mut u32) -> i32;
    clRetainKernel(P) -> i32;
    clReleaseKernel(P) -> i32;
    clSetKernelArg(P, u32, usize, *const c_void) -> i32;
    clGetKernelInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clGetKernelArgInfo(P, u32, u32, usize, *mut c_void, *mut usize) -> i32;
    clGetKernelWorkGroupInfo(P, P, u32, usize, *mut c_void, *mut usize) -> i32;
    clWaitForEvents(u32, *const P) -> i32;
    clGetEventInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clCreateUserEvent(P, *mut i32) -> P;
    clRetainEvent(P) -> i32;
    clReleaseEvent(P) -> i32;
    clSetUserEventStatus(P, i32) -> i32;
    clSetEventCallback(P, i32, P, P) -> i32;
    clGetEventProfilingInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clFlush(P) -> i32;
    clFinish(P) -> i32;
    clEnqueueReadBuffer(P, P, u32, usize, usize, P, u32, *const P, *mut P) -> i32;
    clEnqueueReadBufferRect(P, P, u32, *const usize, *const usize, *const usize, usize, usize, usize, usize, P, u32, *const P, *mut P) -> i32;
    clEnqueueWriteBuffer(P, P, u32, usize, usize, P, u32, *const P, *mut P) -> i32;
    clEnqueueWriteBufferRect(P, P, u32, *const usize, *const usize, *const usize, usize, usize, usize, usize, P, u32, *const P, *mut P) -> i32;
    clEnqueueFillBuffer(P, P, P, usize, usize, usize, u32, *const P, *mut P) -> i32;
    clEnqueueCopyBuffer(P, P, P, usize, usize, usize, u32, *const P, *mut P) -> i32;
    clEnqueueCopyBufferRect(P, P, P, *const usize, *const usize, *const usize, usize, usize, usize, usize, u32, *const P, *mut P) -> i32;
    clEnqueueReadImage(P, P, u32, *const usize, *const usize, usize, usize, P, u32, *const P, *mut P) -> i32;
    clEnqueueWriteImage(P, P, u32, *const usize, *const usize, usize, usize, P, u32, *const P, *mut P) -> i32;
    clEnqueueFillImage(P, P, P, *const usize, *const usize, u32, *const P, *mut P) -> i32;
    clEnqueueCopyImage(P, P, P, *const usize, *const usize, *const usize, u32, *const P, *mut P) -> i32;
    clEnqueueCopyImageToBuffer(P, P, P, *const usize, *const usize, usize, u32, *const P, *mut P) -> i32;
    clEnqueueCopyBufferToImage(P, P, P, usize, *const usize, *const usize, u32, *const P, *mut P) -> i32;
    clEnqueueMapBuffer(P, P, u32, u64, usize, usize, u32, *const P, *mut P, *mut i32) -> P;
    clEnqueueMapImage(P, P, u32, u64, *const usize, *const usize, *mut usize, *mut usize, u32, *const P, *mut P, *mut i32) -> P;
    clEnqueueUnmapMemObject(P, P, P, u32, *const P, *mut P) -> i32;
    clEnqueueMigrateMemObjects(P, u32, *const P, u64, u32, *const P, *mut P) -> i32;
    clEnqueueNDRangeKernel(P, P, u32, *const usize, *const usize, *const usize, u32, *const P, *mut P) -> i32;
    clEnqueueTask(P, P, u32, *const P, *mut P) -> i32;
    clEnqueueMarker(P, *mut P) -> i32;
    clEnqueueWaitForEvents(P, u32, *const P) -> i32;
    clEnqueueBarrier(P) -> i32;
    clEnqueueMarkerWithWaitList(P, u32, *const P, *mut P) -> i32;
    clEnqueueBarrierWithWaitList(P, u32, *const P, *mut P) -> i32;
    clCreateFromGLBuffer(P, u64, u32, *mut i32) -> P;
    clCreateFromGLTexture(P, u64, u32, i32, u32, *mut i32) -> P;
    clCreateFromGLTexture2D(P, u64, u32, i32, u32, *mut i32) -> P;
    clCreateFromGLTexture3D(P, u64, u32, i32, u32, *mut i32) -> P;
    clCreateFromGLRenderbuffer(P, u64, u32, *mut i32) -> P;
    clGetGLObjectInfo(P, *mut c_void, *mut c_void) -> i32;
    clGetGLTextureInfo(P, u32, usize, *mut c_void, *mut usize) -> i32;
    clEnqueueAcquireGLObjects(P, u32, *const P, u32, *const P, *mut P) -> i32;
    clEnqueueReleaseGLObjects(P, u32, *const P, u32, *const P, *mut P) -> i32;
    clLogMessagesToSystemLogAPPLE(*const c_char, *const c_void, usize, *mut c_void) -> ();
    clLogMessagesToStdoutAPPLE(*const c_char, *const c_void, usize, *mut c_void) -> ();
    clLogMessagesToStderrAPPLE(*const c_char, *const c_void, usize, *mut c_void) -> ();
}

fn log_once(what: &CStr, name: &CStr) {
    // SAFETY: two C strings.
    unsafe { m32_log_once(what.as_ptr(), name.as_ptr()) }
}

/// The framework, opened on the first call.
fn cl() -> Option<&'static Cl> {
    static CL: LazyLock<Option<Cl>> = LazyLock::new(|| {
        if env_set!(c"OCERZ_NO_M32_OPENCL") {
            log_once(
                c"OCERZ_NO_M32_OPENCL: every OpenCL call answers no platform or device",
                c"",
            );
            return None;
        }
        // SAFETY: a C string; the framework stays loaded.
        let h = unsafe { libc::dlopen(CL_LIB.as_ptr(), libc::RTLD_NOW | libc::RTLD_LOCAL) };
        if h.is_null() {
            log_once(c"OpenCL did not open, so every call answers no platform:", CL_LIB);
            return None;
        }
        Some(Cl::load(h))
    });
    CL.as_ref()
}

/// The host function, or the call answered with `$err`, the code a call with no such object would get.
macro_rules! need {
    ($cpu:ident, $f:ident, $err:expr) => {
        match cl().and_then(|c| c.$f) {
            Some(f) => f,
            None => {
                log_once(c"OpenCL has no", c_name(concat!(stringify!($f), "\0")));
                return m32_ok($cpu, $err as u32);
            }
        }
    };
}

fn c_name(s: &'static str) -> &'static CStr {
    CStr::from_bytes_with_nul(s.as_bytes()).unwrap_or(c"?")
}

// ---- the objects this file handed out ----

/// Guest handles of memory objects and samplers: whether each is a sampler.
static OBJECTS: LazyLock<Mutex<HashMap<u32, bool>>> = LazyLock::new(Mutex::default);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn handle(p: P) -> u32 {
    // SAFETY: a host object or null.
    unsafe { m32_handle(p) }
}

fn host(g: u32) -> P {
    // SAFETY: any guest value.
    unsafe { m32_host(g) }
}

fn remember(object: P, sampler: bool) -> u32 {
    let g = handle(object);
    if g != 0 {
        lock(&OBJECTS).insert(g, sampler);
    }
    g
}

/// Whether `g` is a memory object or sampler this file handed out.
fn remembered(g: u32) -> bool {
    m32_is_handle(g) != 0 && lock(&OBJECTS).contains_key(&g)
}

// ---- conversions ----

/// A guest pointer as a host one.
fn gp(g: u32) -> P {
    if g != 0 { m32_h(g) } else { core::ptr::null_mut() }
}

fn put(g: u32, v: u32) {
    if g != 0 {
        m32_wr(g, v);
    }
}

fn narrow(v: usize) -> u32 {
    u32::try_from(v).unwrap_or(u32::MAX)
}

/// An array of `n` guest objects as host objects; its pointer is null when there is none.
struct Objs(Vec<P>);

impl Objs {
    fn new(g: u32, n: u32) -> Self {
        Self(if g == 0 {
            Vec::new()
        } else {
            (0..n).map(|i| host(m32_rd(g + 4 * i))).collect()
        })
    }

    fn ptr(&self) -> *const P {
        if self.0.is_empty() {
            core::ptr::null()
        } else {
            self.0.as_ptr()
        }
    }
}

/// Three guest size_t values (an origin, a region, a work size) as host ones; NULL stays NULL.
struct Sizes(Option<[usize; 3]>);

impl Sizes {
    fn new(g: u32, n: u32) -> Self {
        Self((g != 0).then(|| {
            core::array::from_fn(|i| {
                if (i as u32) < n {
                    m32_rd(g + 4 * i as u32) as usize
                } else {
                    1
                }
            })
        }))
    }

    fn ptr(&self) -> *const usize {
        self.0.as_ref().map_or(core::ptr::null(), |a| a.as_ptr())
    }
}

/// Whether a property's value is an object: the platform, a GL context or display, a CGL share group (Apple's key and the
/// KHR one), which cross as the host pointer; other values are numbers and flags.
fn prop_is_object(key: u32) -> bool {
    // CL_CONTEXT_PLATFORM, CL_CONTEXT_PROPERTY_USE_CGL_SHAREGROUP_APPLE, CL_GL_CONTEXT_KHR .. CL_CGL_SHAREGROUP_KHR
    key == 4228 || key == 0x1000_0000 || (0x2008..=0x200c).contains(&key)
}

/// A zero-terminated list of key and value words (cl_context_properties, cl_device_partition_property).
struct Props(Vec<isize>);

impl Props {
    fn new(g: u32) -> Self {
        if g == 0 {
            return Self(Vec::new());
        }
        let mut out = Vec::new();
        let mut at = g;
        while m32_rd(at) != 0 {
            let (key, v) = (m32_rd(at), m32_rd(at + 4));
            out.push(key as isize);
            out.push(if prop_is_object(key) {
                host(v) as isize
            } else {
                v as isize
            });
            at += 8;
        }
        out.push(0);
        Self(out)
    }

    fn ptr(&self) -> *const isize {
        if self.0.is_empty() {
            core::ptr::null()
        } else {
            self.0.as_ptr()
        }
    }
}

fn event_out(g: u32, e: i32, ev: P) {
    if g != 0 && e == SUCCESS {
        m32_wr(g, handle(ev));
    }
}

// ---- information queries ----

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Raw,
    Size,
    Object,
    Props,
    Binaries,
}

fn param_kind(p: u32) -> Kind {
    match p {
        0x1004
        | 0x1005
        | 0x1011
        | 0x1012
        | 0x1013
        | 0x1014
        | 0x1015
        | 0x1040
        | 0x1041
        | 0x1017
        | 0x1025
        | 0x1049
        | 0x1044
        | 0x1046
        | 0x1102
        | 0x1108
        | 0x1111..=0x1117
        | 0x1165
        | 0x1167
        | 0x11b0
        | 0x11b1
        | 0x11b3
        | 0x11b5 => Kind::Size,
        0x1031 | 0x1042 | 0x1081 | 0x1090 | 0x1091 | 0x1103 | 0x1106 | 0x1107 | 0x1118 | 0x1151 | 0x1161 | 0x1163
        | 0x1193 | 0x1194 | 0x11d0 | 0x11d4 => Kind::Object,
        0x1082 => Kind::Props,
        0x1166 => Kind::Binaries,
        _ => Kind::Raw,
    }
}

/// An information query whose parameter, size, value and size_ret are the call's arguments from `first` on; `query`
/// binds the leading ones.
///
/// # Safety
///
/// `cpu` at the call, `query` a host query of these arguments.
unsafe fn info(cpu: *mut Cpu, first: i32, query: impl Fn(u32, usize, *mut c_void, *mut usize) -> i32) -> i32 {
    // SAFETY: per the contract.
    let (p, gsize, gval, gret) = unsafe {
        (
            m32_arg(cpu, first),
            m32_arg(cpu, first + 1),
            m32_arg(cpu, first + 2),
            m32_arg(cpu, first + 3),
        )
    };
    let kind = param_kind(p);
    let mut hret = 0usize;
    let e = if kind == Kind::Raw {
        let e = query(
            p,
            gsize as usize,
            gp(gval),
            if gret != 0 { &mut hret } else { core::ptr::null_mut() },
        );
        if e == SUCCESS {
            put(gret, narrow(hret));
        }
        e
    } else {
        let n = gsize / 4; // the guest's words, each a host word
        let mut buf = vec![0u64; n.max(1) as usize];
        if kind == Kind::Binaries && gval != 0 {
            for i in 0..n {
                buf[i as usize] = gp(m32_rd(gval + 4 * i)) as u64;
            }
        }
        let (size, ptr) = match gval {
            0 => (0, core::ptr::null_mut()),
            _ => (n as usize * 8, buf.as_mut_ptr().cast()),
        };
        let e = query(p, size, ptr, &mut hret);
        if e == SUCCESS {
            let got = (hret / 8) as u32;
            if gval != 0 && kind != Kind::Binaries {
                for i in 0..got.min(n) {
                    let k = i as usize;
                    let v = buf[k];
                    let object = kind == Kind::Object || (i & 1 != 0 && prop_is_object(buf[k - 1] as u32));
                    let w = if kind == Kind::Size {
                        narrow(v as usize)
                    } else if object {
                        handle(v as P)
                    } else {
                        v as u32
                    };
                    m32_wr(gval + 4 * i, w);
                }
            }
            put(gret, got * 4);
        }
        e
    };
    // SAFETY: per the contract.
    unsafe { m32_ok(cpu, e as u32) }
}

/// The information queries of one leading object.
macro_rules! info1 {
    ($($name:ident => $f:ident),*) => {
        m32_handlers! {$(
            fn $name(vm, cpu) {
                let f = need!(cpu, $f, INVALID_VALUE);
                let a = host(m32_arg(cpu, 0));
                info(cpu, 1, |p, s, v, r| f(a, p, s, v, r))
            }
        )*}
    };
}

/// The information queries of two leading objects.
macro_rules! info2 {
    ($($name:ident => $f:ident),*) => {
        m32_handlers! {$(
            fn $name(vm, cpu) {
                let f = need!(cpu, $f, INVALID_VALUE);
                let (a, b) = (host(m32_arg(cpu, 0)), host(m32_arg(cpu, 1)));
                info(cpu, 2, |p, s, v, r| f(a, b, p, s, v, r))
            }
        )*}
    };
}

info1! {
    sp_clGetPlatformInfo => clGetPlatformInfo, sp_clGetDeviceInfo => clGetDeviceInfo,
    sp_clGetContextInfo => clGetContextInfo, sp_clGetCommandQueueInfo => clGetCommandQueueInfo,
    sp_clGetMemObjectInfo => clGetMemObjectInfo, sp_clGetImageInfo => clGetImageInfo,
    sp_clGetSamplerInfo => clGetSamplerInfo, sp_clGetProgramInfo => clGetProgramInfo,
    sp_clGetKernelInfo => clGetKernelInfo, sp_clGetEventInfo => clGetEventInfo,
    sp_clGetEventProfilingInfo => clGetEventProfilingInfo, sp_clGetGLTextureInfo => clGetGLTextureInfo
}

info2! {
    sp_clGetProgramBuildInfo => clGetProgramBuildInfo, sp_clGetKernelWorkGroupInfo => clGetKernelWorkGroupInfo
}

/// Retain and release: one object in, a code out.
macro_rules! one {
    ($($name:ident => $f:ident, $err:ident;)*) => {
        m32_handlers! {$(
            fn $name(vm, cpu) {
                let f = need!(cpu, $f, $err);
                m32_ok(cpu, f(host(m32_arg(cpu, 0))) as u32)
            }
        )*}
    };
}

one! {
    sp_clRetainDevice => clRetainDevice, INVALID_DEVICE;
    sp_clReleaseDevice => clReleaseDevice, INVALID_DEVICE;
    sp_clRetainContext => clRetainContext, INVALID_CONTEXT;
    sp_clReleaseContext => clReleaseContext, INVALID_CONTEXT;
    sp_clRetainCommandQueue => clRetainCommandQueue, INVALID_COMMAND_QUEUE;
    sp_clReleaseCommandQueue => clReleaseCommandQueue, INVALID_COMMAND_QUEUE;
    sp_clRetainMemObject => clRetainMemObject, INVALID_MEM_OBJECT;
    sp_clReleaseMemObject => clReleaseMemObject, INVALID_MEM_OBJECT;
    sp_clRetainSampler => clRetainSampler, INVALID_SAMPLER;
    sp_clReleaseSampler => clReleaseSampler, INVALID_SAMPLER;
    sp_clRetainProgram => clRetainProgram, INVALID_PROGRAM;
    sp_clReleaseProgram => clReleaseProgram, INVALID_PROGRAM;
    sp_clRetainKernel => clRetainKernel, INVALID_KERNEL;
    sp_clReleaseKernel => clReleaseKernel, INVALID_KERNEL;
    sp_clRetainEvent => clRetainEvent, INVALID_EVENT;
    sp_clReleaseEvent => clReleaseEvent, INVALID_EVENT;
    sp_clFlush => clFlush, INVALID_COMMAND_QUEUE;
    sp_clFinish => clFinish, INVALID_COMMAND_QUEUE;
    sp_clEnqueueBarrier => clEnqueueBarrier, INVALID_COMMAND_QUEUE;
    sp_clUnloadPlatformCompiler => clUnloadPlatformCompiler, INVALID_PLATFORM;
}

/// Writes up to `max` handles of the `got` objects in `ids` at guest `out`.
fn handles_out(out: u32, ids: &[P], got: u32) {
    for (i, &id) in ids.iter().take(got as usize).enumerate() {
        m32_wr(out + 4 * i as u32, handle(id));
    }
}

m32_handlers! {
    /// clGetKernelArgInfo(kernel, arg_index, param, size, value, size_ret).
    fn sp_clGetKernelArgInfo(vm, cpu) {
        let f = need!(cpu, clGetKernelArgInfo, INVALID_VALUE);
        let (k, idx) = (host(m32_arg(cpu, 0)), m32_arg(cpu, 1));
        info(cpu, 2, |p, s, v, r| f(k, idx, p, s, v, r))
    }

    fn sp_clUnloadCompiler(vm, cpu) {
        let f = need!(cpu, clUnloadCompiler, SUCCESS);
        m32_ok(cpu, f() as u32)
    }

    // ---- platforms and devices ----

    fn sp_clGetPlatformIDs(vm, cpu) {
        let (n, out, num) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 2));
        let Some(f) = cl().and_then(|c| c.clGetPlatformIDs) else {
            put(num, 0);
            return m32_ok(cpu, PLATFORM_NOT_FOUND_KHR as u32);
        };
        let mut ids = [core::ptr::null_mut(); 16];
        let mut got = 0;
        let (cap, ptr) = if out != 0 { (n.min(16), ids.as_mut_ptr()) } else { (0, core::ptr::null_mut()) };
        let e = f(cap, ptr, &mut got);
        if e == SUCCESS {
            if out != 0 {
                handles_out(out, &ids[..n.min(16) as usize], got);
            }
            put(num, got);
        }
        m32_ok(cpu, e as u32)
    }

    /// clGetDeviceIDs(platform, cl_device_type (two words), num_entries, devices, num_devices).
    fn sp_clGetDeviceIDs(vm, cpu) {
        let f = need!(cpu, clGetDeviceIDs, DEVICE_NOT_FOUND);
        let (n, out, num) = (m32_arg(cpu, 3), m32_arg(cpu, 4), m32_arg(cpu, 5));
        let mut ids = [core::ptr::null_mut(); 64];
        let mut got = 0;
        let (cap, ptr) = if out != 0 { (n.min(64), ids.as_mut_ptr()) } else { (0, core::ptr::null_mut()) };
        let e = f(host(m32_arg(cpu, 0)), m32_arg64(cpu, 1), cap, ptr, &mut got);
        if e == SUCCESS {
            if out != 0 {
                handles_out(out, &ids[..n.min(64) as usize], got);
            }
            put(num, got);
        }
        m32_ok(cpu, e as u32)
    }

    /// clCreateSubDevices(device, properties, num_devices, out_devices, num_devices_ret).
    fn sp_clCreateSubDevices(vm, cpu) {
        let f = need!(cpu, clCreateSubDevices, INVALID_DEVICE);
        let (n, out, num) = (m32_arg(cpu, 2), m32_arg(cpu, 3), m32_arg(cpu, 4));
        let props = Props::new(m32_arg(cpu, 1));
        let mut ids = vec![core::ptr::null_mut(); if out != 0 { n as usize } else { 0 }];
        let ptr = if ids.is_empty() { core::ptr::null_mut() } else { ids.as_mut_ptr() };
        let mut got = 0;
        let e = f(host(m32_arg(cpu, 0)), props.ptr(), n, ptr, &mut got);
        if e == SUCCESS {
            handles_out(out, &ids, got);
            put(num, got);
        }
        m32_ok(cpu, e as u32)
    }
}

// ---- contexts ----

/// The context's error callback: the host's own logger if the guest passed one, else the guest function.
///
/// # Safety
///
/// `fn_` null or a guest function or trap.
unsafe fn context_notify(fn_: u32) -> P {
    if fn_ == 0 {
        return core::ptr::null_mut();
    }
    let lo = crate::dyldapi::DYLDAPI_LO as u32;
    if fn_.wrapping_sub(lo) < (crate::dyldapi::DYLDAPI_HI - crate::dyldapi::DYLDAPI_LO) as u32 {
        // SAFETY: a trap id; its export's name is a C string.
        let name = unsafe { m32_export_by_id(fn_ - lo).as_ref().map(|e| cstr_bytes(e.name)) };
        let logger = match name {
            Some(b"_clLogMessagesToStderrAPPLE") => cl().and_then(|c| c.clLogMessagesToStderrAPPLE),
            Some(b"_clLogMessagesToStdoutAPPLE") => cl().and_then(|c| c.clLogMessagesToStdoutAPPLE),
            Some(b"_clLogMessagesToSystemLogAPPLE") => cl().and_then(|c| c.clLogMessagesToSystemLogAPPLE),
            _ => None,
        };
        if let Some(f) = logger {
            return f as *const () as P;
        }
    }
    // SAFETY: two notations.
    unsafe { m32_callback(fn_, c"v(sppu)".as_ptr(), c"v(sppL)".as_ptr()) }
}

/// A guest callback of notation `sig` as a host function, or null.
///
/// # Safety
///
/// `fn_` null or a guest function of that signature.
unsafe fn callback(fn_: u32, sig: &CStr) -> P {
    if fn_ == 0 {
        return core::ptr::null_mut();
    }
    // SAFETY: per the contract.
    unsafe { m32_callback(fn_, sig.as_ptr(), sig.as_ptr()) }
}

/// A new host object and the error it came with: the error written at guest `err`.
fn created(err: u32, make: impl FnOnce(&mut i32) -> P) -> P {
    let mut e = SUCCESS;
    let object = make(&mut e);
    put(err, e as u32);
    object
}

m32_handlers! {
    /// clCreateContext(properties, num_devices, devices, notify, user_data, errcode_ret).
    fn sp_clCreateContext(vm, cpu) {
        let a = |n| m32_arg(cpu, n);
        let Some(f) = cl().and_then(|c| c.clCreateContext) else {
            put(a(5), DEVICE_NOT_FOUND as u32);
            return m32_ok(cpu, 0);
        };
        let props = Props::new(a(0));
        let devices = Objs::new(a(2), a(1));
        let notify = context_notify(a(3));
        let c = created(a(5), |e| f(props.ptr(), a(1), devices.ptr(), notify, host(a(4)), e));
        m32_ok(cpu, handle(c))
    }

    /// clCreateContextFromType(properties, cl_device_type (two words), notify, user_data, errcode_ret).
    fn sp_clCreateContextFromType(vm, cpu) {
        let a = |n| m32_arg(cpu, n);
        let Some(f) = cl().and_then(|c| c.clCreateContextFromType) else {
            put(a(5), DEVICE_NOT_FOUND as u32);
            return m32_ok(cpu, 0);
        };
        let props = Props::new(a(0));
        let kind = m32_arg64(cpu, 1);
        let notify = context_notify(a(3));
        let c = created(a(5), |e| f(props.ptr(), kind, notify, host(a(4)), e));
        m32_ok(cpu, handle(c))
    }

    /// clCreateCommandQueue(context, device, cl_command_queue_properties (two words), errcode_ret).
    fn sp_clCreateCommandQueue(vm, cpu) {
        let f = need!(cpu, clCreateCommandQueue, 0);
        let (ctx, dev, props) = (host(m32_arg(cpu, 0)), host(m32_arg(cpu, 1)), m32_arg64(cpu, 2));
        let q = created(m32_arg(cpu, 4), |e| f(ctx, dev, props, e));
        m32_ok(cpu, handle(q))
    }

    // ---- memory objects and samplers ----

    /// clCreateBuffer(context, cl_mem_flags (two words), size, host_ptr, errcode_ret).
    fn sp_clCreateBuffer(vm, cpu) {
        let f = need!(cpu, clCreateBuffer, 0);
        let a = |n| m32_arg(cpu, n);
        let flags = m32_arg64(cpu, 1);
        let m = created(a(5), |e| f(host(a(0)), flags, a(3) as usize, gp(a(4)), e));
        m32_ok(cpu, remember(m, false))
    }

    /// clCreateSubBuffer(buffer, flags (two words), create_type, info, errcode_ret); a region is two size_t.
    fn sp_clCreateSubBuffer(vm, cpu) {
        let f = need!(cpu, clCreateSubBuffer, 0);
        let a = |n| m32_arg(cpu, n);
        let gi = a(4);
        let region = (gi != 0).then(|| BufferRegion { origin: m32_rd(gi) as usize, size: m32_rd(gi + 4) as usize });
        let ptr = region.as_ref().map_or(core::ptr::null(), core::ptr::from_ref);
        let flags = m32_arg64(cpu, 1);
        let m = created(a(5), |e| f(host(a(0)), flags, a(3), ptr, e));
        m32_ok(cpu, remember(m, false))
    }

    /// clCreateImage(context, flags (two words), format, desc, host_ptr, errcode_ret); the i386 cl_image_desc is ten
    /// words: type, width, height, depth, array_size, row_pitch, slice_pitch, mip levels, samples, buffer.
    fn sp_clCreateImage(vm, cpu) {
        let f = need!(cpu, clCreateImage, 0);
        let a = |n| m32_arg(cpu, n);
        let g = a(4);
        let desc = (g != 0).then(|| {
            let w = |i: u32| m32_rd(g + 4 * i);
            ImageDesc {
                image_type: w(0),
                width: w(1) as usize,
                height: w(2) as usize,
                depth: w(3) as usize,
                array_size: w(4) as usize,
                row_pitch: w(5) as usize,
                slice_pitch: w(6) as usize,
                num_mip_levels: w(7),
                num_samples: w(8),
                buffer: host(w(9)),
            }
        });
        let ptr = desc.as_ref().map_or(core::ptr::null(), core::ptr::from_ref);
        let flags = m32_arg64(cpu, 1);
        let m = created(a(6), |e| f(host(a(0)), flags, gp(a(3)), ptr, gp(a(5)), e));
        m32_ok(cpu, remember(m, false))
    }

    /// clCreateImage2D(context, flags (two words), format, width, height, row_pitch, host_ptr, errcode_ret).
    fn sp_clCreateImage2D(vm, cpu) {
        let f = need!(cpu, clCreateImage2D, 0);
        let a = |n| m32_arg(cpu, n);
        let flags = m32_arg64(cpu, 1);
        let m = created(a(8), |e| {
            f(host(a(0)), flags, gp(a(3)), a(4) as usize, a(5) as usize, a(6) as usize, gp(a(7)), e)
        });
        m32_ok(cpu, remember(m, false))
    }

    /// clCreateImage3D(context, flags (two words), format, width, height, depth, row_pitch, slice_pitch, host_ptr, err).
    fn sp_clCreateImage3D(vm, cpu) {
        let f = need!(cpu, clCreateImage3D, 0);
        let a = |n| m32_arg(cpu, n);
        let s = |n| m32_arg(cpu, n) as usize;
        let flags = m32_arg64(cpu, 1);
        let m = created(a(10), |e| f(host(a(0)), flags, gp(a(3)), s(4), s(5), s(6), s(7), s(8), gp(a(9)), e));
        m32_ok(cpu, remember(m, false))
    }

    /// clGetSupportedImageFormats(context, flags (two words), image_type, num_entries, formats, num_formats); a
    /// cl_image_format is two cl_uint in both widths.
    fn sp_clGetSupportedImageFormats(vm, cpu) {
        let f = need!(cpu, clGetSupportedImageFormats, INVALID_CONTEXT);
        let a = |n| m32_arg(cpu, n);
        let mut got = 0;
        let ret = if a(6) != 0 { &raw mut got } else { core::ptr::null_mut() };
        let e = f(host(a(0)), m32_arg64(cpu, 1), a(3), a(4), gp(a(5)), ret);
        if e == SUCCESS {
            put(a(6), got);
        }
        m32_ok(cpu, e as u32)
    }

    /// clSetMemObjectDestructorCallback(memobj, notify(memobj, user_data), user_data).
    fn sp_clSetMemObjectDestructorCallback(vm, cpu) {
        let f = need!(cpu, clSetMemObjectDestructorCallback, INVALID_MEM_OBJECT);
        let a = |n| m32_arg(cpu, n);
        let notify = callback(a(1), c"v(pp)");
        if a(1) != 0 && notify.is_null() {
            return m32_ok(cpu, OUT_OF_HOST_MEMORY as u32);
        }
        m32_ok(cpu, f(host(a(0)), notify, host(a(2))) as u32)
    }

    /// clCreateSampler(context, normalized_coords, addressing_mode, filter_mode, errcode_ret).
    fn sp_clCreateSampler(vm, cpu) {
        let f = need!(cpu, clCreateSampler, 0);
        let a = |n| m32_arg(cpu, n);
        let s = created(a(4), |e| f(host(a(0)), a(1), a(2), a(3), e));
        m32_ok(cpu, remember(s, true))
    }

    // ---- programs ----

    /// clCreateProgramWithSource(context, count, strings, lengths, errcode_ret).
    fn sp_clCreateProgramWithSource(vm, cpu) {
        let f = need!(cpu, clCreateProgramWithSource, 0);
        let a = |n| m32_arg(cpu, n);
        let (n, gs, gl) = (a(1), a(2), a(3));
        let strings: Vec<*const c_char> =
            if gs == 0 { Vec::new() } else { (0..n).map(|i| gp(m32_rd(gs + 4 * i)).cast_const().cast()).collect() };
        let lengths: Vec<usize> =
            if gl == 0 { Vec::new() } else { (0..n).map(|i| m32_rd(gl + 4 * i) as usize).collect() };
        let sp = if gs == 0 { core::ptr::null() } else { strings.as_ptr() };
        let lp = if gl == 0 { core::ptr::null() } else { lengths.as_ptr() };
        let p = created(a(4), |e| f(host(a(0)), n, sp, lp, e));
        m32_ok(cpu, handle(p))
    }

    /// clCreateProgramWithBinary(context, num_devices, devices, lengths, binaries, binary_status, errcode_ret).
    fn sp_clCreateProgramWithBinary(vm, cpu) {
        let f = need!(cpu, clCreateProgramWithBinary, 0);
        let a = |n| m32_arg(cpu, n);
        let (n, gl, gb) = (a(1), a(3), a(4));
        let devices = Objs::new(a(2), n);
        let lengths: Vec<usize> = (0..n).map(|i| if gl != 0 { m32_rd(gl + 4 * i) as usize } else { 0 }).collect();
        let binaries: Vec<*const u8> = (0..n)
            .map(|i| if gb != 0 { gp(m32_rd(gb + 4 * i)).cast_const().cast() } else { core::ptr::null() })
            .collect();
        let lp = if gl == 0 { core::ptr::null() } else { lengths.as_ptr() };
        let bp = if gb == 0 { core::ptr::null() } else { binaries.as_ptr() };
        let status = gp(a(5)).cast();
        let p = created(a(6), |e| f(host(a(0)), n, devices.ptr(), lp, bp, status, e));
        m32_ok(cpu, handle(p))
    }

    /// clCreateProgramWithBuiltInKernels(context, num_devices, devices, kernel_names, errcode_ret).
    fn sp_clCreateProgramWithBuiltInKernels(vm, cpu) {
        let f = need!(cpu, clCreateProgramWithBuiltInKernels, 0);
        let a = |n| m32_arg(cpu, n);
        let devices = Objs::new(a(2), a(1));
        let p = created(a(4), |e| f(host(a(0)), a(1), devices.ptr(), gp(a(3)).cast_const().cast(), e));
        m32_ok(cpu, handle(p))
    }
}

/// A build's callback(program, user_data), on the guest's thread once the build is done.
///
/// # Safety
///
/// `vm` at a call's trap.
unsafe fn build_done(vm: *mut Vm, fn_: u32, program: u32, user_data: u32) {
    if fn_ != 0 {
        let args = [program, user_data];
        // SAFETY: per the contract.
        unsafe { m32_call(vm, fn_, args.as_ptr(), 2, core::ptr::null_mut(), core::ptr::null_mut()) };
    }
}

m32_handlers! {
    /// clBuildProgram(program, num_devices, devices, options, notify, user_data).
    fn sp_clBuildProgram(vm, cpu) {
        let f = need!(cpu, clBuildProgram, INVALID_PROGRAM);
        let a = |n| m32_arg(cpu, n);
        let devices = Objs::new(a(2), a(1));
        let (prog, notify, data) = (a(0), a(4), a(5));
        let null = core::ptr::null_mut();
        let e = f(host(prog), a(1), devices.ptr(), gp(a(3)).cast_const().cast(), null, null);
        if e == SUCCESS || e == BUILD_PROGRAM_FAILURE {
            build_done(vm, notify, prog, data);
        }
        m32_ok(cpu, e as u32)
    }

    /// clCompileProgram(program, num_devices, devices, options, num_headers, headers, header_names, notify, user_data).
    fn sp_clCompileProgram(vm, cpu) {
        let f = need!(cpu, clCompileProgram, INVALID_PROGRAM);
        let a = |n| m32_arg(cpu, n);
        let (nh, gn) = (a(4), a(6));
        let devices = Objs::new(a(2), a(1));
        let headers = Objs::new(a(5), nh);
        let names: Vec<*const c_char> =
            if gn == 0 { Vec::new() } else { (0..nh).map(|i| gp(m32_rd(gn + 4 * i)).cast_const().cast()).collect() };
        let names_ptr = if names.is_empty() { core::ptr::null() } else { names.as_ptr() };
        let (prog, notify, data) = (a(0), a(7), a(8));
        let null = core::ptr::null_mut();
        let options = gp(a(3)).cast_const().cast();
        let e = f(host(prog), a(1), devices.ptr(), options, nh, headers.ptr(), names_ptr, null, null);
        if e == SUCCESS || e == COMPILE_PROGRAM_FAILURE {
            build_done(vm, notify, prog, data);
        }
        m32_ok(cpu, e as u32)
    }

    /// clLinkProgram(context, num_devices, devices, options, num_programs, programs, notify, user_data, errcode_ret).
    fn sp_clLinkProgram(vm, cpu) {
        let f = need!(cpu, clLinkProgram, 0);
        let a = |n| m32_arg(cpu, n);
        let devices = Objs::new(a(2), a(1));
        let programs = Objs::new(a(5), a(4));
        let (notify, data) = (a(6), a(7));
        let null = core::ptr::null_mut();
        let options = gp(a(3)).cast_const().cast();
        let out = created(a(8), |e| f(host(a(0)), a(1), devices.ptr(), options, a(4), programs.ptr(), null, null, e));
        let g = handle(out);
        if !out.is_null() {
            build_done(vm, notify, g, data);
        }
        m32_ok(cpu, g)
    }

    // ---- kernels ----

    /// clCreateKernel(program, kernel_name, errcode_ret).
    fn sp_clCreateKernel(vm, cpu) {
        let f = need!(cpu, clCreateKernel, 0);
        let (prog, name) = (host(m32_arg(cpu, 0)), gp(m32_arg(cpu, 1)));
        let k = created(m32_arg(cpu, 2), |e| f(prog, name.cast_const().cast(), e));
        m32_ok(cpu, handle(k))
    }

    /// clCreateKernelsInProgram(program, num_kernels, kernels, num_kernels_ret).
    fn sp_clCreateKernelsInProgram(vm, cpu) {
        let f = need!(cpu, clCreateKernelsInProgram, INVALID_PROGRAM);
        let (n, out) = (m32_arg(cpu, 1), m32_arg(cpu, 2));
        let mut kernels = vec![core::ptr::null_mut(); if out != 0 { n as usize } else { 0 }];
        let (cap, ptr) =
            if kernels.is_empty() { (0, core::ptr::null_mut()) } else { (n, kernels.as_mut_ptr()) };
        let mut got = 0;
        let e = f(host(m32_arg(cpu, 0)), cap, ptr, &mut got);
        if e == SUCCESS {
            handles_out(out, &kernels, got);
            put(m32_arg(cpu, 3), got);
        }
        m32_ok(cpu, e as u32)
    }

    /// clSetKernelArg(kernel, arg_index, arg_size, arg_value): a 4-byte memory object or sampler becomes the host's 8.
    fn sp_clSetKernelArg(vm, cpu) {
        let f = need!(cpu, clSetKernelArg, INVALID_KERNEL);
        let a = |n| m32_arg(cpu, n);
        let (k, idx, size, gv) = (host(a(0)), a(1), a(2), a(3));
        if size == 4 {
            let mut object = false;
            let mut qualifier = 0u32;
            // CL_KERNEL_ARG_ADDRESS_QUALIFIER: global or constant
            if let Some(get) = cl().and_then(|c| c.clGetKernelArgInfo)
                && get(k, idx, 4502, 4, (&raw mut qualifier).cast(), core::ptr::null_mut()) == SUCCESS
            {
                object = qualifier == 4507 || qualifier == 4509;
            }
            let v = if gv != 0 { m32_rd(gv) } else { 0 };
            object |= gv != 0 && remembered(v);
            if object {
                let h = if v != 0 { host(v) } else { core::ptr::null_mut() };
                let ptr = if gv != 0 { (&raw const h).cast() } else { core::ptr::null() };
                return m32_ok(cpu, f(k, idx, size_of::<P>(), ptr) as u32);
            }
        }
        m32_ok(cpu, f(k, idx, size as usize, gp(gv)) as u32)
    }

    // ---- events ----

    /// clWaitForEvents(num_events, event_list).
    fn sp_clWaitForEvents(vm, cpu) {
        let f = need!(cpu, clWaitForEvents, INVALID_EVENT);
        let events = Objs::new(m32_arg(cpu, 1), m32_arg(cpu, 0));
        m32_ok(cpu, f(m32_arg(cpu, 0), events.ptr()) as u32)
    }

    /// clCreateUserEvent(context, errcode_ret).
    fn sp_clCreateUserEvent(vm, cpu) {
        let f = need!(cpu, clCreateUserEvent, 0);
        let ctx = host(m32_arg(cpu, 0));
        let ev = created(m32_arg(cpu, 1), |e| f(ctx, e));
        m32_ok(cpu, handle(ev))
    }

    fn sp_clSetUserEventStatus(vm, cpu) {
        let f = need!(cpu, clSetUserEventStatus, INVALID_EVENT);
        m32_ok(cpu, f(host(m32_arg(cpu, 0)), m32_arg(cpu, 1) as i32) as u32)
    }

    /// clSetEventCallback(event, command_exec_callback_type, notify(event, status, user_data), user_data).
    fn sp_clSetEventCallback(vm, cpu) {
        let f = need!(cpu, clSetEventCallback, INVALID_EVENT);
        let a = |n| m32_arg(cpu, n);
        let notify = callback(a(2), c"v(pip)");
        if notify.is_null() {
            let e = if a(2) != 0 { OUT_OF_HOST_MEMORY } else { INVALID_VALUE };
            return m32_ok(cpu, e as u32);
        }
        m32_ok(cpu, f(host(a(0)), a(1) as i32, notify, host(a(3))) as u32)
    }
}

// ---- commands ----

/// The wait list and the event every enqueue ends with: num_events, event_wait_list, event.
struct Wait {
    list: Objs,
    n: u32,
    ev: P,
    gev: u32,
}

impl Wait {
    /// # Safety
    ///
    /// `cpu` at the call, the three arguments from `first` on.
    unsafe fn new(cpu: *mut Cpu, first: i32) -> Self {
        // SAFETY: per the contract.
        let (n, g, gev) = unsafe { (m32_arg(cpu, first), m32_arg(cpu, first + 1), m32_arg(cpu, first + 2)) };
        Wait {
            list: Objs::new(g, n),
            n,
            ev: core::ptr::null_mut(),
            gev,
        }
    }

    /// The event argument: null when the guest asked for none.
    fn ev(&mut self) -> *mut P {
        if self.gev != 0 {
            &mut self.ev
        } else {
            core::ptr::null_mut()
        }
    }

    /// Writes the event out and returns from the call with `e`.
    ///
    /// # Safety
    ///
    /// `cpu` at the call.
    unsafe fn done(self, cpu: *mut Cpu, e: i32) -> i32 {
        event_out(self.gev, e, self.ev);
        // SAFETY: per the contract.
        unsafe { m32_ok(cpu, e as u32) }
    }
}

/// An enqueue of objects and sizes followed by the wait list at argument `$first`.
macro_rules! enqueue {
    ($name:ident, $f:ident, $first:literal, |$cpu:ident, $a:ident, $s:ident, $w:ident, $call:ident| $body:expr) => {
        m32_handlers! {
            fn $name(vm, $cpu) {
                let $call = need!($cpu, $f, INVALID_COMMAND_QUEUE);
                let $a = |n| host(m32_arg($cpu, n));
                let $s = |n| m32_arg($cpu, n) as usize;
                let mut $w = Wait::new($cpu, $first);
                let e = $body;
                $w.done($cpu, e)
            }
        }
    };
}

// clEnqueueReadBuffer / clEnqueueWriteBuffer(queue, buffer, blocking, offset, size, ptr, wait...)
enqueue!(sp_clEnqueueReadBuffer, clEnqueueReadBuffer, 6, |cpu, a, s, w, f| {
    f(
        a(0),
        a(1),
        m32_arg(cpu, 2),
        s(3),
        s(4),
        gp(m32_arg(cpu, 5)),
        w.n,
        w.list.ptr(),
        w.ev(),
    )
});
enqueue!(sp_clEnqueueWriteBuffer, clEnqueueWriteBuffer, 6, |cpu, a, s, w, f| {
    f(
        a(0),
        a(1),
        m32_arg(cpu, 2),
        s(3),
        s(4),
        gp(m32_arg(cpu, 5)),
        w.n,
        w.list.ptr(),
        w.ev(),
    )
});

// clEnqueue{Read,Write}BufferRect(queue, buffer, blocking, buffer_origin, host_origin, region, buffer_row_pitch,
// buffer_slice_pitch, host_row_pitch, host_slice_pitch, ptr, wait...)
enqueue!(
    sp_clEnqueueReadBufferRect,
    clEnqueueReadBufferRect,
    11,
    |cpu, a, s, w, f| {
        let [bo, ho, r] = [3, 4, 5].map(|n| Sizes::new(m32_arg(cpu, n), 3));
        let ptr = gp(m32_arg(cpu, 10));
        f(
            a(0),
            a(1),
            m32_arg(cpu, 2),
            bo.ptr(),
            ho.ptr(),
            r.ptr(),
            s(6),
            s(7),
            s(8),
            s(9),
            ptr,
            w.n,
            w.list.ptr(),
            w.ev(),
        )
    }
);
enqueue!(
    sp_clEnqueueWriteBufferRect,
    clEnqueueWriteBufferRect,
    11,
    |cpu, a, s, w, f| {
        let [bo, ho, r] = [3, 4, 5].map(|n| Sizes::new(m32_arg(cpu, n), 3));
        let ptr = gp(m32_arg(cpu, 10));
        f(
            a(0),
            a(1),
            m32_arg(cpu, 2),
            bo.ptr(),
            ho.ptr(),
            r.ptr(),
            s(6),
            s(7),
            s(8),
            s(9),
            ptr,
            w.n,
            w.list.ptr(),
            w.ev(),
        )
    }
);

// clEnqueueFillBuffer(queue, buffer, pattern, pattern_size, offset, size, wait...)
enqueue!(sp_clEnqueueFillBuffer, clEnqueueFillBuffer, 6, |cpu, a, s, w, f| {
    f(
        a(0),
        a(1),
        gp(m32_arg(cpu, 2)),
        s(3),
        s(4),
        s(5),
        w.n,
        w.list.ptr(),
        w.ev(),
    )
});

// clEnqueueCopyBuffer(queue, src, dst, src_offset, dst_offset, size, wait...)
enqueue!(sp_clEnqueueCopyBuffer, clEnqueueCopyBuffer, 6, |cpu, a, s, w, f| {
    f(a(0), a(1), a(2), s(3), s(4), s(5), w.n, w.list.ptr(), w.ev())
});

// clEnqueueCopyBufferRect(queue, src, dst, src_origin, dst_origin, region, src_row_pitch, src_slice_pitch,
// dst_row_pitch, dst_slice_pitch, wait...)
enqueue!(
    sp_clEnqueueCopyBufferRect,
    clEnqueueCopyBufferRect,
    10,
    |cpu, a, s, w, f| {
        let [so, d, r] = [3, 4, 5].map(|n| Sizes::new(m32_arg(cpu, n), 3));
        f(
            a(0),
            a(1),
            a(2),
            so.ptr(),
            d.ptr(),
            r.ptr(),
            s(6),
            s(7),
            s(8),
            s(9),
            w.n,
            w.list.ptr(),
            w.ev(),
        )
    }
);

// clEnqueue{Read,Write}Image(queue, image, blocking, origin, region, row_pitch, slice_pitch, ptr, wait...)
enqueue!(sp_clEnqueueReadImage, clEnqueueReadImage, 8, |cpu, a, s, w, f| {
    let [o, r] = [3, 4].map(|n| Sizes::new(m32_arg(cpu, n), 3));
    f(
        a(0),
        a(1),
        m32_arg(cpu, 2),
        o.ptr(),
        r.ptr(),
        s(5),
        s(6),
        gp(m32_arg(cpu, 7)),
        w.n,
        w.list.ptr(),
        w.ev(),
    )
});
enqueue!(sp_clEnqueueWriteImage, clEnqueueWriteImage, 8, |cpu, a, s, w, f| {
    let [o, r] = [3, 4].map(|n| Sizes::new(m32_arg(cpu, n), 3));
    f(
        a(0),
        a(1),
        m32_arg(cpu, 2),
        o.ptr(),
        r.ptr(),
        s(5),
        s(6),
        gp(m32_arg(cpu, 7)),
        w.n,
        w.list.ptr(),
        w.ev(),
    )
});

// clEnqueueFillImage(queue, image, fill_color, origin, region, wait...)
enqueue!(sp_clEnqueueFillImage, clEnqueueFillImage, 5, |cpu, a, _s, w, f| {
    let [o, r] = [3, 4].map(|n| Sizes::new(m32_arg(cpu, n), 3));
    f(
        a(0),
        a(1),
        gp(m32_arg(cpu, 2)),
        o.ptr(),
        r.ptr(),
        w.n,
        w.list.ptr(),
        w.ev(),
    )
});

// clEnqueueCopyImage(queue, src, dst, src_origin, dst_origin, region, wait...)
enqueue!(sp_clEnqueueCopyImage, clEnqueueCopyImage, 6, |cpu, a, _s, w, f| {
    let [so, d, r] = [3, 4, 5].map(|n| Sizes::new(m32_arg(cpu, n), 3));
    f(a(0), a(1), a(2), so.ptr(), d.ptr(), r.ptr(), w.n, w.list.ptr(), w.ev())
});

// clEnqueueCopyImageToBuffer(queue, src_image, dst_buffer, src_origin, region, dst_offset, wait...)
enqueue!(
    sp_clEnqueueCopyImageToBuffer,
    clEnqueueCopyImageToBuffer,
    6,
    |cpu, a, s, w, f| {
        let [o, r] = [3, 4].map(|n| Sizes::new(m32_arg(cpu, n), 3));
        f(a(0), a(1), a(2), o.ptr(), r.ptr(), s(5), w.n, w.list.ptr(), w.ev())
    }
);

// clEnqueueCopyBufferToImage(queue, src_buffer, dst_image, src_offset, dst_origin, region, wait...)
enqueue!(
    sp_clEnqueueCopyBufferToImage,
    clEnqueueCopyBufferToImage,
    6,
    |cpu, a, s, w, f| {
        let [o, r] = [4, 5].map(|n| Sizes::new(m32_arg(cpu, n), 3));
        f(a(0), a(1), a(2), s(3), o.ptr(), r.ptr(), w.n, w.list.ptr(), w.ev())
    }
);

// clEnqueueTask(queue, kernel, wait...)
enqueue!(sp_clEnqueueTask, clEnqueueTask, 2, |cpu, a, _s, w, f| f(
    a(0),
    a(1),
    w.n,
    w.list.ptr(),
    w.ev()
));

// clEnqueue{Marker,Barrier}WithWaitList(queue, wait...)
enqueue!(
    sp_clEnqueueMarkerWithWaitList,
    clEnqueueMarkerWithWaitList,
    1,
    |cpu, a, _s, w, f| { f(a(0), w.n, w.list.ptr(), w.ev()) }
);
enqueue!(
    sp_clEnqueueBarrierWithWaitList,
    clEnqueueBarrierWithWaitList,
    1,
    |cpu, a, _s, w, f| { f(a(0), w.n, w.list.ptr(), w.ev()) }
);

// clEnqueueMigrateMemObjects(queue, num_objects, objects, cl_mem_migration_flags (two words), wait...)
enqueue!(
    sp_clEnqueueMigrateMemObjects,
    clEnqueueMigrateMemObjects,
    5,
    |cpu, a, _s, w, f| {
        let objects = Objs::new(m32_arg(cpu, 2), m32_arg(cpu, 1));
        f(
            a(0),
            m32_arg(cpu, 1),
            objects.ptr(),
            m32_arg64(cpu, 3),
            w.n,
            w.list.ptr(),
            w.ev(),
        )
    }
);

// clEnqueue{Acquire,Release}GLObjects(queue, num_objects, objects, wait...)
enqueue!(
    sp_clEnqueueAcquireGLObjects,
    clEnqueueAcquireGLObjects,
    3,
    |cpu, a, _s, w, f| {
        let objects = Objs::new(m32_arg(cpu, 2), m32_arg(cpu, 1));
        f(a(0), m32_arg(cpu, 1), objects.ptr(), w.n, w.list.ptr(), w.ev())
    }
);
enqueue!(
    sp_clEnqueueReleaseGLObjects,
    clEnqueueReleaseGLObjects,
    3,
    |cpu, a, _s, w, f| {
        let objects = Objs::new(m32_arg(cpu, 2), m32_arg(cpu, 1));
        f(a(0), m32_arg(cpu, 1), objects.ptr(), w.n, w.list.ptr(), w.ev())
    }
);

m32_handlers! {
    /// clEnqueueNDRangeKernel(queue, kernel, work_dim, global_offset, global_size, local_size, wait...).
    fn sp_clEnqueueNDRangeKernel(vm, cpu) {
        let f = need!(cpu, clEnqueueNDRangeKernel, INVALID_COMMAND_QUEUE);
        let dim = m32_arg(cpu, 2);
        if !(1..=3).contains(&dim) {
            return m32_ok(cpu, INVALID_WORK_DIMENSION as u32);
        }
        let [off, gs, ls] = [3, 4, 5].map(|n| Sizes::new(m32_arg(cpu, n), dim));
        let mut w = Wait::new(cpu, 6);
        let (q, k) = (host(m32_arg(cpu, 0)), host(m32_arg(cpu, 1)));
        let e = f(q, k, dim, off.ptr(), gs.ptr(), ls.ptr(), w.n, w.list.ptr(), w.ev());
        w.done(cpu, e)
    }

    fn sp_clEnqueueNativeKernel(vm, cpu) {
        log_once(c"a native kernel would run guest code on an OpenCL device thread, refused:", c"_clEnqueueNativeKernel");
        m32_ok(cpu, INVALID_OPERATION as u32)
    }

    /// clEnqueueMarker(queue, event).
    fn sp_clEnqueueMarker(vm, cpu) {
        let f = need!(cpu, clEnqueueMarker, INVALID_COMMAND_QUEUE);
        let gev = m32_arg(cpu, 1);
        let mut ev = core::ptr::null_mut();
        let ptr = if gev != 0 { &raw mut ev } else { core::ptr::null_mut() };
        let e = f(host(m32_arg(cpu, 0)), ptr);
        event_out(gev, e, ev);
        m32_ok(cpu, e as u32)
    }

    /// clEnqueueWaitForEvents(queue, num_events, event_list).
    fn sp_clEnqueueWaitForEvents(vm, cpu) {
        let f = need!(cpu, clEnqueueWaitForEvents, INVALID_COMMAND_QUEUE);
        let events = Objs::new(m32_arg(cpu, 2), m32_arg(cpu, 1));
        m32_ok(cpu, f(host(m32_arg(cpu, 0)), m32_arg(cpu, 1), events.ptr()) as u32)
    }
}

// ---- mappings ----

struct Shadow {
    guest: u32,
    host: usize,
    size: usize,
    flags: u64,
}

static SHADOWS: Mutex<Vec<Shadow>> = Mutex::new(Vec::new());

/// A host mapping the guest can reach: inside the window it is its own address, else a shadow copy.
///
/// # Safety
///
/// `mapped` null or a mapping of `size` readable bytes.
unsafe fn map_out(mapped: P, size: usize, flags: u64) -> u32 {
    if mapped.is_null() {
        return 0;
    }
    let last = mapped.wrapping_byte_add(size.saturating_sub(1));
    if m32_in_window(mapped) && m32_in_window(last) {
        return m32_g(mapped);
    }
    let g = m32_malloc(size.max(1) as u32);
    if g == 0 {
        return 0;
    }
    if flags & MAP_WRITE_INVALIDATE == 0 {
        // SAFETY: per the contract, and a shadow of that size.
        unsafe { core::ptr::copy_nonoverlapping(mapped.cast::<u8>(), m32_h(g).cast(), size) };
    }
    lock(&SHADOWS).push(Shadow {
        guest: g,
        host: mapped as usize,
        size,
        flags,
    });
    g
}

m32_handlers! {
    /// clEnqueueMapBuffer(queue, buffer, blocking, cl_map_flags (two words), offset, size, wait..., errcode_ret).
    fn sp_clEnqueueMapBuffer(vm, cpu) {
        let a = |n| m32_arg(cpu, n);
        let Some(f) = cl().and_then(|c| c.clEnqueueMapBuffer) else {
            put(a(10), INVALID_COMMAND_QUEUE as u32);
            return m32_ok(cpu, 0);
        };
        let flags = m32_arg64(cpu, 3);
        let size = a(6) as usize;
        let mut w = Wait::new(cpu, 7);
        let mut e = SUCCESS;
        let (q, buffer) = (host(a(0)), host(a(1)));
        let mapped = f(q, buffer, CL_TRUE, flags, a(5) as usize, size, w.n, w.list.ptr(), w.ev(), &mut e);
        let g = if e == SUCCESS { map_out(mapped, size, flags) } else { 0 };
        if e == SUCCESS && !mapped.is_null() && g == 0 {
            e = OUT_OF_HOST_MEMORY;
        }
        put(a(10), e as u32);
        event_out(w.gev, e, w.ev);
        m32_ok(cpu, g)
    }

    /// clEnqueueMapImage(queue, image, blocking, flags (two words), origin, region, row_pitch, slice_pitch, wait...,
    /// errcode_ret): the mapping is the region's rows and slices at the pitches the host answers.
    fn sp_clEnqueueMapImage(vm, cpu) {
        let a = |n| m32_arg(cpu, n);
        let Some(f) = cl().and_then(|c| c.clEnqueueMapImage) else {
            put(a(12), INVALID_COMMAND_QUEUE as u32);
            return m32_ok(cpu, 0);
        };
        let flags = m32_arg64(cpu, 3);
        let (o, r) = (Sizes::new(a(5), 3), Sizes::new(a(6), 3));
        let (mut row, mut slice, mut elem) = (0usize, 0usize, 0usize);
        let mut w = Wait::new(cpu, 9);
        let mut e = SUCCESS;
        let img = host(a(1));
        let slice_ptr = if a(8) != 0 { &raw mut slice } else { core::ptr::null_mut() };
        let (q, list, ev) = (host(a(0)), w.list.ptr(), w.ev());
        let mapped = f(q, img, CL_TRUE, flags, o.ptr(), r.ptr(), &mut row, slice_ptr, w.n, list, ev, &mut e);
        let mut g = 0;
        if e == SUCCESS {
            if let Some(get) = cl().and_then(|c| c.clGetImageInfo) {
                let null = core::ptr::null_mut();
                get(img, 4369 /* element size */, size_of::<usize>(), (&raw mut elem).cast(), null);
            }
            let [width, height, depth] = r.0.unwrap_or([0, 1, 1]);
            let size = depth.saturating_sub(1) * slice + height.saturating_sub(1) * row + width * elem;
            g = map_out(mapped, size, flags);
            if !mapped.is_null() && g == 0 {
                e = OUT_OF_HOST_MEMORY;
            }
            put(a(7), narrow(row));
            put(a(8), narrow(slice));
        }
        put(a(12), e as u32);
        event_out(w.gev, e, w.ev);
        m32_ok(cpu, g)
    }

    /// clEnqueueUnmapMemObject(queue, memobj, mapped_ptr, wait...): a shadow is copied back if the map was for writing.
    fn sp_clEnqueueUnmapMemObject(vm, cpu) {
        let f = need!(cpu, clEnqueueUnmapMemObject, INVALID_COMMAND_QUEUE);
        let a = |n| m32_arg(cpu, n);
        let guest = a(2);
        let shadow = {
            let mut shadows = lock(&SHADOWS);
            shadows.iter().position(|s| s.guest == guest).map(|i| shadows.swap_remove(i))
        };
        let mapped = shadow.as_ref().map_or_else(|| gp(guest), |s| s.host as P);
        if let Some(s) = &shadow
            && s.flags & (MAP_WRITE | MAP_WRITE_INVALIDATE) != 0
        {
            core::ptr::copy_nonoverlapping(m32_h(s.guest).cast::<u8>(), s.host as *mut u8, s.size);
        }
        let mut w = Wait::new(cpu, 3);
        let e = f(host(a(0)), host(a(1)), mapped, w.n, w.list.ptr(), w.ev());
        if let Some(s) = shadow {
            m32_free(s.guest);
        }
        w.done(cpu, e)
    }

    // ---- OpenGL sharing ----

    /// clCreateFromGLBuffer(context, flags (two words), bufobj, errcode_ret).
    fn sp_clCreateFromGLBuffer(vm, cpu) {
        let f = need!(cpu, clCreateFromGLBuffer, 0);
        let (ctx, flags, obj) = (host(m32_arg(cpu, 0)), m32_arg64(cpu, 1), m32_arg(cpu, 3));
        let m = created(m32_arg(cpu, 4), |e| f(ctx, flags, obj, e));
        m32_ok(cpu, remember(m, false))
    }

    /// clCreateFromGLRenderbuffer(context, flags (two words), renderbuffer, errcode_ret).
    fn sp_clCreateFromGLRenderbuffer(vm, cpu) {
        let f = need!(cpu, clCreateFromGLRenderbuffer, 0);
        let (ctx, flags, obj) = (host(m32_arg(cpu, 0)), m32_arg64(cpu, 1), m32_arg(cpu, 3));
        let m = created(m32_arg(cpu, 4), |e| f(ctx, flags, obj, e));
        m32_ok(cpu, remember(m, false))
    }

    /// clGetGLObjectInfo(memobj, gl_object_type, gl_object_name): two 4-byte outputs.
    fn sp_clGetGLObjectInfo(vm, cpu) {
        let f = need!(cpu, clGetGLObjectInfo, INVALID_MEM_OBJECT);
        m32_ok(cpu, f(host(m32_arg(cpu, 0)), gp(m32_arg(cpu, 1)), gp(m32_arg(cpu, 2))) as u32)
    }

    // ---- the rest ----

    /// `clGetExtensionFunctionAddress[ForPlatform]`: a host entry point is nothing the guest can call.
    fn sp_clGetExtensionFunctionAddress(vm, cpu) {
        m32_ok(cpu, 0)
    }
}

/// clCreateFromGLTexture[2D|3D](context, flags (two words), target, miplevel, texture, errcode_ret).
macro_rules! from_texture {
    ($($name:ident => $f:ident),*) => {
        m32_handlers! {$(
            fn $name(vm, cpu) {
                let f = need!(cpu, $f, 0);
                let a = |n| m32_arg(cpu, n);
                let flags = m32_arg64(cpu, 1);
                let m = created(a(6), |e| f(host(a(0)), flags, a(3), a(4) as i32, a(5), e));
                m32_ok(cpu, remember(m, false))
            }
        )*}
    };
}

from_texture! {
    sp_clCreateFromGLTexture => clCreateFromGLTexture,
    sp_clCreateFromGLTexture2D => clCreateFromGLTexture2D,
    sp_clCreateFromGLTexture3D => clCreateFromGLTexture3D
}

/// clLogMessagesTo*APPLE(errstr, private_info, cb, user_data), called directly.
macro_rules! logger {
    ($($name:ident => $f:ident),*) => {
        m32_handlers! {$(
            fn $name(vm, cpu) {
                if let Some(f) = cl().and_then(|c| c.$f) {
                    f(gp(m32_arg(cpu, 0)).cast_const().cast(), core::ptr::null(), 0, core::ptr::null_mut());
                }
                m32_ok(cpu, 0)
            }
        )*}
    };
}

logger! {
    sp_clLogMessagesToSystemLogAPPLE => clLogMessagesToSystemLogAPPLE,
    sp_clLogMessagesToStdoutAPPLE => clLogMessagesToStdoutAPPLE,
    sp_clLogMessagesToStderrAPPLE => clLogMessagesToStderrAPPLE
}

pub static M32_CL_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_clGetPlatformIDs" => sp_clGetPlatformIDs,
    c"_clGetPlatformInfo" => sp_clGetPlatformInfo,
    c"_clGetDeviceIDs" => sp_clGetDeviceIDs,
    c"_clGetDeviceInfo" => sp_clGetDeviceInfo,
    c"_clCreateSubDevices" => sp_clCreateSubDevices,
    c"_clRetainDevice" => sp_clRetainDevice,
    c"_clReleaseDevice" => sp_clReleaseDevice,
    c"_clCreateContext" => sp_clCreateContext,
    c"_clCreateContextFromType" => sp_clCreateContextFromType,
    c"_clRetainContext" => sp_clRetainContext,
    c"_clReleaseContext" => sp_clReleaseContext,
    c"_clGetContextInfo" => sp_clGetContextInfo,
    c"_clCreateCommandQueue" => sp_clCreateCommandQueue,
    c"_clRetainCommandQueue" => sp_clRetainCommandQueue,
    c"_clReleaseCommandQueue" => sp_clReleaseCommandQueue,
    c"_clGetCommandQueueInfo" => sp_clGetCommandQueueInfo,
    c"_clCreateBuffer" => sp_clCreateBuffer,
    c"_clCreateSubBuffer" => sp_clCreateSubBuffer,
    c"_clCreateImage" => sp_clCreateImage,
    c"_clCreateImage2D" => sp_clCreateImage2D,
    c"_clCreateImage3D" => sp_clCreateImage3D,
    c"_clRetainMemObject" => sp_clRetainMemObject,
    c"_clReleaseMemObject" => sp_clReleaseMemObject,
    c"_clGetSupportedImageFormats" => sp_clGetSupportedImageFormats,
    c"_clGetMemObjectInfo" => sp_clGetMemObjectInfo,
    c"_clGetImageInfo" => sp_clGetImageInfo,
    c"_clSetMemObjectDestructorCallback" => sp_clSetMemObjectDestructorCallback,
    c"_clCreateSampler" => sp_clCreateSampler,
    c"_clRetainSampler" => sp_clRetainSampler,
    c"_clReleaseSampler" => sp_clReleaseSampler,
    c"_clGetSamplerInfo" => sp_clGetSamplerInfo,
    c"_clCreateProgramWithSource" => sp_clCreateProgramWithSource,
    c"_clCreateProgramWithBinary" => sp_clCreateProgramWithBinary,
    c"_clCreateProgramWithBuiltInKernels" => sp_clCreateProgramWithBuiltInKernels,
    c"_clRetainProgram" => sp_clRetainProgram,
    c"_clReleaseProgram" => sp_clReleaseProgram,
    c"_clBuildProgram" => sp_clBuildProgram,
    c"_clCompileProgram" => sp_clCompileProgram,
    c"_clLinkProgram" => sp_clLinkProgram,
    c"_clUnloadCompiler" => sp_clUnloadCompiler,
    c"_clUnloadPlatformCompiler" => sp_clUnloadPlatformCompiler,
    c"_clGetProgramInfo" => sp_clGetProgramInfo,
    c"_clGetProgramBuildInfo" => sp_clGetProgramBuildInfo,
    c"_clCreateKernel" => sp_clCreateKernel,
    c"_clCreateKernelsInProgram" => sp_clCreateKernelsInProgram,
    c"_clRetainKernel" => sp_clRetainKernel,
    c"_clReleaseKernel" => sp_clReleaseKernel,
    c"_clSetKernelArg" => sp_clSetKernelArg,
    c"_clGetKernelInfo" => sp_clGetKernelInfo,
    c"_clGetKernelArgInfo" => sp_clGetKernelArgInfo,
    c"_clGetKernelWorkGroupInfo" => sp_clGetKernelWorkGroupInfo,
    c"_clWaitForEvents" => sp_clWaitForEvents,
    c"_clGetEventInfo" => sp_clGetEventInfo,
    c"_clCreateUserEvent" => sp_clCreateUserEvent,
    c"_clRetainEvent" => sp_clRetainEvent,
    c"_clReleaseEvent" => sp_clReleaseEvent,
    c"_clSetUserEventStatus" => sp_clSetUserEventStatus,
    c"_clSetEventCallback" => sp_clSetEventCallback,
    c"_clGetEventProfilingInfo" => sp_clGetEventProfilingInfo,
    c"_clFlush" => sp_clFlush,
    c"_clFinish" => sp_clFinish,
    c"_clEnqueueReadBuffer" => sp_clEnqueueReadBuffer,
    c"_clEnqueueReadBufferRect" => sp_clEnqueueReadBufferRect,
    c"_clEnqueueWriteBuffer" => sp_clEnqueueWriteBuffer,
    c"_clEnqueueWriteBufferRect" => sp_clEnqueueWriteBufferRect,
    c"_clEnqueueFillBuffer" => sp_clEnqueueFillBuffer,
    c"_clEnqueueCopyBuffer" => sp_clEnqueueCopyBuffer,
    c"_clEnqueueCopyBufferRect" => sp_clEnqueueCopyBufferRect,
    c"_clEnqueueReadImage" => sp_clEnqueueReadImage,
    c"_clEnqueueWriteImage" => sp_clEnqueueWriteImage,
    c"_clEnqueueFillImage" => sp_clEnqueueFillImage,
    c"_clEnqueueCopyImage" => sp_clEnqueueCopyImage,
    c"_clEnqueueCopyImageToBuffer" => sp_clEnqueueCopyImageToBuffer,
    c"_clEnqueueCopyBufferToImage" => sp_clEnqueueCopyBufferToImage,
    c"_clEnqueueMapBuffer" => sp_clEnqueueMapBuffer,
    c"_clEnqueueMapImage" => sp_clEnqueueMapImage,
    c"_clEnqueueUnmapMemObject" => sp_clEnqueueUnmapMemObject,
    c"_clEnqueueMigrateMemObjects" => sp_clEnqueueMigrateMemObjects,
    c"_clEnqueueNDRangeKernel" => sp_clEnqueueNDRangeKernel,
    c"_clEnqueueTask" => sp_clEnqueueTask,
    c"_clEnqueueNativeKernel" => sp_clEnqueueNativeKernel,
    c"_clEnqueueMarker" => sp_clEnqueueMarker,
    c"_clEnqueueWaitForEvents" => sp_clEnqueueWaitForEvents,
    c"_clEnqueueBarrier" => sp_clEnqueueBarrier,
    c"_clEnqueueMarkerWithWaitList" => sp_clEnqueueMarkerWithWaitList,
    c"_clEnqueueBarrierWithWaitList" => sp_clEnqueueBarrierWithWaitList,
    c"_clCreateFromGLBuffer" => sp_clCreateFromGLBuffer,
    c"_clCreateFromGLTexture" => sp_clCreateFromGLTexture,
    c"_clCreateFromGLTexture2D" => sp_clCreateFromGLTexture2D,
    c"_clCreateFromGLTexture3D" => sp_clCreateFromGLTexture3D,
    c"_clCreateFromGLRenderbuffer" => sp_clCreateFromGLRenderbuffer,
    c"_clGetGLObjectInfo" => sp_clGetGLObjectInfo,
    c"_clGetGLTextureInfo" => sp_clGetGLTextureInfo,
    c"_clEnqueueAcquireGLObjects" => sp_clEnqueueAcquireGLObjects,
    c"_clEnqueueReleaseGLObjects" => sp_clEnqueueReleaseGLObjects,
    c"_clLogMessagesToSystemLogAPPLE" => sp_clLogMessagesToSystemLogAPPLE,
    c"_clLogMessagesToStdoutAPPLE" => sp_clLogMessagesToStdoutAPPLE,
    c"_clLogMessagesToStderrAPPLE" => sp_clLogMessagesToStderrAPPLE,
    c"_clGetExtensionFunctionAddress" => sp_clGetExtensionFunctionAddress,
    c"_clGetExtensionFunctionAddressForPlatform" => sp_clGetExtensionFunctionAddress,
};
