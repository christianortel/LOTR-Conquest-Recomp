#!/usr/bin/env bash
# mods.sh <game program> : mods in the real game, unseen. Makes small ones from this PC's own copy
# (mods.mjs) and plays into the Training level three times at once: with mods for pictures and sound,
# with the level as a whole from a mod, and with a patch on top of the level. Takes 2 minutes.
source "$(dirname "${BASH_SOURCE[0]}")/together/lib.sh"
begin mods
new="${1:-$PLAY_DIR/Conquest Rust.exe}"
export CONQUEST_SIZE=1280x720 PROFILE="$here/profile"
export CONQUEST_PLAY="4 UIAccept, 9 UIAccept, 14 UIAccept, 30 UIAccept, 36 UIDpadD, 37 UIAccept, 42 UIAccept, 47 UIAccept, 52 UIAccept, 81 UIAccept, 88 UIAccept, 96 KeyLJoyU 1, 104 MeleeAttack1, 113 close"
export CONQUEST_PICTURES="53,54,55,56,58,60,66,110"
take_place
declare -A on=([looks]="Gold Squares | Own Sounds | Film | not there" [level]="Broken | Whole Level" [patch]="Patch")
for run in looks level patch; do
    mkdir -p "$D/$run-made"
    node "$here/../mods.mjs" "$(cygpath -m "$GAME_DIR")" "$(cygpath -m "$D/$run-made")" || { fail "the mods are made"; finish; }
    printf 'mods = %s\r\n' "${on[$run]}" > "$D/$run-made/conquest.ini"
    BESIDE="$D/$run-made" bash "$here/real.sh" "$D/$run" 153 "$new" "$(cygpath -w "$GAME_DIR")" > "$D/$run.txt" 2>&1 &
done
wait
says() { grep -aqiE -- "$2" "$D/$1/log.txt"; }
for run in looks level patch; do
    check "$run: the Training level opens" says $run 'open .*levels.training\.bin.* -> ok'
    all_ended_well $run
done
check "a name that is not there is only noted" says looks 'there is no mod not there'
check "the picture of a mod, one folder deeper and with other capital letters" says looks 'mod Gold Squares: flash.loadscreen_training\.dds is read'
check "a bank of sounds as a file of its own" says looks 'open .*Own Sounds.*UI\.bnk -> ok'
check "a film" says looks 'mod Film: video.logo.ea\.bik is read'
check "a whole level" says level 'open .*Whole Level.*training\.pak -> ok'
check "an empty file does not count" [ "$(grep -aic 'mod Broken: .*filler' "$D/level/log.txt")" = 0 ]
check "a patch on a level" says patch 'open .*Patch.*training\.pak\.mini -> ok'
finish
