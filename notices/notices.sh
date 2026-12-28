#!/usr/bin/env bash
# Writes the third-party notices of both programs. Run it after every change of
# a Cargo.toml or Cargo.lock and before every release; it changes no source. If the
# lists of libraries differ from launcher/for-players/"Launcher licences.txt", that
# file has to follow: it is the launcher's list, which holds all of the game's too.
#   notices.sh <project's recomp folder> <output folder> [game program] [launcher program]
# With the programs given it also checks them. Ends with an error if a text is
# missing. Needs only cargo and Git Bash's perl, and no internet.
set -uo pipefail
[ $# -ge 2 ] || { sed -n 2,8p "$0"; exit 2; }
here="$(cd "$(dirname "$0")" && pwd)"; recomp="$(cygpath -m "$1")"; out="$2"; mkdir -p "$out"; bad=0
one() { perl "$here/notices.pl" "$@" || bad=1; }
one --game --title "Conquest Rust.exe" --manifest "$recomp/generated/Cargo.toml" --package conquest \
    --target i686-pc-windows-msvc --out "$out/game" ${3:+--program "$3"}
one --title "Conquest Launcher.exe" --manifest "$recomp/launcher/Cargo.toml" --package conquest-launcher \
    --target x86_64-pc-windows-msvc --out "$out/launcher" ${4:+--program "$4"}
exit $bad
