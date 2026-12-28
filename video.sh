#!/usr/bin/env bash
# Decodes the logo films with the translated video library and compares the
# checksums of all pictures with those found when the pictures were inspected.
set -uo pipefail
cd "$(dirname "$0")"; root="$PWD"
eval "$(sed -n '/^vs=/,/^export LIB=/p' test.sh)"
tool="${RECOMPILER:-./target/release/conquest-recompiler.exe}"
[ -n "${RECOMPILER:-}" ] || cargo build -q --release -p conquest-recompiler
dir="$root/generated/tests/video"; mkdir -p "$dir/analysis"; cd "$dir"
game="${GAME_DIR:-$root/../The Lord of the Rings Conquest}"
analysis="$(cd "$root"; cd "${ANALYSIS_DIR:-../analysis}"; pwd)"
cp "$game/binkw32.dll" "$game"/Video/logo/*.bik .
printf 'LIBRARY binkw32.dll\nEXPORTS\n_BinkOpen@8\n_BinkDoFrame@4\n_BinkNextFrame@4\n_BinkCopyToBuffer@28\n_BinkClose@4\n_BinkGetError@0\n' > bink.def
{
    export MSYS2_ARG_CONV_EXCL='*'
    "$vs/bin/Hostx64/x86/lib.exe" /nologo /def:bink.def /machine:x86 /out:bink.lib &&
    "$vs/bin/Hostx64/x86/cl.exe" /nologo /W0 /MT /O2 /EHsc /Fe:program.exe "$(cygpath -w "$root/tests/video.cpp")" bink.lib /link /MAP:program.map /DYNAMICBASE:NO /BASE:0x400000 /FIXED /INCREMENTAL:NO
} > build.log 2>&1 || { cat build.log; exit 1; }
unset MSYS2_ARG_CONV_EXCL
awk '$1 ~ /^0001:/ && $3 ~ /^00/ { n = $2; sub(/^[_?]/, "", n); print $3 "\t0\t-\t-\tMAP\t" $2 }' program.map | sort -u > analysis/functions.tsv
: > analysis/switches.tsv
cp "$root/Cargo.lock" . # the same versions of the libraries as in the game
"$root/${tool#./}" lift . 8 program.exe analysis binkw32.dll "$analysis/bink/ghidra" > lift.log || { cat lift.log; exit 1; }
env -u CARGO_TARGET_DIR cargo build -q --release --target i686-pc-windows-msvc -p conquest 2>&1 | grep -A9 '^error' | head -40
rm -f ./*.bmp
timeout 100 ./target/i686-pc-windows-msvc/release/conquest.exe . 2> recompiled.log | tee recompiled.txt
for sum in 6cd85458 105a7a73; do
    if grep -q "$sum" recompiled.txt; then echo "same: $sum"; else echo "DIFFERENT: $sum is missing"; bad=1; fi
done
exit "${bad:-0}"
