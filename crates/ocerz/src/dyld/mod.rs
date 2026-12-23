//! Mini-dyld: loads, links and launches a dynamic x86_64 executable against the
//! shared cache.
//!
//! ---- binding ----
//! A cache dependency is bound in the SPECIFIC dylib the image linked, not by a
//! flat search across every cache image: openssl links libcrypto.46.dylib
//! (3.3.6) while the cache also holds libcrypto.44 (2.8.3) exporting the same
//! names, and the flat fallback bound OpenSSL_version to .44 and reported the
//! wrong version.  In the export trie, a terminal size of 0 with the name fully
//! consumed is not a miss: the node carries an empty edge to the terminal child,
//! which happens whenever a symbol is a strict prefix of others (_libiconv
//! versus _libiconv_open), so the search falls through to the child.
//!
//! Real dyld maps each segment with its initprot; this one maps every image
//! read-write so the copy and the fixups can land, then gives __TEXT its real
//! protection once fixups are done.  Leaving it writable is not merely untidy:
//! code sitting in a writable slot is treated as possibly self-modifying, and a
//! write-trapped page costs a fault per store to its data neighbours.
//!
//! dlsym on a handle searches the image, then everything it links breadth
//! first, skipping upward links, which is what dyld answers: a symbol two
//! dependencies down is found, one behind an upward link is not.  The disk-image
//! path used to search the image alone, so dlsym(handle, "malloc") failed for
//! any dylib, and the cache path followed upward links, so CoreFoundation's
//! handle found OpenGL's glBegin by way of Foundation.  A cache image met on the
//! way hands its own closure to ocerz_cache_dlsym_image.  OCERZ_NO_DLSYM_DEPS
//! restores the image-only search for disk images.
//!
//! ---- the initial stack ----
//! Every argument and environment entry goes onto the guest stack, counted first
//! and sized to the real need.  The arrays were once fixed at 64 with the
//! environment cut at 60, which silently dropped the last variables of a large
//! environment - and Wine's loader marks its one-time re-exec by appending
//! WINELOADERNOEXEC=1, so a launch with one variable too many re-exec'd every
//! Wine process forever (2026-09-06, Steam).  The three vectors are one
//! contiguous ascending run - argv NULL envp NULL apple NULL - because that is
//! what XNU's exec path produces and libSystem relies on it: apple is not passed
//! anywhere, it is found by walking off the end of envp.  Stacking them downward
//! instead put the argv vector where apple belongs, so that walk ran past argv's
//! terminator into the string area and handed strlen() the bytes of
//! "th_port=0x..." as a pointer, and python3 died there.
//!
//! The ProgramVars block handed to libSystem's initializer and to every image
//! initializer points at the real NXArgc, NXArgv, environ and __progname -
//! libdyld's in cache mode, the host's in native mode - and not at cells of its
//! own beside the vectors.  libc's _NSGetEnviron and _NSGetArgv answer whatever
//! that block points at, while the environ a program reads is libdyld's variable,
//! so with cells of their own the two came apart at the first setenv: setenv moved
//! *_NSGetEnviron() to a new array and environ went on naming the old one, and a
//! program that called setenv and then execve with environ handed its child an
//! environment without the variable.  On a real system they are one variable,
//! which the app_bundle native case checks against an arm64 build and cache mode.
//!
//! ---- initializers ----
//! Getting this phase right is most of the file.  Whether a program pulls in
//! CoreFoundation/Foundation/AppKit cannot be asked of the main executable's own
//! load commands, because a .app is a small stub linking one umbrella framework
//! and libSystem - Safari, a Cocoa app by any measure, read as "not a CF
//! program" and skipped the dependency-ordered phase entirely.  But libSystem's
//! own closure is deliberately not followed either: libxpc weak-links
//! XPCSupport, which links Foundation, so descending there makes every
//! dynamically linked program look like a Cocoa app, /usr/bin/sort included.
//!
//! The eager set is closed under dependencies as well as over data references,
//! because the walk recurses into every dependency but only RUNS the
//! initializers of images in the set - so an image in it whose dependency is
//! missing gets initialized on top of an uninitialized library.  That is how
//! Safari aborted in an Engram static initializer that called operator new
//! before libc++abi's own initializer had run.
//!
//! The order is dyld's: per image and bottom-up, that image's objc load
//! notification and then its own initializers, with every dependency already
//! finished.  Neither global order works - all +load first runs SiriTTSService's
//! ahead of libc++'s initializer, and all initializers first recurses
//! libsystem_malloc into its own zone setup.  Pruning on the done flag is what
//! keeps the walk small: libSystem's closure is marked done the moment
//! libSystem_initializer returns, so a library whose only dependency is
//! libSystem stops right there instead of descending through libxpc into
//! Foundation and dragging the whole system into its subtree.  Its objc load
//! notifications are therefore delivered before that prune can hide them.
//!
//! A dependency is looked for in the shared cache both before and after its
//! symlinks are followed.  Only the first lookup used to happen, so a path that
//! named the cache under a different spelling was followed to a target that is
//! not on disk and the load failed as a missing file.  Eleven of the twelve
//! dylibs in /usr/lib/swift are symlinks into frameworks whose binaries exist
//! only in the cache, which is how Tailscale lost Network.framework through
//! Sparkle, naming a path the cache was holding all along.
//! An upward link is how a library declares the back edge of a dependency cycle,
//! and it is an ordering edge for nothing: the library that declares it may be
//! initialized first.  So it is not followed on the way DOWN.  Following it
//! there made CoreFoundation's upward link to CoreServicesInternal a real edge,
//! which put QuickLookThumbnailing, SiriTTS and CoreML inside libc++abi's
//! subtree, and libc++abi then sat unfinished on the recursion stack while
//! MLAssetIO's initializer called operator new into a libc++ that had not been
//! initialized yet.
//!
//! It is followed afterwards instead, because the target still has to be
//! initialized at some point - dyld loads and initializes an upward dependency
//! like any other, it only declines to order it first.  "Afterwards" means once
//! the whole walk from the root has finished, not once the declaring image has:
//! each upward target goes on a list the root call owns, and that list is worked
//! through after the root's own initializers, including the targets it adds.
//! Following it right after the declaring image broke sw_vers on macOS 26.7.1,
//! where libobjc links libswiftCore upward and libswiftCore links Foundation
//! upward.  libobjc is a dependency of CoreFoundation, so Foundation's whole
//! subtree, SkyLight among it, ran its initializers while CoreFoundation was
//! still unfinished on the recursion stack, and SkyLight's first allocation
//! through CoreFoundation's allocator recursed between malloc and
//! malloc_zone_malloc until the stack ran out.  Leaving it out entirely is what
//! broke sw_vers on macOS 27:
//! CoreFoundation links Foundation upward, so Foundation's code was reachable,
//! the whole cache being mapped, and its classes were registered, but its
//! initializer never ran.  NSString therefore stayed an abstract class cluster,
//! and the first +[NSString stringWithFormat:] fell into
//! _NSRequestConcreteObject, whose complaint is itself built with
//! +[NSString stringWithFormat:].  That recursion ran the 8 MB guest stack out.
//! OCERZ_NO_UPWARD_INIT=1 restores the old behaviour.
//!
//! The dlopen closure (init_closure) collects its images in dependency
//! post-order and runs them in that order, never sorted by load address: a
//! dlopen'd image is mapped below the dependencies it pulls in, so address
//! order ran a dependent ahead of its dependency.  steamui initialized before
//! libtier0_s, and its first CUtlMemory growth called through g_pMemAlloc while
//! tier0's allocator singleton still had a null vtable.
//!
//! Each image in that closure has its +load methods run before its
//! initializers, as dyld does and as the startup phase always did.  The closure
//! used to run initializers only, so a cache framework first pulled in by a
//! dlopen - Foundation under Wine's ntdll.so - never had its +load run, and
//! +[NSString alloc] and +[NSMutableString alloc] kept handing out the abstract
//! classes instead of their placeholders.  Wine's mountmgr then answered
//! Steam's DHCP query through SystemConfiguration, CFBundle built a string on an
//! abstract NSMutableString, and the same _NSRequestConcreteObject recursion
//! ran winedevice's stack out; Steam saw no network adapters.  The dynamic test
//! dlopen_load_phase pins it; OCERZ_NO_CLOSURE_LOADS=1 restores the old
//! behaviour.
//!
//! The dlopen closure and the dlopen load phase follow an upward link only when
//! it points at Foundation, CoreFoundation or libobjc, so a program that
//! dlopens SystemConfiguration still gets Foundation's +load and initializer
//! through CoreFoundation's upward link.  Following every upward link there
//! brings in CoreServicesInternal's subtree - some 360 more initializers in
//! every Wine process, SkyLight and CoreML among them - and Steam's CEF browser
//! process then died in objc_msgSend.  The dynamic test dlopen_objc_core pins
//! it; OCERZ_NO_DLOPEN_UPWARD=1 turns it off.
//!
//! A dlopen path that begins with @ is resolved against the image that called
//! dlopen, as dyld does: @rpath through that image's LC_RPATHs and then the
//! main executable's, @loader_path against its directory.  The caller is the
//! return address of the dlopen slot, or dlopen_from's third argument.  The
//! path used to go to the loader as written, so it only ever worked relative to
//! nothing; the Game Porting Toolkit's libd3dshared.dylib dlopens
//! @rpath/D3DMetal.framework through its own @loader_path rpath, failed, and
//! aborted every D3DMetal game at its first Direct3D call.  The dynamic test
//! dlopen_caller_rpath pins it; OCERZ_NO_DLOPEN_CALLER_RPATH=1 restores the old
//! behaviour.
//!
//! The same chain finds a dlopened image's own @rpath dependencies: its
//! LC_RPATHs first, then the caller's, then the main executable's, as dyld's
//! load chain runs from the image back to the main executable.  Cache mode used
//! only the image's own, so a plugin with no LC_RPATH that links a library from
//! its loader's directory had those imports left unbound: CrossOver's
//! cxcompatdb.so, dlopened by ntdll.so, links @rpath/libgnutls.30.dylib, which
//! only ntdll's @loader_path/../../../lib64 reaches, and every CrossOver bottle
//! crashed at startup.  Native mode already passed the chain.  A leaf name
//! goes through the same rpaths, after DYLD_LIBRARY_PATH and before the working
//! directory: cache mode skipped them, and CrossOver's win32u.so, which dlopens
//! libfreetype.6.dylib, found no FreeType and drew no text.  The dynamic test
//! dlopen_chain_rpath pins both, and OCERZ_NO_DLOPEN_CALLER_RPATH=1 turns them
//! off too.
//!
//! ---- thread-local variables ----
//! Two descriptor layouts share the same 24 bytes.  A static linker emits the
//! classic tlv_descriptor { thunk, key:u64, offset:u64 }, so the offset is at
//! +0x10; the shared cache ships the packed form dyld uses now - { thunk,
//! key:u32, offset:u32, initialContentDelta:i32, initialContentSize:u32 } -
//! where the offset is the u32 at +0xc and +0x10 is the delta.  We always WRITE
//! the packed form, so reading +0x10 unconditionally took the delta (0) for a
//! cache image and stored it over the real offset: every thread-local in the
//! image collapsed onto offset 0 and they all aliased each other.  SwiftUI reads
//! a thread-local holding its current PropertyList element that way, got the
//! small integer living at block offset 0, and cast it unconditionally to a
//! class - "Could not cast value of type 'NSIndirectTaggedPointerString'".  A
//! key is small enough that a classic descriptor's u64 leaves +0xc zero, so a
//! non-zero +0xc means the packed form is already there.
//!
//! ---- the hand-built main thread ----
//! libpthread caches __thread_selfid() at TSD base - 8, and guest libpthread
//! only fills it in _pthread_set_self_internal, which the hand-built main thread
//! never runs - so pthread_threadid_np() returned 0 on it.  The pthread firstfit
//! mutex protocol stores that tid as the lock owner, and owner 0 looks UNLOCKED,
//! so any mutex taken by the main thread had no mutual exclusion at all against
//! other threads (CFRunLoopSource locks among them): lost psynch wakes,
//! corrupted signaled flags, and the explorer sync freeze.
//!
//! OCERZ_DLOPEN_PIGGYBACK loads a chosen dylib, guest initializers and all,
//! right after the first successful dlopen whose path, as the caller wrote it,
//! matches - a probe placed inside the real process, on the same thread, at the
//! same point in its life.  It fires for shared-cache images too, which is how
//! a CGL probe was walked through Wine's process start to show that the only
//! thing that mattered was the stack CGL first ran on.
//!
//! ---- the executable's own identity ----
//! The main-executable path is realpath()'d so the guest always sees an
//! ABSOLUTE exec path - it feeds executable_path=, the DynFrame exec_path and
//! the host path used for matching.  Real macOS always resolves `argv[0]` to
//! absolute, and without it a `./prog` launch gave a relative
//! _dyld_get_image_name(0) and _NSGetExecutablePath: Steam's tier1 built
//! "/../Steam.AppBundle/..." out of one and V_RemoveDotSlashes asserted.
//! Pinned by the dynamic test exec_abspath.
//!
//! A dlopen of the main executable's own path returns the already-loaded main
//! image rather than mapping a second copy, matched against that host path raw
//! or realpath'd.  Native dyld never loads a second copy of the running
//! executable; deduping only against the loaded-image list was not enough, so
//! Steam's bootstrapper dlopening its own steam_osx mapped a duplicate, which
//! gave duplicate GURLHelper and UpdateEventHandlers objc classes and crashed
//! steamui on a null vtable.  Pinned by the dynamic test dlopen_self.
//!
//! ---- native mode ----
//! OCERZ_MODE_NATIVE maps no shared cache at all: the guest's system libraries
//! are to become synthesized x86 images whose exports bridge into the host's own
//! arm64 frameworks, and until one of those exists there is nothing for a system
//! import to bind to.  The loader is not forked for it.  Every consumer still
//! receives the same static OcerzCache, simply left zeroed, because a zeroed
//! cache already answers the way this mode needs: mapped is 0, so each resolve
//! reports not-found and the has-image test says no, and images_cnt is 0, so the
//! dependency map and the initializer search walk nothing, ran_init stays clear
//! and control reaches the cache-free process start at the tail of
//! ocerz_dyld_run.  A null pointer would say exactly the same thing at the price
//! of a null check in every one of those callers and a second path to keep
//! honest, so the zeroed struct is the one that travels.
//!
//! Unresolved imports are collected rather than announced one at a time.  In
//! cache mode a miss is a real failure and prints where it happens; in native
//! mode a program commonly imports several things no virtual library exports
//! yet, and the report is only useful if it names all of them, so a miss is
//! recorded by (library, symbol) pair in a fixed table, deduplicated, and the set
//! is reported once the main image's fixups are done - after which the process
//! stops with 71 rather than running a program with imports bound to zero.  The
//! library is the two-level ordinal's target install name, or (flat) when the
//! import names no ordinal.
//!
//! An import whose ordinal names a virtual image is resolved in that image and
//! nowhere else.  The flat search over every loaded image that follows a
//! two-level miss is there for disk dylibs whose re-exports the resolver does not
//! follow, and a virtual image re-exports nothing, so falling back would only let
//! a CoreFoundation import CoreFoundation does not export bind silently to a
//! libSystem export of the same name.
//!
//! Foundation's Swift interface is exported by Foundation.framework itself, so
//! a Swift program's `_$s` imports name the virtual framework whose API
//! database has stubs rather than bridges for them.  When the guest root has
//! libswiftFoundation.dylib and OCERZ_SWIFT_FOUNDATION_OVERLAY is set to a
//! non-empty value other than 0, native mode loads it for the first such import
//! and answers from that x86_64 image instead; the redirect is opt-in because
//! the native runtime can return an arm64 tagged pointer x86_64 Swift does not expect,
//! so without an enabling value the virtual framework's answer stands and
//! unresolved imports are refused by name.
//!
//! A system library that a dependency names is not on disk at all on a modern
//! macOS - /usr/lib/libSystem.B.dylib exists only inside the cache - so in
//! native mode failing to read one is the ordinary case rather than a fault,
//! and it is logged rather than announced as fatal.  The collected import
//! report is what names the consequence, symbol by symbol.
//!
//! Which libraries ocerz synthesizes, and what each exports, comes from the API
//! database (apidb.h), whose version directory is chosen by the minimum macOS
//! the main image declares.  So before any dependency is loaded, native mode
//! reads that version out of the main image - the minos of an LC_BUILD_VERSION
//! whose platform is macOS, or else the version of an LC_VERSION_MIN_MACOSX -
//! and hands it to ocerz_apidb_set_minos; an image declaring neither, or only
//! another platform's version, hands over zero, which chooses the newest
//! directory.
//!
//! At the same point, before any framework can be opened and run its
//! initializers, native mode hands the guest's arguments to
//! ocerz_bridge_set_process_args, which makes them the host's own argv, argc and
//! program name, and it hands over the vectors on the guest's stack once the
//! frame is built, so that the host's variables name the argv main is given.  The
//! process path CoreFoundation takes the main bundle from is the main image's real
//! path, the one ocerz_dyld_main_path answers, which is set before the first
//! dependency is looked at; bridge.c hands it to CoreFoundation when it first opens
//! a framework.
//!
//! A name that ocerz synthesizes is answered rather than missed.  Before an
//! install name is expanded at all, native mode asks ocerz_vdylib_have whether
//! it has an image for it, and if it does the image is built in memory and
//! registered as an ordinary DynImage whose slice points at that buffer instead
//! of at the bytes of a file - which is the only difference, since every disk
//! image is already mapped and read out of a host buffer, so the segment copy,
//! the trie walker, the import resolver, dlopen and dladdr all carry on
//! unchanged.  Asking before the expansion keeps @-resolution off a path that
//! was never going to exist, and asking before the dep_find veto - which
//! refuses anything the cache already owns - leaves that veto dead in native
//! mode by position rather than by an exception written into it.
//!
//! A virtual image then returns right there instead of falling through the rest
//! of the disk loader.  It names no dependencies, it is built needing no fixups
//! because its one data slot holds a constant and its stubs reach that slot
//! rip-relative, it carries no Objective-C, and the dyld-API image list is a
//! cache-mode structure: ocerz_dyldapi_register_image ends in closure_add, and
//! the closure is allocated by ocerz_dyldapi_setup, which native mode does not
//! run.  Both of its call sites are therefore confined to cache mode, so that a
//! registration that would do nothing is not made at all.  Mapping the segments
//! and handing __TEXT back its protection is the whole of the work.
//!
//! A cache image reached by dlopen has to join that same list, and this was the
//! one kind of image that never did.  dlopen of a disk dylib registered; dlopen
//! of a cache image returned the mach header and appended nothing, so the
//! library was loaded, its symbols resolved and dladdr knew where they lived,
//! while every walk of the image list said it was absent.  libobjc keys its
//! per-image queries off that list, and Metal loads its GPU driver through
//! them, so MTLCreateSystemDefaultDevice returned nil, MTLCopyAllDevices found
//! no device, OpenGL had no accelerated renderer left to offer and
//! CGLChoosePixelFormat failed for every accelerated attribute set.  Brawlhalla
//! put a window on screen and never drew into it.
//!
//! The registration happens at the end of cache_dlopen_hit, after the objc
//! mapping and the initializer phase, and the order is the whole of it.  libobjc
//! calls back into the dyld APIs while it maps an image, and an image already
//! standing in the list when that callback arrives is one it takes as handled:
//! registering first cost the newly loaded image its categories, which is
//! exactly what a late-loaded framework is usually dlopened for.
//!
//! An @rpath name is tried in each LC_RPATH directory in order, and the first
//! candidate ocerz can supply wins, as dyld's first existing file does: a file
//! on disk, an image of the x86 cache, or in native mode the guest runtime's
//! copy or an image an API database builds (rpath_supplied).  An app built for
//! systems before 10.14.4 bundles the Swift runtime and lists /usr/lib/swift
//! ahead of its own Frameworks, so every later system loads its own
//! libswiftCore, which exists only in the shared cache.  Counting files alone
//! loaded the bundled one, which stops with "This copy of libswiftCore.dylib
//! requires an OS version prior to 10.14.4" (iGlance).  In native
//! mode the image found that way is loaded by its absolute name and remembers
//! the @rpath name it was found for, which the binder looks images up by.
//!
//! Native mode runs no libSystem initializer, so the initializer phase that
//! cache mode gates on it never runs either, and for a while nothing ran a guest
//! image's own initializers at all: a C constructor or a C++ static object's
//! constructor was silently skipped.  Each guest image's __mod_init_func and
//! __init_offsets entries now run just before main, after every +load, and the
//! main image last.  The dylibs run in dyld's order, from the bottom of the
//! dependency graph up and the libraries of one image in the order it links
//! them, which is the order load_disk_dylib finished them in (seq, numbered once
//! an image's own dependencies are loaded; dlopen has always used it).  They
//! used to run in the reverse of the order they were found in, which is not the
//! same thing: it turns the libraries of one image round, and it runs a library
//! ahead of a dependency that an earlier sibling had brought in first.  Chrome's
//! program links a small library whose initializer prepares the allocator for
//! the framework it links second, and aborted when the framework's ran first.
//! OCERZ_NO_INIT_SEQ=1 goes back to the reverse order.  dyld
//! interleaves the two per image, +load then constructors, image by image; ocerz
//! runs all +load methods first, a difference only a constructor that sends a
//! message to a class in a later image could see.  Virtual images carry no
//! initializers, so walking them costs a header scan.
//!
//! A guest's main returns into a few bytes ocerz writes at the top of its stack.
//! In cache mode they make the exit syscall with main's result, since dyld's own
//! start has already been bypassed.  In native mode they call the virtual
//! libSystem's _exit export instead, the C library's exit, because that is what
//! start does on a real system and it is what runs the guest's atexit handlers
//! and flushes its stdio; the exit syscall stays behind the call only as the path
//! taken if that export is missing.
//!
//! No x86 Objective-C runtime runs in native mode, so nothing canonicalizes a
//! guest image's selectors, or reads its classes, the way the translated runtime
//! does in cache mode.  canonicalize_objc_selrefs hands each disk dylib, after
//! its fixups, to ocerz_objcbridge_fix_selrefs instead, which makes every
//! selector reference the host runtime's own SEL, and then to
//! ocerz_objcbridge_define_image, which makes the image's protocols, classes and
//! categories the host runtime's own and queues its +load methods; a dylib's
//! dependencies are loaded, and so defined, before it.  The main image gets the
//! same two passes right after the unresolved-import report, before any guest
//! code runs.  When the guest links libobjc, ocerz's uncaught-exception handler
//! is installed at that same point, once every host framework the guest links
//! has been opened and has installed its own handler for ocerz's to chain to
//! (objcbridge.h).  The queued +load methods run through
//! ocerz_objcbridge_run_loads once the guest's thread block is in place and the
//! handlers are installed, just before main, which is the first point guest code
//! can run at all.  A dlopen defines its images the same way, but only once the
//! whole closure has bound, and runs each image's own +load methods just before
//! that image's initializers.
//!
//! ---- thread-local variables in native mode ----
//! Descriptors are rewritten into the same packed form as in cache mode, but the
//! thunk word is left exactly as the fixups bound it.  In cache mode the import
//! binds to __tlv_bootstrap, which is not the code that answers, so the rewrite
//! points the word at tlv_get_addr beside it; in native mode the same import binds
//! to the synthesized libSystem's __tlv_bootstrap stub, which is itself the entry
//! that answers, so the binding already says the right thing and resolving the stub
//! a second time could only disagree with it.  The fixups have landed by the time
//! registration looks: each disk dylib is bound inside its own load, and the main
//! image before the unresolved-import report.
//!
//! The key is ocerz's own, a small integer per image counted from 1, not a pthread
//! key.  Cache mode's key is read by the guest's tlv_get_addr through the guest's
//! pthread_getspecific; here nothing reads it but ocerz_tlv_address, and there is no
//! x86 libpthread to create one in.  A dense key makes each thread's table a flat
//! array indexed by it, and leaves 0 to mean a descriptor registration never
//! rewrote - a classic descriptor's key word is 0 on disk - so such a descriptor is
//! refused instead of resolved into some other image's block.  The table has an
//! entry for every image the loader can hold, DYN_DIMG_MAX dylibs and the main
//! image, so no key can outgrow it and it never has to be reallocated under a
//! thread that is reading it.
//!
//! The table lives in guest memory, found through the slot OCERZ_TLV_TABLE_SLOT
//! past gs in the thread block ocerz built, and not in host thread-local storage.
//! An attached thread is torn down by a pthread key destructor, and by then the
//! host's own __thread storage has already been released and reads back as zero
//! (see the attach section of vm.c): a table reached through a host thread variable
//! would be invisible at the one moment it has to be freed, and every block behind
//! it would leak.  The slot also travels with the cpu.  A guest call runs a copy of
//! the thread's cpu and the copy carries the same gs, so a variable touched inside a
//! native callback is the same variable as outside it.  Nothing else in ocerz
//! writes that slot, and in native mode no x86 libpthread is there to use it.
//!
//! A thread's block for an image is made the first time that thread touches one of
//! the image's variables - copied from the template when the image has initialized
//! thread data, left zeroed when it has only __thread_bss - and from then on an
//! access is the descriptor, the table pointer and one entry.  An attached thread's
//! blocks and its table are freed when its personality is torn down, at thread exit
//! or detach, before its region is unmapped.  Each block is unmapped by the length
//! recorded when its key was given out, never by a length read back out of guest
//! memory, and a descriptor whose size disagrees with its key's is refused for the
//! same reason.  The main thread's blocks live as long as the process, and since
//! dlclose unloads nothing, a key always names the image it was given to.
//!
//! Registration runs for the main image and everything loaded with it right after
//! the unresolved-import report, before any guest code can run, and as soon as a
//! dlopen has bound, before anything in the new images runs.  The dlopen pass
//! walks every image the loader holds rather than only the new ones, which costs
//! a scan per image and spares it knowing which those are.  An image already
//! registered is skipped, and that is not a formality - once a descriptor for a
//! variable at offset 0 has been packed it no longer reads as packed, so packing
//! it again would store the template delta as its offset.  A dlopen that fails
//! registers nothing, because it unmaps everything it mapped before this pass.
//!
//! ---- loading code at run time in native mode ----
//! Native mode's dlopen family is answered here, reached from special exports in
//! src/bridge.c, and it is not cache mode's ocerz_dlopen: that one resolves
//! against the x86 shared cache and leaves Objective-C, thread-local variables
//! and the image list to the translated libobjc and libdyld, which native mode
//! does not have.
//!
//! A handle is the mach header of the image, which is also what dladdr and the
//! image list answer with, so a header obtained either way can be handed to
//! dlsym.  Its low bit, never set in a page-aligned header, marks a handle that
//! RTLD_FIRST asked for.  dlopen(NULL) answers RTLD_DEFAULT, or RTLD_MAIN_ONLY
//! under RTLD_FIRST, because that is what dyld answers: an arm64 program on the
//! host printed 0xfffffffffffffffe and 0xfffffffffffffffb for them.
//!
//! A path is resolved the way dyld resolves one: @executable_path against the
//! main executable, @loader_path against the image holding the caller's return
//! address, @rpath through that image's LC_RPATHs and then the main
//! executable's, and a bare name through DYLD_LIBRARY_PATH, the working
//! directory and the fallback path.  Each candidate is asked, in order, whether
//! it is the main executable, an image already loaded by path, install name or
//! file identity, an install name a database describes, the same once its
//! symlinks are resolved, a file on disk, or a library the host's shared cache
//! holds, whose real path the host's _dyld_shared_cache_real_path answers
//! without loading anything.  That last is how /usr/lib/libc.dylib, libz.dylib or
//! a framework's top-level symlink turn into the install name a database is
//! filed under.  A file with no x86_64 slice and a host library no database
//! describes are both refused as a native library without an API database, since
//! native mode runs x86 code only and reaches native code only through one.
//! As a dependency of something being dlopened, such a library is passed over
//! instead, and only an import from it fails the load, as Symbol not found:
//! Qt's Cocoa platform plugin links AGL.framework, which the SDK no longer
//! describes, and imports nothing from it, so every Qt app (ClipGrab) aborted
//! with "Could not load the Qt platform plugin". OCERZ_NO_HOST_ONLY_DEP=1 goes
//! back to refusing it.
//!
//! A load binds its whole closure before anything in it runs.  The loader's
//! usual path defines an image's Objective-C as soon as that image's fixups are
//! bound, which is harmless at startup, where a failed bind ends the process; a
//! dlopen that fails must leave nothing behind, and a class handed to the native
//! runtime cannot be taken back, so while a dlopen loads, those passes wait.
//! Misses are counted against the collected-import table and a non-weak
//! dependency that did not load is recorded, and either fails the dlopen with
//! dyld's wording, Symbol not found or Library not loaded, naming the image that
//! referenced it.  Every image the attempt mapped is then unmapped and dropped
//! and the table put back as it was, so a second attempt fails the same way.
//! Only a closure that bound completely is published into the image list - one
//! release store of the count, which readers load with acquire, so no reader
//! sees an image half built and none takes a lock - and then, in dyld's order,
//! its thread-local descriptors are registered, every add-image callback is
//! called for each new image, every new image's selectors are rewritten and its
//! classes, categories and protocols defined, dependencies first by the order
//! their loads completed, every objc_addLoadImageFunc function is called for
//! each new image, and then image by image, again dependencies first,
//! that image's +load methods and its initializers run on the calling thread
//! below the caller's stack pointer.  RTLD_LOCAL marks the image it loaded, not
//! its dependencies, which hides it from RTLD_DEFAULT, RTLD_NEXT and flat lookups
//! until a dlopen without it; RTLD_NOLOAD answers only what is already loaded.
//! Nothing is ever unloaded, so dlclose checks its handle and answers 0, and a
//! mach header never comes to name a second image.
//!
//! dlsym takes the C name and searches for it with a leading underscore, as
//! dyld does.  RTLD_DEFAULT searches the main executable and then every global
//! image in load order, RTLD_MAIN_ONLY the main executable alone, RTLD_NEXT the
//! images after the one holding the caller's return address and RTLD_SELF that
//! image first; a handle searches its image and then its dependencies breadth
//! first, or its image alone under RTLD_FIRST.  A plug-in bundle's imports from
//! the executable that loaded it carry the main-executable ordinal, and the
//! resolver answers those from the main image once every other place has
//! missed, as it does for a flat or weak lookup nothing else answered; before
//! that, no other image's import could bind to the main image at all.
//!
//! dladdr names a guest image's symbol from its symbol table, read out of the
//! mapped __LINKEDIT so that the name is guest memory, and an image with none -
//! every synthesized one - from its export trie, walked once into a sorted
//! table.  An address in no guest image is native memory, a data export's target
//! or a host framework's code, and the host's own dladdr answers it, with
//! strings and a base that are host addresses the identity map makes guest ones.
//!
//! dlerror is per thread, as POSIX and dyld make it.  Each thread keeps a buffer
//! in guest memory behind a pthread key whose destructor unmaps it; a message
//! stays readable until that thread's next failure, and dlerror answers it once.
//!
//! The image list is the main executable and then every image the loader holds,
//! synthesized libraries included, in load order.  x86 code walks it expecting
//! the libraries it links to be in it - a crash reporter naming libSystem, a
//! framework looking for its own header by name - and those libraries are the
//! synthesized images, so a list of guest dylibs alone would hide what the guest
//! believes it has linked, while listing the host's images would hand x86 code
//! arm64 headers.  An add-image callback registered late is called at once for
//! every image already listed, and then for each image a dlopen adds.  A
//! function the guest gives objc_addLoadImageFunc, which the Swift runtime uses
//! to find each image's Swift sections, is kept the same way and called with
//! each image's header: for those already listed when it is registered, and
//! then for each new image after its classes are defined and before its +load
//! methods run, which is where libobjc calls one.  It is never registered with
//! the native runtime, whose images are the host's.
//!
//! Chained fixups name an import by ordinal at every location that uses it, so
//! apply_fixups resolves each ordinal once and reuses the answer, and the
//! classic bind opcodes, which repeat a symbol across consecutive locations,
//! reuse the last answer when the symbol, library and weakness are unchanged.
//! A weak-coalescing bind is answered only from cache images that define weak
//! symbols, as dyld does; see src/cache.c.  Of those, only images already loaded
//! in the guest count, again as dyld does: it coalesces among the images loaded
//! so far, in load order, so a weak definition in a cache image nobody has
//! loaded never wins.  ocerz searched every cache image, and a library that
//! carries its own copy of a C++ template bound it to Apple's copy instead.
//! DXMT's winemetal.so statically links its own LLVM, and its 4481 weak binds
//! include `llvm::AnalysisManager<Module>::getResultImpl`, which Apple's libLLVM in
//! GPUCompiler.framework also exports; DXMT's shader compiler then ran Apple's
//! LLVM on its own LLVM's objects, read a garbage pointer, failed every shader,
//! and Metal aborted on the nil function it was handed (R.E.P.O., 2026-10-03).
//! The main program and its startup dependencies are bound before the set of
//! loaded images exists, so until then every cache image still counts, which
//! is what it was; OCERZ_WEAK_ALL_CACHE=1 keeps that for every bind.
//!
//! Some x86_64 libraries ship only in the Rosetta cryptex, and Intel code names
//! them by their system path: Metal opens /usr/lib/libMTLHud.dylib for its
//! performance HUD, and nothing exists there on disk.  In cache mode a dlopen
//! of an absolute path found neither in the cache nor on disk retries the same
//! path under /System/Volumes/Preboot/Cryptexes/Rosetta.
//!
//! A dylib built for macOS 10.5 or earlier has no compressed fixup information:
//! its pointers are fixed through local relocations, which are rebased by the
//! slide, external relocations, which add a symbol's address to the value in
//! place, and the indirect symbol table behind its lazy and non-lazy symbol
//! pointer sections.  On x86_64 a relocation's address counts from the first
//! writable segment.  ocerz applied none of this, so such a library kept every
//! pointer unslid and unbound, and Steam's steamloader.dylib, which Steam
//! injects into every game it launches, jumped to zero in its first call.
//!
//! DYLD_INSERT_LIBRARIES is honoured in cache mode: once the startup
//! initializers have run, each library it names is opened as the guest's dlopen
//! would, before the program's entry point.  src/main.c keeps the host's dyld
//! from acting on the same variable.

#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use core::ffi::{c_char, c_void};
#[allow(unused_imports)]
use core::sync::atomic::{
    AtomicBool, AtomicI8, AtomicI16, AtomicI32, AtomicI64, AtomicIsize, AtomicU8, AtomicU16, AtomicU32, AtomicU64,
    AtomicUsize,
};

/// C `OCERZ_TLV_TABLE_SLOT`.
pub const TLV_TABLE_SLOT: u64 = 0x1808u64;

/// C `OCERZ_ERRNO_SLOT`.
pub const ERRNO_SLOT: u64 = 0x1810u64;

/// C typedef `OcerzTrieVisit`.
pub type TrieVisit = Option<unsafe extern "C" fn(*mut c_void, *const c_char, u64, u64) -> i32>;

mod part1;
mod part2;
#[allow(unused_imports)]
pub use self::part1::*;
#[allow(unused_imports)]
pub use self::part2::*;
