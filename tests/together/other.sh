#!/usr/bin/env bash
# other.sh [game program] : a guest in the game's own list whose level files are not the host's.
#
# It proves: he gets into the lobby while no battlefield is chosen, has to leave when the host chooses
# one whose files differ, and the first thing he reads then is the reason, not "connection lost".
# Ben, a friend with the launcher and the same other files, stays and is told so in his launcher; the
# host reads it in the lobby (look at host/user/picture-*.png of the last seconds).
# Takes 4 minutes and 2 GB on the disk for the game files of both, which are copied once to
# runs/other-files.
#   MODS=yes      the two have the game's own files, and a mod that changes the level
#   PACE, LOBBY: see journey.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
source "$here/journey.sh"
MAP=3 MODE=0 LOBBY=${LOBBY:-60} PLAY=30 FRIENDS=lobby

eval "$(sed -n '/^open_lobby()/p; /^choose_battle()/,/^}/p' "$here/host.sh")"
play_host() { :; }
friend_keys() { :; }

# His game files: only what the menus and one battlefield need, and that one is another.
other_files() {
    local to="$RUNS/other-files" f
    [ ! -e "$to/ready" ] || return 0
    mkdir -p "$to/Levels" || return 1
    for f in Audio Flash Shaders_PC_ati.bin Shaders_PC_generic.bin Shaders_PC_nvidia.bin Conquest.exe binkw32.dll input.xml GL.ini; do cp -r "$GAME_DIR/$f" "$to/" || return 1; done
    for f in shell.BIN shell.PAK Legal.BIN Legal.PAK Isengard.BIN Isengard.PAK level_info.dat; do cp "$GAME_DIR/Levels/$f" "$to/Levels/" || return 1; done
    chmod u+w "$to/Levels/Isengard.PAK" && printf 'another' >> "$to/Levels/Isengard.PAK" && : > "$to/ready"
}
# One page back from the kinds of games stands "Join Game". Then the first game of the list.
guest_starts() {
    local out="$1" times
    to_online_game
    press UICancel; paced 2500; times=$((at / 1000 - 1))
    press UIDpadD; paced 1500; times+=",$((at / 1000 - 1))"; press UIAccept; paced 2500; times+=",$((at / 1000))"
    at=$((lobby + 14000)); press UIAccept
    for t in $(seq $((at / 1000 + 3)) 3 $out); do times+=",$t"; done
    at=$((out * 1000)); press close # after the host: he is gone already, and nobody waits for him
    (
        export CONQUEST_ONLINE="$NET.$((SUBNET + 5)).1" CONQUEST_PLAY="$keys" PROFILE="$here/profile" CONQUEST_PICTURES="$times" CONQUEST_ANYWAY=1
        [ -z "${MODS:-}" ] || export BESIDE="$D/mod"
        exec bash "$here/real.sh" "$D/guest" $((out + 60)) "$HOST" "$(cygpath -w "$GUEST_FILES")"
    ) > "$D/guest.txt" 2>&1 &
}

# The same by a mod: the folder that is put beside both programs.
other_mod() {
    mkdir -p "$D/mod/mods/Another Isengard/Levels" && cp "$GAME_DIR/Levels/Isengard.PAK" "$D/mod/mods/Another Isengard/Levels/" || return 1
    chmod u+w "$D/mod/mods/Another Isengard/Levels/Isengard.PAK" && printf 'another' >> "$D/mod/mods/Another Isengard/Levels/Isengard.PAK"
    printf 'mods = Another Isengard\r\n' > "$D/mod/conquest.ini"
    mkdir -p "$D/mod-ben/Ben" && cp -rl "$D/mod/mods" "$D/mod-ben/Ben/" # his launcher's folder, which writes its own conquest.ini
}

begin "other${MODS:+-mods}"
HOST="${1:-$PLAY_DIR/Conquest Rust.exe}" SUBNET=60 END=close PACE="${PACE:-130}" INVITE="$D/host/user/clipboard.txt"
copies=(host guest) GUEST="$HOST"
FRIEND="$(friend_exe)" && [ -x "$FRIEND" ] || die "friend.exe could not be built"
GUEST_FILES="$RUNS/other-files"
if [ -n "${MODS:-}" ]; then GUEST_FILES="$GAME_DIR"; check "the mod is made" other_mod; else check "the guest's files are there" other_files; fi
[ $FAILED = 0 ] || finish
take_place
host_starts
guest_starts $((start / 1000 + 25))
check "the host reaches his lobby" wait_for $((lobby / 1000 + PACE * 40 / 100)) in_lobby
check "his invite is in the clipboard" wait_for 40 test -s "$INVITE"
[ $FAILED = 0 ] || { stop_all; finish; }
cp "$INVITE" "$D/guest/user/clipboard.txt"
G="$D/guest/log.txt"
export LAUNCHER_GAME="$(cygpath -m "$GUEST_FILES")"
[ -z "${MODS:-}" ] || export BESIDE="$D/mod-ben" LINES_Ben="mods = Another Isengard"
friend_joins 0 60
check "the guest gets into the lobby" wait_for 40 has "$G" "joining: after .* there is a place"
check "he has to leave when the battlefield is chosen" wait_for $((LOBBY + 20)) has "$G" "other files for .* than the host has"
check "the box gives him the reason" wait_for 60 has "$G" "the box says: Your game files differ"
check "Ben's launcher tells the host that his files are others" wait_for 5 has "$(friend_log Ben)" "Ben (me) other files"
wait
all_ended_well "${copies[@]}"
finish
