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

use crate::cpu::Cpu;
use crate::diag;
use crate::m32::{M32SpecialEntry, m32_arg, m32_h, m32_ok, m32_rd, m32_wr};
use crate::m32_handle::{m32_handle, m32_host};
use crate::m32_mem::{m32_free, m32_malloc};
use crate::types::diag_write;
use crate::util::getenv;
use crate::vm::Vm;
use crate::{cached, env_set, m32_handlers, m32_table};
use core::ffi::{CStr, c_void};
use std::sync::{Mutex, MutexGuard, PoisonError};

const AT_LIB: &CStr = c"/System/Library/Frameworks/AudioToolbox.framework/Versions/A/AudioToolbox";

type P = *mut c_void;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// # Safety
///
/// `F` the function's pointer type.
unsafe fn func<F: Copy>(f: P) -> Option<F> {
    const { assert!(size_of::<F>() == size_of::<P>()) };
    // SAFETY: per the contract.
    (!f.is_null()).then(|| unsafe { core::mem::transmute_copy(&f) })
}

/// The AudioToolbox function.
fn at(sym: &CStr) -> P {
    // SAFETY: C strings.
    let mut f = unsafe { crate::bridge::bridge_host_symbol(AT_LIB.as_ptr(), sym.as_ptr()) };
    if f.is_null() {
        // the bridge not set up (test_m32): the framework itself
        // SAFETY: a fixed path and a C string.
        unsafe {
            let lib = cached!(
                usize,
                libc::dlopen(AT_LIB.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) as usize
            ) as P;
            if !lib.is_null() {
                f = libc::dlsym(lib, sym.as_ptr());
            }
        }
    }
    f
}

/// The Component Manager's function.
fn cm(sym: &CStr) -> P {
    // SAFETY: a C string.
    unsafe { libc::dlsym(libc::RTLD_DEFAULT, sym.as_ptr()) }
}

/// AudioBuffer, arm64.
#[repr(C)]
struct HostBuffer {
    channels: u32,
    size: u32,
    data: *mut u8,
}

/// AudioBufferList: buffers at offset 8.
#[repr(C)]
struct HostBufferList {
    n: u32,
    b: [HostBuffer; 0],
}

struct Render {
    vm: *mut Vm,
    proc: u32,
    refcon: u32,
    /// Mac OS X 10.1's callback: flags by value, one AudioBuffer.
    v1: bool,
    /// Guest: flags (4), time stamp (64), buffer list (4 + 12 n), the samples; and its capacity.
    scratch: u32,
    cap: u32,
}

#[repr(C)]
struct Timebase {
    numer: u32,
    denom: u32,
}

unsafe extern "C" {
    fn mach_timebase_info(info: *mut Timebase) -> i32;
}

unsafe extern "C" fn render_thunk(
    ctx: P,
    flags: *mut u32,
    ts: *const u8,
    bus: u32,
    frames: u32,
    io: *mut HostBufferList,
) -> i32 {
    // SAFETY: the Render made for this callback, and CoreAudio's arguments.
    unsafe {
        let r = &mut *ctx.cast::<Render>();
        let buffers = if io.is_null() {
            &mut []
        } else {
            let first = (&raw mut (*io).b).cast::<HostBuffer>();
            core::slice::from_raw_parts_mut(first, (*io).n as usize)
        };
        let n = buffers.len() as u32;
        let bytes: u32 = buffers.iter().map(|b| b.size).sum();
        let need = 4 + 64 + 4 + 12 * n + bytes;
        if need > r.cap {
            m32_free(r.scratch);
            r.scratch = m32_malloc(need);
            r.cap = if r.scratch != 0 { need } else { 0 };
            if r.scratch == 0 {
                return -108; // memFullErr
            }
        }
        let gf = r.scratch;
        let (gts, gl) = (gf + 4, gf + 4 + 64);
        let mut d = gl + 4 + 12 * n;
        m32_wr(gf, if flags.is_null() { 0 } else { *flags });
        core::ptr::write_bytes(m32_h(gts).cast::<u8>(), 0, 64);
        if !ts.is_null() {
            let (numer, denom) = cached!((u32, u32), {
                let mut tb = Timebase { numer: 0, denom: 0 };
                mach_timebase_info(&mut tb);
                (tb.numer, tb.denom)
            });
            core::ptr::copy_nonoverlapping(ts, m32_h(gts).cast::<u8>(), 64);
            let host = ts.add(8).cast::<u64>().read_unaligned();
            // m32's clocks are nanoseconds, timebase 1/1
            let host = (host as u128 * u128::from(numer) / u128::from(denom.max(1))) as u64;
            m32_h(gts).cast::<u8>().add(8).cast::<u64>().write_unaligned(host);
        }
        m32_wr(gl, n);
        for (i, b) in buffers.iter().enumerate() {
            let e = gl + 4 + 12 * i as u32;
            m32_wr(e, b.channels);
            m32_wr(e + 4, b.size);
            m32_wr(e + 8, d);
            if !b.data.is_null() {
                core::ptr::copy_nonoverlapping(b.data, m32_h(d).cast::<u8>(), b.size as usize);
            }
            d += b.size;
        }
        let mut args = [
            r.refcon,
            if flags.is_null() { 0 } else { gf },
            if ts.is_null() { 0 } else { gts },
            bus,
            frames,
            if io.is_null() { 0 } else { gl },
        ];
        if r.v1 {
            // (refcon, flags, time stamp, bus, AudioBuffer *): the list's first buffer, interleaved
            args[1] = if flags.is_null() { 0 } else { *flags };
            args[4] = if n != 0 { gl + 4 } else { 0 };
        }
        // OCERZ_M32LOG=render: each render callback the host makes, its frames and bytes
        if cached!(
            bool,
            getenv(c"OCERZ_M32LOG").is_some_and(|v| v.to_bytes().windows(6).any(|w| w == b"render"))
        ) {
            let v = if r.v1 { "v1" } else { "v2" };
            diag!(
                "ocerz: m32: render {v} {:#x}: {frames} frames, {bytes} bytes in {n} buffers\n",
                r.proc
            );
        }
        let nargs = if r.v1 { 5 } else { 6 };
        let none = core::ptr::null_mut();
        let status =
            crate::m32_callback::m32_call(r.vm, r.proc, args.as_ptr(), nargs, none, core::ptr::null_mut()) as i32;
        if !flags.is_null() {
            *flags = m32_rd(gf);
        }
        // OCERZ_M32_MUTE=1: the guest still renders (and keeps its time), the host plays silence
        let mute = env_set!(c"OCERZ_M32_MUTE");
        for (i, b) in buffers.iter_mut().enumerate() {
            let e = gl + 4 + 12 * i as u32;
            let size = m32_rd(e + 4).min(b.size);
            let data = m32_rd(e + 8);
            b.size = size;
            if !b.data.is_null() && mute {
                core::ptr::write_bytes(b.data, 0, size as usize);
            } else if !b.data.is_null() && data != 0 {
                // the guest may point mData at its own buffer
                core::ptr::copy(m32_host(data).cast::<u8>(), b.data, size as usize);
            }
        }
        status
    }
}

// AudioQueue output (Bink's and Miles' CoreAudio drivers, MW3's movies and sound).  An AudioQueueBuffer is a structure
// the guest writes through: i386 {capacity, mAudioData, mAudioDataByteSize, mUserData, mPacketDescriptionCapacity,
// mPacketDescriptions, mPacketDescriptionCount}, 28 bytes (clang -arch i386), where the host's pointers are 8 bytes
// (mAudioData at 8, mAudioDataByteSize at 16).  Each host buffer gets a guest twin in that layout with its samples in
// guest memory; enqueueing copies the samples to the host buffer, and the output callback hands the guest its twin.
// AudioStreamPacketDescription and AudioStreamBasicDescription are the same bytes to both sides.
// ponytail: a table of 512 buffers, searched linearly; AudioQueueNewInput and AudioQueueFreeBuffer are not covered
// (Bink and Miles free their buffers with the queue).

const AQB_CAP: u32 = 0;
const AQB_DATA: u32 = 4;
const AQB_SIZE: u32 = 8;
const AQB_SIZE32: u32 = 28;

struct QueueBuffer {
    queue: usize,
    host: usize,
    guest: u32,
}

static G_QBUFS: Mutex<Vec<QueueBuffer>> = Mutex::new(Vec::new());

struct QueueOut {
    proc: usize,
    user: u32,
}

unsafe extern "C" fn queue_out(ctx: P, queue: P, host: P) {
    let g = lock(&G_QBUFS)
        .iter()
        .find(|b| b.host == host as usize)
        .map_or(0, |b| b.guest);
    if g != 0 {
        // SAFETY: the QueueOut made for this queue, its callback a guest thunk.
        unsafe {
            let q = &*ctx.cast::<QueueOut>();
            let f: unsafe extern "C" fn(u32, u32, u32) = core::mem::transmute(q.proc);
            f(q.user, m32_handle(queue), g);
        }
    }
}

/// An OSStatus or OSErr result, sign-extended as the guest reads it.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn status(cpu: *mut Cpu, r: i32) -> i32 {
    // SAFETY: per the contract.
    unsafe { m32_ok(cpu, r as u32) }
}

fn handle_of(p: P) -> u32 {
    // SAFETY: an object of the host's, or null.
    unsafe { m32_handle(p) }
}

/// # Safety
///
/// `cpu` at the call.
unsafe fn h(cpu: *const Cpu, i: i32) -> P {
    // SAFETY: per the contract.
    unsafe { m32_host(m32_arg(cpu, i)) }
}

/// The host's pointer for guest argument `i`, null for 0.
///
/// # Safety
///
/// `cpu` at the call.
unsafe fn ptr(cpu: *const Cpu, i: i32) -> P {
    // SAFETY: per the contract.
    let g = unsafe { m32_arg(cpu, i) };
    if g != 0 { m32_h(g) } else { core::ptr::null_mut() }
}

// The Component Manager calls 32-bit programs find their audio units with (FindNextComponent for the default output, then
// OpenAComponent): on Apple silicon the Component Manager no longer lists audio units, which are AudioComponents, so
// SuperTuxKart's OpenAL found no output and played nothing ("Could not open the default sound device").  Its
// ComponentDescription is an AudioComponentDescription, word for word, and an AudioComponentInstance is the AudioUnit the
// AudioUnit calls take, so a description the AudioComponent registry answers is answered from it; anything else is the
// host's Component Manager.  The components and instances made this way are remembered, for the calls that take them.
// (Crossed, a Component was taken for a pointer to a one-word structure and copied.)

/// AudioComponents and AudioComponentInstances handed out.
static G_AC: Mutex<Vec<usize>> = Mutex::new(Vec::new());

fn ac_note(p: P) {
    let mut ac = lock(&G_AC);
    if !ac.contains(&(p as usize)) && ac.len() < 256 {
        ac.push(p as usize);
    }
}

fn ac_known(p: P) -> bool {
    !p.is_null() && lock(&G_AC).contains(&(p as usize))
}

/// A description in Mac OS X 10.1's terms, which SDL 1.2's CoreAudio driver still uses: type kAudioUnitComponentType
/// ('aunt'), the kind of unit as subtype ('out ' for an output), and the unit's ID as manufacturer ('def ', the default
/// output).  Today the kind is the type ('auou'), the ID the subtype and Apple the manufacturer.  Answered as it was, SDL
/// found no output and Neverball played silent ("Failed to start CoreAudio: FindNextComponent returned NULL").
///
/// # Safety
///
/// `desc` 0 or a guest ComponentDescription.
unsafe fn modern_desc(desc: u32) -> Option<[u32; 5]> {
    const fn four(s: &[u8; 4]) -> u32 {
        u32::from_be_bytes(*s)
    }
    const KINDS: [(u32, u32); 6] = [
        (four(b"out "), four(b"auou")),
        (four(b"muse"), four(b"aumu")),
        (four(b"mufx"), four(b"aumf")),
        (four(b"fmtc"), four(b"aufc")),
        (four(b"efct"), four(b"aufx")),
        (four(b"mixr"), four(b"aumx")),
    ];
    if desc == 0 {
        return None;
    }
    let mut out: [u32; 5] = core::array::from_fn(|i| m32_rd(desc + 4 * i as u32));
    if out[0] == four(b"aunt") {
        if let Some(&(_, kind)) = KINDS.iter().find(|k| k.0 == out[1]) {
            (out[0], out[1], out[2]) = (kind, out[2], four(b"appl"));
        }
    }
    Some(out)
}

fn desc_ptr(d: &Option<[u32; 5]>) -> *const u32 {
    d.as_ref().map_or(core::ptr::null(), |d| d.as_ptr())
}

/// # Safety
///
/// `c` a component.
unsafe fn open_component(c: P) -> (P, i32) {
    type New = unsafe extern "C" fn(P, *mut P) -> i32;
    // SAFETY: the registry's and the Component Manager's functions.
    unsafe {
        let mut inst = core::ptr::null_mut();
        let known = ac_known(c);
        let err = match (
            func::<New>(at(c"AudioComponentInstanceNew")),
            func::<New>(cm(c"OpenAComponent")),
        ) {
            (Some(new), _) if known => new(c, &mut inst),
            (_, Some(open)) if !c.is_null() => open(c, &mut inst),
            _ => -50,
        };
        if err != 0 {
            inst = core::ptr::null_mut();
        } else if known {
            ac_note(inst);
        }
        (inst, err)
    }
}

m32_handlers! {
    // AudioUnitSetProperty(unit, id, scope, element, data, size)
    fn sp_audio_unit_set_property(vm, cpu) {
        type Set = unsafe extern "C" fn(P, u32, u32, u32, *const c_void, u32) -> i32;
        let Some(f) = func::<Set>(at(c"AudioUnitSetProperty")) else { return status(cpu, -4) }; // unimpErr
        let unit = h(cpu, 0);
        let (id, scope, element) = (m32_arg(cpu, 1), m32_arg(cpu, 2), m32_arg(cpu, 3));
        let (data, size) = (m32_arg(cpu, 4), m32_arg(cpu, 5));
        // OCERZ_M32_NO_AUDIOCB=1: the struct goes through as before (the host rejects it)
        let off = env_set!(c"OCERZ_M32_NO_AUDIOCB");
        // kAudioUnitProperty_SetInputCallback (7) is Mac OS X 10.1's render callback, which audio units no longer take
        // (kAudioUnitErr_InvalidProperty): SDL 1.2's CoreAudio driver sets it, and Neverball played silent.  It becomes
        // kAudioUnitProperty_SetRenderCallback, whose thunk calls the guest the old way.
        let v1 = id == 7;
        if (id == 23 || id == 2005 || v1) && data != 0 && size == 8 && !off {
            // SetRenderCallback, SetInputCallback
            #[repr(C)]
            struct Host {
                proc: *const c_void,
                refcon: *const c_void,
            }
            let mut host = Host { proc: core::ptr::null(), refcon: core::ptr::null() };
            if m32_rd(data) != 0 {
                let r = Box::into_raw(Box::new(Render {
                    vm,
                    proc: m32_rd(data),
                    refcon: m32_rd(data + 4),
                    v1,
                    scratch: 0,
                    cap: 0,
                }));
                host.proc = render_thunk as *const c_void;
                host.refcon = r.cast_const().cast();
            }
            let host_size = size_of::<Host>() as u32;
            let r = f(unit, if v1 { 23 } else { id }, scope, element, (&raw const host).cast(), host_size);
            return status(cpu, r);
        }
        let r = f(unit, id, scope, element, m32_host(data), size);
        status(cpu, r)
    }

    // AudioQueueNewOutput(format, callback, userData, runLoop, runLoopMode, flags, outQueue*)
    fn sp_audio_queue_new_output(_vm, cpu) {
        type New = unsafe extern "C" fn(P, *const c_void, P, P, P, u32, *mut P) -> i32;
        let (fmt, cb, out) = (m32_arg(cpu, 0), m32_arg(cpu, 1), m32_arg(cpu, 6));
        let f = func::<New>(at(c"AudioQueueNewOutput")).filter(|_| cb != 0 && fmt != 0 && out != 0);
        let Some(f) = f else { return status(cpu, -50) }; // kAudio_ParamError
        let proc = crate::m32_callback::m32_callback(cb, c"v(uuu)".as_ptr(), c"v(uuu)".as_ptr()) as usize;
        let q = Box::into_raw(Box::new(QueueOut { proc, user: m32_arg(cpu, 2) }));
        let mut queue = core::ptr::null_mut();
        let (run_loop, mode) = (h(cpu, 3), h(cpu, 4));
        let flags = m32_arg(cpu, 5);
        let r = f(m32_h(fmt), queue_out as *const c_void, q.cast(), run_loop, mode, flags, &mut queue);
        m32_wr(out, if r != 0 { 0 } else { handle_of(queue) });
        status(cpu, r)
    }
    // AudioQueueAllocateBuffer(queue, capacity, outBuffer*)
    fn sp_audio_queue_allocate_buffer(_vm, cpu) {
        type Alloc = unsafe extern "C" fn(P, u32, *mut P) -> i32;
        let queue = h(cpu, 0);
        let mut host = core::ptr::null_mut();
        let (cap, out) = (m32_arg(cpu, 1), m32_arg(cpu, 2));
        let mut r = func::<Alloc>(at(c"AudioQueueAllocateBuffer")).map_or(-4, |f| f(queue, cap, &mut host));
        let mut g = if r != 0 { 0 } else { m32_malloc(AQB_SIZE32 + cap) };
        if r == 0 && g == 0 {
            r = -108; // memFullErr
        }
        if g != 0 {
            let mut bufs = lock(&G_QBUFS);
            if bufs.len() < 512 {
                bufs.push(QueueBuffer { queue: queue as usize, host: host as usize, guest: g });
            } else {
                drop(bufs);
                m32_free(g);
                g = 0;
                r = -108;
            }
        }
        if g != 0 {
            core::ptr::write_bytes(m32_h(g).cast::<u8>(), 0, AQB_SIZE32 as usize);
            m32_wr(g + AQB_CAP, cap);
            m32_wr(g + AQB_DATA, g + AQB_SIZE32);
        }
        if out != 0 {
            m32_wr(out, g);
        }
        status(cpu, r)
    }
    // AudioQueueEnqueueBuffer(queue, buffer, numPacketDescs, packetDescs)
    fn sp_audio_queue_enqueue_buffer(_vm, cpu) {
        type Enqueue = unsafe extern "C" fn(P, P, u32, P) -> i32;
        let g = m32_arg(cpu, 1);
        let host = lock(&G_QBUFS).iter().find(|b| b.guest == g).map_or(0, |b| b.host) as *mut u8;
        let f = func::<Enqueue>(at(c"AudioQueueEnqueueBuffer")).filter(|_| !host.is_null());
        let Some(f) = f else { return status(cpu, -66687) }; // kAudioQueueErr_InvalidBuffer
        let size = m32_rd(g + AQB_SIZE).min(m32_rd(g + AQB_CAP));
        let data = host.add(8).cast::<*mut u8>().read(); // the host's mAudioData
        core::ptr::copy(m32_h(m32_rd(g + AQB_DATA)).cast::<u8>(), data, size as usize);
        host.add(16).cast::<u32>().write(size); // the host's mAudioDataByteSize
        let r = f(h(cpu, 0), host.cast(), m32_arg(cpu, 2), ptr(cpu, 3));
        status(cpu, r)
    }
    // AudioQueueDispose(queue, immediate): its buffers go with it
    fn sp_audio_queue_dispose(_vm, cpu) {
        type Dispose = unsafe extern "C" fn(P, u8) -> i32;
        let queue = h(cpu, 0);
        let r = func::<Dispose>(at(c"AudioQueueDispose")).map_or(-4, |f| f(queue, m32_arg(cpu, 1) as u8));
        lock(&G_QBUFS).retain(|b| {
            if b.queue == queue as usize {
                m32_free(b.guest);
            }
            b.queue != queue as usize
        });
        status(cpu, r)
    }

    // The classic Sound Manager is gone on arm64.  Unresolved, SndNewChannel answered 0 (noErr) without a channel, and
    // Bink (Batman's movies) then waited on callbacks that never came: about half of the launches hung at the intro or
    // skipped to a blank screen.  No channel and an honest error: Bink plays its movies without sound.
    // ponytail: no Sound Manager; movie sound would need SndDoCommand's bufferCmd/callBackCmd on an AudioQueue.
    fn sp_snd_new_channel(_vm, cpu) {
        // (SndChannelPtr *chan, short, long, SndCallBackUPP)
        if m32_arg(cpu, 0) != 0 {
            m32_wr(m32_arg(cpu, 0), 0);
        }
        m32_ok(cpu, u32::from(-201i16 as u16)) // notEnoughHardwareErr
    }
    fn sp_snd_bad_channel(_vm, cpu) {
        m32_ok(cpu, u32::from(-205i16 as u16)) // badChannel
    }

    // QuickTime is gone from macOS too.  Unresolved, its calls answered 0 (noErr) without doing anything, and Left 4
    // Dead 2's valve_avi used the Movie NewMovieFromFile never wrote.  The Source engine needs EnterMovies to succeed
    // (its IQuickTime system is required), so QuickTime starts, and no movie opens: unimpErr, with a null reference or
    // Movie.  The game shows no video materials.  ponytail: no QuickTime playback.
    fn sp_enter_movies(_vm, cpu) {
        m32_ok(cpu, 0)
    }
    fn sp_get_movies_error(_vm, cpu) {
        status(cpu, -4) // unimpErr, an OSErr in AX
    }
    fn sp_open_movie_file(_vm, cpu) {
        // (const FSSpec *, short *resRefNum, SInt8)
        if m32_arg(cpu, 1) != 0 {
            m32_h(m32_arg(cpu, 1)).cast::<i16>().write_unaligned(0);
        }
        status(cpu, -4)
    }
    fn sp_new_movie_from_file(_vm, cpu) {
        // (Movie *, short, short *, StringPtr, short, Boolean *)
        if m32_arg(cpu, 0) != 0 {
            m32_wr(m32_arg(cpu, 0), 0);
        }
        status(cpu, -4)
    }

    // FindNextComponent(Component prev, ComponentDescription *looking)
    fn sp_find_next_component(_vm, cpu) {
        type Find = unsafe extern "C" fn(P, *const u32) -> P;
        let find_ac = func::<Find>(at(c"AudioComponentFindNext"));
        let find = func::<Find>(cm(c"FindNextComponent"));
        let prev = h(cpu, 0);
        let desc = modern_desc(m32_arg(cpu, 1));
        let mut c = core::ptr::null_mut();
        if let Some(f) = find_ac.filter(|_| prev.is_null() || ac_known(prev)) {
            c = f(prev, desc_ptr(&desc));
        }
        if !c.is_null() {
            ac_note(c);
        } else if let Some(f) = find.filter(|_| prev.is_null() || !ac_known(prev)) {
            c = f(prev, desc_ptr(&desc));
        }
        m32_ok(cpu, handle_of(c))
    }
    // CountComponents(ComponentDescription *looking)
    fn sp_count_components(_vm, cpu) {
        let count_ac = func::<unsafe extern "C" fn(*const u32) -> u32>(at(c"AudioComponentCount"));
        let count = func::<unsafe extern "C" fn(*const u32) -> i64>(cm(c"CountComponents"));
        let desc = modern_desc(m32_arg(cpu, 0));
        let n = count_ac.map_or(0, |f| f(desc_ptr(&desc)));
        let n = if n != 0 { n } else { count.map_or(0, |f| f(desc_ptr(&desc)) as u32) };
        m32_ok(cpu, n)
    }
    // OpenComponent(Component) -> ComponentInstance
    fn sp_open_component(_vm, cpu) {
        let (inst, _) = open_component(h(cpu, 0));
        m32_ok(cpu, handle_of(inst))
    }
    // OpenAComponent(Component, ComponentInstance *) -> OSErr
    fn sp_open_a_component(_vm, cpu) {
        let (inst, err) = open_component(h(cpu, 0));
        if m32_arg(cpu, 1) != 0 {
            m32_wr(m32_arg(cpu, 1), handle_of(inst));
        }
        status(cpu, i32::from(err as i16))
    }
    // CloseComponent(ComponentInstance) -> OSErr
    fn sp_close_component(_vm, cpu) {
        let dispose_ac = func::<unsafe extern "C" fn(P) -> i32>(at(c"AudioComponentInstanceDispose"));
        let close = func::<unsafe extern "C" fn(P) -> i16>(cm(c"CloseComponent"));
        let inst = h(cpu, 0);
        let r = match (dispose_ac, close) {
            (Some(d), _) if ac_known(inst) => d(inst),
            (_, Some(c)) if !inst.is_null() => c(inst).into(),
            _ => -50,
        };
        status(cpu, i32::from(r as i16))
    }
    // CallComponentVersion(ComponentInstance) -> long
    fn sp_call_component_version(_vm, cpu) {
        let component_of = func::<unsafe extern "C" fn(P) -> P>(at(c"AudioComponentInstanceGetComponent"));
        let version_ac = func::<unsafe extern "C" fn(P, *mut u32) -> i32>(at(c"AudioComponentGetVersion"));
        let version = func::<unsafe extern "C" fn(P) -> i64>(cm(c"CallComponentVersion"));
        let inst = h(cpu, 0);
        let mut v = 0;
        match (component_of, version_ac, version) {
            (Some(of), Some(ver), _) if ac_known(inst) => {
                ver(of(inst), &mut v);
            }
            (_, _, Some(f)) if !inst.is_null() => v = f(inst) as u32,
            _ => {}
        }
        m32_ok(cpu, v)
    }
    // GetComponentInfo(Component, ComponentDescription *, Handle name, Handle info, Handle icon): an audio unit's
    // description; its name, info and icon handles are left as they are, and another component is invalidComponentID
    fn sp_get_component_info(_vm, cpu) {
        let describe = func::<unsafe extern "C" fn(P, P) -> i32>(at(c"AudioComponentGetDescription"));
        let c = h(cpu, 0);
        if !ac_known(c) {
            return status(cpu, -3000);
        }
        let r = match describe.filter(|_| m32_arg(cpu, 1) != 0) {
            Some(f) => f(c, ptr(cpu, 1)),
            None => -50,
        };
        status(cpu, i32::from(r as i16))
    }
}

/// C `const M32SpecialEntry[] m32_audio_specials`.
pub static M32_AUDIO_SPECIALS: &[M32SpecialEntry] = m32_table! {
    c"_FindNextComponent" => sp_find_next_component, c"_CountComponents" => sp_count_components,
    c"_OpenComponent" => sp_open_component, c"_OpenAComponent" => sp_open_a_component,
    c"_CloseComponent" => sp_close_component, c"_CallComponentVersion" => sp_call_component_version,
    c"_GetComponentInfo" => sp_get_component_info,
    c"_AudioUnitSetProperty" => sp_audio_unit_set_property,
    c"_AudioQueueNewOutput" => sp_audio_queue_new_output,
    c"_AudioQueueAllocateBuffer" => sp_audio_queue_allocate_buffer,
    c"_AudioQueueEnqueueBuffer" => sp_audio_queue_enqueue_buffer, c"_AudioQueueDispose" => sp_audio_queue_dispose,
    c"_SndNewChannel" => sp_snd_new_channel,
    c"_EnterMovies" => sp_enter_movies, c"_GetMoviesError" => sp_get_movies_error,
    c"_OpenMovieFile" => sp_open_movie_file,
    c"_NewMovieFromFile" => sp_new_movie_from_file,
    c"_SndDoCommand" => sp_snd_bad_channel, c"_SndDoImmediate" => sp_snd_bad_channel,
    c"_SndChannelStatus" => sp_snd_bad_channel, c"_SndDisposeChannel" => sp_snd_bad_channel,
};
