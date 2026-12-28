#!/usr/bin/env bash
# Builds small C++ programs, runs them natively and recompiled, and compares
# the output. Needs the Visual Studio C++ build tools for 32-bit x86.
set -uo pipefail
cd "$(dirname "$0")"
root="$PWD"; out="$PWD/generated/tests"
vs="${VC_TOOLS:-$(ls -d "/c/Program Files (x86)/Microsoft Visual Studio/"*/*/VC/Tools/MSVC/* | tail -1)}"
kit="/c/Program Files (x86)/Windows Kits/10"; ver="$(ls "$kit/Lib" | grep '^10' | tail -1)"
w() { cygpath -w "$1"; }
export INCLUDE="$(w "$vs/include");$(w "$kit/Include/$ver/ucrt");$(w "$kit/Include/$ver/um");$(w "$kit/Include/$ver/shared")"
export LIB="$(w "$vs/lib/x86");$(w "$kit/Lib/$ver/ucrt/x86");$(w "$kit/Lib/$ver/um/x86")"
tool="${RECOMPILER:-./target/release/conquest-recompiler.exe}"
[ -n "${RECOMPILER:-}" ] || cargo build -q --release -p conquest-recompiler
fail=0
one() {
    local name="$1" kind="$2"; shift 2
    local dir="$out/$name-$kind"; mkdir -p "$dir/analysis"; cd "$dir"
    MSYS2_ARG_CONV_EXCL='*' "$vs/bin/Hostx64/x86/cl.exe" /nologo /W0 /MT /GS /Zc:threadSafeInit- "$@" /Fe:program.exe "$(w "$root/tests/$name.cpp")" \
        /link /MAP:program.map /DYNAMICBASE:NO /BASE:0x400000 /FIXED /INCREMENTAL:NO /OPT:REF > build.log || { cat build.log; return 1; }
    # The linker's map stands in for Ghidra's analysis.
    awk '$1 ~ /^0001:/ && $3 ~ /^00/ { n = $2; sub(/^[_?]/, "", n); print $3 "\t0\t-\t-\tMAP\t" $2 }' program.map | sort -u > analysis/functions.tsv
    : > analysis/switches.tsv
    cp "$root/Cargo.lock" . # the same versions of the libraries as in the game
    "$root/${tool#./}" lift . 8 program.exe analysis > lift.log || { cat lift.log; return 1; }
    ./program.exe > native.txt 2>&1; local expected=$?
    cargo build -q --release --target i686-pc-windows-msvc -p conquest 2> cargo.log || { grep -A9 '^error' cargo.log | head -40; return 1; }
    ./target/i686-pc-windows-msvc/release/conquest.exe . > recompiled.txt 2> recompiled.log; local got=$?
    if cmp -s native.txt recompiled.txt && [ $expected = $got ]; then echo "same: $name $kind ($(wc -l < native.txt) lines, exit code $got)"
    else echo "DIFFERENT: $name $kind (exit codes $expected and $got)"; diff native.txt recompiled.txt | head -10; grep -a -E 'FATAL|callers|entered' recompiled.log | head -5; return 1; fi
}
one exceptions O2 /EHs /O2 & one exceptions Od /EHs /Od & one exceptions O1 /EHa /O1 & one assembly O2 /EHsc /O2 & one general O2 /EHsc /O2 & one general x87 /EHsc /O2 /arch:IA32 &
one general Od /EHsc /Od /RTC1 & one general O1 /EHsc /O1 /arch:SSE &
for job in $(jobs -p); do wait "$job" || fail=1; done
exit $fail
