# Rust against C

AArchX was C until December 2026. This compares the last C version (`95aec7dc`) with the Rust port, on an M5 with macOS
27.2.1. `cargo xtask parity <C tree>` and `cargo xtask compare <C tree>` repeat the comparison.

## Tests

| Gate | C | Rust |
|---|---|---|
| Unit harnesses | 32 | 32, all passing |
| 32-bit harness | 773 checks, 551 in `carbon` mode | the same, 0 failed |
| Guest programs, interpreter and JIT | 150 / 150 each | 150 / 150 each |
| Interpreter against JIT | 111 / 0 | 111 / 0; i386 112 / 0 |
| Dynamic | 593 pass, 2 fail | 593 pass, the same 2 fail |
| Native | 115 / 0 | 115 / 0 |
| Native frameworks, formats, C++ | 72, 6 and 14 pass, 0 fail | the same |
| Native Swift, Swift overlays, cache Swift | 12, 15 and 11 pass, 0 fail | the same |
| 32-bit programs | 81 pass, 1 skipped | 81 pass, 1 skipped |
| AArchX.app | 47 / 0 | 47 / 0 |
| Dynamic under `-fex` | 486 pass, 109 fail | 488 pass, 107 fail: one test, in both modes, depends on timing |
| Native under `-fex` | 110 pass, 5 fail | the same tests |

The two dynamic failures are `dtest_jcc_gap_low` with and without the JIT: on macOS 27.2.1 it counts 59 faults, not 60.

`sdkgen` writes byte-identical databases for all 202 native libraries and the 32 i386 ones.

## The code the JIT makes

`OCERZ_JITDIS` dumps every block. Over the 111 guest programs (7,391 blocks), `ls`, `perl` and `xbench` (15,130) and the
ordered-memory programs (671), both JITs make the same instructions once addresses are left out. In 32-bit code one thing
differs on purpose: a leaf called in place has xmm0 to xmm7 saved around it, because Rust cannot be told to keep a
function off those registers.

## Speed

Wall-clock seconds, median of 3 interleaved runs (15 for `hello`), translation cache off.

| workload | C (s) | Rust (s) | Rust/C | Rosetta (s) | C and Rust output |
|---|---|---|---|---|---|
| xbench icall 50000000 | 0.389 | 0.389 | 1.00 | 0.394 | same |
| xbench jtab 50000000 | 0.399 | 0.401 | 1.00 | 0.448 | same |
| xbench depchain 100000000 | 0.206 | 0.206 | 1.00 | 0.229 | same |
| xbench brmiss 50000000 | 0.323 | 0.323 | 1.00 | 0.329 | same |
| xbench memcpy 9419374 | 0.304 | 0.302 | 0.99 | 0.301 | same |
| xbench str 57327629 | 0.386 | 0.392 | 1.02 | 0.381 | same |
| xbench hash 69779 | 0.391 | 0.390 | 1.00 | 0.391 | same |
| xbench idiv 250000000 | 0.300 | 0.300 | 1.00 | 0.304 | same |
| xbench fpsse 110048531 | 0.268 | 0.269 | 1.00 | 0.314 | same |
| xbench fpvec 488508 | 0.254 | 0.254 | 1.00 | 0.308 | same |
| xbench chase 107695501 | 0.273 | 0.273 | 1.00 | 0.271 | same |
| xbench qsort 143 | 0.407 | 0.407 | 1.00 | 0.410 | same |
| xbench leafcall 115176611 | 0.176 | 0.176 | 1.00 | 0.351 | same |
| xbench mixed 312576 | 0.269 | 0.269 | 1.00 | 0.331 | same |
| xbench vm 500000 | 0.210 | 0.210 | 1.00 | 0.242 | same |
| xbench x87 20000 | 0.057 | 0.057 | 1.00 | 0.961 | same |
| xbench x87pc24 20000 | 0.079 | 0.078 | 1.00 | 0.961 | same |
| hello (startup) | 0.002 | 0.002 | 1.06 | 0.003 | same |

The time goes into the code the JIT makes, so the translator's language shows little.

## Memory

Peak memory in MB, median of 3 runs of `/usr/bin/time -l`. "Footprint" is macOS's peak memory footprint; "resident" also
counts shared pages. Rosetta's figures leave out the translation macOS does in a daemon.

| workload | C footprint | Rust footprint | Rosetta footprint | C resident | Rust resident | Rosetta resident |
|---|---|---|---|---|---|---|
| hello, static | 4.9 | 4.5 | 0.3 | 6.4 | 6.5 | 0.3 |
| xbench hash | 7.2 | 6.8 | 0.3 | 8.7 | 8.8 | 0.3 |
| xbench chase | 8.0 | 7.7 | 0.8 | 9.6 | 9.8 | 0.8 |
| xbench vm | 8.0 | 7.6 | 0.3 | 9.4 | 9.7 | 0.5 |
| xbench mixed | 8.0 | 7.7 | 0.3 | 9.6 | 9.8 | 0.3 |
| xbench_dyn hash, dynamically linked | 29.2 | 28.6 | 2.5 | 35.2 | 35.3 | 3.2 |
| /bin/ls, a system program | 32.4 | 31.9 | 2.6 | 38.8 | 39.0 | 3.3 |

## Size and build

| | C | Rust |
|---|---|---|
| `ocerz` | 3.5 MB (3.0 MB stripped) | 6.7 MB (5.4 MB stripped) |
| Clean build of the translator | 6 s (`make -j8`) | about 40 s (release: fat LTO, one codegen unit) |
| Translator source, lines | 135,668 | 187,138 |
| `unsafe` | n/a | 3,073 of 6,563 functions, 4,947 blocks |

The release profile unwinds on a panic, because a native exception has to unwind through Rust frames. A Rust panic still
ends the process, through a hook `ocerz` installs as it starts.
