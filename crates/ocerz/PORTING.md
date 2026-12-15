# Porting guide: the C tree to Rust

This crate is a module-for-module port of AArchX's C tree (`src/*.c`, `include/ocerz/*.h`, which stay in the
repository until the port is complete). The skeleton under `src/` was generated from the C with libclang: every C
function, static variable, type and constant already has its Rust declaration, with the exact signature, and the
body is `todo!("port <c name>")`. Porting a module means replacing those bodies (and `TODO(port)` placeholders)
with a faithful translation of the C.

`port-map.tsv` lists where every C symbol went (`c_name  rust_path  kind  origin`).

## What "faithful" means

- Behaviour is identical: same command line, the same `OCERZ_*` environment variables read at the same moments,
  the same messages to stderr byte for byte, the same exit codes, the same on-disk formats (translation cache
  records, `runtime/apis` databases), the same guest-visible results. The test gates compare output byte for byte.
- Keep the algorithms and the order of side effects. Do not "simplify" a heuristic, a threshold, a retry, an
  environment knob or a log line; each one exists because a real program needed it.
- Keep the C file's explanatory comments: the generated `//!` block at the top of each module is the C file's
  header comment; carry the comments inside functions over as `//` comments where they still apply.
- Structures read by generated arm64 code, assembly, the kernel or disk keep `#[repr(C)]` and their layout
  asserts. Never reorder their fields.

## Interface rules (several people port at once)

- `pub` items and, in split modules (`jit/`, `syscall/`, `dyld/`), `pub(super)` items are the shared contract.
  Do not rename them or change their parameter or return types: other modules are being ported against them at
  the same time. Allowed without asking: adding `extern "C"`, `#[unsafe(no_mangle)]`, `#[inline]`, `#[must_use]`,
  or making a function `unsafe`/safe when its callers in your own files are updated.
- If a signature is genuinely wrong (for example a `*mut c_char` that must be a different pointee), fix it and
  list the change in your final report so the integrator can fix other modules' calls.
- Private items (no `pub`) in a module you own entirely are yours: restructure freely, merge or split helpers,
  turn raw pointers into references or slices, return `Option`/`Result`.
- Only edit the files you were assigned (plus `crates/ocerz/tests/<your tests>.rs`). If you need a function from
  another module that is still `todo!()`, call it anyway; do not implement it yourself.

## Rust conventions

- Edition 2024, toolchain 1.100.1. Run `cargo fmt`, and keep `cargo clippy -p ocerz --all-targets` free of
  warnings in your files.
- `unsafe` only where needed, kept small, and every `unsafe { }` block carries a `// SAFETY:` comment saying why
  it is sound (clippy's `undocumented_unsafe_blocks` is on). Every `pub unsafe fn` has a `# Safety` section.
- C integer semantics: unsigned arithmetic that may wrap uses `wrapping_add`/`wrapping_sub`/`wrapping_mul`/
  `wrapping_shl`/`wrapping_shr`; a shift whose count may reach the width must be guarded (Rust panics in debug
  builds, C was undefined). Use `as` casts for the C conversions, deliberately.
- Globals: the skeleton made scalar globals atomics (use `Ordering::Relaxed` unless the C used `__atomic`
  builtins with a stronger order, then match it), pointer globals `AtomicPtr`, everything else
  `crate::util::RacyCell` (raw access with a SAFETY comment naming the lock or the single-threaded phase that
  makes it sound). `__thread` became `thread_local!` with `Cell`/`RefCell`.
- `static const` tables: the skeleton has a zeroed placeholder and a `TODO(port): initializer` line; write the
  real table. A table of strings becomes `&CStr` / `c"..."` literals where the type allows.
- Function-like macros in a `.c` file (`TODO(port): C function-like macro`) become `#[inline(always)] fn`s or a
  local `macro_rules!`.
- Environment: `crate::util::getenv(c"OCERZ_X")`, `crate::util::env_flag`, `crate::util::env_int` (same
  semantics as C `getenv`/`atoi`).
- Diagnostics: `fprintf(stderr, ...)` is `diag!(...)`; `OCERZ_LOG`/`OCERZ_TRACE`/`OCERZ_FATAL` are
  `ocerz_log!`/`ocerz_trace!`/`ocerz_fatal!`. They take Rust format strings: translate `%s`, `%llx`, `%d` etc.
  to the equivalent `{}`/`{:x}`/`{:#x}` so the output is byte-identical (`%016llx` is `{:016x}`, `%p` is
  `{:p}` but prints like C's `0x...`; check).
- `sigsetjmp(buf, 0)`/`siglongjmp` are `crate::recover::{call_with_recovery, jump, resume_context}`; read the
  module docs. Signal handlers are `extern "C" fn(c_int, *mut libc::siginfo_t, *mut c_void)`.
- System calls and libc: the `libc` crate. Mach calls and anything `libc` lacks: declare them in an
  `unsafe extern "C" { }` block in your module (Rust 2024 requires `unsafe extern`).
- Objective-C runtime: `objc2` (and its `ffi`), or raw `extern "C"` declarations for runtime internals.
- Assembly stays assembly (`src/asm/*.s`, pulled in with `global_asm!`); do not rewrite it.
- No new crate dependencies unless your assignment says so.

## Tests

The C unit harnesses (`tests/unit/test_<name>.c`) become integration tests `crates/ocerz/tests/<name>.rs`, one
`#[test]` per logical group of checks, the same checks and the same inputs (exhaustive loops stay exhaustive).
Tests that touch process-global emulator state take `common::serial()` (see `tests/common/mod.rs`) so they do not
run concurrently. The harnesses ran with `OCERZ_NO_ARM_EXEC=1`; `cargo xtask unit` sets it, and so must you when
running them directly: `OCERZ_NO_ARM_EXEC=1 cargo test -p ocerz --test <name>`.

The guest test binaries (`tests/guest/bin`) and the gate scripts (`tests/run_*.sh`) are unchanged; they run
`./ocerz`, which `cargo xtask build` produces.

## Build hygiene (disk is shared)

Use `CARGO_INCREMENTAL=0 CARGO_BUILD_JOBS=2`. Prefer `cargo check` while porting; build tests only when you run
them. Never run `cargo clean` on another worktree's target.

## Commits

Commit your work in your worktree branch with messages like `port: decode, flags and flags_live` and the trailer
`Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Do not push. Do not read or use the `origin/rust`
branch.
