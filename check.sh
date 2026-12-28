#!/usr/bin/env bash
# Compares translated instructions with the real CPU. Fails on any difference.
set -euo pipefail
cd "$(dirname "$0")"
game="${GAME_DIR:-../The Lord of the Rings Conquest}"
analysis="${ANALYSIS_DIR:-../analysis}"
target="${CARGO_TARGET_DIR:-target}"
cargo build -q --release -p conquest-recompiler
mkdir -p generated
"$target/release/conquest-recompiler" conformance generated \
    "$game/Conquest.exe" "$analysis/ghidra" "$game/binkw32.dll" "$analysis/bink/ghidra"
cargo build -q --release --target i686-pc-windows-msvc -p conquest-conformance
"$target/i686-pc-windows-msvc/release/conquest-conformance.exe" "${1:-200}"
