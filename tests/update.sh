#!/usr/bin/env bash
# update.sh : a real launcher brings itself up to date, unseen, from a server inside the test.
#   good   the made-up version 9.9.9 takes its place and starts
#   broken its launcher ends at once: the old version comes back
# The programs are built with "try-update": they ask only 127.172.x.x, with a key of this test.
# They stay in generated/update and must never be given away. BUTTON=x,y: where "Update" is.
set -euo pipefail
cd "$(dirname "$0")/../launcher"
work="../generated/update"; game="${GAME_DIR:-../../The Lord of the Rings Conquest}"; mkdir -p "$work/key"
export CARGO_TARGET_DIR="$(cygpath -m "$PWD/../generated/update/target")" CARGO_NET_OFFLINE=true
say() { printf '%s\n' "$*"; }
if [ "${1:-}" != --again ]; then
    TRY_VERSION=9.9.9 cargo build -q --release --config profile.release.lto=false --config profile.release.codegen-units=16 --features try-update -j 12
    cp "$CARGO_TARGET_DIR/release/conquest-launcher.exe" "$work/new.exe"
    cargo build -q --release --config profile.release.lto=false --config profile.release.codegen-units=16 --features try-update -j 12
    cp "$CARGO_TARGET_DIR/release/conquest-launcher.exe" "$work/old.exe"
fi
unset CARGO_TARGET_DIR
cargo test -q --release --test program --no-run -j 12
[ -f "$work/key/k.pem" ] || node sign.mjs key "$work/key/k.pem" > "$work/key/k.txt"
one() { # <name> <new launcher> <end>
    local d="$work/$1" r="$work/$1-release"
    rm -rf "$d" "$r"; mkdir -p "$d/user" "$r/Try 9.9.9"
    cp "$work/old.exe" "$d/Conquest Launcher.exe"; cp ../dist/"Conquest Rust.exe" "$d/"
    printf 'game_folder = %s\r\n' "$(cygpath -w "$game")" > "$d/conquest.ini"; printf 'name = Anna\r\n' > "$d/user/launcher.ini"
    cp "$2" "$r/Try 9.9.9/Conquest Launcher.exe"; { cat ../dist/"Conquest Rust.exe"; echo new; } > "$r/Try 9.9.9/Conquest Rust.exe"; cp for-players/*.txt "$r/Try 9.9.9/"
    ( cd "$r" && "$(cygpath "$SYSTEMROOT")/System32/tar.exe" -a -cf Try-9.9.9.zip "Try 9.9.9" ); rm -r "$r/Try 9.9.9"
    printf 'version 9.9.9\ntogether 9.9.9\nwords A try.\n' > "$r/newest.txt"; node sign.mjs sign "$r" "$work/key/k.pem" > /dev/null
    if CONQUEST_ONLINE="127.162.$4.1" LAUNCHER_WORK="$(cygpath -wa "$d")" LAUNCHER_RELEASE="$(cygpath -wa "$r")" LAUNCHER_KEY="$(cat "$work/key/k.txt")" LAUNCHER_END="$3" LAUNCHER_BUTTON="${BUTTON:-830,102}" \
        cargo test -q --release --test program -- --ignored --exact an_update --nocapture > "$d/log.txt" 2>&1; then say "good: $1"; else say "FAILED: $1, see $d/log.txt"; return 1; fi
}
one good "$work/new.exe" new 71 & a=$!
one broken "$(cygpath "$SYSTEMROOT")/System32/where.exe" old 72 & b=$!
bad=0; wait $a || bad=1; wait $b || bad=1; exit $bad
