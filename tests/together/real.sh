#!/usr/bin/env bash
# real.sh <folder below runs/> <seconds> <program> [arguments]
# Runs one real program unseen and silent in a folder of its own, for at most so many seconds.
#
# The folder is emptied first. Then it holds the program's copy, log.txt (every line with its second)
# and exit.txt ("exit 0", or why it was stopped); for the game also user/ with saves and pictures.
#   PROFILE=<folder>   the game's user folder to begin with
#   BESIDE=<folder>    files to put beside the program, such as conquest.ini and mods
#   CONQUEST_PLAY, CONQUEST_PICTURES, CONQUEST_ONLINE ..   see "Work on it" in the source's README
# While the player's own game or launcher runs nothing is started, and a run under way is stopped at
# once: a test must never cost him speed or his place in a match. Stopped is only what was started
# here, by its number.
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
folder="$1"; limit="$2"; program="$3"; shift 3 || die "real.sh <folder> <seconds> <program> [arguments]"
program="$(realpath -- "$program")"
case "$folder" in
    *..*) die "real.sh: no .. in the folder" ;;
    "$RUNS"/?*) ;;
    *) die "real.sh: the folder must lie below $RUNS, because it is emptied" ;;
esac
make_room

export CONQUEST_QUIET=1
unset CONQUEST_SHOW

stop_program() {
    local number
    number=$(cat "/proc/$(cat "$folder/pid" 2> /dev/null)/winpid" 2> /dev/null) && taskkill.exe //F //PID "$number" > /dev/null 2>&1
}
end() {
    [ -z "$running" ] || { stop_program; wait; echo "stopped by the test" > "$folder/exit.txt"; }
    give_place
}
running=
trap end EXIT
trap 'exit 130' INT TERM
take_place # does nothing if the script that called has one

# With little free memory the copies push each other out to the disk. Wait for up to 3 minutes.
for _ in $(seq 36); do
    [ "$(awk '/^MemFree:/ { print int($2 / 1024) }' /proc/meminfo)" -lt 2500 ] || break
    sleep 5
done

rm -rf "$folder"; mkdir -p "$folder" && cd "$folder" || exit 2
name="$(basename "$program")"
[ "$name" != "Conquest Rust.exe" ] || name=conquest.exe # that name is for the player's own, see player_plays
cp "$program" "$name" || exit 2
[ -z "${PROFILE:-}" ] || cp -r "$PROFILE" user
[ -z "${BESIDE:-}" ] || cp -rl "$BESIDE"/. . || exit 2

make_room
# Every line gets its second. The folders of the game and of its user files are left out: the same
# file has the same name in every run, and no name of a person stands there.
cut="$(for d in "$GAME_DIR" "$folder/user" "$folder"; do cygpath -w "$d"; cygpath -d "$d" 2> /dev/null; done)"
export cut
stamp='BEGIN { $| = 1; $start = time; @cut = split /\n/, $ENV{cut} } for my $folder (@cut) { s/\Q$folder\E\\//i } printf "%6.2f %s", time - $start, $_'
{
    "./$name" "$@" 2>&1 &
    echo $! > pid
    wait $!
    echo "exit $?" > ended
} | perl -MTime::HiRes=time -ne "$stamp" > log.txt &
running=yes
end_at=$((SECONDS + limit))
why=
until [ -s ended ]; do
    sleep 1
    if [ $((SECONDS % 2)) = 0 ] && player_plays; then why="stopped for the player"; break; fi
    if [ $SECONDS -ge $end_at ]; then why="stopped after $limit seconds"; break; fi
done
[ -z "$why" ] || stop_program
wait
running=
[ -n "$why" ] || why="$(cat ended)"
rm -f ended pid
echo "$why" > exit.txt
echo "$why; $(grep -ao '[0-9.]* frames per second.*' log.txt | tr -d '\r' | paste -sd';' | cut -c1-200)"
case "$why" in "exit 0") exit 0 ;; *player) exit $STOPPED ;; *) exit 1 ;; esac
