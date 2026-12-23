#!/bin/sh
# i386diff.sh [tree] [extra args for tools/i386diff.py]
#
# The 32-bit decode gate. Builds the tree's i386diff (crates/ocerz-devtools),
# sweeps, and compares every probe against capstone
# CS_MODE_32. Prints a classified summary and a coverage percentage.
#
#   tools/i386diff.sh                     # this tree, full 2^24 + 2^16 sweep
#   tools/i386diff.sh . --quick           # 2-byte openings only, ~2s
#   tools/i386diff.sh . --mode 64         # calibration: ocerz is known-good in
#                                         # 64-bit, so anything this reports is
#                                         # a gap in the harness, not in ocerz
#   tools/i386diff.sh . --min-coverage 95 # use as a pass/fail CI gate
#   tools/i386diff.sh . --by-opcode       # per-opcode coverage table
#
# Companion gate, and the one that must stay green at all times:
#   tools/decodiff-cmp.sh <pristine> <patched>   -> "IDENTICAL"
# i386diff says how much 32-bit works; decodiff says 64-bit did not move. A
# decode patch is only acceptable if BOTH are satisfied.
#
# cargo brings the tool up to date every time, so this never measures an older
# tree.
set -e

HERE=$(cd "$(dirname "$0")" && pwd)
TREE="${1:-$(dirname "$HERE")}"
[ $# -gt 0 ] && shift
TREE=$(cd "$TREE" && pwd)
W="${TMPDIR:-/tmp}/i386diff.$$"
mkdir -p "$W"
trap 'rm -rf "$W"' EXIT

"${CARGO:-cargo}" build --quiet --release --locked --manifest-path "$TREE/Cargo.toml" -p ocerz-devtools --bin i386diff
cp "$TREE/target/release/i386diff" "$W/i386diff"

QUICK=""
MODE=32
prev=""
for a in "$@"; do
    case "$a" in --quick) QUICK="quick" ;; esac
    case "$prev" in --mode) MODE="$a" ;; esac
    prev="$a"
done

"$W/i386diff" sweep "$MODE" "$W/ocerz.bin" $QUICK
exec python3 "$HERE/i386diff.py" --harness "$W/i386diff" --recs "$W/ocerz.bin" "$@"
