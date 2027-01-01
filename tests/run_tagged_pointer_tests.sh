#!/usr/bin/env bash
# What native mode's stand-ins for arm64 tagged pointers must agree with,
# measured with no ocerz in the process: tests/tagged/tagged_equivalence.m is
# built for arm64 without ARC and run as itself.  Its own prose says what the
# five parts are; arguments are passed on, so `-v` prints every operation and
# `box`, `indexset`, `enum`, `weak` or `forward` selects a part.  It skips on a
# Mac that cannot run arm64 programs, where there are no arm64 tagged pointers
# to measure.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ "$(sysctl -n hw.optional.arm64 2> /dev/null || echo 0)" != 1 ]; then
    echo 'SKIP tagged pointer tests: not an arm64 Mac'
    exit 0
fi
work=$(mktemp -d /tmp/ocerz-tagged.XXXXXX)
trap 'rm -rf "$work"' EXIT
${CC:-clang} -arch arm64 -fno-objc-arc -O1 -Wall -Wextra -Wno-unused-parameter -Werror \
    -framework Foundation -o "$work/tagged_equivalence" tests/tagged/tagged_equivalence.m
"$work/tagged_equivalence" "$@"
