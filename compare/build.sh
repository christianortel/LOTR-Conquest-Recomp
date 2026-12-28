#!/usr/bin/env bash
# Translates the game with every direct call going through the comparison's
# engine and builds generated/compare/target/.../compare.exe.
# Arguments go to cargo, for example `-p code000 -p code001` or `-j 8`.
set -euo pipefail
cd "$(dirname "$0")/.."
game="${GAME_DIR:-../The Lord of the Rings Conquest}"
out="$(cygpath -m "$PWD")/generated/compare"
mkdir -p "$out"
export CARGO_TARGET_DIR="$out/target"
cargo build -q --release --offline -p conquest-recompiler
"$CARGO_TARGET_DIR/release/conquest-recompiler.exe" compare "$out" 96 "$game/Conquest.exe" ../analysis/ghidra "$game/binkw32.dll" ../analysis/bink/ghidra > "$out/export.txt"
grep -v "^  " "$out/export.txt"
cd "$out"
cargo build --release --offline --target i686-pc-windows-msvc "$@" 2>&1 | grep -E '^error|Finished' -A9 | cut -c1-300
