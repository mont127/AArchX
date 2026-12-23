#!/bin/sh
# decodiff-cmp.sh <pristine-tree> <patched-tree>
#
# Builds each tree's decodiff (crates/ocerz-devtools) and reports every 64-bit
# decode difference. Exit 0 iff there are none.
#
# Each tree is built in its own target directory, so neither can be measured
# with the other's decoder, which would be a false "IDENTICAL".
set -e
A="$1"; B="$2"; W="${TMPDIR:-/tmp}/decodiff.$$"
mkdir -p "$W"
build() { # tree, copy
    (cd "$1" && "${CARGO:-cargo}" build --quiet --release --locked --target-dir target -p ocerz-devtools --bin decodiff)
    cp "$1/target/release/decodiff" "$2"
}
build "$A" "$W/da"
build "$B" "$W/db"
"$W/da" digest "$W/a.bin"
"$W/db" digest "$W/b.bin"
if cmp -s "$W/a.bin" "$W/b.bin"; then
    echo "decodiff: IDENTICAL -- 16777216/16777216 64-bit decodes match"
    rm -rf "$W"; exit 0
fi
python3 - "$W" "$W/da" "$W/db" <<'PY'
import sys, struct, subprocess, re
w, da, db = sys.argv[1], sys.argv[2], sys.argv[3]
a = open(w+"/a.bin","rb").read(); b = open(w+"/b.bin","rb").read()
n = len(a)//8
diff = [i for i in range(n) if a[i*8:i*8+8] != b[i*8:i*8+8]]
print("decodiff: DIFFERENT -- %d/%d 64-bit decodes changed" % (len(diff), n))
kinds = {}
for i in diff:
    la = subprocess.run([da,"line","%06x"%i],capture_output=True,text=True).stdout
    lb = subprocess.run([db,"line","%06x"%i],capture_output=True,text=True).stdout
    def f(t,k):
        m=re.search(k+r"=(\S+)",t); return m.group(1) if m else "?"
    kinds[(f(la,"op"),f(la,"addrsize"),f(la,"len")+"->"+f(lb,"len"))] = \
        kinds.get((f(la,"op"),f(la,"addrsize"),f(la,"len")+"->"+f(lb,"len")),0)+1
print("  change classes (op, addrsize, len_before->len_after) x count:")
for k,v in sorted(kinds.items(), key=lambda x:-x[1]):
    print("    %-28s x %d" % (str(k), v))
for i in diff[:6]:
    la = subprocess.run([da,"line","%06x"%i],capture_output=True,text=True).stdout.strip()
    lb = subprocess.run([db,"line","%06x"%i],capture_output=True,text=True).stdout.strip()
    print("  - %s" % la); print("  + %s" % lb)
if len(diff) > 6: print("  ... %d more records" % (len(diff)-6))
PY
rm -rf "$W"; exit 1
