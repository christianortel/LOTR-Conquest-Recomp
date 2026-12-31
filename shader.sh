#!/usr/bin/env bash
# Compiles crates/runtime/src/smooth.hlsl into smooth_code.rs. Only needed after a change to it;
# takes fxc.exe of the Windows SDK.
set -euo pipefail
cd "$(dirname "$0")"; mkdir -p generated/shader
fxc="$(ls -d "/c/Program Files (x86)/Windows Kits/10/bin/"*/x86/fxc.exe | tail -1)"
cp crates/runtime/src/smooth.hlsl generated/shader/; cd generated/shader
out=../../crates/runtime/src/smooth_code.rs
echo "//! smooth.hlsl, compiled by shader.sh. Not to be changed by hand." > $out
for s in "PIXEL ps_3_0 smooth" "VERTEX vs_3_0 corners"; do
    set -- $s
    MSYS2_ARG_CONV_EXCL='*' "$fxc" /nologo /T $2 /E $3 /O3 /Fo $1.bin smooth.hlsl > /dev/null
    echo "pub static $1: [u32; $(($(stat -c %s $1.bin) / 4))] = [" >> $out
    od -An -v -tx4 -w32 $1.bin | sed -E 's/ ([0-9a-f]{8})/ 0x\1,/g; s/^ /    /' >> $out
    echo "];" >> $out
done
