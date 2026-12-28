#!/usr/bin/env bash
# host.sh [game program] : a battle hosted in the game itself, without the launcher, with one to three friends.
#
# It proves: the game's menus open a lobby and an invite, a friend who pastes the invite gets in, his
# game starts by itself when the host starts, a friend can come while the battle runs, all are in one
# battle with the same armies, and all are told when the host ends it. Takes 3.5 minutes.
#   MAP=3 MODE=0        how often "down" in the lists of battlefields and modes (3 0 = Isengard, Conquest)
#   FRIENDS, GUEST, INVITE, END and more: see journey.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
source "$here/journey.sh"
MAP=${MAP:-3} MODE=${MODE:-0} LOBBY=${LOBBY:-30} PLAY=${PLAY:-60} FRIENDS=${FRIENDS:-lobby match}

# "Online Game" has "War of the Ring", "Rise of Sauron" (closed in this profile) and "Instant Action".
open_lobby() { press UIDpadD; paced 1500; press UIAccept; }
# "Add a Map", its battlefield, its mode; ready 5 seconds before "Start Game".
choose_battle() {
    at=$((lobby + LOBBY * 1000 - 14000 * PACE / 100 - (MAP + MODE) * 800))
    press UIAccept; paced 3000
    for _ in $(seq $MAP); do press UIDpadD; later 800; done
    later 700; press UIAccept; paced 3000
    for _ in $(seq $MODE); do press UIDpadD; later 800; done
    later 700; press UIAccept
}
# The other army, the first class, a place to appear, some steps.
play_host() {
    paced 26000; press UIDpadL
    paced 1500; press UIAccept
    paced 3500; press UIAccept
    paced 4000; press UIAccept
    paced 7000; press KeyLJoyU 3
}
friend_keys() { echo "24 UIDpadR, 25.5 UIAccept, 29 UIAccept, 33 UIAccept, 40 KeyLJoyU $((3 + $1))"; }

begin host
level=; [ "$MAP" = 3 ] && level=Isengard
journey "${1:-$PLAY_DIR/Conquest Rust.exe}" 40 "$level"
