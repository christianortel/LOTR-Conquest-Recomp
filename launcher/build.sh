#!/bin/bash
# Builds "Conquest Launcher.exe" into recomp/launcher/dist. It belongs beside
# "Conquest Rust.exe". Tests: cargo test
set -e
cd "$(dirname "$0")"
target="${CARGO_TARGET_DIR:-target}"
# A program remembers the folders it was built in, and they hold the name of this PC's user.
# "..": the crates that the game shares lie beside this folder.
here="$(cygpath -m "$(cd .. && pwd)")"; lib="$(cygpath -m "${CARGO_HOME:-$HOME/.cargo}")/registry/src"
cargo build --release -j "${JOBS:-4}" -p conquest-launcher \
    --config "target.x86_64-pc-windows-msvc.rustflags=[\"--remap-path-prefix=$lib=lib\",\"--remap-path-prefix=$here=conquest\"]"
mkdir -p dist
cp "$target/release/conquest-launcher.exe" "dist/Conquest Launcher.exe"
if grep -aqiE '[a-z]:[\\/]+users[\\/]' "dist/Conquest Launcher.exe"; then echo "STOP: the program contains folder names of this PC"; exit 1; fi
if grep -aq CONQUEST_TRY_UPDATE "dist/Conquest Launcher.exe"; then echo "STOP: this is a build for tests/update.sh"; exit 1; fi
# What players get beside the programs, with the line ends of Windows.
version="$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)"
grep -q "^Version $version, " "for-players/READ ME FIRST.txt" || { echo "STOP: for-players/READ ME FIRST.txt is not that of version $version"; exit 1; }
for f in "READ ME FIRST.txt" "Launcher licences.txt"; do sed 's/\r*$/\r/' "for-players/$f" > "dist/$f"; done
ls -la dist
