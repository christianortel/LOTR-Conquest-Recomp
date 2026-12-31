#!/usr/bin/env bash
# Builds the player's program from this source: "dist/Conquest Rust.exe". The
# launcher is built by launcher/build.sh; install.sh puts both into Play.
# JOBS: how many compilers at once (6). GAME_DIR, ANALYSIS_DIR: where the game and
# Ghidra's export are, if not in the folder above this one.
set -euo pipefail
cd "$(dirname "$0")"
unset CARGO_TARGET_DIR
game="${GAME_DIR:-../The Lord of the Rings Conquest}"
analysis="${ANALYSIS_DIR:-../analysis}"
stop() { echo "STOP: $*"; exit 1; }
number() { sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' "$1"; }
version="$(number Cargo.toml)"
[ -n "$version" ] && [ "$version" = "$(number launcher/Cargo.toml)" ] || stop "the version is $version in Cargo.toml and $(number launcher/Cargo.toml) in launcher/Cargo.toml"
if grep -rlE '^(<<<<<<<|>>>>>>>) ' crates; then stop "unsettled merges in these files"; fi
# Test help that belongs to nobody's game: it moves players and plays by itself.
aid='mod duel;|duel::tick|user/do\.txt|CONQUEST_MENUS|CONQUEST_CAMP|CONQUEST_SLOW'
if grep -rlE "$aid" crates; then stop "test help in these files"; fi
if [ -s ../Play/user/missing-functions.txt ]; then echo "NOTE: a run in Play found functions that are not translated. dev.sh takes them in."; fi

echo "source: $(git describe --always --dirty=' with changes that are not committed' 2>/dev/null || echo "not in git"), version $version"
cargo build -q --release -j "${JOBS:-6}" -p conquest-recompiler
mkdir -p generated
./target/release/conquest-recompiler lift generated 96 \
    "$game/Conquest.exe" "$analysis/ghidra" "$game/binkw32.dll" "$analysis/bink/ghidra" > generated/lift.txt
grep -i "unsupported\|outside\|^NEW " generated/lift.txt | head -5 | cut -c1-150 || true
# The same versions of the libraries as in all other builds and tests.
cp Cargo.lock generated/Cargo.lock
# A program remembers the folders it was built in, and they hold the name of this PC's user.
here="$(cygpath -m "$PWD")"; lib="$(cygpath -m "${CARGO_HOME:-$HOME/.cargo}")/registry/src"; flags=""
for p in "$lib=lib" "$here/crates=crates" "$here/generated=generated"; do
    back="$(cygpath -w "${p%=*}" | sed 's#\\#\\\\#g')"
    flags="$flags\"--remap-path-prefix=$p\",\"--remap-path-prefix=$back=${p##*=}\","
done
target=i686-pc-windows-msvc; out="generated/target/$target/release"
( cd generated && cargo build --release -j "${JOBS:-6}" --target $target -p conquest --config "target.$target.rustflags=[$flags]" ) > generated/build.txt 2>&1 ||
    { grep -E '^error' -A9 generated/build.txt | head -40; stop "it does not build, see generated/build.txt"; }
grep -E '^warning' -A5 generated/build.txt | head -20 || true

# Nothing of this PC and no test help may be in it, and Windows must show the version.
new="$out/conquest.exe"
user="$(printf %s "$USERNAME" | sed 's/[.(){}^$]/\\&/g')" # as the name of a folder only: "Max" alone stands in every program
for w in "[\\\\/]$user[\\\\/]" '[a-z]:[\\/]+users[\\/]' 'CONQUEST_(MENUS|CAMP|SLOW|TRY_UPDATE)'; do
    if grep -aqiE "$w" "$new"; then stop "the program contains: $w"; fi
done
shown="$(powershell.exe -NoProfile -Command "(Get-Item -LiteralPath '$(cygpath -w "$new")').VersionInfo.FileVersion" | tr -d '\r')"
[ "$shown" = "$version" ] || stop "Windows shows version '$shown', not $version"
mkdir -p dist
cp "$new" "dist/Conquest Rust.exe"
told="$(grep -aoE 'CONQUEST-BUILD 1 [0-9a-f]{16}' "$new" | head -1 | cut -d' ' -f3)"
made="$(find "$out/build" -name made-of.txt -printf '%T@ %p\n' | sort -n | tail -1 | cut -d' ' -f2- | xargs -d '\n' cat)"
echo "dist/Conquest Rust.exe: version $version, $(stat -c %s "$new") bytes"
echo "SHA-256     $(sha256sum "$new" | cut -d' ' -f1)"
echo "fingerprint $told: plays with every program of this fingerprint and with no other"
[ "$made" = "$told" ] || echo "            (these files make $made, which plays exactly like it: game_build.rs)"
