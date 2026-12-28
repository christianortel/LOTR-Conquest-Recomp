#!/usr/bin/env bash
# window.sh [launcher program] : the finished launcher itself, as Windows starts it, on a hidden desktop.
#
# It proves: the window appears and something is drawn in it, the keyboard alone is enough to type a
# name and to reach the pages, a second start does not open a second one, it rests when nobody does
# anything, and it ends cleanly and has kept the name. No connection. Takes half a minute.
# The test itself is launcher/app/tests/program.rs, "on_a_hidden_desktop".
#   window.sh --build   only builds it, before games run beside it
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
in_launcher() {
    (cd "$top/launcher" && CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}" nice -n 10 cargo test -q -j "${JOBS:-6}" --test program "$@")
}
if [ "${1:-}" = --build ]; then in_launcher --no-run; exit; fi

begin window
# The whole path: the test runs in another folder.
launcher="$(realpath -- "${1:-$PLAY_DIR/Conquest Launcher.exe}")"
say "launcher $(sum "$launcher")"
in_launcher --no-run > "$D/build.txt" 2>&1 || { fail "the test can be built (see build.txt)"; finish; }
# Else it would look for the game's files in the folders of this PC.
printf 'game_folder = %s\r\n' "$(cygpath -w "$GAME_DIR")" > "$D/conquest.ini"
LAUNCHER_EXE="$(cygpath -w "$launcher")" LAUNCHER_WORK="$(cygpath -w "$D")" in_launcher -- --ignored --exact on_a_hidden_desktop --nocapture > "$D/log.txt" 2>&1
check "the window appears, takes the keyboard, rests and ends (see log.txt)" has "$D/log.txt" "test result: ok. 1 passed"
grep -a "panicked" -A 2 "$D/log.txt" | cut -c1-240 | tee -a "$D/result.txt"
pictures=()
for p in first later name tab0 tab2 tab4; do [ -s "$D/$p.png" ] && pictures+=("$D/$p.png"); done
check "there are pictures of it" [ ${#pictures[@]} = 6 ]
[ ${#pictures[@]} = 0 ] || { sheet "$D/sheet.png" "${pictures[@]}"; say "look at $D/sheet.png"; }
finish
