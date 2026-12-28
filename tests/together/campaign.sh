#!/usr/bin/env bash
# campaign.sh [game program] : the campaign for two, hosted in the game itself, with one friend.
#
# It proves: "War of the Ring" opens a lobby and an invite, the friend gets in and follows into the
# first mission by himself, both get through its film into the fight on the same side, and he is told
# when the host ends it. Takes 5 minutes.
#   GUEST, INVITE, END and more: see journey.sh
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
source "$here/journey.sh"
LOBBY=${LOBBY:-30} PLAY=${PLAY:-140} FRIENDS=lobby

open_lobby() { press UIAccept; }  # "War of the Ring"
choose_battle() { :; }            # the first mission is chosen already
# "Accept" skips the film and chooses a class and a place to appear. Then steps and a blow.
play_host() {
    later 30000
    for _ in $(seq 17); do press UIAccept; later 4000; done
    at=$((start + 104000)); press KeyLJoyU 4
    at=$((start + 116000)); press KeyLJoyD 3
    at=$((start + 130000)); press MeleeAttack1
}
friend_keys() { for t in $(seq 20 4 100); do printf '%s UIAccept, ' $t; done; echo "110 KeyLJoyU 3"; }

begin campaign
journey "${1:-$PLAY_DIR/Conquest Rust.exe}" 60 "Helm'sDeep"
