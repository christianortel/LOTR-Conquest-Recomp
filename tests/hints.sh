#!/usr/bin/env bash
# hints.sh <game program> : the HUD's hints in the real game, unseen, while the player changes between
# keyboard and controller. Three games at once: the first hint of Training as it is, and out of mods
# made from this PC's own copy (hints.mjs) four hints at once and one that stops the game. Takes 2 minutes.
source "$(dirname "${BASH_SOURCE[0]}")/together/lib.sh"
begin hints
new="${1:-$PLAY_DIR/Conquest Rust.exe}"
export CONQUEST_SIZE=1280x720 PROFILE="$here/profile"
export CONQUEST_PLAY="4 UIAccept, 9 UIAccept, 14 UIAccept, 30 UIAccept, 36 UIDpadD, 37 UIAccept, 42 UIAccept, 47 UIAccept, 52 UIAccept, 81 UIAccept, 88 UIAccept, 95 pad:Block, 99 Block, 103 pad:Block, 107 Block, 113 close"
export CONQUEST_PICTURES="94,97,101,105,109"
take_place
mkdir -p "$D/made"
node "$here/../hints.mjs" "$(cygpath -m "$GAME_DIR")" "$(cygpath -m "$D/made")" || { fail "the mods are made"; finish; }
for run in Plain Four Pause; do
    mkdir -p "$D/$run-made/mods"; [ $run = Plain ] || mv "$D/made/mods/$run" "$D/$run-made/mods/"
    printf 'mods = %s\r\n' $run > "$D/$run-made/conquest.ini"
    [ $run = Pause ] && CONQUEST_PLAY="${CONQUEST_PLAY/ 88 UIAccept,/}" # which would close it
    BESIDE="$D/$run-made" bash "$here/real.sh" "$D/$run" 125 "$new" "$(cygpath -w "$GAME_DIR")" > "$D/$run.txt" 2>&1 &
done
wait
changes() { grep -aic "hint $2 now names the $3" "$D/$1/log.txt"; }
for run in Plain Four Pause; do
    all_ended_well $run
    pictures=(); while IFS= read -r p; do pictures+=("$p"); done < <(find "$D/$run/user" -name 'picture-*.png' | sort -t- -k2 -V)
    sheet "$D/sheet-$run.png" "${pictures[@]}"
done
for box in "Plain 0" "Pause 0" "Four 1" "Four 2" "Four 3"; do
    check "$box: the controller's buttons, twice" [ "$(changes $box "controller's buttons")" = 2 ]
    check "$box: the keys, twice" [ "$(changes $box keys)" = 2 ]
done
finish
