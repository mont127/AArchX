//! AArchX (`ocerz`): runs x86-64 and i386 macOS programs on Apple silicon.
//!
//! The guest program is mapped into this process, its instructions are decoded ([`decode`]), interpreted
//! ([`interp`]) or translated to arm64 ([`jit`]), and everything the guest believes is the operating system is
//! answered here: the Mach-O loader ([`loader`]), a dynamic linker ([`dyld`]), system calls ([`syscall`]), and in
//! native mode bridges into the Mac's own arm64 frameworks ([`bridge`], [`objcbridge`], [`abi`]). The 32-bit
//! side lives in the `m32*` modules. `docs/architecture.md` gives the whole picture; every module opens with the
//! prose explaining what it does and why it has the shape it has.
//!
//! This crate is a port of the C tree, module for module: `src/<name>.c` became `src/<name>.rs` (`main.c` became
//! [`cli`]), and `port-map.tsv` lists where each C symbol went.
// Skeleton phase of the port: stubs keep their parameters and items until their bodies land.
#![allow(dead_code, unused_variables, unused_imports, unused_mut)]
#![allow(clippy::missing_safety_doc, clippy::not_unsafe_ptr_arg_deref)]

pub mod a64emit;
pub mod abi;
pub mod abicall;
pub mod apidb;
pub mod blocks;
pub mod bridge;
pub mod bundle;
pub mod cache;
pub mod cache_holder;
pub mod cacheguest;
pub mod cli;
pub mod complexdiv;
pub mod cpu;
pub mod decode;
pub mod dyld;
pub mod dyldapi;
pub mod fex;
pub mod flags;
pub mod flags_live;
pub mod globals;
pub mod interp;
pub mod interp_common;
pub mod interp_ext;
pub mod interp_sse;
pub mod jit;
pub mod leaf;
pub mod loader;
pub mod m32;
pub mod m32_agl;
pub mod m32_atsu;
pub mod m32_audio;
pub mod m32_blocks;
pub mod m32_bridge;
pub mod m32_callback;
pub mod m32_carbon;
pub mod m32_catch;
pub mod m32_cf;
pub mod m32_cg;
pub mod m32_cl;
pub mod m32_controls;
pub mod m32_cross;
pub mod m32_db;
pub mod m32_dyld;
pub mod m32_fstream;
pub mod m32_gl;
pub mod m32_handle;
pub mod m32_image;
pub mod m32_iokit;
pub mod m32_leaf;
pub mod m32_libsystem;
pub mod m32_mem;
pub mod m32_objc;
pub mod m32_objc_exc;
pub mod m32_objc_types;
pub mod m32_objcrt;
pub mod m32_qd;
pub mod m32_selfload;
pub mod m32_sig;
pub mod m32_stdio;
pub mod m32_steam;
pub mod m32_thread;
pub mod m32_tsearch;
pub mod m32_unwind;
pub mod m32_zlib;
pub mod macho;
pub mod machx;
pub mod mem;
pub mod mode;
pub mod objcbridge;
pub mod objcclass;
pub mod objcguard;
pub mod prelude;
pub mod recover;
pub mod report;
pub mod stack;
pub mod sys_raw;
pub mod sysbridge;
pub mod syscall;
pub mod syslink;
pub mod tcache;
pub mod types;
pub mod util;
pub mod vdylib;
pub mod version;
pub mod vm;
pub mod x87;
