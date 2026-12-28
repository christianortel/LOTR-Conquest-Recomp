#!/usr/bin/env bash
# export.sh [folder] : has Ghidra examine the player's own Conquest.exe and
# binkw32.dll and writes what the recompiler needs (functions, jump tables,
# strings) into <folder>/ghidra and <folder>/bink/ghidra. Without a folder:
# ../analysis. What is there already is not made again. About 5 minutes.
# The programs are only read, never started. GHIDRA_HOME and JAVA_HOME say where
# the tools are, if not in ../tools.
set -euo pipefail
cd "$(dirname "$0")/.."
top="$(cd .. && pwd)"; out="${1:-$top/analysis}"; mkdir -p "$out"; out="$(cd "$out" && pwd)"
game="${GAME_DIR:-$top/The Lord of the Rings Conquest}"
# All three files, or it was broken off and is made again.
whole() { [ -s "$1/functions.tsv" ] && [ -s "$1/switches.tsv" ] && [ -s "$1/strings.tsv" ]; }
if whole "$out/ghidra" && whole "$out/bink/ghidra"; then echo "STOP: $out has an export already"; exit 1; fi
tool="${GHIDRA_HOME:-$(ls -d "$top"/tools/ghidra/ghidra_* 2>/dev/null | tail -1 || true)}/support/analyzeHeadless.bat"
[ -f "$tool" ] || { echo "STOP: no Ghidra found. Type: export GHIDRA_HOME=\"/c/<folder>/ghidra_12.2_PUBLIC\""; exit 1; }
w() { cygpath -w "$1"; }
java="${JAVA_HOME:-$(ls -d "$top"/tools/jdk/jdk-* 2>/dev/null | tail -1 || true)}"
[ -f "$java/bin/java.exe" ] || { echo "STOP: no JDK found. Type: export JAVA_HOME=\"/c/<folder>/jdk-25...\""; exit 1; }
export JAVA_HOME="$(w "$java")"
one() { # <file> <project folder> <project> <folder for the result>
    if whole "$4"; then echo "$(basename "$1"): is there already"; return 0; fi
    mkdir -p "$2" "$4"; rm -rf "$4"/{functions,switches,strings}.tsv "$4/new"
    # Settings: not in AppData, which some programs redirect; Ghidra then stops with an
    # error. And a folder for each: two first starts at once in one folder fail at times.
    XDG_CONFIG_HOME="$(w "$out/ghidra-home/$3/config")" XDG_CACHE_HOME="$(w "$out/ghidra-home/$3/cache")" \
        powershell.exe -NoProfile -Command "& '$(w "$tool")' '$(w "$2")' $3 -import '$(w "$1")' -overwrite -scriptPath '$(w "$PWD/ghidra")' -postScript ExportForRecomp.java '$(w "$4/new")'" </dev/null > "$4/export.log" 2>&1 || true
    # Only what was written to the end is taken over.
    grep -q "exported [0-9]* functions" "$4/export.log" && whole "$4/new" && mv "$4"/new/{functions,switches,strings}.tsv "$4/" && rmdir "$4/new" &&
        echo "$(basename "$1"): $(wc -l < "$4/functions.tsv") functions, $(wc -l < "$4/switches.tsv") jumps" || { echo "FAILED: $(basename "$1"), see $4/export.log"; return 1; }
}
one "$game/binkw32.dll" "$out/bink/ghidra-project" bink "$out/bink/ghidra" & first=$!
bad=0; one "$game/Conquest.exe" "$out/ghidra-project" conquest "$out/ghidra" || bad=1
wait $first || bad=1
[ $bad = 0 ] || { echo "Start it again: it makes only what is missing."; exit 1; }
# A function of Conquest.exe that Ghidra does not find; a run of the game found it.
for d in "$out" "$out/bink"; do [ -e "$d/missing-functions.txt" ] || echo 00954eb9 > "$d/missing-functions.txt"; done
