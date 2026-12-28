#!/usr/bin/env bash
# Runs the recompiled game for at most N seconds and prints the end of its log.
# Nobody is watching, so it shows no message boxes and starts even if files are
# missing. BIN: folder of the program, GAME_DIR: folder of the game's files.
cd "$(dirname "$0")"
game="$(cygpath -w "${GAME_DIR:-$PWD/../The Lord of the Rings Conquest}")"
bin="${BIN:-$(ls -td generated/{dev,target}/i686-pc-windows-msvc/release 2>/dev/null | head -1)}"
CONQUEST_QUIET=1 CONQUEST_ANYWAY=1 timeout "${1:-20}" "$bin/conquest.exe" "$game" > generated/run.txt 2>&1
echo "exit $? ($(wc -l < generated/run.txt) log lines in generated/run.txt)"
tail -"${2:-12}" generated/run.txt | cut -c1-260
