//! CoreAudio render callbacks for i386 guests (include/ocerz/m32.h).
//!
//! AudioUnitSetProperty's render and input callbacks (kAudioUnitProperty_SetRenderCallback,
//! kAudioOutputUnitProperty_SetInputCallback) are an AURenderCallbackStruct, two 4-byte words in i386 code: the host
//! rejected it (kAudioUnitErr_InvalidPropertyValue), so FMOD Ex never started its CoreAudio output and Batman ran
//! without sound or the time its sounds take (scripted scenes wait for lines to finish).  The host now gets a thunk.
//! On CoreAudio's I/O thread it hands the guest proc guest copies of the flags, the time stamp (host time in the
//! nanoseconds m32 presents) and the buffer list, with the samples in guest memory, then copies them back.
//!
//! ponytail: one scratch block per callback, grown on the I/O thread when a larger buffer list arrives; contexts are
//! never freed (an app sets a handful).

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

/// C `AT_LIB` (src/m32_audio.c:25).
const AT_LIB: &core::ffi::CStr = c"/System/Library/Frameworks/AudioToolbox.framework/Versions/A/AudioToolbox";

// TODO(port): C function-like macro `RET` at src/m32_audio.c:26

/// C `HostBuffer` (m32_audio.c:28).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostBuffer {
    pub channels: u32,
    pub size: u32,
    pub data: *mut c_void,
}

const _: () = {
    assert!(core::mem::offset_of!(HostBuffer, channels) == 0);
    assert!(core::mem::offset_of!(HostBuffer, size) == 4);
    assert!(core::mem::offset_of!(HostBuffer, data) == 8);
    assert!(core::mem::size_of::<HostBuffer>() == 16);
    assert!(core::mem::align_of::<HostBuffer>() == 8);
};

impl Default for HostBuffer {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `HostBufferList` (m32_audio.c:29).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct HostBufferList {
    pub n: u32,
    pub b: [HostBuffer; 0],
}

const _: () = {
    assert!(core::mem::offset_of!(HostBufferList, n) == 0);
    assert!(core::mem::offset_of!(HostBufferList, b) == 8);
    assert!(core::mem::size_of::<HostBufferList>() == 8);
    assert!(core::mem::align_of::<HostBufferList>() == 8);
};

impl Default for HostBufferList {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `Render` (m32_audio.c:31).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Render {
    pub vm: *mut Vm,
    pub proc: u32,
    pub refcon: u32,
    pub v1: i32,
    pub scratch: u32,
    pub cap: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(Render, vm) == 0);
    assert!(core::mem::offset_of!(Render, proc) == 8);
    assert!(core::mem::offset_of!(Render, refcon) == 12);
    assert!(core::mem::offset_of!(Render, v1) == 16);
    assert!(core::mem::offset_of!(Render, scratch) == 20);
    assert!(core::mem::offset_of!(Render, cap) == 24);
    assert!(core::mem::size_of::<Render>() == 32);
    assert!(core::mem::align_of::<Render>() == 8);
};

impl Default for Render {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `render_thunk` (src/m32_audio.c:38).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn render_thunk(
    ctx: *mut c_void,
    flags: *mut u32,
    ts: *const u8,
    bus: u32,
    frames: u32,
    io: *mut HostBufferList,
) -> i32 {
    todo!("port render_thunk")
}

/// Port of C `sp_AudioUnitSetProperty` (src/m32_audio.c:109).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_audio_unit_set_property(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_AudioUnitSetProperty")
}

/// C `AQB_CAP` (src/m32_audio.c).
const AQB_CAP: i64 = 0;

/// C `AQB_DATA` (src/m32_audio.c).
const AQB_DATA: i64 = 4;

/// C `AQB_SIZE` (src/m32_audio.c).
const AQB_SIZE: i64 = 8;

/// C `AQB_SIZE32` (src/m32_audio.c).
const AQB_SIZE32: i64 = 28;

/// C `QueueBuffer` (m32_audio.c:154).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct QueueBuffer {
    pub queue: *mut c_void,
    pub host: *mut c_void,
    pub guest: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(QueueBuffer, queue) == 0);
    assert!(core::mem::offset_of!(QueueBuffer, host) == 8);
    assert!(core::mem::offset_of!(QueueBuffer, guest) == 16);
    assert!(core::mem::size_of::<QueueBuffer>() == 24);
    assert!(core::mem::align_of::<QueueBuffer>() == 8);
};

impl Default for QueueBuffer {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// C `static QueueBuffer[512] g_qbufs` (src/m32_audio.c:155).
static G_QBUFS: crate::util::RacyCell<[QueueBuffer; 512]> =
    // SAFETY: all-zero bytes are a valid `[QueueBuffer; 512]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

// TODO(port): initializer at src/m32_audio.c:156
/// C `static pthread_mutex_t g_qlock` (src/m32_audio.c:156).
static G_QLOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `QueueOut` (m32_audio.c:157).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct QueueOut {
    pub proc: *mut c_void,
    pub user: u32,
}

const _: () = {
    assert!(core::mem::offset_of!(QueueOut, proc) == 0);
    assert!(core::mem::offset_of!(QueueOut, user) == 8);
    assert!(core::mem::size_of::<QueueOut>() == 16);
    assert!(core::mem::align_of::<QueueOut>() == 8);
};

impl Default for QueueOut {
    fn default() -> Self {
        // SAFETY: every field is an integer, raw pointer, `Option` of a function pointer, atomic
        // or array/record of those, for which all-zero bytes are a valid value.
        unsafe { core::mem::zeroed() }
    }
}

/// Port of C `at` (src/m32_audio.c:159).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn at(sym: *const c_char) -> *mut c_void {
    todo!("port at")
}

/// Port of C `queue_guest` (src/m32_audio.c:170).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn queue_guest(host: *mut c_void) -> u32 {
    todo!("port queue_guest")
}

/// Port of C `queue_host` (src/m32_audio.c:180).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn queue_host(guest: u32) -> *mut c_void {
    todo!("port queue_host")
}

/// Port of C `queue_out` (src/m32_audio.c:190).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn queue_out(ctx: *mut c_void, queue: *mut c_void, host: *mut c_void) {
    todo!("port queue_out")
}

/// Port of C `sp_AudioQueueNewOutput` (src/m32_audio.c:198).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_audio_queue_new_output(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_AudioQueueNewOutput")
}

/// Port of C `sp_AudioQueueAllocateBuffer` (src/m32_audio.c:214).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_audio_queue_allocate_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_AudioQueueAllocateBuffer")
}

/// Port of C `sp_AudioQueueEnqueueBuffer` (src/m32_audio.c:245).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_audio_queue_enqueue_buffer(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_AudioQueueEnqueueBuffer")
}

/// Port of C `sp_AudioQueueDispose` (src/m32_audio.c:262).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_audio_queue_dispose(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_AudioQueueDispose")
}

/// Port of C `sp_SndNewChannel` (src/m32_audio.c:281).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_snd_new_channel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SndNewChannel")
}

/// Port of C `sp_SndBadChannel` (src/m32_audio.c:288).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_snd_bad_channel(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_SndBadChannel")
}

// TODO(port): C macro QT_UNIMP = ( ( uint32_t ) ( int32_t ) - 4 ) (src/m32_audio.c:298)

/// Port of C `sp_EnterMovies` (src/m32_audio.c:299).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_enter_movies(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_EnterMovies")
}

/// Port of C `sp_GetMoviesError` (src/m32_audio.c:300).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_movies_error(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetMoviesError")
}

/// Port of C `sp_OpenMovieFile` (src/m32_audio.c:301).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_open_movie_file(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_OpenMovieFile")
}

/// Port of C `sp_NewMovieFromFile` (src/m32_audio.c:308).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_new_movie_from_file(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_NewMovieFromFile")
}

/// C `static void *[256] g_ac` (src/m32_audio.c:323).
static G_AC: crate::util::RacyCell<[*mut c_void; 256]> =
    // SAFETY: all-zero bytes are a valid `[*mut c_void; 256]`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// C `static int g_nac` (src/m32_audio.c:324).
static G_NAC: AtomicI32 = AtomicI32::new(0);

// TODO(port): initializer at src/m32_audio.c:325
/// C `static pthread_mutex_t g_aclock` (src/m32_audio.c:325).
static G_ACLOCK: crate::util::RacyCell<libc::pthread_mutex_t> =
    // SAFETY: all-zero bytes are a valid `libc::pthread_mutex_t`, as for the C static.
    crate::util::RacyCell::new(unsafe { core::mem::zeroed() });

/// Port of C `ac_note` (src/m32_audio.c:326).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ac_note(p: *mut c_void) {
    todo!("port ac_note")
}

/// Port of C `ac_known` (src/m32_audio.c:336).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn ac_known(p: *mut c_void) -> i32 {
    todo!("port ac_known")
}

/// Port of C `cm` (src/m32_audio.c:345).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn cm(sym: *const c_char) -> *mut c_void {
    todo!("port cm")
}

/// Port of C `modern_desc` (src/m32_audio.c:351).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn modern_desc(desc: *const c_void, out: [u32; 5]) -> *const c_void {
    todo!("port modern_desc")
}

/// Port of C `sp_FindNextComponent` (src/m32_audio.c:371).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_find_next_component(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_FindNextComponent")
}

/// Port of C `sp_CountComponents` (src/m32_audio.c:386).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_count_components(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CountComponents")
}

/// Port of C `open_component` (src/m32_audio.c:396).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn open_component(c: *mut c_void, err: *mut i32) -> *mut c_void {
    todo!("port open_component")
}

/// Port of C `sp_OpenComponent` (src/m32_audio.c:413).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_open_component(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_OpenComponent")
}

/// Port of C `sp_OpenAComponent` (src/m32_audio.c:420).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_open_acomponent(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_OpenAComponent")
}

/// Port of C `sp_CloseComponent` (src/m32_audio.c:430).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_close_component(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CloseComponent")
}

/// Port of C `sp_CallComponentVersion` (src/m32_audio.c:440).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_call_component_version(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_CallComponentVersion")
}

/// Port of C `sp_GetComponentInfo` (src/m32_audio.c:456).
///
/// # Safety
///
/// Pointer arguments follow the C function's contract.
unsafe fn sp_get_component_info(vm: *mut Vm, cpu: *mut Cpu) -> i32 {
    todo!("port sp_GetComponentInfo")
}

/// C `const M32SpecialEntry[22] m32_audio_specials`.
pub static M32_AUDIO_SPECIALS: &[crate::m32::M32SpecialEntry] = &[]; // TODO(port): table
