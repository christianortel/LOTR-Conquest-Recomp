#!/usr/bin/env bash
# Quick rebuild while working on the port: translate again and build into
# generated/dev, without touching the finished program in generated/target and
# dist. Pass "trace" to record recently entered functions for crash reports.
set -euo pipefail
cd "$(dirname "$0")"
export CARGO_TARGET_DIR="$(cygpath -m "$PWD")/generated/dev"
game="${GAME_DIR:-../The Lord of the Rings Conquest}"
analysis="${ANALYSIS_DIR:-../analysis}"
# Functions that a run found missing are translated from now on.
for seen in ../Play generated/target/i686-pc-windows-msvc/release generated/dev/i686-pc-windows-msvc/release; do
    seen="$seen/user/missing-functions.txt"
    [ -f "$seen" ] || continue
    sort -u "$seen" | tee -a "$analysis/missing-functions.txt" >> "$analysis/bink/missing-functions.txt"
    rm "$seen"
done
cargo build -q --release -p conquest-recompiler
mkdir -p generated
"$CARGO_TARGET_DIR/release/conquest-recompiler.exe" lift generated 96 "$game/Conquest.exe" "$analysis/ghidra" "$game/binkw32.dll" "$analysis/bink/ghidra" > generated/lift.txt
cp Cargo.lock generated/Cargo.lock
cd generated
cargo build --release --target i686-pc-windows-msvc -p conquest ${1:+--features "$1"} 2>&1 | grep -E '^error|Finished' -A9 | cut -c1-300
