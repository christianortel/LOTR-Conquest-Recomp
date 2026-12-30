# The meeting server

A small program, `conquest-meet`. It leads players to each other, so that nobody has to
open a router, and it keeps the list of public games. It carries the game only for those
who cannot reach each other directly.

**You do not need it to play with a friend who can reach you today.** Without it everything
works as before. You need it when friends cannot join, or when you want the public list.

## What it needs

- A computer that is always on, with an internet address of its own. The cheapest rented
  Linux or Windows server is enough.
- One open **UDP** port: **2370**. Nothing else: no database, no web page, no domain name.
- Place it near most of the players: for the eastern USA that is the US East Coast.

## Setting it up in one step

`bash crates/meet/server/send.sh ubuntu@ADDRESS [KEY FILE]` on this PC sends the source to a new
Ubuntu server and installs it there (`setup.sh`): the program, its service, the port in the
server's own firewall. The company's firewall on its web page has to let UDP port 2370 through
as well. The same command brings a newer version. The steps by hand are below.

## Setting it up on a rented Linux server

Not yet tried on a real Linux server: only the Windows program was built and tested.

1. Rent the smallest server with a current Debian or Ubuntu. Write down its address.
2. Copy `Cargo.toml`, `Cargo.lock` and the folder `crates/meet` to it, into one new folder and
   with the same names (nothing else is needed),
   and install Rust there as described at rustup.rs, and `build-essential` for the linker.
3. In that folder:
   ```
   cargo build --profile server -p conquest-meet
   sudo cp target/server/conquest-meet /usr/local/bin/
   ```
4. So that it starts by itself, save this as `/etc/systemd/system/conquest-meet.service`:
   ```
   [Unit]
   Description=Conquest meeting server
   After=network-online.target
   Wants=network-online.target

   [Service]
   ExecStart=/usr/local/bin/conquest-meet
   Restart=always
   DynamicUser=yes
   ProtectSystem=strict
   ProtectHome=yes
   NoNewPrivileges=yes
   MemoryMax=300M

   [Install]
   WantedBy=multi-user.target
   ```
   Then `sudo systemctl enable --now conquest-meet`.
5. Open UDP port 2370 in the server's firewall (`sudo ufw allow 2370/udp`) and, if the
   company has one, in the firewall on its web page.
6. `journalctl -u conquest-meet` shows that it runs.

## On Windows

Build it with `cargo build --profile server -p conquest-meet`, start
`target/server/conquest-meet.exe` and allow it in the firewall when Windows asks. At home the
router has to pass UDP port 2370 on to that PC, and your home address becomes known to
every player. A rented server is better.

## Options

| Option | Meaning |
|---|---|
| `--port 2370` | another port |
| `--address 1.2.3.4` | listen only on this address |
| `--speed 100` | most traffic it sends, in megabits per second, everything included. About as much comes in again; some companies charge for both. |
| `--blocked FILE` | a text file with what you do not want on the server, see "Looking after the public list" |
| `--show-games` | print the name and the internet address of each new public game |
| `--per-address 512` | most players from one internet address of the older kind. Some providers let hundreds of homes share one. A quarter of them may host, and one in 32 may be in the public list. |
| `--quiet` | do not print the numbers every ten minutes |

## Looking after the public list

Before strangers use the server, somebody should look at the list now and then.
Write what you do not want into a text file, one rule in each line:

```
# lines like this are remarks
word gold
address 203.0.113.7
address 2001:db8:7::/48
```

- `word` keeps every game out of the public list that has it in its name. Capitals, spaces,
  dots and digits instead of letters do not help against it ("G0 L.D"). Do not take very short
  words: they are found inside harmless ones too. The host can still play with friends.
- `address` keeps everybody from there off the server. `/48` means the whole network of one
  customer; for the newer, long addresses always use it. An older address can belong to many homes of
  one provider: all of them are kept off.

Start the server with `--blocked` and the name of the file. On Linux put it at
`/etc/conquest-blocked.txt` and write `ExecStart=/usr/local/bin/conquest-meet --blocked /etc/conquest-blocked.txt`.
You can change the file at any time: the rules hold a second later, also for games that are
in the list already. Nobody else is disturbed. To learn from which address a bad game comes,
add `--show-games` for a while. It prints addresses, so do not leave it on and do not
publish what it prints.

## Telling the launcher and the game

- **One player:** in the launcher, Settings, "Playing together", "Address of the server". A name or
  a number, with `:port` if it is not 2370. It is entered once: the game reads the same line of
  `user/launcher.ini`. Only the host needs it: the invite brings it to the guests. For the public
  list every player needs it. The list is then in the launcher ("Join a game") and in the game
  itself (Multiplayer, Online Game, Join Game).
- **Showing your own games to everyone:** the switch "Show my games to everyone" right below, or the
  one on the page "Host a game"; they are the same. It also counts for battles that you host in the
  game itself. A campaign is never shown.
- **Everybody:** put the address into `crates/tunnel/src/meeting.rs`, line `pub const SERVER: &str = "";`,
  and build both programs again. The game then has a new fingerprint: it plays only with
  others that have the same one, so everybody needs the new version. Raise the version number first (BUILD.md, 7): the public
  list tells only by the number which games fit. A name
  (`meet.example.org`) is better than a number: you can move the server later without a new
  version. If it is empty there is no list and no way
  through a server. A player can do without it: Settings, "Use the meeting server".

Restarting or updating the server is harmless: tested on this PC, a match that went
through the server stood still for about a second and went on; when the server was away for
5 seconds, the match went on after about 6. Players connected directly notice nothing. The game
itself gives up after 15 seconds of silence. If the server is away for more than about 20
seconds, players who come through it drop out of the match. An invite also works without the server if
the host's router had already opened the way when the invite was copied.

A new version of the server may one day need a new launcher. Older launchers then say so,
instead of only finding the server silent.

## What it costs

- **The server:** about 5 to 7 dollars a month for the smallest kind (companies’ own pages, 27 December 2026):
  OVHcloud VPS-1 $5.35 if in stock, Linode Newark $5, DigitalOcean New York $4 or $6.
- **Traffic:** in version 0.3.0 a player who comes through the server uses about 40 KB a second, about
  143 MB an hour (measured on one PC at 144 steps a second, one guest standing still). At the old rate of 25
  it is about 16 KB a second, 57 MB an hour. As much comes in to the server as goes out; this counts what goes
  out. Everybody who is connected directly uses almost nothing. 1000 GB are about 7,000 player-hours through
  the server. With `--speed 100` about 315 such players fit, with `--speed 20` about 63.
- **How many it can carry** (measured with the real program on a fast PC, one processor core;
  a small rented server is slower: probably by half or more). **These numbers are from the old rate of 25;
  at 144 expect about three times the traffic per match and more work for the processor, not measured:**

| Matches with 8 guests, all of them through the server | Traffic out | Processor (one core) | Memory |
|---|---|---|---|
| 10 (80 guests) | 9 Mbit/s | 8 % | 15 MB |
| 50 (400 guests) | 43 Mbit/s | 26 % | 16 MB |
| 100 (800 guests) | 86 Mbit/s | 47 % | 17 MB |
| 200 (1600 guests) | 172 Mbit/s | 69 % | 19 MB |

  Nothing was lost, and the server added about 0.1 ms. With the normal setting (`--speed 100`)
  about 100 such matches fit at the old rate, about 40 at the new one. Usually only some of the players need the way through the server
  (an estimate: 10 to 30 in 100), so there is room for several times as many.

## What it can see

| It sees | It does not see |
|---|---|
| internet addresses of players and hosts, also of hosts who hide theirs from the guests; and a number by which it can recognise the same host again (hosts who hide have a new one for each game; an invite to a campaign that is opened again keeps its own) | what is played, said or typed: it is locked between the players, and the server has no key |
| who plays with whom, when, how long, how much | names of players, except as below |
| for a public game: its name, battle, mode, number of players, version. **Everybody who opens the list sees this too.** If the host types no name, the game is called after the player, for example "Anna's game". | the friends' invite of a game |

The program writes nothing to the disk. Every ten minutes it prints sums only: number of games
and guests, megabytes. No address is printed, unless you use `--show-games`. But Linux keeps
what the program prints. After using `--show-games`, delete it:
`sudo journalctl --rotate` and then `sudo journalctl --vacuum-time=1s` (this deletes the
older notes of all programs on that server). The company you rent from can see addresses too.

An honest limit: for a game in the **public list** the server hands out what one needs to join.
A dishonest server could put itself in between there. With an invite from a friend it cannot,
because the invite carries the host's key. The same holds for somebody who controls the line
between a player and the server, for example the owner of a public Wi-Fi: the launcher cannot
tell a false server from yours. So players should use the public list only of a
server whose owner they trust, and over a connection they trust.

Addresses belong to people. If you offer the server to strangers, say on your page what is
in this table. In some countries you have to.

## What strangers can do to it

Tested on this PC:

- **Overload:** while others sent it 98,000 useless packets a second from 200 addresses, 50
  matches went on without a lost packet. More than its line can take stops any server; then
  only the players who come through it and new players are affected, not those connected directly.
- **Very large packets:** a stream of them could stop the Windows program in an earlier build. That
  is repaired and tested: now they are thrown away at once.
- **Misusing it to flood others:** it never sends more bytes to an address than came from there,
  until that address has proven itself: less than half as much, and at most 2000 short answers
  a second to one address.
- **Misusing it as a way for other things:** it passes packets only between a host and a guest
  who both asked for each other. Until the host answers, a guest can only knock, a few times a second.
- **Pretending to be somebody's game:** impossible without the host's key. Recorded packets are useless.
- **Taking all the places:** limits for each address, for its neighbours and for a whole
  provider, because who has one address can often use many next to it. A home with the newer
  kind of address gets 64 connections, 16 games and 4 entries in the public list; the whole
  network of one customer 512, 64 and 8; one older address 512, 128 and 16, as hundreds of
  homes may share it. No provider's network gets more than a quarter of the server or of its
  speed. Packets that are not sealed for the server keep nobody's place.
- **Blocking one public game:** strangers can use at most 24 of the 40 places that a game has
  at the server. The other 16 are for people with the host's invite.
- **Filling one public game from one home:** at most two players from one home come in by the
  list, in games with 12 and more places up to a quarter. Whoever the host removes does not
  come back by the list, nor does anybody else from there, as long as this game is open.
  Friends with the invite are not affected. Several homes behind one shared address count as
  one home here. For this the server gives a host a number for each guest's home, not the address.
- **Keeping one player away:** 1000 false first packets a second in the name of a player's
  address, half of them with the right port: he still connected at once, 10 times of 10.
- **Finding a host who hides:** such a host answers only the server, and people at home if the
  game is shown there. Whoever tries addresses hears nothing.
- **Reading the list again and again:** counts as traffic, is limited for each address, and
  stops first when the server's speed is used up. Games go on. Whoever has to wait is told
  to ask again some seconds later: with 240 games and 40 readers behind one address all had
  the whole list after 8 seconds.
- **Hiding the others in the list:** who opens many public games does not push the others
  down: the first game of each network stands before the second of any.

Not solved: somebody with addresses in many different networks can still fill the server or
the public list. Then block these networks, or wait; players who are connected directly play on.
Somebody who may send in the name of other addresses can make it slow for one chosen player to
connect; it takes more than 2000 packets a second.

## The project's own server

Since version 0.4.0 `SERVER` is `conquest-recomp.duckdns.org`, a free name at duckdns.org. It leads to a free
server at Oracle (Ashburn). To move the server: install it elsewhere (`send.sh`), change the address at
duckdns.org, then stop the old one. Launchers look the name up again after 30 seconds of silence. Oracle may
take back a free server that is hardly used for seven days. To try it out:
`"Conquest Launcher.exe" --connection-test out.txt meet:conquest-recomp.duckdns.org`.

Measured on that server on 30 December 2026 (Oracle VM.Standard.E2.1.Micro), at 144 steps a second, all guests
through the server, the made-up players on the same small machine:

| Guests through the server | Traffic out | Lost | Delay in the server |
|---|---|---|---|
| 64, for 150 seconds | 20 Mbit/s | 0.15 % | 0.8 ms, 99 % below 92 ms |
| 96, for 150 seconds | 31 Mbit/s | 0 % | 1.1 ms, 99 % below 4 ms |
| 120, for 20 seconds | 34 Mbit/s | 4.7 % | 0.4 s: the processor is full, made-up players included |

The way through Oracle's network was not part of this.
