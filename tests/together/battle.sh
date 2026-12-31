#!/usr/bin/env bash
# battle.sh [game program] : a battle hosted by the launcher, with one friend or more.
#
# Both sides are the launcher's own code without its window (friend/). It proves: the launcher makes
# an invite, a friend gets in with it, both games start by themselves and are in one battle, and the
# friend's game ends and says why when the host ends it. Takes 1.5 minutes.
#   GUEST=<program> INVITE=<file>   as in journey.sh: another version or a wrong invite must end in FAIL
#   GUESTS=Ben,Cleo                 the friends (default: Ben)
#   MAP=Weathertop MODE=teamdm      names as in the launcher's maps.rs
#   LINES="antialiasing = best"     more lines for conquest.ini (\n between them); LINES_Ben: only for him
#   PLAY=30                         seconds in the battle
#   SYNC=Anna AWAY=60               the host has vertical sync, and after PLAY seconds he minimizes his
#                                   window for so many more, then plays on for PLAY seconds
#   BUSY=yes                        while he is away his PC is too slow for ten seconds
#   SYNC=Anna AWAY=always           his window is minimized as soon as it is there
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
begin battle
game="${1:-$PLAY_DIR/Conquest Rust.exe}" GUEST="${GUEST:-${1:-$PLAY_DIR/Conquest Rust.exe}}" GUESTS="${GUESTS:-Ben}"
IFS=, read -ra guests <<< "$GUESTS"
friend="$(friend_exe)" && [ -x "$friend" ] || die "friend.exe could not be built"
host=Anna
INVITE="${INVITE:-$D/$host/clipboard.txt}"
note_players
export CONQUEST_PICTURES=15,28,38,48
# Side, class, a place to appear, some steps; in seconds after the start of each game.
keys="25.5 UIAccept, 29 UIAccept, 33 UIAccept, 40 KeyLJoyU 3"
take_place
say "place $(basename "$PLACE"); host's game $(sum "$game"), friends' game $(sum "$GUEST")"

CONQUEST_PLAY="24 UIDpadL, $keys" bash "$here/real.sh" "$D/$host" 290 "$friend" host work=. program="$(cygpath -ma "$game")" at="$NET.70.1" \
    name=$host guests=${#guests[@]} map="${MAP:-Weathertop}" mode="${MODE:-teamdm}" pictures=yes seconds=260 > "$D/$host.txt" 2>&1 &
n=0
for who in "${guests[@]}"; do
    n=$((n + 1))
    CONQUEST_PLAY="24 UIDpadR, $keys" bash "$here/real.sh" "$D/$who" 280 "$friend" join work=. program="$(cygpath -ma "$GUEST")" at="$NET.$((70 + n)).1" \
        names="$who" invite="$(cygpath -m "$INVITE")" pictures=yes seconds=250 wait=60 > "$D/$who.txt" 2>&1 &
done

window() { say "$host's window: $(powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$here/away.ps1")" "$(cygpath -w "$D/$host")" "$1" | tr -d "\r")"; }
check "$host's launcher makes an invite" wait_for 60 test -s "$D/$host/clipboard.txt"
for who in "${guests[@]}"; do check "$who gets in with it" wait_for 30 has "$(friend_log "$who")" "connection: is in"; done
if [ "${AWAY:-}" = always ]; then for _ in 1 2 3 4 5 6; do window away; ! tail -n 1 "$D/result.txt" | grep -q minimized || break; done; fi
everybody_plays() { local w; for w in $host "${guests[@]}"; do [ "$(most_players "$w")" = $((${#guests[@]} + 1)) ] || return 1; done; }
if [ $FAILED = 0 ]; then
    check "all $((${#guests[@]} + 1)) are in one battle, in every copy" wait_for 120 everybody_plays
    sleep "${PLAY:-30}"
    if [ "${AWAY:-0}" -gt 0 ] 2> /dev/null; then
        window away; [ -z "${BUSY:-}" ] || window busy; sleep "$AWAY"; window back; sleep "${PLAY:-30}"
    fi
    say "the host ends it"
    echo "$host end" > "$D/do.tmp"; mv "$D/do.tmp" "$D/$host/do.txt"
else
    say "without his friends the rest proves nothing"
    for who in $host "${guests[@]}"; do echo quit > "$D/$who/do.txt"; done
fi
wait
if [ $FAILED = 0 ]; then
    for who in "${guests[@]}"; do check "$who is told that the host has ended it" has "$(friend_log "$who")" "TOLD: The host has ended the game"; done
    same_battle $host "${guests[@]}"
    all_ended_well $host "${guests[@]}"
    pictures=()
    while IFS= read -r p; do pictures+=("$p"); done < <(find "$D" -path '*/user/picture-*.png' | sort -t- -k2)
    [ ${#pictures[@]} = 0 ] || { sheet "$D/sheet.png" "${pictures[@]}"; say "look at $D/sheet.png"; }
fi
what_they_were_told $host "${guests[@]}"
finish
