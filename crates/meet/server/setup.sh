#!/bin/bash
# Installs or renews the meeting server on a rented Ubuntu or Debian server. Run there as root,
# from the folder with Cargo.toml, Cargo.lock and crates/meet (`send.sh` does both).
set -euo pipefail
[ "$(id -u)" = 0 ] || { echo "Run it with sudo."; exit 1; }
cd "$(dirname "$0")/../../.."
port=2370
export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -yq build-essential curl ca-certificates unattended-upgrades

# The smallest servers have 1 GB of memory; building needs more for a few minutes.
swap=/var/conquest-swap
[ ! -e $swap ] || { swapoff $swap 2>/dev/null || true; rm -f $swap; }
if [ "$(awk '/MemTotal/{print $2}' /proc/meminfo)" -lt 3000000 ] && [ ! -e $swap ]; then
    fallocate -l 2G $swap; chmod 600 $swap; mkswap $swap; swapon $swap
fi
export RUSTUP_HOME=/opt/conquest-rust CARGO_HOME=/opt/conquest-rust
[ -x $CARGO_HOME/bin/cargo ] || curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --no-modify-path
# Not "--locked": the list also names the crates that are not here. The versions in it are kept.
$CARGO_HOME/bin/cargo build --profile server -p conquest-meet
install -m 755 target/server/conquest-meet /usr/local/bin/conquest-meet.new
mv /usr/local/bin/conquest-meet.new /usr/local/bin/conquest-meet
if [ -e $swap ]; then swapoff $swap; rm -f $swap; fi

# Security updates come by themselves; some need a restart. 09:00 UTC is early morning in America.
printf 'Unattended-Upgrade::Automatic-Reboot "true";\nUnattended-Upgrade::Automatic-Reboot-Time "09:00";\n' > /etc/apt/apt.conf.d/52conquest-restart
# The server asks for these buffers; without this Linux gives it much less.
printf 'net.core.rmem_max = 8388608\nnet.core.wmem_max = 8388608\n' > /etc/sysctl.d/90-conquest.conf
sysctl -q -p /etc/sysctl.d/90-conquest.conf

# Rules for the public list; never overwritten.
[ -e /etc/conquest-blocked.txt ] || echo "# word ... or address ..., one in each line" > /etc/conquest-blocked.txt
cat > /etc/systemd/system/conquest-meet.service <<UNIT
[Unit]
Description=Conquest meeting server
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/usr/local/bin/conquest-meet --port $port --speed 40 --blocked /etc/conquest-blocked.txt
Restart=always
RestartSec=2
DynamicUser=yes
ProtectSystem=strict
ProtectHome=yes
NoNewPrivileges=yes
MemoryMax=300M

[Install]
WantedBy=multi-user.target
UNIT

# Oracle's Ubuntu refuses everything but SSH by itself; its last rule is the refusal.
if iptables -S INPUT | grep -q -- '-j REJECT' && ! iptables -C INPUT -p udp --dport $port -j ACCEPT 2>/dev/null; then
    iptables -I INPUT 1 -p udp --dport $port -j ACCEPT
    if [ -d /etc/iptables ]; then iptables-save > /etc/iptables/rules.v4; else echo "NOTE: the open port is forgotten at the next start of the server"; fi
fi
if command -v ufw >/dev/null && ufw status | grep -q "Status: active"; then ufw allow $port/udp; fi

systemctl daemon-reload
systemctl enable conquest-meet
systemctl restart conquest-meet
sleep 2
systemctl is-active conquest-meet
journalctl -u conquest-meet -n 3 --no-pager
