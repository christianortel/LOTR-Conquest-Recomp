# lib.sh : what the scripts in this folder share. It is read by them ("source"), not started.
#
# From the environment:
#   GAME_DIR     the folder of the game's files (default: "The Lord of the Rings Conquest" beside the source)
#   PLAY_DIR     where the finished programs are (default: "Play" beside the source); only copied from
#   PAIRS        how many matches may run at once on this PC (default 2)
#   PLACES_DIR   where the places are kept (default: one folder for the whole PC)
#   NET          the first two numbers of the addresses, 127.x: two people who test at once need different ones
#   TEST_COPIES  one more folder whose "Conquest Rust.exe" is not the player's, but a test's

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
top="$(cd "$here/../.." && pwd)"
RUNS="$here/runs"
export GAME_DIR="${GAME_DIR:-$top/../The Lord of the Rings Conquest}"
export PLAY_DIR="${PLAY_DIR:-$top/../Play}"
# Without "..", because the logs leave this folder out (real.sh).
GAME_DIR="$(cd "$GAME_DIR" 2> /dev/null && pwd || echo "$GAME_DIR")"
export PAIRS="${PAIRS:-2}" PLACES_DIR="${PLACES_DIR:-${TMP:-/tmp}/conquest-places}" NET="${NET:-127.173}"

STOPPED=3 # exit code: it made room for the player, this says nothing about the programs

die() { echo "$*" >&2; exit 2; }
sum() { sha256sum "$1" | cut -c1-16; }

# ---- the player goes first ----

# The player's own game or launcher runs. That is every "Conquest Rust.exe" and "Conquest Launcher.exe"
# but the copies in the results of these tests. If Windows gives no answer, it counts as yes.
player_plays() {
    local all copies=(-e '\tests\together\runs\')
    [ -z "${TEST_COPIES:-}" ] || copies+=(-e "$(cygpath -w "$TEST_COPIES")\\")
    all="$(ps -W)" && [ -n "$all" ] || return 0
    grep -Ei 'Conquest (Rust|Launcher)\.exe' <<< "$all" | grep -qviF "${copies[@]}"
}
make_room() { ! player_plays || { echo "The player's game or launcher is running: nothing is started."; exit $STOPPED; }; }

# ---- places ----

# A PC carries only a few copies of the game at once: too many, and a match fails because it is slow.
# So every test holds a place while its copies run, and the next one waits. A place is a folder,
# because only one program can make it. What a killed test has left behind is taken away.
take_place() {
    [ -z "${PLACE:-}" ] || return 0
    mkdir -p "$PLACES_DIR"
    local n place
    while :; do
        for n in $(seq "$PAIRS"); do
            place="$PLACES_DIR/match$n"
            if [ -s "$place/holder" ] && ! kill -0 "$(< "$place/holder")" 2> /dev/null && mv "$place" "$place.left.$$" 2> /dev/null; then rm -r "$place.left.$$"; fi
            mkdir "$place" 2> /dev/null || continue
            echo $$ > "$place/holder"
            export PLACE="$place"
            HOLDS=yes
            return 0
        done
        sleep 1
    done
}
give_place() { [ -z "${HOLDS:-}" ] || { rm -f "$PLACE/holder"; rmdir "$PLACE" 2> /dev/null; HOLDS=; PLACE=; }; }

# ---- one part of the tests ----

# begin <name> : the folder for its results, and nothing inherited that would change how the game runs.
begin() {
    local v
    [[ "$NET" =~ ^127\.[0-9]+$ ]] || die "NET=$NET: tests stay on this PC, the addresses begin with 127."
    [ -f "$GAME_DIR/Conquest.exe" ] || die "No game in \"$GAME_DIR\". Set GAME_DIR."
    make_room
    for v in $(compgen -A export CONQUEST_) $(compgen -A export TUNNEL_); do unset "$v"; done
    export CONQUEST_QUIET=1 LAUNCHER_GAME="$(cygpath -m "$GAME_DIR")"
    D="$RUNS/${NAME:-$1}"
    [[ "$(basename "$D")" =~ ^[A-Za-z0-9_-]+$ ]] || die "NAME: letters, digits, - and _ only"
    rm -rf "$D"; mkdir -p "$D" || exit 2
    FAILED=0
    host=host # the folder of the program that hosts
    T0=$SECONDS
    trap clean_up EXIT
    trap 'exit 130' INT TERM
}
# Whatever happens: everything started from here ends, and the place is free again.
stop_all() {
    local job
    for job in $(jobs -p); do kill "$job" 2> /dev/null; done
    wait
}
clean_up() { stop_all; give_place; }
say() { printf '%s %4d s: %s\n' "$(date +%H:%M:%S)" $((SECONDS - T0)) "$*" | tee -a "$D/result.txt"; }
pass() { say "PASS $*"; }
fail() { say "FAIL $*"; FAILED=$((FAILED + 1)); }
# check "<what should be so>" <command that tells>
check() { local what="$1"; shift; if "$@"; then pass "$what"; else fail "$what"; fi; }
# The last line, and the exit code: 0 passed, 1 failed, 3 stopped for the player.
finish() {
    wait
    if grep -qs "for the player" "$D"/*/exit.txt; then say "RESULT: STOPPED for the player. Run it again."; exit $STOPPED; fi
    if [ $FAILED = 0 ]; then say "RESULT: PASS"; exit 0; fi
    say "RESULT: FAIL, $FAILED of the checks"
    exit 1
}

has() { grep -aq -- "$2" "$1" 2> /dev/null; } # has <file> <words>
# wait_for <seconds> <command> : until it succeeds. Gives up early once the host's program has ended.
wait_for() {
    local end=$((SECONDS + $1)); shift
    until "$@"; do
        if [ $SECONDS -ge $end ] || [ -e "$D/$host/exit.txt" ]; then return 1; fi
        sleep 0.5
    done
}

# ---- what every match has to show ----

friend_log() { echo "$D/$1/$1/friend.log"; } # what the launcher of this friend said and showed

# How many players his game has seen at once.
most_players() { grep -ao 'his game says: Playing([0-9]*' "$(friend_log "$1")" 2> /dev/null | grep -o '[0-9]*$' | sort -n | tail -n 1; }

# The last words in the friends' launchers, and when each of them got how far.
what_they_were_told() {
    local who line
    for who; do
        while IFS= read -r line; do say "  $who: $line"; done < <(grep -aoE "(connection|his game's end|trouble): TOLD: .*|RESULT.*" "$(friend_log "$who")" 2> /dev/null | cut -c1-260)
    done
}

# The game notes the names and armies of the first four players in its log on every change (peek.pl).
note_players() {
    local p all=
    for p in 24 28 2c 30; do all+=",cd7f20+$p+84+ac,cd7f20+$p+1ca4,cd7f20+$p+1ca0"; done
    export CONQUEST_SIZE=960x540 CONQUEST_PEEK="${all#,}"
}
# same_battle <who> .. : every copy has the players in its memory that the first one has, in the same armies.
same_battle() {
    local first="$1" who his seen
    first="$(perl "$here/peek.pl" "$D/$1/log.txt")"
    for who in "${@:2}"; do
        his="$(perl "$here/peek.pl" "$D/$who/log.txt")"
        seen="$who and $1 have the same players in the same armies: $his"
        [ "$his" = "$first" ] || seen+="; $1: $first"
        check "$seen" [ "$his" = "$first" -a "$his" != nobody ]
    done
}

# all_ended_well <folder of a program> .. : by itself, without an error, and with a picture that is not black.
all_ended_well() {
    local who log bright invites
    for who; do
        log="$D/$who/log.txt"
        check "$who: ended by itself with exit code 0 ($(cat "$D/$who/exit.txt" 2> /dev/null))" grep -qsx "exit 0" "$D/$who/exit.txt"
        check "$who: no error in the log" no_error "$log"
        bright=$(grep -ao 'average brightness [0-9]*' "$log" | tail -n 3 | grep -o '[0-9]*$' | sort -n | tail -n 1)
        check "$who: the last pictures show something (brightness ${bright:-none})" [ "${bright:-0}" -ge 10 ]
    done
    # An invite lets in whoever has it, so it belongs into no log.
    invites=$(find "$D" -name '*.log' -o -name 'log.txt' -o -name 'result.txt' | tr '\n' '\0' | xargs -0 grep -alE 'CONQUEST[0-9A-Z]{40}')
    check "no invite stands in a log${invites:+: $invites}" [ -z "$invites" ]
}
no_error() { local e; e=$(grep -am 1 'FATAL\|panicked' "$1") && { say "  $e"; return 1; }; [ -s "$1" ]; }

# ---- programs and pictures ----

# Builds friend.exe if the launcher's or the tunnel's source has changed, and says where it is.
# New crates are fetched only with CARGO_NET_OFFLINE=false.
friend_exe() {
    if [ -n "${FRIEND_EXE:-}" ]; then echo "$FRIEND_EXE"; return; fi
    local target="${CARGO_TARGET_DIR:-$here/friend/target}"
    CARGO_NET_OFFLINE="${CARGO_NET_OFFLINE:-true}" nice -n 10 cargo build -q --release -j "${JOBS:-6}" --manifest-path "$(cygpath -m "$here/friend/Cargo.toml")" --target-dir "$(cygpath -m "$target")" >&2 || return 1
    cygpath -u "$target/release/friend.exe"
}
# sheet <file.png> <picture> .. : several pictures on one sheet, two in a row, each with its name.
sheet() {
    local out="$1" all= f; shift
    for f; do all+="${all:+|}$(cygpath -w "$f")"; done
    powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$(cygpath -w "$here/sheet.ps1")" "$(cygpath -w "$out")" 800 "$all" > /dev/null
}
