# AArchX, for whoever works on it next

AArchX (binary `ocerz`) runs x86-64 and i386 macOS programs on Apple silicon by translating them to arm64. It is a
Cargo workspace, edition 2024, toolchain pinned in `rust-toolchain.toml`. It was C until December 2026; the last C
version is commit `95aec7dc`.

## Layout

| Path | What it is |
|---|---|
| `crates/ocerz` | the translator: library, `ocerz`, `ocerz-umbrella` |
| `crates/ocerz/tests` | the unit harnesses |
| `crates/ocerz/fex/shim.cpp` | the C++ FEXCore's classes require, for `-fex` |
| `crates/ocerz-devtools` | `diff32`, `i386diff`, `decodiff`, `dec32probe` |
| `crates/sdkgen` | `sdkgen`, `steamgen`: the API databases' generators |
| `crates/aarchx-app` | AArchX.app and its icon |
| `xtask` | `cargo xtask`: every build and test task |

Every module opens with what it owns and why it has the shape it has. `docs/architecture.md` is the overview.

## Commands

`cargo xtask` alone lists the tasks. The ones used daily:

```bash
cargo xtask build
```

```bash
cargo xtask unit
```

```bash
cargo xtask check
```

`build` copies `ocerz` and `ocerz-umbrella` to the repository root, where every `tests/*.sh` gate expects them. `check`
takes about half an hour; `cargo xtask check-m32` is the 32-bit half. `runtime/apis` and `runtime/apis32` are generated
from the Mac's own SDK (`cargo xtask apis`, `apis32`) and never committed.

`-fex` needs a FEXCore built by `tools/fex-build.sh <dir>`:

```bash
FEX_DIR=<dir> cargo xtask build
```

Ask before running what downloads: `guest-cxx`, `guest-swift`, `steam32`, `tools/fetch_guest32_*.sh`.

## Conventions

- `cargo fmt --check` and `cargo clippy --workspace --all-targets -- -D warnings` stay clean, and so does `cargo doc`.
- `#[repr(C)]` with `const` offset asserts for anything generated code or assembly reads.
- `unsafe` blocks are small and say in a `// SAFETY:` comment why they are sound.
- Command line, `OCERZ_*` variables, messages, on-disk formats and exit codes are an interface: scripts and the tests
  read them.

## Things that already bit

- Release builds use `panic = "unwind"`: a native exception unwinds through Rust frames. `cli::main` installs a hook that
  aborts on a Rust panic. `panic = "abort"` breaks 32-bit Objective-C exceptions.
- `ocerz` must not link Foundation or CoreFoundation, not even through a crate: they fix the main bundle as they load,
  before ocerz can point it at the guest's. `objc2` links Foundation, so the translator does without it.
- The weak libSystem link arguments in `build.rs` apply to the `ocerz` binary only.
- C structs with trailing alignment: `CatInfo` records are 148 bytes apart in the guest, not `size_of` (152).
- Rust does not preserve struct padding through by-value passing; tests that compare bytes need explicit padding fields.
- Harnesses that need the main thread are `harness = false` in `crates/ocerz/Cargo.toml`.
- Keep one SDK version under `runtime/apis/macos`: `native_kept` edits the first it finds, not the one in use.
- The JIT's output is deterministic apart from addresses: `OCERZ_JITDIS=<file>` before and after a change shows exactly
  what the change did to the code.

## Known failures

- `dtest_jcc_gap_low` (both modes) on macOS 27.2.1: it counts 59 faults, not 60. The C version fails it too.
- 60 of the 202 coverage baselines under `tools/sdkgen/baseline` predate the macOS 27.2 SDK.
- `-fex` passes 488 of the 595 dynamic tests and 110 of the 115 native ones, the same ones as the C version did. In
  about one run in sixty it lets two threads see a store late (`dtso_narrow`).
- The Swift suites skip without `cargo xtask guest-swift` and `guest-swift-overlays`, so run them where that runtime is.
- `steamgen` has not been run on Valve's own headers since the port (a 50 MB download).
