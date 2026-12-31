#!/usr/bin/env bash
# Puts a finished pair, game and launcher, into Play and "For your friend":
#   bash install.sh <sum of the game> <sum of the launcher> [<pair> [<Play> <friend> <backup>]]
# <sum>: SHA-256, at least 16 digits, of the programs that were tested: no other build gets in.
# <pair>: a folder with both programs and, if they changed, "Launcher licences.txt" and
#     "READ ME FIRST.txt". Without it: dist and launcher/dist.
# The other folders are ../Play, "../For your friend" and backup, where the old files stay.
# Either everything is replaced or nothing. Play/user and conquest.ini are never touched.
set -euo pipefail
stop() { echo "STOP: $*. Nothing is changed."; exit 1; }
[ $# = 2 ] || [ $# = 3 ] || [ $# = 6 ] || { sed -n '2,8s/^# //p' "$0"; exit 2; }
sums=("${1,,}" "${2,,}"); shift 2
for d; do shift; set -- "$@" "$(realpath -m -- "$d")"; done
cd "$(dirname "$0")"
play="${2:-../Play}"; friend="${3:-../For your friend}"; backup="${4:-backup}"
# Another ending than .exe is for the test with small text files (tests/install.sh).
game="Conquest Rust.${ENDING:-exe}"; launcher="Conquest Launcher.${ENDING:-exe}"
if [ $# = 0 ]; then from=(dist launcher/dist launcher/dist launcher/dist); else from=("$1" "$1" "$1" "$1"); fi

# What goes where: source, target.
src=(); dst=(); add() { src+=("$1"); dst+=("$2"); }
for d in "$play" "$friend"; do
    [ -d "$d" ] || stop "there is no folder $d"
    add "${from[0]}/$game" "$d/$game"; add "${from[1]}/$launcher" "$d/$launcher"
    if [ -f "${from[2]}/Launcher licences.txt" ]; then add "${from[2]}/Launcher licences.txt" "$d/Launcher licences.txt"; fi
done
if [ -f "${from[3]}/READ ME FIRST.txt" ]; then add "${from[3]}/READ ME FIRST.txt" "$friend/READ ME FIRST.txt"; fi

sum() { sha256sum < "$1" | cut -d' ' -f1; }
# The name of this PC's user, only as the name of a folder: "Max" alone stands in every program.
user="$(printf %s "$USERNAME" | sed 's/[.(){}^$]/\\&/g')"
check() { # <program> <its sum as it was tested>
    [ -s "$1" ] || stop "there is no $1"
    [ ${#2} -ge 16 ] || stop "the sum $2 is too short"
    case "$(sum "$1")" in "$2"*) ;; *) stop "$1 is $(sum "$1" | cut -c1-16), tested was ${2:0:16}";; esac
    if grep -aqiE "[\\\\/]$user[\\\\/]|[a-z]:[\\\\/]+users[\\\\/]|CONQUEST_(MENUS|CAMP|SLOW|TRY_UPDATE)" "$1"; then stop "$1 contains folder names of this PC or test help"; fi
}
check "${src[0]}" "${sums[0]}"; check "${src[1]}" "${sums[1]}"
shown() { FILE="$(cygpath -wa "$1")" powershell.exe -NoProfile -Command '(Get-Item -LiteralPath $env:FILE).VersionInfo.FileVersion' | tr -d '\r'; }
version="$(shown "${src[0]}")"; other="$(shown "${src[1]}")"
# The game of 0.3.0 and before shows no version, its launcher does: the way back to them stays open.
if [ -z "$version" ]; then case "$other" in 0.[0-2].*|0.3.0) echo "NOTE: the game shows no version, as those up to 0.3.0 do. The launcher is '$other'."; version="$other";; esac; fi
[ "$version" = "$other" ] || stop "the game is version '$version', the launcher '$other'"

# A program that runs cannot be replaced, and its player would lose his game.
idle() {
    local names f
    names="$(A="$(cygpath -wal "$play")" B="$(cygpath -wal "$friend")" powershell.exe -NoProfile -Command '
        $n = Get-CimInstance Win32_Process -ErrorAction Stop | Where-Object { $p = $_.ExecutablePath
            if ($p) { $p.StartsWith($env:A + "\", 5) -or $p.StartsWith($env:B + "\", 5) } else { $_.Name -like "Conquest *" } } | ForEach-Object Name
        "looked: " + ($n -join ", ")' 2>/dev/null | tr -d '\r')" || true
    case "$names" in "looked: ") ;; "looked: "*) stop "a program from these folders runs: ${names#looked: }";; *) stop "could not look which programs run";; esac
    # Windows lets nobody write to a program that runs, under whatever name it was started.
    for f in "${dst[@]}"; do if [ -e "$f" ] && ! ( exec 3<>"$f" ) 2>/dev/null; then stop "$f is in use"; fi; done
}
idle

# First everything beside its place and the old files into the backup, then the change itself.
kept=(); moved=0
back() {
    local n bad=""; trap - EXIT
    for f in "${dst[@]}"; do rm -f "$f.new" || true; done
    [ $moved = 0 ] && return
    # One file that cannot be put back must not keep the others from it.
    for ((n = 0; n < moved; n++)); do
        if [ -z "${kept[$n]}" ]; then rm -f "${dst[$n]}" || bad="$bad, ${dst[$n]}"
        else cmp -s "${kept[$n]}" "${dst[$n]}" || cp -p "${kept[$n]}" "${dst[$n]}" || bad="$bad, ${dst[$n]}"; fi
    done
    if [ -z "$bad" ]; then echo "STOP: a file could not be replaced. The old files are back."
    else echo "STOP: a file could not be replaced, and these are not the old ones again: ${bad#, }. Close game and launcher and copy them from $backup."; fi
}
trap back EXIT
mkdir -p "$backup"
for n in "${!dst[@]}"; do
    f="${dst[$n]}"; cp -p "${src[$n]}" "$f.new"; cmp "${src[$n]}" "$f.new"
    if [ ! -e "$f" ]; then kept+=(""); continue; fi
    # The day and minute of the file and its sum: the same file is kept once.
    name="$(basename "$f")"; k="$backup/${name%.*} $(date -r "$f" +%m%d-%H%M) $(sum "$f" | cut -c1-8).${name##*.}"
    cmp -s "$f" "$k" || cp -p "$f" "$k" # not there yet, or broken off half way
    cmp "$f" "$k"; kept+=("$k")
done
idle
for f in "${dst[@]}"; do moved=$((moved + 1)); mv -f "$f.new" "$f"; done
for n in "${!dst[@]}"; do cmp "${src[$n]}" "${dst[$n]}"; done
trap - EXIT
echo "installed: version ${version:-?}, game $(sum "${src[0]}" | cut -c1-16), launcher $(sum "${src[1]}" | cut -c1-16)"
printf '  %s\n' "${dst[@]}"
echo "the old files are in $backup"
