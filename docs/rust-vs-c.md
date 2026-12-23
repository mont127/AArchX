# Rust port against the C tree

Measured on the unfinished `rust-rewrite` branch against `main` (95aec7dc), same Mac (M2, macOS 27), same day.
What is not ported yet is listed in `CLAUDE.md`.

## Tests

| Gate | C | Rust |
|---|---|---|
| Unit harnesses | 32 | all ported, passing |
| `test_m32` (M5, macOS 27.2.1) | 773 checks, 551 in `carbon` mode, 0 failed | the same |
| `sdkgen`, 202 libraries and 32 for i386 | | output byte-identical |
| `run_app_tests.sh` | 47/0 | 47/0 |
| `run_m32_tests.sh` | 76 pass, 0 fail, 4 skip | 76 pass, 0 fail, 4 skip |
| `run_guest_tests.sh` | 150/150 | 150/150 |
| `run_native_tests.sh` | 115/0 | 115/0 |
| `run_dynamic_tests.sh` | 587 pass, 8 fail | 587 pass, the same 8 fail |

Not run: native cxx, swift and swift-overlay suites (their runtimes need downloads), `-fex`.

## Speed

Wall-clock seconds, median of 7 interleaved runs (15 for `hello`), translation cache off.
`jtab` and `fpvec` were measured again with 60 runs: the first pass had put them at 0.84 and 1.11, which was noise
from other work on the machine.

| workload | C (s) | Rust (s) | Rust/C | Rosetta (s) | C and Rust output |
|---|---|---|---|---|---|
| xbench icall 50000000 | 0.474 | 0.457 | 0.96 | 0.490 | same |
| xbench jtab 50000000 (60 runs) | 0.462 | 0.462 | 1.00 | 0.517 | same |
| xbench depchain 100000000 | 0.265 | 0.264 | 1.00 | 0.305 | same |
| xbench brmiss 50000000 | 0.386 | 0.387 | 1.00 | 0.458 | same |
| xbench memcpy 9419374 | 0.443 | 0.407 | 0.92 | 0.435 | same |
| xbench str 57327629 | 0.501 | 0.502 | 1.00 | 0.500 | same |
| xbench hash 69779 | 0.505 | 0.499 | 0.99 | 0.494 | same |
| xbench idiv 250000000 | 0.440 | 0.438 | 1.00 | 0.434 | same |
| xbench fpsse 110048531 | 0.413 | 0.414 | 1.00 | 0.500 | same |
| xbench fpvec 488508 (60 runs) | 0.497 | 0.497 | 1.00 | 0.512 | same |
| xbench chase 107695501 | 0.522 | 0.503 | 0.96 | 0.503 | same |
| xbench qsort 143 | 0.500 | 0.499 | 1.00 | 0.499 | same |
| xbench leafcall 115176611 | 0.253 | 0.253 | 1.00 | 0.493 | same |
| xbench mixed 312576 | 0.478 | 0.478 | 1.00 | 0.466 | same |
| xbench vm 500000 | 0.319 | 0.318 | 1.00 | 0.315 | same |
| xbench x87 20000 | 0.070 | 0.070 | 0.99 | 1.399 | same |
| xbench x87pc24 20000 | 0.106 | 0.106 | 1.00 | 1.431 | same |
| hello (startup) | 0.003 | 0.003 | 1.05 | 0.002 | same |

The Rust build keeps the C build's speed. Both engines spend their time in the code they generate, so the language of
the translator shows little.

## Memory

Peak memory in MB, median of 7 runs from `/usr/bin/time -l`, translation cache off. "Footprint" is macOS's peak
memory footprint; "resident" is the maximum resident set size, which also counts shared pages.

| workload | C footprint | Rust footprint | Rosetta footprint | C resident | Rust resident | Rosetta resident |
|---|---|---|---|---|---|---|
| hello, static | 4.8 | 4.5 | 0.3 | 6.1 | 6.2 | 0.3 |
| xbench hash (small heap) | 7.0 | 6.7 | 0.3 | 8.4 | 8.5 | 0.3 |
| xbench chase (pointer chasing) | 8.0 | 7.6 | 0.8 | 9.3 | 9.5 | 0.8 |
| xbench vm (mmap churn) | 7.9 | 7.5 | 0.3 | 9.1 | 9.3 | 0.5 |
| xbench mixed | 7.9 | 7.6 | 0.3 | 9.2 | 9.5 | 0.3 |
| xbench jtab | 6.7 | 6.3 | 0.3 | 7.9 | 8.1 | 0.5 |
| xbench_dyn hash, dynamically linked | 29.1 | 28.7 | 2.3 | 34.9 | 35.4 | 3.1 |
| /bin/ls, system x86_64 binary | 32.0 | 31.7 | 2.4 | 38.2 | 38.7 | 3.2 |
| perl -e 1 | 40.1 | 39.7 | 2.9 | 49.1 | 49.5 | 4.7 |
| perl, 200k-entry hash | 91.9 | 92.0 | 43.6 | 100.8 | 101.7 | 45.6 |

C and Rust use the same memory: the footprints are within 0.5 MB of each other (Rust the lower), and Rust's
resident size is up to 0.9 MB higher. The output matched on every row. Rosetta's figures leave out the
translation work macOS does in its own daemon, so they are not a like-for-like total.

## Size and build

| | C | Rust |
|---|---|---|
| `ocerz` binary | 3.5 MB (3.0 MB stripped) | 6.9 MB (5.6 MB stripped) |
| Clean build of the translator | 6 s (`make -j8`) | 58 s (release: fat LTO, one codegen unit) |
| Translator source, lines | 135,668 (`src`, `include`) | 191,969 (`crates/ocerz/src`, rustfmt-formatted) |
| `unsafe` blocks, all crates | n/a | about 5,000 |
| Third-party code | vendored dlmalloc | `libc`, `mach2`, `objc2`, `block2`, `dlmalloc` |

## One behaviour difference in the build

The release profile uses `panic = "unwind"`, because a native exception has to unwind through Rust frames. A Rust
panic still aborts, through a panic hook installed by `ocerz`'s entry point.
