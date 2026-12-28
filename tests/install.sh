#!/usr/bin/env bash
# Tries install.sh on made-up folders with small text files, never on the real ones.
set -uo pipefail
cd "$(dirname "$0")/.."
t="$PWD/generated/tests/install"; rm -rf "$t"; mkdir -p "$t"/{pair,Play/user/saves,friend,backup}
export ENDING=txt; g="Conquest Rust.txt"; l="Conquest Launcher.txt"; bad=0
sum() { sha256sum < "$1" | cut -c1-64; }
all() { ( cd "$t" && find Play friend backup -type f -printf '%T@ %p\n' | sort -k2 && find Play friend backup -type f | sort | tr '\n' '\0' | xargs -0 sha256sum ); }
ok() { if "${@:2}"; then echo "ok: $1"; else echo "WRONG: $1"; bad=1; fi; }
try() { bash install.sh "$(sum "$t/pair/$g")" "$(sum "$t/pair/$l")" "$t/pair" "$t/Play" "$t/friend" "$t/backup" > "$t/out.txt" 2>&1; }
# It must stop, say why, and leave every file as it is, with its time.
stops() { # <name> <words> <command>
    local before; before="$(all)"; if "${@:3}"; then echo "WRONG: $1: it went on"; bad=1; return; fi
    if ! grep -q "$2" "$t/out.txt"; then echo "WRONG: $1 says: $(cat "$t/out.txt")"; bad=1
    elif [ "$before" != "$(all)" ]; then echo "WRONG: $1: files changed"; diff <(echo "$before") <(all); bad=1; else echo "ok: $1: $(head -1 "$t/out.txt")"; fi
}
for d in Play friend; do echo "old game" > "$t/$d/$g"; echo "old launcher" > "$t/$d/$l"; echo "old licences" > "$t/$d/Launcher licences.txt"; done
echo "old words" > "$t/friend/READ ME FIRST.txt"; echo "settings" > "$t/Play/conquest.ini"; echo "a saved game" > "$t/Play/user/saves/one"
echo "new game" > "$t/pair/$g"; echo "new launcher" > "$t/pair/$l"; echo "new words" > "$t/pair/READ ME FIRST.txt"; echo "new licences" > "$t/pair/Launcher licences.txt"

other() { bash install.sh "$(echo x | sha256sum | cut -c1-64)" "$(sum "$t/pair/$l")" "$t/pair" "$t/Play" "$t/friend" "$t/backup" > "$t/out.txt" 2>&1; }
stops "another game than the tested one" "tested was" other
none() { bash install.sh "$(sum "$t/pair/$g")" "$(sum "$t/pair/$l")" "$t/nothing" "$t/Play" "$t/friend" "$t/backup" > "$t/out.txt" 2>&1; }
stops "no pair there" "there is no" none

# Something runs from Play: Windows' own ping, which only calls this PC.
cp /c/Windows/System32/ping.exe "$t/Play/"; "$t/Play/ping.exe" -n 60 127.0.0.1 > /dev/null & p=$!; sleep 1
stops "a program from Play runs" "runs: ping.exe" try
kill $p; wait $p 2>/dev/null; for i in 1 2 3 4 5 6; do rm -f "$t/Play/ping.exe" 2>/dev/null && break; sleep 0.5; done

# <file> <what others may do with it> <seconds>: somebody has the file open.
hold() { FILE="$(cygpath -w "$1")" SHARE="$2" powershell.exe -NoProfile -Command '$f = [IO.File]::Open($env:FILE, "Open", "Read", $env:SHARE); "open"; Start-Sleep 60' > "$t/hold.txt" & h=$!; until grep -q open "$t/hold.txt" 2>/dev/null; do sleep 0.2; done; }
free() { kill $h; wait $h 2>/dev/null; rm -f "$t/hold.txt"; }
hold "$t/friend/$l" Read; stops "a file is in use" "is in use" try; free
# The last but one can be written to but not replaced: the others must come back.
hold "$t/friend/Launcher licences.txt" ReadWrite
try && { echo "WRONG: it went on"; bad=1; }
ok "a change that fails half way says so" grep -q "The old files are back" "$t/out.txt"
is() { [ "$(cat "$t/$1" 2>/dev/null)" = "$2" ]; }
for d in Play friend; do ok "$d has its old files" eval "is '$d/$g' 'old game' && is '$d/$l' 'old launcher' && is '$d/Launcher licences.txt' 'old licences'"; done
ok "nothing half done is left" [ -z "$(find "$t/Play" "$t/friend" -name '*.new')" ]
free; rm -f "$t/backup"/*

user="$(cd "$t/Play" && find user conquest.ini -type f -printf '%T@ %p\n' && cat user/saves/one conquest.ini)"
ok "installs" try; tail -9 "$t/out.txt" | sed "s#$t/##"
for d in Play friend; do ok "$d has the new files" eval "is '$d/$g' 'new game' && is '$d/$l' 'new launcher' && is '$d/Launcher licences.txt' 'new licences'"; done
ok "the friend's words are new" is "friend/READ ME FIRST.txt" "new words"
ok "Play has no words for a friend" [ ! -e "$t/Play/READ ME FIRST.txt" ]
ok "user and conquest.ini as before" [ "$user" = "$(cd "$t/Play" && find user conquest.ini -type f -printf '%T@ %p\n' && cat user/saves/one conquest.ini)" ]
ok "every old file is in the backup, once" [ "$(cat "$t/backup"/* | sort | paste -sd,)" = "old game,old launcher,old licences,old words" ]
ls "$t/backup" | sed 's/^/  /'
ok "installs again" try
ok "the backup has both" [ "$(cat "$t/backup"/* | sort | paste -sd,)" = "new game,new launcher,new licences,new words,old game,old launcher,old licences,old words" ]
[ $bad = 0 ] && echo "install.sh: all as it should be" || echo "install.sh: SOMETHING IS WRONG"
exit $bad
