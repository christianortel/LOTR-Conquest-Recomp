#!/usr/bin/env bash
# single.sh [game program] [older game program] : one player alone, beside an older program.
#
# It proves: menus, the Training level, walking and striking work without a connection, the program
# opens none, and it ends cleanly. With an older program the same run is made with it at the same
# moment: the new one must open the same files and not be much slower, and what else differs in the
# log is shown, for a person to judge. Takes 2 minutes.
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
begin single
new="${1:-$PLAY_DIR/Conquest Rust.exe}" old="${2:-}"
export CONQUEST_SIZE=1280x720 PROFILE="$here/profile"
runs=(new)
[ -z "$old" ] || runs+=(old)

# What the player presses, with its second. Three presses skip the films. "Click to start" takes a press
# about 6 seconds after the last film, so it gets it late: a press too early is lost, and all later ones
# hit another menu. Then the first menu's second row and its first choice, the level, class and place to
# appear, a step and a blow, and the window is closed.
KEYS="4 UIAccept, 9 UIAccept, 14 UIAccept, 30 UIAccept, 36 UIDpadD, 37 UIAccept, 42 UIAccept, 47 UIAccept, 52 UIAccept, 81 UIAccept, 88 UIAccept, 96 KeyLJoyU 1, 104 MeleeAttack1, 113 close"
play_all() { # play_all <pace in percent> : each program in its own copy, at the same moment
    export CONQUEST_PLAY="$(perl -pe "s/(^|, )(\d+)/\$1 . int(\$2 * $1 \/ 100)/ge" <<< "$KEYS")"
    pictures=($((66 * $1 / 100)) $((91 * $1 / 100)) $((110 * $1 / 100)))
    export CONQUEST_PICTURES="$(IFS=,; echo "${pictures[*]}")"
    for run in "${runs[@]}"; do
        bash "$here/real.sh" "$D/$run" $((113 * $1 / 100 + 40)) "${!run}" "$(cygpath -w "$GAME_DIR")" > "$D/$run.txt" 2>&1 &
    done
    wait
    ! grep -qs "for the player" "$D"/*/exit.txt || finish
}
files() { grep -aos "open .* -> ok" "$D/$1/log.txt" | sort -u; }
opened() { files "$1" | grep -qi 'levels.training\.bin'; }
all_opened() { for run in "${runs[@]}"; do opened "$run" || return 1; done; }

# Frames per second in the middle of all reports.
speed() { grep -ao '[0-9]* *frames per second\|[0-9.]* frames per second' "$D/$1/log.txt" | sort -n | awk '{ v[NR] = int($1) } END { print NR ? v[int((NR + 1) / 2)] : 0 }'; }
# The kinds of lines in a log: without times, numbers of threads and measured values.
kinds() {
    sed -E 's/^ *[0-9]+\.[0-9]+ +//; s/\[ *[0-9]+\] *//; s/[0-9]+(\.[0-9]+)? (frames per second|ms|seconds|s\b)/N \2/g
            s/0x[0-9a-fA-F]+/0xN/g; s/\b[0-9]+x\b/Nx/g; s/ [0-9.]+ of [0-9.]+ MiB/ N of N MiB/; s/brightness [0-9]+/brightness N/' "$D/$1/log.txt" | sort -u
}

take_place
say "place $(basename "$PLACE"); new program $(sum "$new"), older one $([ -n "$old" ] && sum "$old" || echo none)"
play_all "${PACE:-100}"
if ! all_opened; then
    say "not all came to the Training level: once more, slower"
    for run in "${runs[@]}"; do mv "$D/$run" "$D/$run-first-try"; done
    play_all 160
fi
check "the Training level opens" opened new
check "no connection is opened" [ "$(grep -aic 'LAN socket\|hosting:\|router' "$D/new/log.txt")" = 0 ]
all_ended_well new
[ -z "$old" ] || check "the older program opens it too" opened old
if [ -n "$old" ] && opened old; then
    check "it opens the same files as the older program ($(files new | wc -l))" [ "$(files new)" = "$(files old)" ]
    a=$(speed new) b=$(speed old)
    check "it is not much slower: $a frames per second, the older one $b" [ $((a * 100)) -ge $((b * 70)) ]
    kinds new > "$D/new.kinds"; kinds old > "$D/old.kinds"
    say "lines in only one of the logs (< older, > new), to be judged by a person:"
    diff "$D/old.kinds" "$D/new.kinds" | grep '^[<>]' | cut -c1-200 | head -n 30 | tee -a "$D/result.txt"
fi
sheet "$D/sheet.png" $(for s in "${pictures[@]}"; do for r in "${runs[@]}"; do ls "$D/$r/user/picture-$s.png" 2> /dev/null; done; done) && say "look at $D/sheet.png"
finish
