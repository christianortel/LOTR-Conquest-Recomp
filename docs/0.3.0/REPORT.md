# Version 0.3.0, one package (27 Dec 2026, 20:19 to 21:12)
Written before the last change: the launcher was built once more afterwards, with "Play anyway" for a friend whose battlefield files differ. Installed was that one, 031ad0d8dfc69ee8, not cbf750a97cf8345c.

[M] measured or seen, [R] read, [I] inferred. One PC, only addresses 127.162.x, all test windows unseen and silent.

## What to install
`package/`, proven with `cd package && sha256sum -c ../package.sha256`:
| file | sha256 | |
|---|---|---|
| Conquest Rust.exe | c90e296cbaf005f3 | game p4, built with buildfinal.sh, build mark 87879aab55b464da |
| Conquest Launcher.exe | cbf750a97cf8345c | launcher/W a33ec9b, built with the tree's own build.sh |
| READ ME FIRST.txt, Launcher licences.txt | a029c574, 90922a12 | |

Both programs: 0 names of this PC's user, 0 folder names, 0 test helps [M]. Both players need both programs: 0.2.1 and 0.3.0 refuse each other in plain words.

Beside it: `package.sha256`, `crates.diff` and `launcher.diff` (against 0.2.1: assemble/sources/21-today/crates and assemble/L/launcher; `git apply -p1` in a folder that holds `crates` and `launcher`; laid on copies they give exactly my trees [M]), `CHANGES.md` (for players), `friend/friend.exe` (f98baaa0: the friend with the 0.3.0 launcher's code, for the checkers), `game/aid/tp4.exe` (56939c04: test program of the same sources, never for players).

## Laid over the two halves
Game (together/game/git, tags p1 to p4 on s8): smooth late.diff with read-game's extra line; screens of 30 and 50 Hz (read-game 2); black on all four sides and a quiet end while a battle loads (maps strips, quiet); the net of crash-cause (both steps); crash-ai's longer lists (5 patches, read by me against 007aa34d, 007a9e10, 007a9e90, 007a9f92 [R]). 97 patches, 151 wraps.
Launcher (together/launcher/W): look-late-on-0.3.0.diff, read-launcher 1, 2, 4, and 3 in the texts.
Library: net/deliver had nothing newer. One change of mine, the same in both: a host or guest waits up to 1 s for local places that whoever has just left still holds ("Conquest Rust is already open" when joining again at once). `tunnel` and `meet` are letter for letter the same in game and launcher [M].

## The crash of the campaign's host
Cause: the AI's list of all living soldiers has room for 150 and is filled without a look; from soldier 153 on it writes over other memory. In the game of 2009 and in 0.2.1, too. Found by crash-ai, checked by the main session, by me in the code [R]. Runs by crash-compare [M]: not repaired, 5 of 6 big crowds crashed (0.2.1: 3 of 3); repaired, 8 of 8 went on to Moria with 161 to 167 soldiers in the list; D7x and D8x with tp4, the test program of the package's own sources (164 and 167). My own run h1x (p4) went on to Moria too, but reached only 150.
Left as it is, said by crash-ai: the squad organiser has 100 places per side without a look; at most 20 were in use.

## Tests of this state
| what | program | result |
|---|---|---|
| all checks of the project | p4 | test.sh 8 of 8, video 2 of 2, 503320 comparisons 0 differ, unit 31 + 2, memory 10880, maths 163, guard 46, rate 58, objects 20: 0 wrong; stand-in level 0 fatal |
| connection library, 32 bit | p1 (library unchanged since) | all ok |
| launcher: app, meet, pe, tunnel | final sources | app 43 + 41 + 10 + 10 + 29 + 4 single ones, pe 11, meet 30, tunnel 125 |
| finished launcher, unseen, by mouse | cbf750a9 | CONQUEST_QUIET=1: 13 steps, 531 looks, no socket. Host and guest: joined by a copied invite, sockets only 127.162.240 and .242; pictures looked at |
| launcher battle through the launcher's code (friend.exe on both sides) | package | F1: in after 1.4 s, both games start by themselves and load the battle, host ends, friend reads why; 0 fatal |
| the same with test help, so that both play | tp4 | T2: Anna evil, Ben good, both stand in the battle, the same score on both screens (3 and 2 of 50); steps per second 144 -> 72 -> 144 by itself; 0 fatal. T1 the same with Ben still choosing: his side was "full", which is the rule of the game of 2009 with one player each [I] |
| match hosted in the game, automatic rate, two friends | p1 and p3 final | a1, f1: 0 failed, everybody in everybody's memory; p4 (package): f2 0 failed, everybody in everybody's memory, 0 fatal |
| campaign for two: mission 1, friend's game ended hard, back, mission 2, defeat, again | tp1, tp4 | c1, c2: all PASS, 0 FATAL, pictures looked at |
| single player beside 0.2.1 | p3 final | 140 and 139 pictures/s, same pictures, no new kind of line in the log; p4 (package): 137 beside 137 pictures/s, 0 fatal, no new kind of line |
| Windows Defender, only the package folder, no setting changed | package | "found no threats"; no new entry in its history since 16:35 (the made-up test files of this afternoon) |

## Not tested, or not proven
- "Start playing" pressed in the finished launcher's own window, starting a file called "Conquest Rust.exe". friend.exe runs the same launcher code and starts the package's program under the name conquest.exe.
- The crowd above 150 ran with the test program tp4, not with the players' program: that one has no test help that could force such a crowd. Same sources, other build.
- Two PCs, the internet, a router, the question of the Windows firewall, the launcher without its test lock, the real clipboard, Windows 10, a real controller.
- 144 steps per second held for a whole evening. This PC was full of other tests, and the rate went up and down between 25 and 144.
- The connection library's 32-bit tests ran on p1, not again on p4; `tunnel` and `meet` did not change after that [M].

## Known and left as it is
- A line of about 184 to 197 ms loses 3 to 6 % of commands (read-game 3).
- An existing conquest.ini gets the line `picture` only when the launcher's setting is used.
- A guest with other level files first reads "connection lost".
- The squad organiser's 100 places per side are not checked (see above).
- The programs are not signed. Windows may ask before the first start.
- Invites of ended test games (only addresses 127.x) by my predecessor still lie in launcher/walk/host2, guest2 and in game/t, game/tj (clipboard.txt, first.txt). Mine are deleted. None is in the package, NOTES.md or this report.

## For the installation
1. End the game and the launcher. Keep conquest.ini, the key and the saved games.
2. Copy both programs and both texts from `package/` over the old ones, then `sha256sum -c`.
3. The friend needs the same two programs. 0.2.1 cannot join.
