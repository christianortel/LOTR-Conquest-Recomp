#!/bin/bash
# Sends the server's source to a rented server and installs it: send.sh <user@address> [<key file>]
set -euo pipefail
to="${1:?user@address}"; key="${2:-$HOME/.ssh/conquest_meet}"
cd "$(dirname "$0")/../../.."
tar -cz Cargo.toml Cargo.lock crates/meet | ssh -i "$key" -o IdentitiesOnly=yes -o ServerAliveInterval=20 "$to" \
    'sudo rm -rf ~/conquest-new && mkdir ~/conquest-new && tar -xz -C ~/conquest-new && sudo bash ~/conquest-new/crates/meet/server/setup.sh && sudo rm -rf ~/conquest-new/target'
