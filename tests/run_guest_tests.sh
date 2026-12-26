#!/usr/bin/env bash
# Runs every prebuilt guest binary under ./ocerz and diffs stdout against its
# golden.
#
# The same binaries are run several ways, because each configuration reaches
# code the others cannot. The ordered-memory (multi-observer) model sends the
# RMW and atomic emitters down the LSE and ldapr/stlr paths, so the tests that
# exercise them are run again under OCERZ_NO_PLAIN_MEM=1. A tiny code arena
# makes almost every block run through the interpreted-block path, which is
# where a superblock side exit taken mid-block must stop the block -- the bug
# fixed 2026-08-17, where the rest of the block ran on after a taken jcc, was
# crashing roughly 1 in 150 wine runs. A 512 KB arena puts ~650k blocks through
# that path.
#
# Exact x86 NaN results come from two different places. On a processor with
# FPCR.AH the JIT emits SSE arithmetic bare and the hardware produces them; on
# one without, the JIT checks results and replays a batch through the
# interpreter when a NaN appears. The main pass runs whichever the machine
# selects, so where sysctl reports FEAT_AFP it is the hardware the goldens judge. The
# NaN tests are therefore run twice more with OCERZ_NO_AFP=1, once as they are
# and once with OCERZ_FPB_FORCEREPLAY=1 making every check take its replay arm,
# so the translated checks stay covered on a machine that no longer needs them.
#
# The dynamic-mode case is a real Mach-O from the x86_64 shared cache world:
# the synthetic guests all run in plain/static mode, so it is the only test
# here that exercises the commpage guard, dyld-cache-sized block counts and the
# hostwq path. It is skipped, not counted, when no x86_64 Wine is installed.
#
# Note that insn_count only ticks in the interpreter, so a fully-JITed loop
# never reaches an ICOUNT.

set -u
export OCERZ_TCACHE="${OCERZ_TCACHE:-off}"

REPO_ROOT="$(cd "$(dirname "$0")/.." && pwd)"
OCERZ="$REPO_ROOT/ocerz"
GUEST_DIR="tests/guest"
BIN_DIR="$GUEST_DIR/bin"
EXPECT_DIR="$GUEST_DIR/expect"
TIMEOUT_SECS=120

JIT_FLAG=""
if [ "${1:-}" = "--no-jit" ]; then
    JIT_FLAG="-no-jit"
    shift
fi

if [ ! -x "$OCERZ" ]; then
    echo "error: ocerz binary not found or not executable at $OCERZ" >&2
    echo "build it first with: make ocerz" >&2
    exit 2
fi

TIMEOUT_BIN=""
if command -v timeout >/dev/null 2>&1; then
    TIMEOUT_BIN="timeout"
elif command -v gtimeout >/dev/null 2>&1; then
    TIMEOUT_BIN="gtimeout"
fi

run_with_timeout() {
    local out_file="$1"
    local err_file="$2"
    shift 2
    if [ -n "$TIMEOUT_BIN" ]; then
        "$TIMEOUT_BIN" "${TIMEOUT_SECS}s" "$@" >"$out_file" 2>"$err_file"
        return $?
    fi
    "$@" >"$out_file" 2>"$err_file" &
    local pid=$!
    local waited=0
    while kill -0 "$pid" 2>/dev/null; do
        if [ "$waited" -ge "$TIMEOUT_SECS" ]; then
            kill -TERM "$pid" 2>/dev/null
            sleep 1
            kill -KILL "$pid" 2>/dev/null
            wait "$pid" 2>/dev/null
            return 124
        fi
        sleep 1
        waited=$((waited + 1))
    done
    wait "$pid"
    return $?
}

declare -a NAMES=(hello exit42 args alu branches strings fib sse mmap_test fileio memstress longblock signal_test signal_jump0 rip_test stack_test popmem_test fault_regs fault_resume fault_chain callret_fault imul_flags interrupt_test ras_stress link_spin fault_link fault_xlive fork_order fork_exec shared_order unaligned_order jit_ops jit_div jit_sse jit_cvt jit_sse2 nan_rules jit_mul jit_scan jit_rmw jit_bt jit_movq jit_narrow jit_misc2 jit_misc3 jit_align jit_align2 jit_nanabs jit_divtrap sigmask_test int3_test sse42_test rsp_ops fcntl_locks cvt_nan_batch fp_loop_nan fpb_defer_nan cvt_merge_nan machdep_rdx ret_flags mov_sreg far_sel_bits filemap_private bigenv stack_align jcc_chain_rec atomic_unaligned lddqu jcc_gap_fuse smc pop_rsp_mem enter_leave avx_basic avx_jit sse_int_jit avx_sse128 avx_fp_jit simd_misc_jit bmi_jit avx_cmpblend_jit fpb_loop_nan fpb_undo_nan fault_xmm_pair vzeroupper_flag fault_lane movnt_stores punpck_qdq movhlpd side_exit_l0 xorpd_movhpd xf_epilogue tso_forms simd_pack_jit mmx_jit pair_flags cont_place cont_fork cont_spin jit_flags_mem jit_btsmem jit_btsmem_ord jit_cvtround jit_ssefp jit_flagops jit_avxlane jit_avxperm)

expected_exit() {
    case "$1" in
        exit42) echo 42 ;;
        *) echo 0 ;;
    esac
}

test_args() {
    case "$1" in
        args) echo "one two three" ;;
        *) echo "" ;;
    esac
}

test_env() {
    case "$1" in
        interrupt_test) echo "OCERZ_TEST_ASYNC_STOP_MS=200" ;;
        link_spin) echo "OCERZ_TEST_ASYNC_STOP_MS=200" ;;
        cont_spin) echo "OCERZ_TEST_ASYNC_STOP_MS=200" ;;
        jit_btsmem_ord) echo "OCERZ_NO_PLAIN_MEM=1" ;;
        *) echo "" ;;
    esac
}

PASS=0
FAIL=0
ACTUAL_OUT="$(mktemp /tmp/ocerz_guest_actual.XXXXXX)"
ACTUAL_ERR="$(mktemp /tmp/ocerz_guest_stderr.XXXXXX)"
trap 'rm -f "$ACTUAL_OUT" "$ACTUAL_ERR"' EXIT

for name in "${NAMES[@]}"; do
    bin="$BIN_DIR/$name"
    golden="$EXPECT_DIR/$name.out"
    if [ ! -x "$bin" ]; then
        echo "FAIL $name (missing binary $bin; run: make -C tests/guest)"
        FAIL=$((FAIL + 1))
        continue
    fi
    if [ ! -f "$golden" ]; then
        echo "FAIL $name (missing golden $golden)"
        FAIL=$((FAIL + 1))
        continue
    fi

    extra="$(test_args "$name")"
    tenv="$(test_env "$name")"
    if [ -n "$tenv" ]; then
        export "$tenv"
    fi
    run_with_timeout "$ACTUAL_OUT" "$ACTUAL_ERR" "$OCERZ" $JIT_FLAG "$bin" $extra
    rc=$?
    if [ -n "$tenv" ]; then
        unset "${tenv%%=*}"
    fi

    want_rc="$(expected_exit "$name")"
    ok=1
    reason=""

    if [ "$rc" -eq 124 ]; then
        ok=0
        reason="timed out after ${TIMEOUT_SECS}s"
    elif [ "$rc" -ne "$want_rc" ]; then
        ok=0
        reason="exit code $rc, expected $want_rc"
    elif ! cmp -s "$ACTUAL_OUT" "$golden"; then
        ok=0
        reason="stdout differs from golden"
    fi

    if [ "$ok" -eq 1 ]; then
        echo "PASS $name"
        PASS=$((PASS + 1))
    else
        echo "FAIL $name ($reason)"
        FAIL=$((FAIL + 1))
        if [ "$reason" = "stdout differs from golden" ]; then
            echo "  --- expected (golden) ---" >&2
            sed 's/^/  | /' "$golden" >&2
            echo "  --- actual ---" >&2
            sed 's/^/  | /' "$ACTUAL_OUT" >&2
        fi
        if [ -s "$ACTUAL_ERR" ]; then
            echo "  --- stderr ---" >&2
            sed 's/^/  | /' "$ACTUAL_ERR" >&2
        fi
    fi
done

for name in jit_rmw jit_scan jit_ops jit_bt jit_align jit_align2 jit_movq jit_sse jit_misc2 unaligned_order tso_forms cont_place; do
    bin="$BIN_DIR/$name"; golden="$EXPECT_DIR/$name.out"
    [ -x "$bin" ] && [ -f "$golden" ] || continue
    export OCERZ_NO_PLAIN_MEM=1
    run_with_timeout "$ACTUAL_OUT" "$ACTUAL_ERR" "$OCERZ" $JIT_FLAG "$bin"
    rc=$?
    unset OCERZ_NO_PLAIN_MEM
    if [ "$rc" -eq 0 ] && cmp -s "$ACTUAL_OUT" "$golden"; then
        echo "PASS $name (ordered)"; PASS=$((PASS + 1))
    else
        echo "FAIL $name (ordered: rc=$rc)"; FAIL=$((FAIL + 1))
        diff "$golden" "$ACTUAL_OUT" | head -20 | sed 's/^/  | /' >&2
    fi
done

NAN_TESTS="fpb_loop_nan fpb_undo_nan fp_loop_nan fpb_defer_nan cvt_nan_batch cvt_merge_nan simd_misc_jit avx_fp_jit avx_cmpblend_jit jit_sse jit_sse2 nan_rules"

for name in $NAN_TESTS; do
    bin="$BIN_DIR/$name"; golden="$EXPECT_DIR/$name.out"
    [ -x "$bin" ] && [ -f "$golden" ] || continue
    export OCERZ_NO_AFP=1
    run_with_timeout "$ACTUAL_OUT" "$ACTUAL_ERR" "$OCERZ" $JIT_FLAG "$bin"
    rc=$?
    unset OCERZ_NO_AFP
    if [ "$rc" -eq 0 ] && cmp -s "$ACTUAL_OUT" "$golden"; then
        echo "PASS $name (translated NaN checks)"; PASS=$((PASS + 1))
    else
        echo "FAIL $name (translated NaN checks: rc=$rc)"; FAIL=$((FAIL + 1))
        diff "$golden" "$ACTUAL_OUT" | head -20 | sed 's/^/  | /' >&2
    fi
done

for name in $NAN_TESTS; do
    bin="$BIN_DIR/$name"; golden="$EXPECT_DIR/$name.out"
    [ -x "$bin" ] && [ -f "$golden" ] || continue
    export OCERZ_FPB_FORCEREPLAY=1 OCERZ_NO_AFP=1
    run_with_timeout "$ACTUAL_OUT" "$ACTUAL_ERR" "$OCERZ" $JIT_FLAG "$bin"
    rc=$?
    unset OCERZ_FPB_FORCEREPLAY OCERZ_NO_AFP
    if [ "$rc" -eq 0 ] && cmp -s "$ACTUAL_OUT" "$golden"; then
        echo "PASS $name (forced replay)"; PASS=$((PASS + 1))
    else
        echo "FAIL $name (forced replay: rc=$rc)"; FAIL=$((FAIL + 1))
        diff "$golden" "$ACTUAL_OUT" | head -20 | sed 's/^/  | /' >&2
    fi
done

for name in cont_place cont_fork; do
    bin="$BIN_DIR/$name"; golden="$EXPECT_DIR/$name.out"
    [ -x "$bin" ] && [ -f "$golden" ] || continue
    export OCERZ_CONT_PROMOTE=1
    run_with_timeout "$ACTUAL_OUT" "$ACTUAL_ERR" "$OCERZ" $JIT_FLAG "$bin"
    rc=$?
    unset OCERZ_CONT_PROMOTE
    if [ "$rc" -eq 0 ] && cmp -s "$ACTUAL_OUT" "$golden"; then
        echo "PASS $name (placed at once)"; PASS=$((PASS + 1))
    else
        echo "FAIL $name (placed at once: rc=$rc)"; FAIL=$((FAIL + 1))
        diff "$golden" "$ACTUAL_OUT" | head -20 | sed 's/^/  | /' >&2
    fi
done

for name in branches jit_ops jit_misc2 fib strings cont_place cont_fork; do
    bin="$BIN_DIR/$name"; golden="$EXPECT_DIR/$name.out"
    [ -x "$bin" ] && [ -f "$golden" ] || continue
    export OCERZ_JIT_CODE_KB=64
    run_with_timeout "$ACTUAL_OUT" "$ACTUAL_ERR" "$OCERZ" $JIT_FLAG "$bin"
    rc=$?
    unset OCERZ_JIT_CODE_KB
    if [ "$rc" -eq 0 ] && cmp -s "$ACTUAL_OUT" "$golden"; then
        echo "PASS $name (tiny arena)"; PASS=$((PASS + 1))
    else
        echo "FAIL $name (tiny arena: rc=$rc)"; FAIL=$((FAIL + 1))
        diff "$golden" "$ACTUAL_OUT" | head -20 | sed 's/^/  | /' >&2
    fi
done

WINE_BIN="${OCERZ_WINE:-$HOME/Wine Devel.app/Contents/Resources/wine/bin/wine}"
if [ -x "$WINE_BIN" ]; then
    export OCERZ_HOSTWQ=1
    saved_timeout=$TIMEOUT_SECS
    TIMEOUT_SECS=60
    run_with_timeout "$ACTUAL_OUT" "$ACTUAL_ERR" "$OCERZ" $JIT_FLAG "$WINE_BIN" --version
    rc=$?
    TIMEOUT_SECS=$saved_timeout
    unset OCERZ_HOSTWQ
    if [ "$rc" -eq 0 ] && grep -q '^wine-' "$ACTUAL_OUT"; then
        echo "PASS wine_version ($(head -1 "$ACTUAL_OUT"))"
        PASS=$((PASS + 1))
    else
        if [ "$rc" -eq 124 ]; then reason="timed out (dynamic-mode hang)"; else reason="exit code $rc / no wine- banner"; fi
        echo "FAIL wine_version ($reason)"
        FAIL=$((FAIL + 1))
        if [ -s "$ACTUAL_ERR" ]; then
            echo "  --- stderr ---" >&2
            tail -20 "$ACTUAL_ERR" | sed 's/^/  | /' >&2
        fi
    fi
    export OCERZ_HOSTWQ=1 OCERZ_JIT_CODE_KB=512
    TIMEOUT_SECS=120
    run_with_timeout "$ACTUAL_OUT" "$ACTUAL_ERR" "$OCERZ" $JIT_FLAG "$WINE_BIN" --version
    rc=$?
    TIMEOUT_SECS=$saved_timeout
    unset OCERZ_HOSTWQ OCERZ_JIT_CODE_KB
    if [ "$rc" -eq 0 ] && grep -q '^wine-' "$ACTUAL_OUT"; then
        echo "PASS wine_version (tiny arena)"
        PASS=$((PASS + 1))
    else
        echo "FAIL wine_version (tiny arena: rc=$rc)"
        FAIL=$((FAIL + 1))
        if [ -s "$ACTUAL_ERR" ]; then
            echo "  --- stderr ---" >&2
            tail -20 "$ACTUAL_ERR" | sed 's/^/  | /' >&2
        fi
    fi
else
    echo "SKIP wine_version (no x86_64 wine at $WINE_BIN; set OCERZ_WINE)"
fi

TOTAL=$((PASS + FAIL))
echo "----------------------------------------"
echo "guest tests: $PASS/$TOTAL passed, $FAIL failed"

if [ "$FAIL" -ne 0 ]; then
    exit 1
fi
exit 0
