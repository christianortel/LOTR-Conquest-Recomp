# journey.sh : one player hosts through the game's own menus, friends join him with an invite.
# It is read by host.sh and campaign.sh, which say what the host presses; "journey" does the rest.
#
#   GUEST=<program>     the friends' game, if it is not the host's: another version must end in FAIL
#   INVITE=<file>       the invite the friends paste, if it is not the host's: must end in FAIL
#   FRIENDS="lobby match"   when each friend pastes it (up to three): in the lobby, or when the match runs
#   PACE=130            how slowly the host presses his keys, in percent; 100 is enough on an idle PC
#   LOBBY=30 PLAY=60    seconds from the lobby to "Start Game", and from there to the end
#   END=close           at the end the host closes his window; END=kill: his PC fails
#   NAME=<name>         the folder below runs/ for the results
#
# The host's program is exactly the one that players get. It is steered from outside by CONQUEST_PLAY,
# a list of keys with their second. That list must be complete before the start, so it relies on the
# menus being there in time; if the lobby does not come, the host tries once more and slower.

NAMES=(Ben Cleo Dora)

# ---- the list of keys; times in ms ----

at=0 keys=
later() { at=$((at + $1)); }
paced() { at=$((at + $1 * PACE / 100)); } # like later, but longer at a slower pace
press() { keys+="${keys:+, }$((at / 1000)).$(printf %03d $((at % 1000))) $*"; } # press <action> [seconds]

# From the start to the page "Online Game". "Accept" skips the films, passes "Click to start" and
# opens page after page however long the PC takes, up to the lobby of the first kind of game; one
# "Cancel" goes back from there.
to_online_game() {
    at=0 keys=
    paced 4000
    for _ in $(seq 11); do press UIAccept; paced 3000; done
    paced 1000; press UICancel
    paced 3000; press UIDpadD
    paced 1500; press UIAccept
    paced 3500
}

# ---- the host ----

host_starts() {
    to_online_game
    open_lobby;  paced 4000; lobby=$at
    choose_battle
    at=$((lobby + LOBBY * 1000)); start=$at; press UIAccept # "Start Game"
    play_host
    end=$((start + PLAY * 1000))
    at=$end; [ "$END" = kill ] || press close
    say "the host starts, keys at $PACE %: lobby after $((lobby / 1000)) s, Start Game after $((start / 1000)) s, end after $((end / 1000)) s"
    (
        export CONQUEST_ONLINE="$NET.$SUBNET.1" CONQUEST_PLAY="$keys" PROFILE="$here/profile"
        CONQUEST_PICTURES="$(picture_times)" exec bash "$here/real.sh" "$D/host" $((end / 1000 + 60)) "$HOST" "$(cygpath -w "$GAME_DIR")"
    ) > "$D/host.txt" 2>&1 &
    host_job=$!
    host_since=$SECONDS
}
picture_times() {
    local l=$((lobby / 1000)) s=$((start / 1000)) e=$((end / 1000)) t
    printf '%d,%d,%d,%d' $((l - 10)) $((l + 5)) $((s - 3)) $((s + 8))
    for ((t = s + 22; t < e - 1; t += 10)); do printf ',%d' $t; done
}
# His program ends at once, as when his PC fails. Only the copy that was started here.
stop_host() { kill "$host_job" 2> /dev/null; wait "$host_job" 2> /dev/null; }
in_lobby() { has "$D/host/log.txt" "hosting: the invite is ready"; }
host_reaches_lobby() {
    host_starts
    wait_for $((lobby / 1000 + PACE * 40 / 100)) in_lobby && return
    say "no lobby at this pace: once more, slower"
    stop_host
    grep -qs "for the player" "$D/host/exit.txt" && finish
    mv "$D/host" "$D/host-first-try"
    PACE=$((PACE * 160 / 100))
    host_starts
    wait_for $((lobby / 1000 + PACE * 40 / 100)) in_lobby
}
# The first level he opens that is no menu.
level() { grep -aio 'open levels.*\.bin -> ok' "$D/host/log.txt" 2> /dev/null | sed 's/.*levels.//; s/\.bin.*//' | grep -vix 'legal\|shell' | head -n 1; }
match_runs() { [ -n "$(level)" ]; }

# ---- the friends ----

friend_joins() { # friend_joins <number> <seconds to wait for the invite>
    local name="${NAMES[$1]}"
    (
        export CONQUEST_PLAY="$(friend_keys "$1")" CONQUEST_PICTURES="18,28,36,42,54,66,78,90,102,114,126,138"
        exec bash "$here/real.sh" "$D/$name" 440 "$FRIEND" join work=. program="$(cygpath -ma "$GUEST")" at="$NET.$((SUBNET + 1 + $1)).1" \
            invite="$(cygpath -m "$INVITE")" names="$name" pictures=yes wait="$2" seconds=420
    ) > "$D/$name.txt" 2>&1 &
}
is_in() { has "$(friend_log "$1")" "connection: is in"; }
all_friends() { # all_friends lobby|match <command> : for those who come then; the command gets the number
    local n=0 when
    for when in $FRIENDS; do [ "$when" != "$1" ] || "$2" $n; n=$((n + 1)); done
}
lobby_friend_starts() { friend_joins "$1" 90; }
match_friend_starts() { friend_joins "$1" 60; }
lobby_friend_is_in() { check "${NAMES[$1]} pasted it, is in the host's game and waits" wait_for 40 is_in "${NAMES[$1]}"; }

# ---- all of it ----

# journey <host's program> <third number of the addresses> <level that must open, "" for any>
journey() {
    HOST="$1" SUBNET="$2" EXPECTED="$3"
    GUEST="${GUEST:-$HOST}" INVITE="${INVITE:-$D/host/user/clipboard.txt}" END="${END:-close}" PACE="${PACE:-130}"
    copies=(host)
    for _ in $FRIENDS; do copies+=("${NAMES[$((${#copies[@]} - 1))]}"); done
    friends=("${copies[@]:1}")
    [ ${#friends[@]} -ge 1 ] && [ ${#friends[@]} -le ${#NAMES[@]} ] || die "FRIENDS: one to three times lobby or match"
    FRIEND="$(friend_exe)" && [ -x "$FRIEND" ] || die "friend.exe could not be built"
    note_players
    take_place
    say "place $(basename "$PLACE"); host's game $(sum "$HOST"), friends' game $(sum "$GUEST"), friends come in: $FRIENDS"
    friends_come_in
    battle_runs
    judge
    sheets
    finish
}
# If one step fails, the next ones prove nothing: everybody goes home.
give_up() {
    say "the rest would prove nothing, everything stops here"
    stop_all
    what_they_were_told "${friends[@]}"
    sheets
    finish
}

friends_come_in() {
    check "the host reaches his lobby" host_reaches_lobby
    [ $FAILED = 0 ] || give_up
    all_friends lobby lobby_friend_starts
    check "his invite is in the clipboard" wait_for 40 test -s "$D/host/user/clipboard.txt"
    all_friends lobby lobby_friend_is_in
    [ $FAILED = 0 ] || give_up
}

battle_runs() {
    check "the battle opens" wait_for $((LOBBY + PLAY)) match_runs
    [ $FAILED = 0 ] || give_up
    local level; level="$(level)"
    [ -z "$EXPECTED" ] || check "it is the one that was chosen: $level" [ "${level,,}" = "${EXPECTED,,}" ]
    sleep 10
    all_friends match match_friend_starts
    if [ "$END" = kill ]; then
        while [ $SECONDS -lt $((host_since + end / 1000)) ] && [ ! -e "$D/host/exit.txt" ]; do sleep 1; done
        say "the host's PC fails: his program is stopped"
        stop_host
    fi
    wait "$host_job"
    say "the host's game has ended"
    wait
}

judge() {
    ! grep -qs "for the player" "$D"/*/exit.txt || finish
    local who seen reason="The host has ended the game"
    for who in "${friends[@]}"; do
        seen="$(most_players "$who")"
        check "$who was in the battle with everybody: saw ${seen:-no} of ${#copies[@]} players" [ "${seen:-0}" -ge ${#copies[@]} ]
    done
    same_battle "${copies[@]}"
    [ "$END" != kill ] || reason="The connection to the host was lost"
    for who in "${friends[@]}"; do check "$who is told: $reason" has "$(friend_log "$who")" "his game's end: TOLD: $reason"; done
    if [ "$END" = kill ]; then all_ended_well "${friends[@]}"; else all_ended_well "${copies[@]}"; fi
    what_they_were_told "${friends[@]}"
}

# ---- pictures: what all of them saw at the same moment ----

# The picture of a friend's game nearest to that moment, at most 9 seconds away; while his game does
# not run, what stood in his launcher's window then.
seen_by() { # seen_by <name> <time>
    local found
    found=$(find "$D/$1/$1/user" -name 'picture-*.png' -printf '%T@ %p\n' 2> /dev/null | awk -v t="$2" '{ d = $1 - t; if (d < 0) d = -d } d <= 9 && (best == "" || d < best) { best = d; sub(/^[^ ]* /, ""); f = $0 } END { print f }')
    [ -n "$found" ] || found=$(find "$D/$1/$1" -maxdepth 1 -name 'window-*.png' -printf '%T@ %p\n' 2> /dev/null | sort -n | awk -v t="$2" '$1 <= t + 1 { sub(/^[^ ]* /, ""); f = $0 } END { print f }')
    echo "$found"
}
sheets() {
    local picture who found files second n=0
    while IFS= read -r picture; do
        files=("$picture")
        for who in "${NAMES[@]}"; do
            [ -d "$D/$who" ] || continue
            found="$(seen_by "$who" "$(date -r "$picture" +%s)")"
            [ -z "$found" ] || files+=("$found")
        done
        second="$(basename "$picture" .png)"
        printf -v second %03d "${second#picture-}"
        sheet "$D/sheet-$second.png" "${files[@]}" && n=$((n + 1))
    done < <(find "$D/host/user" -maxdepth 1 -name 'picture-*.png' 2> /dev/null)
    say "$n sheets of pictures, look at them: $D/sheet-*.png"
}
