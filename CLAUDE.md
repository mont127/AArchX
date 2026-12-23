# AArchX: Rust rewrite, handoff notes

AArchX (binary `ocerz`) translates x86-64 and i386 macOS programs to arm64. The branch `rust-rewrite` ports the C tree
on `main` to Rust. **The port is not finished.** This file says where it stands and what is left.

## The task

Rewrite AArchX entirely in Rust from the C code on `main`, following Rust and Cargo conventions, on the latest
toolchain and crate versions; make everything work; compare with the C version; replace the `rust` branch with the new
one and open a PR to `main`.

- Do not read the old `origin/rust` branch. It is outdated; port from `main`.
- `origin/rust` (at `9e7a62dc`) has not been touched. Replace it only once the port is finished:
  `git push --force-with-lease=rust:9e7a62dc origin rust-rewrite:rust`
- After that, open the final PR from `rust` (and close the draft from `rust-rewrite`), and comment on PR #10
  (a fork's PR into `rust`) linking the new one, then close it.
- The owner asked for the work to be done sequentially, without subagents, because of usage limits.
- Ask before downloading anything (`make guest-cxx`, `make guest-swift`, `tools/fetch_guest32_*.sh`, `make steam32`).

## Layout

Cargo workspace, edition 2024, toolchain pinned in `rust-toolchain.toml` (1.100.1).

| Path | What it is | State |
|---|---|---|
| `crates/ocerz` | the translator: library, `ocerz`, `ocerz-umbrella` | ported (FEX excepted) |
| `crates/ocerz/tests` | the C unit harnesses | ported |
| `crates/ocerz-devtools` | `diff32`, `i386diff`, `decodiff`, `dec32probe` | only `diff32` ported |
| `crates/sdkgen` | `sdkgen`, `steamgen` | ported |
| `crates/aarchx-app` | AArchX.app and its icon | ported |
| `xtask` | `cargo xtask build\|unit\|guest\|check\|apis` | missing tasks, below |
| `src/`, `include/`, `tests/unit/`, `tools/*.c`, `Makefile` | the C tree | still present, remove last |

Each `crates/ocerz/src/<name>.rs` is the port of `src/<name>.c` (large ones are split into directories).
`cargo xtask build` builds release and copies `ocerz` and `ocerz-umbrella` to the repository root, where every
`tests/*.sh` gate expects them.

## Commands

```bash
cargo xtask build
```

```bash
OCERZ_NO_ARM_EXEC=1 cargo test --workspace
```

```bash
cargo xtask apis
```

`runtime/apis` and `runtime/apis32` are generated and not committed: `cargo xtask apis` and `cargo xtask apis32` run
`crates/sdkgen` through `tools/sdkgen.sh`, several libraries at once. The apidb, bridge,
vdylib, syscall and similar tests need `runtime/apis`.

The 32-bit gate (the databases, the harness's `carbon` half, the i386 programs):

```bash
cargo xtask check-m32
```

To compare with C, keep a second checkout of `main` built with `make` next to this one.

## State of the gates

| Gate | Rust | C (`main`) |
|---|---|---|
| `cargo test --workspace` (32 harnesses) | all pass | `make unit` |
| `tests/m32` harness | 773 checks, 551 in `carbon` mode, 0 failed | the same counts |
| `run_m32_tests.sh` | 76 pass, 0 fail, 4 skip | same |
| `run_guest_tests.sh` | 150/150 | same |
| `run_native_tests.sh` | 115/0 | same |
| `run_dynamic_tests.sh` | 587 pass, 8 fail | the same 8 fail |
| `run_diff32.sh` | 40044/0 | |
| `cargo fmt --check` | clean | |
| `cargo clippy` | runs, ~700 warnings (`-D warnings` would fail) | |
| `cargo doc` | 145 warnings/errors lines | |

The 8 dynamic failures (`dnative_afp-keep` x2, `dobjc_fastcall-native` x4, `dobjc_fastcall_low` x2) fail in C too on
the Mac the port was written on. On an M5 with macOS 27.2.1 (2026-12-23) those pass and `dtest_jcc_gap_low` fails in
both modes, in C as well: it counts 59 faults, not 60. Guest `--no-jit`, diff, guest-library, native-format,
native-framework and native-cache-swift pass there since the panic-strategy change. Keep one SDK version under
`runtime/apis/macos`: `native_kept` edits the first it finds, not the one in use. Never run here: native cxx, swift
and swift-overlay (they need downloads), `-fex`.

`sdkgen` against the C one, macOS 27.2 SDK: the `.api`, `.objc32`, `.coverage` and `.layouts` files and every message
are byte-identical for all 202 libraries and the 32 i386 ones, as are the errors of 38 broken configurations.
`steamgen` matches on made-up headers; it has not been run on Valve's, which are a 50 MB download.

`cargo xtask app` builds AArchX.app. `run_app_tests.sh` passes 47 of 47 (one skipped where AArchX is installed). Its
window was compared with the Objective-C app's off screen, both driven through the same steps by a library loaded into
them: menus, views, layout, alerts, runs, logs, settings, drops, the CrossOver sheet and twelve update cases came out
the same, and the pictures of the window and the icon are the same pixels.

Performance and size against C: `docs/rust-vs-c.md`.

## What is left, in order

1. `i386diff`, `decodiff`, `dec32probe`, and the scripts that still compile `src/decode.c`
   (`tools/i386diff.sh`, `decodiff-cmp.sh`, `dec32-cmp.sh`).
2. FEX: `crates/ocerz/src/fex.rs` is only a doc comment and `crates/ocerz/fex/shim.cpp` does not exist, so
   `--features fex` does not build. Plan: a thin C++ shim for FEXCore's subclassing API, everything else Rust.
3. xtask: add `diff32`, `i386diff`, `parity` (every non-static C function has a Rust
   counterpart; every `OCERZ_*` name and user-visible message survives), `compare`.
4. Delete the C tree, update README and `docs/`, make `clippy -D warnings` and `cargo doc` clean (includes the
   clashing `clock_gettime_nsec_np` and `scalbn` declarations and the missing `// SAFETY:` comments).
5. Rerun every gate, update `docs/rust-vs-c.md`, then do the branch replacement and PR described above.

## Conventions

- Behaviour-identical: same CLI, `OCERZ_*` variables, stderr messages, on-disk formats, exit codes.
- `#[repr(C)]` with `const` offset asserts for anything generated code or assembly reads.
- `unsafe extern "C"` only at FFI, JIT and signal boundaries.

## Things that already bit

- Release builds must use `panic = "unwind"`: a native exception unwinds through Rust frames. `cli::main` installs a
  hook that aborts on a Rust panic. `panic = "abort"` breaks 32-bit Objective-C exceptions.
- The weak libSystem link arguments in `build.rs` apply to the `ocerz` binary only.
- C structs with trailing alignment: `CatInfo` records are 148 bytes apart in the guest, not `size_of` (152).
- Rust does not preserve struct padding through by-value passing; tests that compare bytes need explicit padding
  fields.
- Harnesses that need the main thread are `harness = false` in `crates/ocerz/Cargo.toml`.
