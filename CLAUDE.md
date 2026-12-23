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
| `crates/ocerz/tests` | the C unit harnesses | 31 ported; `m32` partly |
| `crates/ocerz-devtools` | `diff32`, `i386diff`, `decodiff`, `dec32probe` | only `diff32` ported |
| `crates/sdkgen` | `sdkgen`, `steamgen` | modules ported, both programs are stubs |
| `crates/aarchx-app` | AArchX.app | `main.rs` and `aarchx-icon.rs` are stubs |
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

`runtime/apis` and `runtime/apis32` are generated and not committed. `runtime/apis` comes from `cargo xtask apis`
(still the C `sdkgen`, through `tools/sdkgen.sh`). `runtime/apis32` comes from `make apis32`. The apidb, bridge,
vdylib, syscall and similar tests need `runtime/apis`.

The 32-bit gates:

```bash
bash tests/run_m32_tests.sh
```

```bash
bash tests/m32/dbcheck.sh
```

To compare with C, keep a second checkout of `main` built with `make` next to this one.

## State of the gates

| Gate | Rust | C (`main`) |
|---|---|---|
| `cargo test --workspace` (32 harnesses) | all pass | `make unit` |
| `tests/m32` partial harness | 370 checks, 0 failed | full harness: 771, plus 488 in `carbon` mode |
| `run_m32_tests.sh` | 76 pass, 0 fail, 4 skip | same |
| `run_guest_tests.sh` | 150/150 | same |
| `run_native_tests.sh` | 115/0 | same |
| `run_dynamic_tests.sh` | 587 pass, 8 fail | the same 8 fail |
| `run_diff32.sh` | 40044/0 | |
| `cargo fmt --check` | clean | |
| `cargo clippy` | runs, ~700 warnings (`-D warnings` would fail) | |
| `cargo doc` | 145 warnings/errors lines | |

The 8 dynamic failures (`dnative_afp-keep` x2, `dobjc_fastcall-native` x4, `dobjc_fastcall_low` x2) fail in C too on
this Mac. Guest `--no-jit`, diff, guest-library, native-format, native-framework and native-cache-swift passed, but
before the last panic-strategy change; rerun them. Never run here: native cxx, swift and swift-overlay (they need
downloads), `run_app_tests.sh` (app not ported), `-fex`.

Performance and size against C: `docs/rust-vs-c.md`.

## What is left, in order

1. **Finish `crates/ocerz/tests/m32`** (from `tests/unit/test_m32.c`). The `m32_controls`, `m32_cl`, `m32_steam`,
   `m32_atsu` and `m32_qd` modules were written last and have had little or no execution.
   - Missing from the default run: tsearch, positional, map_table, sF, removed_calls, opencl, sdl_shims, game_libs,
     image_order, queues, gl_buffers, unix_calls, signals, iret32, thread_stacks, syscall, fault_handlers.
   - The whole `carbon` run: menus_controls, carbon, db_shapes, objc_pairs, objc1_strings, fstreams, display_modes,
     data_provider, encoding_cache, posix_spawn (and the `spawned` child mode in `main`).
   - `graphics.rs` already has `test_agl`, `test_event_params`, `test_float_arrays` and `view_pixel` for that run;
     they are not called yet. Drop the `allow(dead_code)` in `main.rs` when they are.
2. `sdkgen` and `steamgen` programs. Their output must match the C generator's `runtime/apis` byte for byte. Then
   point `tools/sdkgen.sh` and `tools/steamgen.sh` at them.
3. `aarchx-app`: write `main.rs` and `aarchx-icon.rs`. The modules beside them (`crossover`, `dispatch`, `locate`,
   `macho`, `ns`, `update`) are not declared by any `mod`, so **they have never been compiled**. Then
   `tests/run_app_tests.sh`.
4. `i386diff`, `decodiff`, `dec32probe`, and the scripts that still compile `src/decode.c`
   (`tools/i386diff.sh`, `decodiff-cmp.sh`, `dec32-cmp.sh`).
5. FEX: `crates/ocerz/src/fex.rs` is only a doc comment and `crates/ocerz/fex/shim.cpp` does not exist, so
   `--features fex` does not build. Plan: a thin C++ shim for FEXCore's subclassing API, everything else Rust.
6. xtask: add `check-m32`, `apis32`, `app`, `diff32`, `i386diff`, `parity` (every non-static C function has a Rust
   counterpart; every `OCERZ_*` name and user-visible message survives), `compare`.
7. Delete the C tree, update README and `docs/`, make `clippy -D warnings` and `cargo doc` clean (includes the
   clashing `clock_gettime_nsec_np` and `scalbn` declarations and the missing `// SAFETY:` comments).
8. Rerun every gate, update `docs/rust-vs-c.md`, then do the branch replacement and PR described above.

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
