//! Objective-C: calls into the host's runtime, and m32's crossings to AppKit and Foundation.

use std::ffi::{CStr, c_char, c_void};

use ocerz::m32_handle::{m32_handle, m32_handle_twin_lookup, m32_host, m32_is_handle};
use ocerz::m32_image::M32Sect;
use ocerz::m32_objc::*;

use crate::system::{close, image, temp_file, unlink, write_fd};
use crate::*;

type Id = *mut c_void;
type Send0 = unsafe extern "C" fn(Id, Id) -> Id;
type Send1 = unsafe extern "C" fn(Id, Id, *const c_void) -> Id;
type SendAt = unsafe extern "C" fn(Id, Id, usize) -> Id;

#[link(name = "objc")]
unsafe extern "C" {
    fn objc_msgSend();
    fn objc_getClass(name: *const c_char) -> *mut c_void;
    fn sel_registerName(name: *const c_char) -> *mut c_void;
    fn objc_autoreleasePoolPush() -> *mut c_void;
    fn objc_autoreleasePoolPop(pool: *mut c_void);
    fn objc_getProtocol(name: *const c_char) -> *mut c_void;
    fn protocol_conformsToProtocol(p: *mut c_void, other: *mut c_void) -> bool;
    fn class_conformsToProtocol(cls: *mut c_void, p: *mut c_void) -> bool;
    fn class_getSuperclass(cls: *mut c_void) -> *mut c_void;
}

pub fn class(name: &CStr) -> *mut c_void {
    unsafe { objc_getClass(name.as_ptr()) }
}

pub fn sel(name: &CStr) -> *mut c_void {
    unsafe { sel_registerName(name.as_ptr()) }
}

/// `objc_msgSend` as the function type `T`.
pub fn msg<T: Copy>() -> T {
    let f = objc_msgSend as unsafe extern "C" fn() as *const ();
    assert_eq!(size_of::<T>(), size_of_val(&f));
    unsafe { core::mem::transmute_copy(&f) }
}

fn send(o: Id, name: &CStr) -> Id {
    unsafe { msg::<Send0>()(o, sel(name)) }
}

fn send1(o: Id, name: &CStr, a: *const c_void) -> Id {
    unsafe { msg::<Send1>()(o, sel(name), a) }
}

/// An autoreleased NSString.
fn nsstring(s: &CStr) -> Id {
    send1(class(c"NSString"), c"stringWithUTF8String:", s.as_ptr().cast())
}

fn guest(o: Id) -> u32 {
    unsafe { m32_objc_to_guest(o) }
}

fn guest_sel(name: &CStr) -> u32 {
    unsafe { m32_sel_guest(sel(name)) }
}

/// The guest's objc_msgSend: receiver, selector, argument words.
fn guest_send(o: u32, name: &CStr, args: &[u32]) -> u32 {
    let mut a = vec![o, guest_sel(name)];
    a.extend_from_slice(args);
    call(c"_objc_msgSend", &a)
}

fn c_name<const N: usize>(s: &str) -> [c_char; N] {
    let mut out = [0; N];
    for (d, b) in out[..N - 1].iter_mut().zip(s.bytes()) {
        *d = b as c_char;
    }
    out
}

fn section(seg: &str, name: &str, addr: u32, size: u32) -> M32Sect {
    M32Sect {
        seg: c_name(seg),
        name: c_name(name),
        addr,
        size,
        offset: 0,
        flags: 0,
        reserved1: 0,
        reserved2: 0,
    }
}

/// NSCreateMapTable with Foundation's own callbacks, as a guest that copied NSNonOwnedPointerMapKeyCallBacks has
/// them: handles of host functions.
pub fn test_map_table() {
    if dlopen(FOUNDATION, libc::RTLD_LAZY | libc::RTLD_GLOBAL).is_null() {
        return;
    }
    let d = libc::RTLD_DEFAULT;
    type Insert = unsafe extern "C" fn(Id, *const c_void, *const c_void);
    type Get = unsafe extern "C" fn(Id, *const c_void) -> *mut c_void;
    let (Some(keys), Some(values), Some(insert), Some(lookup)) = (
        sym::<*const [*mut c_void; 5]>(d, c"NSNonOwnedPointerMapKeyCallBacks"),
        sym::<*const [*mut c_void; 3]>(d, c"NSNonOwnedPointerMapValueCallBacks"),
        sym::<Insert>(d, c"NSMapInsert"),
        sym::<Get>(d, c"NSMapGet"),
    ) else {
        return;
    };
    let word = |p: *mut c_void| if p.is_null() { 0 } else { unsafe { m32_handle(p) } };
    let mut a = Vec::with_capacity(10);
    a.extend(unsafe { *keys }.map(word));
    a.push(0);
    a.extend(unsafe { *values }.map(word));
    a.push(4);
    let t = call(c"_NSCreateMapTable", &a);
    check("NSCreateMapTable with callbacks by value", t != 0);
    if t == 0 {
        return;
    }
    let (key, value) = (m32_h(DATA + 0x1300), m32_h(DATA + 0x1304));
    check("... makes a table that keeps what goes in", unsafe {
        insert(m32_host(t), key, value);
        lookup(m32_host(t), key) == value
    });
}

/// AudioToolbox's AudioBuffer.
#[repr(C)]
struct AudioBuffer {
    channels: u32,
    size: u32,
    data: *mut c_void,
}

/// AudioToolbox's AudioBufferList of one buffer, which starts at 8.
#[repr(C)]
struct BufferList {
    n: u32,
    buffers: [AudioBuffer; 1],
}

/// AudioToolbox's AudioTimeStamp.
#[repr(C)]
#[derive(Default)]
struct TimeStamp {
    sample_time: f64,
    host_time: u64,
    rate: f64,
    word: u64,
    smpte: [u32; 6],
    flags: u32,
    reserved: u32,
}

/// What SDL 1.2's Quartz code needs (AssaultCube): no KCHR from the Script Manager, the CPS process calls, and
/// NSBitmapImageRep planes in guest memory.
pub fn test_sdl_shims() {
    check(
        "GetScriptManagerVariable(smKCHRCache) is no KCHR",
        call(c"_GetScriptManagerVariable", &[38]) == 0,
    );
    fill(DATA + 0x2200, 0, 8);
    check(
        "CPSGetCurrentProcess",
        call(c"_CPSGetCurrentProcess", &[DATA + 0x2200]) == 0
            && (m32_rd(DATA + 0x2200) != 0 || m32_rd(DATA + 0x2204) != 0),
    );
    if dlopen(APPKIT, libc::RTLD_LAZY | libc::RTLD_GLOBAL).is_null() {
        return;
    }
    let rep = send(class(c"NSBitmapImageRep"), c"alloc");
    let space = nsstring(c"NSDeviceWhiteColorSpace");
    // SDL's cursor: 16 x 16, one bit per sample, white and alpha planes, no planes given
    let r = guest_send(
        guest(rep),
        c"initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bytesPerRow:bitsPerPixel:",
        &[0, 16, 16, 1, 2, 1, 1, guest(space), 2, 0],
    );
    let hr = if r != 0 {
        unsafe { m32_objc_to_host(r) }
    } else {
        core::ptr::null_mut()
    };
    check("initWithBitmapDataPlanes: with no planes", !hr.is_null());
    if hr.is_null() {
        return;
    }
    fill(DATA + 0x2240, 0xff, 20);
    guest_send(r, c"getBitmapDataPlanes:", &[DATA + 0x2240]);
    let (p0, p1) = (m32_rd(DATA + 0x2240), m32_rd(DATA + 0x2244));
    let in_guest = p0 != 0 && m32_is_handle(p0) == 0;
    check(
        "getBitmapDataPlanes: answers planes in guest memory",
        in_guest && p1 == p0 + 32 && m32_rd(DATA + 0x2248) == 0,
    );
    if !in_guest {
        return;
    }
    fill(p0, 0xaa, 32);
    let data = send(hr, c"bitmapData");
    check(
        "the rep draws from the guest's plane",
        data == m32_h(p0) && unsafe { *data.cast::<u8>() } == 0xaa,
    );
    // the default output audio unit through the Component Manager, as OpenAL finds it
    let auou = four(b"auou");
    put(DATA + 0x2280, [auou, four(b"def "), four(b"appl"), 0, 0]);
    let comp = call(c"_FindNextComponent", &[0, DATA + 0x2280]);
    check("FindNextComponent finds the default output unit", comp != 0);
    check("CountComponents", call(c"_CountComponents", &[DATA + 0x2280]) >= 1);
    m32_wr(DATA + 0x22a0, 0);
    check(
        "OpenAComponent",
        comp != 0 && call(c"_OpenAComponent", &[comp, DATA + 0x22a0]) == 0 && m32_rd(DATA + 0x22a0) != 0,
    );
    let inst = m32_rd(DATA + 0x22a0);
    check(
        "CallComponentVersion",
        inst != 0 && call(c"_CallComponentVersion", &[inst]) != 0,
    );
    fill(DATA + 0x22c0, 0, 20);
    check(
        "GetComponentInfo",
        call(c"_GetComponentInfo", &[comp, DATA + 0x22c0, 0, 0, 0]) == 0 && m32_rd(DATA + 0x22c0) == auou,
    );
    check("CloseComponent", inst != 0 && call(c"_CloseComponent", &[inst]) == 0);
    test_old_audio_unit();
}

/// SDL 1.2's CoreAudio driver: Mac OS X 10.1's description ('aunt', 'out ', the unit's ID 'def ') and its render
/// callback (kAudioUnitProperty_SetInputCallback, the flags by value, one AudioBuffer).
fn test_old_audio_unit() {
    const AUDIO_TOOLBOX: &CStr = c"/System/Library/Frameworks/AudioToolbox.framework/Versions/A/AudioToolbox";
    type Render = unsafe extern "C" fn(Id, *mut u32, *const TimeStamp, u32, u32, *mut BufferList) -> i32;
    type Init = unsafe extern "C" fn(Id) -> i32;
    put(DATA + 0x2300, [four(b"aunt"), four(b"out "), four(b"def "), 0, 0]);
    let oc = call(c"_FindNextComponent", &[0, DATA + 0x2300]);
    check("FindNextComponent of a Mac OS X 10.1 description", oc != 0);
    m32_wr(DATA + 0x2320, 0);
    if oc == 0 || call(c"_OpenAComponent", &[oc, DATA + 0x2320]) != 0 {
        return;
    }
    let unit = m32_rd(DATA + 0x2320);
    let toolbox = dlopen(AUDIO_TOOLBOX, libc::RTLD_LAZY);
    let render = sym::<Render>(toolbox, c"AudioUnitRender");
    let init = sym::<Init>(toolbox, c"AudioUnitInitialize");
    graphics::put_cg_code();
    m32_wr(DATA + 0x2340, 0); // renders counted by the guest's counter
    put(DATA + 0x2348, [graphics::COUNTER, DATA + 0x2340]); // AudioUnitInputCallback: inputProc, inputProcRefCon
    let st = call(c"_AudioUnitSetProperty", &[unit, 7, 1, 0, DATA + 0x2348, 8]);
    check("kAudioUnitProperty_SetInputCallback", st == 0);
    let mut samples = [0f32; 2 * 64];
    let mut list = BufferList {
        n: 1,
        buffers: [AudioBuffer {
            channels: 2,
            size: size_of_val(&samples) as u32,
            data: samples.as_mut_ptr().cast(),
        }],
    };
    let ts = TimeStamp {
        rate: 1.0,
        flags: 1, // kAudioTimeStampSampleTimeValid
        ..Default::default()
    };
    let mut flags = 0;
    if let (Some(init), Some(render)) = (init, render)
        && st == 0
    {
        unsafe {
            if init(m32_host(unit)) == 0 {
                render(m32_host(unit), &mut flags, &ts, 0, 64, &mut list);
            }
        }
    }
    check("... the old callback runs as guest code", m32_rd(DATA + 0x2340) == 1);
    call(c"_CloseComponent", &[unit]);
}

#[repr(C)]
struct Range {
    loc: u64,
    len: u64,
}

const NOT_FOUND: u32 = 0x7fff_ffff;

/// Adium's Objective-C, crossing to AppKit and Foundation: a guest class paired with a host one, its protocols, its
/// nib outlets and its twins' lifetime; NSNotFound, NSError and NSRange pointers, AppKit's 64-bit tags; sorting with
/// a guest function; method_exchangeImplementations.
pub fn test_objc_pairs() {
    if dlopen(APPKIT, libc::RTLD_LAZY | libc::RTLD_GLOBAL).is_null() {
        return;
    }
    unsafe { ocerz::vm::vm_install_handlers(vm()) }; // a callback finds the guest through the process's VM
    let pool = unsafe { objc_autoreleasePoolPush() };
    test_foundation_values();
    let paired = test_guest_class();
    unsafe { objc_autoreleasePoolPop(pool) };
    let Some((owner, twin)) = paired else { return };
    // the twin goes with its host object: no alias is left for the next object malloc puts there
    send(owner, c"release");
    check("a deallocated object's twin is no longer its", unsafe {
        m32_handle_twin_lookup(owner) == 0 && m32_host(twin) == m32_h(twin)
    });
    test_guest_functions();
}

/// Results and pointers whose i386 layouts differ.
fn test_foundation_values() {
    // NSNotFound is INT64_MAX here and INT32_MAX there, in a result and in an NSRange either way
    let empty = send(class(c"NSArray"), c"array");
    check(
        "indexOfObject: answers i386's NSNotFound",
        guest_send(guest(empty), c"indexOfObject:", &[guest(nsstring(c"x"))]) == NOT_FOUND,
    );
    let loc = guest_send(guest(nsstring(c"hello")), c"rangeOfString:", &[guest(nsstring(c"z"))]);
    check(
        "rangeOfString: answers {NSNotFound, 0}",
        loc == NOT_FOUND && reg(RDX) as u32 == 0,
    );
    let v = guest_send(guest(class(c"NSValue")), c"valueWithRange:", &[NOT_FOUND, 0]);
    let range: unsafe extern "C" fn(Id, Id) -> Range = msg();
    check("... and NSNotFound reaches the host as its own", unsafe {
        v != 0 && range(m32_objc_to_host(v), sel(c"rangeValue")).loc == i64::MAX as u64
    });
    // an NSError ** is a 4-byte guest id, stored only when the callee stores one
    let file = temp_file(c"/tmp/test_m32_error.XXXXXX");
    if let Some((_, fd)) = &file {
        write_fd(*fd, b"hi");
        close(*fd);
    }
    let path = file.as_ref().map_or(c"", |(p, _)| p);
    let err = DATA + 0x4100;
    let read = |path: &CStr| {
        guest_send(
            guest(class(c"NSString")),
            c"stringWithContentsOfFile:encoding:error:",
            &[guest(nsstring(path)), 4, err],
        )
    };
    put(err, [0x1111_1111u32, 0x2222_2222]);
    let r = read(c"/nonexistent/m32");
    let e = if r != 0 {
        core::ptr::null_mut()
    } else {
        unsafe { m32_objc_to_host(m32_rd(err)) }
    };
    let is_kind: unsafe extern "C" fn(Id, Id, Id) -> bool = msg();
    check(
        "error: answers an NSError in a guest word",
        r == 0
            && !e.is_null()
            && unsafe { is_kind(e, sel(c"isKindOfClass:"), class(c"NSError")) }
            && m32_rd(err + 4) == 0x2222_2222,
    );
    m32_wr(err, 0x3333_3333);
    let r = read(path);
    check(
        "... and is left alone when the call succeeds",
        r != 0 && m32_rd(err) == 0x3333_3333,
    );
    unlink(path);
    // an NSRangePointer: the guest's 8-byte NSRange, written back, its neighbour untouched
    let text = send1(
        send(class(c"NSAttributedString"), c"alloc"),
        c"initWithString:",
        nsstring(c"hello"),
    );
    let rp = DATA + 0x4200;
    put(rp, [0xffff_ffffu32, 0xffff_ffff, 0x4444_4444]);
    guest_send(
        guest(text),
        c"attribute:atIndex:longestEffectiveRange:inRange:",
        &[guest(nsstring(c"NSFont")), 0, rp, 0, 5],
    );
    check(
        "longestEffectiveRange: fills the i386 NSRange",
        get::<[u32; 3]>(rp) == [0, 5, 0x4444_4444],
    );
    // AppKit's tags: a small number each, the host's own back for it, freed for reuse
    use ocerz::m32_cross::{m32_tag_free, m32_tag_guest, m32_tag_host};
    let (t1, t2) = (m32_tag_guest(0x7a_1234_5678), m32_tag_guest(0x7a_9abc_def0));
    check(
        "a 64-bit tag gets a small guest number",
        t1 != 0
            && t2 != 0
            && t1 != t2
            && t1 < 0x1_0000
            && m32_tag_guest(0x7a_1234_5678) == t1
            && m32_tag_host(t1) == 0x7a_1234_5678
            && m32_tag_host(t2) == 0x7a_9abc_def0,
    );
    m32_tag_free(t1);
    check(
        "... and a removed one's number is reused",
        m32_tag_guest(0x7a_5555_5555) == t1,
    );
}

/// A guest class M32TestOwner : NSObject <M32TestA> with an outlet ivar moreInfoView at 4; M32TestA adopts M32TestB,
/// which comes after it in __OBJC,__protocol.  Answers an instance and its guest twin.
fn test_guest_class() -> Option<(Id, u32)> {
    const G: u32 = DATA + 0x5000;
    const VALIDATE: u32 = CODE + 0x840;
    const BUMP: u32 = CODE + 0x880;
    fill(G, 0, 0x600); // the strings at G + 0x400
    let mut next = G + 0x400;
    let mut name = |s: &str| {
        let at = next;
        put_str(at, s);
        next += s.len() as u32 + 1;
        at
    };
    let owner_name = name("M32TestOwner");
    let ns_object = name("NSObject");
    let outlet = name("moreInfoView");
    let outlet_type = name("@");
    let protocol_a = name("M32TestA");
    let protocol_b = name("M32TestB");
    let validate_name = name("validateValue:forKey:error:");
    let validate_types = name("c20@0:4^@8@12^@16");
    let (cls, meta, ivars, plist, apl) = (G, G + 0x40, G + 0x80, G + 0xa0, G + 0xb0);
    let (protos, symtab, module, methods) = (G + 0xc0, G + 0x100, G + 0x120, G + 0x140);
    // -validateValue:(id *)v forKey:(id)k error:(NSError **)e { id old = *v; *v = k; *e = old; return YES; }
    put_bytes(
        VALIDATE,
        &[
            0x8b, 0x44, 0x24, 0x0c, 0x8b, 0x4c, 0x24, 0x10, 0x8b, 0x10, 0x89, 0x08, 0x8b, 0x44, 0x24, 0x14, 0x89, 0x10,
            0xb8, 0x01, 0, 0, 0, 0xc3,
        ],
    );
    // old_method_list: obsolete, count, {name, types, imp}
    put(methods + 4, [1, validate_name, validate_types, VALIDATE]);
    put(ivars, [1, outlet, outlet_type, 4]);
    put(protos, [0, protocol_a, apl]); // M32TestA: isa, name, protocol_list, instance and class methods
    m32_wr(protos + 20 + 4, protocol_b);
    put(apl + 4, [1, protos + 20]); // protocol_list: next, count, list[]
    put(plist + 4, [1, protos]);
    m32_wr(cls + OC_ISA, meta);
    m32_wr(cls + OC_SUPER, ns_object);
    m32_wr(cls + OC_NAME, owner_name);
    m32_wr(cls + OC_INFO, OC_CLS_CLASS);
    m32_wr(cls + OC_ISIZE, 8);
    m32_wr(cls + OC_IVARS, ivars);
    m32_wr(cls + OC_PROTOCOLS, plist);
    m32_wr(cls + OC_METHODS, methods);
    m32_wr(meta + OC_ISA, ns_object);
    m32_wr(meta + OC_SUPER, ns_object);
    m32_wr(meta + OC_NAME, owner_name);
    m32_wr(meta + OC_INFO, OC_CLS_META);
    m32_wr(meta + OC_ISIZE, 48);
    put(symtab + 8, [1, cls]); // one class, no categories
    put(module, [7u32, 16]);
    m32_wr(module + 12, symtab);
    let img = image("/test_m32/objc");
    img.sect[0] = section("__OBJC", "__module_info", module, 16);
    img.sect[1] = section("__OBJC", "__protocol", protos, 40);
    img.nsect = 2;
    unsafe { m32_objc_load(img) };
    let (pa, pb) = unsafe {
        (
            objc_getProtocol(c"M32TestA".as_ptr()),
            objc_getProtocol(c"M32TestB".as_ptr()),
        )
    };
    check("guest protocols get host twins", unsafe {
        !pa.is_null() && !pb.is_null() && m32_host(protos) == pa && protocol_conformsToProtocol(pa, pb)
    });
    let hc = unsafe { m32_class_host(cls) };
    check("the guest class is paired and adopts its protocol", unsafe {
        !hc.is_null() && class_getSuperclass(hc) == class(c"NSObject") && class_conformsToProtocol(hc, pa)
    });
    if hc.is_null() {
        return None;
    }
    let owner = send(send(hc, c"alloc"), c"init");
    let twin = guest(owner);
    check(
        "an instance has a guest twin",
        twin != 0 && m32_is_handle(twin) == 0 && m32_rd(twin) == cls,
    );
    // a nib outlet with no setter is the ivar of that name, as NSNibOutletConnector sets it
    let view = send(class(c"NSObject"), c"new");
    let conn = send(class(c"NSNibOutletConnector"), c"new");
    let set: unsafe extern "C" fn(Id, Id, Id, Id) = msg();
    for (value, key) in [
        (owner, c"source"),
        (view, c"destination"),
        (nsstring(c"moreInfoView"), c"label"),
    ] {
        unsafe { set(conn, sel(c"setValue:forKey:"), value, nsstring(key)) };
    }
    send(conn, c"establishConnection");
    check("a nib outlet sets the guest ivar", m32_rd(twin + 4) == guest(view));
    // the host calling the guest's override with an id * read and written and an NSError **
    let (input, key) = (nsstring(c"in"), nsstring(c"key"));
    let (mut value, mut error) = (input, core::ptr::null_mut());
    let validate: unsafe extern "C" fn(Id, Id, *mut Id, Id, *mut Id) -> bool = msg();
    let ok = unsafe { validate(owner, sel(c"validateValue:forKey:error:"), &mut value, key, &mut error) };
    check(
        "a guest method gets guest copies of the host's id pointers",
        ok && value == key && error == input,
    );
    // a guest function the host hands an NSRange *: its i386 copy, written back
    put_bytes(
        BUMP,
        &[0x8b, 0x44, 0x24, 0x04, 0xff, 0x00, 0xc7, 0x40, 0x04, 4, 0, 0, 0, 0xc3],
    );
    let bump = unsafe { ocerz::m32_callback::m32_callback(BUMP, c"v(R{uu})".as_ptr(), c"v(R{LL})".as_ptr()) };
    let mut range = Range { loc: 9, len: 0 };
    if !bump.is_null() {
        let bump: unsafe extern "C" fn(*mut Range) = unsafe { core::mem::transmute(bump) };
        unsafe { bump(&mut range) };
    }
    check(
        "a guest function gets an i386 copy of the host's NSRange",
        range.loc == 10 && range.len == 4,
    );
    send(conn, c"release");
    Some((owner, twin))
}

/// Guest functions and Methods the runtime's calls take, and Carbon's process information.
fn test_guest_functions() {
    const BY_ID: u32 = CODE + 0x800;
    // sortUsingFunction:context: with a guest comparator: by the ids' values, the order their handles were made in
    // (a > b) - (a < b), unsigned
    put_bytes(
        BY_ID,
        &[
            0x8b, 0x44, 0x24, 0x04, 0x8b, 0x4c, 0x24, 0x08, 0x39, 0xc8, 0xb8, 0, 0, 0, 0, 0x0f, 0x97, 0xc0, 0x83, 0xd8,
            0x00, 0xc3,
        ],
    );
    let n = [c"a", c"b", c"c"].map(nsstring);
    let g = n.map(guest);
    let array = send(class(c"NSMutableArray"), c"new");
    for i in [1, 2, 0] {
        send1(array, c"addObject:", n[i]);
    }
    guest_send(guest(array), c"sortUsingFunction:context:", &[BY_ID, 0]);
    let at: SendAt = msg();
    let sorted = [0, 1, 2].map(|i| guest(unsafe { at(array, sel(c"objectAtIndex:"), i) }));
    check(
        "sortUsingFunction:context: calls the guest's function",
        sorted == g && g[0] < g[1] && g[1] < g[2],
    );
    // method_exchangeImplementations of two guest methods {SEL, types, IMP}
    let (m1, m2) = (DATA + 0x4300, DATA + 0x4310);
    m32_wr(m1 + 8, 0x1111);
    m32_wr(m2 + 8, 0x2222);
    call(c"_method_exchangeImplementations", &[m1, m2]);
    check(
        "method_exchangeImplementations swaps guest methods",
        m32_rd(m1 + 8) == 0x2222 && m32_rd(m2 + 8) == 0x1111,
    );
    // the collector's write barriers store, with no collector
    let cell = DATA + 0x4320;
    m32_wr(cell, 0);
    m32_wr(cell + 8, 0);
    check(
        "objc_assign_global stores",
        call(c"_objc_assign_global", &[0x1234, cell]) == 0x1234 && m32_rd(cell) == 0x1234,
    );
    check(
        "objc_assign_ivar stores at the offset",
        call(c"_objc_assign_ivar", &[0x5678, cell, 8]) == 0x5678 && m32_rd(cell + 8) == 0x5678,
    );
    check("objc_read_weak reads", call(c"_objc_read_weak", &[cell + 8]) == 0x5678);
    // GetProcessInformation of this process, an i386 ProcessInfoRec: its name, number and the FSSpec * left alone
    let (psn, info, pname) = (DATA + 0x4340, DATA + 0x4360, DATA + 0x43c0);
    put(psn, [0u32, 2 /* kCurrentProcess */]);
    fill(info, 0, 60);
    put(info, [60, pname]);
    m32_wr(info + 56, 0x1234);
    fill(pname, 0, 64);
    let err = call(c"_GetProcessInformation", &[psn, info]) as i16;
    check(
        "GetProcessInformation fills an i386 ProcessInfoRec",
        err == 0
            && (m32_rd(info + 8) != 0 || m32_rd(info + 12) != 0)
            && get::<u8>(pname) > 0
            && m32_rd(info + 4) == pname
            && m32_rd(info + 56) == 0x1234,
    );
}

/// An Objective-C 1 constant string, a 12-byte {isa, cString, length} in __OBJC,__cstring_object, stands for a host
/// string, as a __cfstring literal does (ScummVM's Info.plist keys), and the system allocators hand out guest heap.
/// In the carbon run, where the bridge has CoreFoundation.
pub fn test_objc1_strings() {
    const LITERAL: u32 = DATA + 0xa00;
    let img = image("");
    img.nsect = 1;
    img.sect[0] = section("__OBJC", "__cstring_object", LITERAL, 12);
    put_str(DATA + 0xa40, "CFBundleName");
    put(LITERAL, [0x1234, DATA + 0xa40, 12]);
    unsafe { ocerz::m32_cf::m32_cf_alias_strings(img) };
    let s = unsafe { m32_host(LITERAL) };
    let text = if !s.is_null() && s != m32_h(LITERAL) {
        host_str(send(s, c"UTF8String").cast())
    } else {
        b""
    };
    check(
        "an Objective-C 1 constant string is a host string",
        text == b"CFBundleName",
    );
    // CFAllocatorAllocate with the default allocator hands out guest heap the program can write (PhysFS's paths)
    let p = call(c"_CFAllocatorAllocate", &[0, 64, 0]);
    check(
        "CFAllocatorAllocate with the default allocator is guest memory",
        p != 0 && u64::from(p) < M32_HANDLE_LO && ocerz::m32::m32_in_window(m32_h(p)),
    );
    if p != 0 {
        put_str(p, "/Library/Application Support/");
        let q = call(c"_CFAllocatorReallocate", &[0, p, 4096, 0]);
        check(
            "CFAllocatorReallocate keeps the contents in guest memory",
            q != 0 && u64::from(q) < M32_HANDLE_LO && str_at(q) == b"/Library/Application Support/",
        );
        call(c"_CFAllocatorDeallocate", &[0, q]);
    }
}

/// The i386 encoding of a selector, looked up once per class and kept: asked again it is the same, and a variadic
/// method is still known as one when the answer comes from the cache.
pub fn test_encoding_cache() {
    use ocerz::m32_objc_types::{guest_encoding, last_variadic};
    let (string, app) = (class(c"NSString"), class(c"NSApplication"));
    if string.is_null() || app.is_null() {
        return;
    }
    let ask = |cls: Id, name: &'static CStr, is_class| {
        let e = unsafe { guest_encoding(cls, name.as_ptr(), is_class) }.map(|c| c.into_owned());
        (e, last_variadic())
    };
    let (e1, v1) = ask(string, c"stringWithFormat:", true);
    let (d1, dv) = ask(app, c"setDelegate:", false);
    let (e2, v2) = ask(string, c"stringWithFormat:", true);
    check("+stringWithFormat: is found and variadic", e1.is_some() && v1);
    check("... -setDelegate: is not variadic", d1.is_some() && !dv);
    check(
        "... and asked again, the cached answer is the same and still variadic",
        e2.is_some() && e1 == e2 && v2,
    );
}
