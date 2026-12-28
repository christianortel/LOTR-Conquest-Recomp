#!/usr/bin/env bash
# all.sh [folder with the two finished programs] [parts] : every part, with one line PASS or FAIL for each.
#
#   bash all.sh                          the programs in Play
#   bash all.sh ../../../Play host single   only these parts
#   OLD=<older game program> bash all.sh    the part "single" compares with it
# The parts are window, single, battle, host and campaign, each a script of that name. They run side
# by side as far as PAIRS (default 2) allows. The exit code is 0 only if all have passed, 3 if a run
# made room for the player. More in README.md.
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
folder="$PLAY_DIR"
if [ -d "${1:-}" ]; then folder="$(cd "$1" && pwd)"; shift; fi
parts=("$@"); [ $# -gt 0 ] || parts=(host campaign single battle window)
for part in "${parts[@]}"; do [[ " host campaign single battle window " == *" $part "* ]] || die "no part \"$part\""; done
game="$folder/Conquest Rust.exe" launcher="$folder/Conquest Launcher.exe"
[ -f "$game" ] && [ -f "$launcher" ] || die "\"$folder\" does not hold Conquest Rust.exe and Conquest Launcher.exe"
make_room
trap 'for j in $(jobs -p); do kill "$j" 2> /dev/null; done; wait' EXIT
trap 'exit 130' INT TERM

echo "game $(sum "$game"), launcher $(sum "$launcher")${OLD:+, older game $(sum "$OLD")}"
echo "building the helpers .."
# Before the matches: a build beside them takes the time that they need.
FRIEND_EXE="$(friend_exe)" && [ -x "$FRIEND_EXE" ] || die "friend.exe could not be built"
export FRIEND_EXE
if [[ " ${parts[*]} " == *" window "* ]]; then bash "$here/window.sh" --build || die "the launcher's test could not be built"; fi

mkdir -p "$RUNS/all"
start=$SECONDS
declare -A job
for part in "${parts[@]}"; do
    case $part in
        window) set -- "$launcher" ;;
        single) set -- "$game" ${OLD:+"$OLD"} ;;
        *) set -- "$game" ;;
    esac
    NAME= bash "$here/$part.sh" "$@" > "$RUNS/all/$part.txt" 2>&1 &
    job[$part]=$!
    sleep 1 # so that they take their places in this order
done
failed=0 stopped=0
for part in "${parts[@]}"; do
    wait "${job[$part]}"
    case $? in
        0) verdict=PASS ;;
        $STOPPED) verdict=STOPPED; stopped=1 ;;
        *) verdict=FAIL; failed=1 ;;
    esac
    printf '%-8s %-9s %s\n' $verdict "$part" "$(tail -n 1 "$RUNS/all/$part.txt")"
    if [ $verdict = FAIL ]; then grep -a "s: FAIL " "$RUNS/all/$part.txt" | sed 's/^/           /' | cut -c1-240; tail -n 3 "$RUNS/all/$part.txt" | grep -av "FAIL" | sed 's/^/           /'; fi
done
echo "$((SECONDS - start)) seconds. Results and pictures: $RUNS/<part>/result.txt and sheet*.png"
[ $failed = 0 ] || exit 1
[ $stopped = 0 ] || exit $STOPPED
