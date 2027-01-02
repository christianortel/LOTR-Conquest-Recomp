# Changes to the launcher after its builder finished (newest last)

- 2026-12-26 21:00, main session: `"Conquest Launcher.exe" --connection-test <file>` (new `app/src/check.rs`, two lines in `lib.rs`, six in `main.rs`): starts the host part without window and game, waits for the router, lets test guests on the same PC come in by each kind of address of the invite (home network, provider-shared, internet, IPv6) and writes the result into the file with shortened addresses; closes the router again. Meant to become a button "Can friends reach me?" on the page "Playing together".
- 2026-12-26 21:25, main session: `"Conquest Launcher.exe" --connection-test <file> [<server:port>]`: with a second argument (a public address-check server, STUN) the test first opens the router for port 2350 with the tunnel's own `Way` objects, sends one 20-byte question from that port, compares the address and port the server saw with what the router reported, and closes the port again (`app/src/check.rs`: `question`, `seen`, `outside`; `run` takes the server as second argument; `main.rs` passes it on; test `reads_the_address_check_answer` with the example of RFC 5769). Nothing of it is reachable from the window. Idea for later: a button "Can friends reach me?" and a reach test by the meeting server.
- 2026-12-26, evening, laid together from the work of many teams (each piece is a diff of its own, in this order; the folders below `mp/` hold their reports):
  1. `extra/verify-launcher`: 25 repairs, among them: a wrong text or packet no longer ends the launcher, a removed player stays out (a new invite is made), one person can no longer fill all places at the door, a launcher in a ZIP file and a blocked or damaged program are explained, the report holds no names and no invites, the launcher waits for a game that hangs only 10 s at the end.
  2. `finish/check-launcher`: the host's status is told only when it changes (host and guests used up to 65 % of a processor core without end).
  3. `maps/build`: pictures of the battlefields, read from the player's own copy of the game.
  4. `ingame/help/library`: one connection library for the launcher and the game program: places that can change, several games in a list, `GamePort`.
  5. `meet/launcher`: meeting server (new crate `meet`), relay, list of public games, "Hide my address from guests". Without an address of a server nothing changes.
  6. `extra/compat`: everybody must have the same game program and the same files of the battlefield; both sides read which one is older.
  7. `extra/internet-ready`: a second router and a provider that shares addresses are told apart; tests with the lines of real homes (`tunnel/tests/internet.rs`).
  8. `finish/check-launcher`, small findings: Enter without a name, Esc and arrow keys in lists, addresses that work only at home, game files that Windows does not let us read.
  9. `extra/player-guide`: two words that the game itself uses otherwise.
  10. `extra/first-timer`: words and buttons for people who never did this. The invite is copied with a message that tells friends what to do (`message()` in `pages/play.rs`).
  11. `extra/notices`: `build.sh` keeps the names of this PC's folders out of the program.
  12. Hosts in the game's own lobby: "The host is choosing the battle" while map and mode are empty (`Battle::line`).
  13. `ingame/help/library`, part 2: nothing that a packet or an invite holds can end the program; rubbish at every door as a test.
  14. `meet/launcher`, last changes: tries for another way are not counted as lost packets.
  15. Hosts in the game itself, part 2: a guest's launcher no longer waits for a fingerprint of the battlefield's files that such a host never tells; `tunnel::Build::from_line` reads the line in a game program, so that the game can say which build it is (`Settings::build`: without it launcher and game refuse each other).
  16. `ingame/help/library`, part 3: what joining from the game's own list needs: a place before the game itself knocks, delays of listed games, "not open", asking an ended game again.
  17. `ingame/help/library`, part 4: nobody is told anything while a list is locked (who asked back at once would have hung for ever); whoever only looks at the list is no news for the host.
  18. The invite stays the same when the router's one way (NAT-PMP or UPnP) does not answer for a moment: before, the other way was asked at once and opened another port, and the invite that friends had already was worth nothing after an hour (`Inner::router` in `tunnel/src/host.rs`; test `one_way_is_silent`).
  19. Whoever ends or leaves a game: his game program closes first and says goodbye to the others, and only then the connection goes (at most 3 seconds later). Before, the friends' games stood still for 17 seconds and said that the connection was lost (measured by `ingame/friend`, runs t1 and t2; `App::part` in `app/src/app.rs`, test `the_games_say_goodbye`).
  20. One packet that is under way while they are counted is no longer called lost: of the first twenty it was five percent, and the launcher called a good line "Shaky connection" (`Link::health` in `tunnel/src/link.rs`).
  21. `finish/repair`: a game is shown at home only if the host switches it on, and whoever finds it there has to ask: the host lets each of them in or not (`HostSettings::ask_home`, `Host::asking`, `let_in`, `decline`). Rules of a battle: points, time, computer soldiers and their skill, heroes, sides (`app/src/rules.rs`). A game that still runs is recognised when the launcher is opened again. Texts promise only what is certain.
  22. Somebody asks at the door while the host plays: the launcher's button in the taskbar flashes. The game's own list learns that the host has been asked (`Entry::asked`), so that it does not say "no answer".
  23. "Host a game": the box with the battle is as high as the window that opens, so that "Create the game" is in sight. With the picture, the rules and the home network together the button lay below the edge (`battle_box` in `app/src/pages/play.rs`).
  24. `ingame/help/library`, part 6: whoever picked a game in the game's own list waits as long as its host is asked; no packet gets lost at the end of a wait (meeting server, pretended network of the tests); letters that the font of the game's list lacks are shown as plain ones.
  25. Test `app/tests/program.rs`: the program has to come to rest (less than 100 ms of the processor in 5 s). Before it only printed the number, and measured while Windows let the window flash.
  26. `ingame/help/library`, part 7 (the hosting team's first repairs): the invite waits up to 20 seconds for a router that answers slowly (before 8: then it was good at home only); people at one address on the internet get at most half of the places, but never less than 4, so that one guest cannot keep all others out; a port that the launcher could not close (PC switched off) closes by itself after 20 minutes instead of an hour.

## 2026-12-27, repair, round 1


**NEEDS THE NEWER GAME.** The launcher now names the rules of a battle in CONQUEST_START (`win= time= soldiers= skill= heroes= balance=`). Only a game with the changes of finish-game (mp/finish/finish-game/deliver/change.diff) understands them. An older one, also the "Conquest Rust.exe" that was in `Play` on 2026-12-26, does not take such a start. Never give out this launcher with such a game.

Taken over from others (their commits, unchanged):
- c8fa32f and before: the 25 repairs of verify-launcher (new invite after a removal and on request, port and address checks, frozen window at the end, report without names, settings file, ZIP notice and others), and the host's status is sent only when it changes.
- 4e651a1: check-tunnel's repairs (small provider networks as home, `set_places`). This commit alone does not compile; the next one completes it.
- 1c41793: check-launcher's small findings (Enter without a name, Esc and arrows in lists, addresses from home, files that may not be read).

New:
- Home network, `tunnel/src/{host,guest,home,frames,problem}.rs`: a game is told to the home network only if the host switches on "Show to my home network" (off at first; `HostSettings::at_home` is off by default too). What the home network is told opens nothing any more: with it one can look and ask. New: `Host::asking`, `let_in`, `decline`, `Guest::asked`, `Problem::Declined`, packet kind 22 ASKED, goodbye reason 6, verdict 4. A yes holds as long as the game, until the person is removed; after a no the same launcher gets in only with the invite. People without the invite never take the room of those who have it. Who asks stays when the invite is made anew.
- Pages for it: "Let in" and "No" on "Your game", "Ask to join" on "Join a game", "Waiting for ... to let you in" (`app/src/pages/play.rs`, `net.rs`, `real_net.rs`).
- Rules of a battle on the page "Host": new `app/src/rules.rs`, `Battle::rules`, `Form::rules`. All are always sent, first with the game's own defaults, and are remembered in launcher.ini (win_points, win_rings, win_kills, time, soldiers, skill, heroes, balance). Not offered: the side of a player (`team=`); the game asks for it.
- Texts: Help says plainly that playing over the internet needs a host whose router lets the others in, by itself or opened by hand, and that there is no other way yet. `Reach` says only what the router said.
- The launcher finds the game again that still runs from before it was closed (`user/launcher-game.txt`, `win::Process`, `Games::runs_already`).
- "Play without these files" remembers which files, not only how many: whoever chose it is asked once more.
- Settings, "Game files" uses the words of the page that explains the fault.
- `build.sh` (from the integrating team): no folder names of this PC in the program. `dist/Launcher licences.txt`: licences of the libraries; it belongs beside the program when it is given out.
- `tunnel/src/host.rs`, `clock`: somebody who came in just while the host told its news got the first word up to two seconds later (found by reading, a small gap).
- Tests, `tunnel/tests/world`: the pretended internet lost packets now and then, because Windows can lose one that comes in the moment a time limit for reading ends. That made `upnp` and others fail by chance. The launcher itself reads its line without a time limit.
- Tests: `attacks.rs` and `speed.rs` allow for a busy PC (one lost packet of three, 15 late of 200, one good run of three); `program.rs` has a desktop of its own and waits for the first drawing; `roads.rs` lets the shown delay settle; new tests `asking_at_home`, `a_crowd_at_home`, `choosing_the_rules`, `somebody_asks`, `a_game_from_before`, `what_is_accepted`; `real.rs` checks that the real game has taken the rules.
- Left as it is: the launcher's key stays in `user/launcher.ini` (moving it would break copies in use). A program that is given out must never contain a folder `user`.
- 2026-12-27, campaign for two (coop/early/invite): after the host has closed a campaign, or the connection to it is lost, the page says that the same invite works on for three hours, with a button "Try again"; the launcher looks for the campaign by itself every few seconds (`app.rs`: `Again`, `follow_again`) and lets the PC fall asleep meanwhile. Only who had a place does so. Between two missions ("loading") who has left the game reads "Waiting for ... to start" and is started again with the next one. A third friend reads that the campaign is for two players. Needs a host whose game keeps the invite of a campaign (`campaign.ini`); with an older one the page says after the first look that the invite is no longer valid.
- 2026-12-27, final package (mp/final/assemble): an invite to a match does not become one to a campaign when the host goes over to that (`app.rs`: `invited`); `tunnel/` is the library of the game in the same package (`HostSettings::secret`, `Host::change_invite`).

## 2026-12-27, repair, round 2 (the five faults that "together" found with the finished launcher)

Same git history, branch `mine`, after 055bb41. Only the app changed; the tunnel is the one of round 1.

- After a battle or a crash the host's "Start playing" was below the visible part of the window. "Your game" now shows "Start playing" and "Change the battle" as step 1 and the invite as step 2 as soon as a battle was played there (`Hosted::played`), and "Start playing" is the highlighted button. It does not change places when a friend comes in, because the buttons would move under the mouse. "The match is over." is a line below the heading instead of a box (`pages/play.rs`, `hosted`).
- The way home at the top (`App::home_page`, `go_home`, `Visited::goes_on`, `Visited::end_seen`): once a guest has read that the game is over, it is called "Home" and leads there. If it ended while he was on another page, "Your game" shows him the message first. After a lost connection "Join again" can still be reached. The PC may go to sleep again when a visit is over.
- A guest whose host has gone back to the launcher reads "This battle is over" and "You are still connected to ..." instead of "The host has ended the game." (`pages/start.rs`, `troubles`).
- "Play again" and "Try again" in the message about a crash are only there for who plays alone. Hosts and guests have the button of their page; two buttons did the same. A game played alone that crashed while an invite was open on "Join a game" would have been started again as a guest; that is gone too.
- When the host has closed the game or removed the player, the player's own game is closed after 3 seconds (`App::follow_visit`, `WITHOUT_HOST`) instead of standing still for about 17.
- Tests: `the_host_has_gone`, more in `hosting_with_the_keyboard_alone` and `joining_with_an_invite`, four new states in `pictures.rs`; `real.rs` wants the guest's game closed within 10 seconds.
- `README.md` for players is by "together".

For whoever lays this over the integrated launcher (mp/integrate/launcher, mp/final): `troubles` there has its own texts for the end of a match. Take one of the two, not both. There `leave` and `end_for_all` keep the connection until the own game has said goodbye (`Ending`); that stays, the 3 seconds are only for a host whose game says nothing.

## 2026-12-27, repair, round 3 (three faults that "together" found with round 2)

Same git history, branch `mine`, after f2a55a7. Only the app changed; the tunnel is the one of round 1.

- Whoever waited for a place in a full game was let in by the launcher before the host's game had the place free, read "This game is full." and stayed outside. If the player's own game ends with that message, it is now started again after 5 seconds, five times at most; the page says "Waiting for a place" meanwhile. After that the message and "Back into the battle" are there as before (`Visited::full`, `refused`, `tries_again`, `App::back`, `FULL*`). The text is compared with the one in `online.rs` of the game: whoever changes it there has to change `FULL` in `app/src/app.rs`.
- "Leave the game", "End the game for everybody" and closing the launcher keep the connection until the player's own game has said goodbye and ended, 3 seconds at most (`Ending`, `part`, `follow_ending`, as in the integrated launcher). The place in the host's game was held for 17 seconds before.
- A crash of the host's game: the host's launcher says so with a new word, `Doing::Stopped` ("stopped"; older launchers read it as "waiting"). The guests' games are closed after 3 seconds instead of standing still for 20, and the page says "Anna's game has stopped. You are still connected." A normal end is never cut short, because the others may still see the score (`App::follow_visit`, `Hosted::stopped`).
- Tests: `the_place_is_not_free_yet`, `the_hosts_game_has_stopped`, `the_games_say_goodbye` (from the integrated launcher), `a_crash_reaches_the_guests`, two new pictures; `real.rs` also leaves by the launcher and wants the place free within 6 seconds.

For whoever lays this over the integrated launcher: `Ending` is there already, take it once. `follow_visit`, `follow_game` and `doing` are the places that need care.

## 2026-12-27, laid together (final team)

Repair rounds 2 and 3 of the launcher, the campaign's invite that stays (`early/invite`), the integrated launcher and the campaign repairs are in one state now.

- The rule for places per internet address stands in one place only, `enter` in `tunnel/src/host.rs`: four, or half of the places if that is more; no limit in the host's own home.
- A removed player stays out with every invite of that time, at home and in the list; a new invite that the host gives lets them in again (test `removed_until_a_new_invite`).
- The host's game goes back to its menus while a friend still sees the last film of the campaign: the friend's game is not closed (test `the_last_film_goes_on`), and the page then says "You have won the campaign."
- Tests of the tunnel (`rubbish.rs`): they wait for each other now; they failed on a busy PC although nothing was wrong.

## 2026-12-27, final team, repair round 1. Version 0.2.0

- The campaign for two is hosted in the game itself: Help has a page about it, "Host a game" says where to find it, and texts for a campaign speak of the class, not of the side.
- "You need a new invite" is not promised any more where the invite of a campaign goes on for three hours.
- The firewall page names both programs: Conquest Launcher and Conquest Rust.
- The version is 0.2.0 in the launcher and in the game program. Who may play together is still decided by the build of the game program.
- The connection library is the game's own again, with the repairs of `ingame/build` (`r3.js`).

## 2026-12-27, version 0.2.1

- Only words: a friend is "they", and "A campaign invite keeps working for three hours." instead of a sentence that was hard to read (Help, "The host has closed the game", `Problem::HostClosed`).
- The version is 0.2.1, together with the game program 0.2.1, which holds the repairs of the lost messages. The two programs of one package belong together.

## 2026-12-27, the meeting server

New crate `meet` (program `conquest-meet`, guide: SERVER.md beside this file when it is delivered) and its launcher side. Without a server address (`tunnel/src/meeting.rs`, `SERVER`, empty now; or Settings, "Playing together") everything stays as it was.

- `tunnel`: `meeting.rs`, `public.rs` new; `limit.rs` moved to `meet`; `host.rs`, `guest.rs`, `link.rs`, `invite.rs`, `wire.rs`: guests come by the server first and then change to a direct way if one opens; back again if it breaks, works in one direction only, or loses a fifth and more.
- `app`: "Show my game to everyone", "Public games", "Hide my address from guests", address of the server.
- Together with asking at home: people from the home network ask, people from the public list join at once; "Show to my home network" and "Show my game to everyone" do not depend on each other.
- A guest who follows the host to a new address starts measuring that way anew; before, he could go back and forth between it and the server (test `the_host_comes_back_elsewhere`).
- After two checks: limits for neighbourhoods of addresses, places kept for people with an invite, a file with blocked words and addresses, the list counts as traffic, an answer to launchers of another version; the invite gets addresses again when the server has been silent for 20 seconds; the page of an open game says what was chosen when it was opened.
- After a second check of the server (27 December, morning): a host who hides answers only the server and has a new key for each game; at most two players from one home (a quarter in large games) come in by the public list (`Problem::Crowd`), and a removed home does not come back by it; the search for a direct way, which tells both sides an address, begins only when the guest joins (until then the delay shown is the one through the server); an invite carries the host's address as well if the port is open, and waits up to 3 seconds for the router. Server: `--speed` counts everything that leaves; a reader who has to wait is told so (`Hear::Later`); the first half of a channel's number stands for the guest's home and is the same after a restart of the server. Nothing of this was given out before, so the version stays 1; use the launcher and the server of the same delivery.
- After the check of the network (`check.diff`): own words for players who come from the public list, two test addresses.

## 2026-12-27, the meeting server and version 0.2.1 in one state

Laid together by hand on the last state that both had in common. FEATURES.md beside the delivery lists what each side brought and the test that proves it. The address of the server is still empty: the list and the way through a server are off until somebody enters one.

Decided where both had changed the same place:
- Places per home (at most half, never less than four) also count who comes through the server, by the number that it gives a home, and stay right when such a guest gets a direct way (`near` in `tunnel/src/host.rs`; test `places_of_one_home`).
- A host who hides has a new key for each game, and still the same invite when a campaign is opened again: the key is made of the launcher's own key and the secret of the invite (`Key::hidden`; test `a_kept_invite_of_a_hidden_host`). Only if he goes from a match to the campaign without closing the game is the invite another one: the server knows the game by the key that it was opened with.
- Loss: counted by the sender's own numbers; the player does not read of the one packet that is under way, the choice of the way counts it (`Meter::loss`; test `one_may_be_under_way`).
- The host reads who could not join because of another version, but not of strangers from the public list: he could not send them anything.
- Somebody who asked at home and then comes by the public list is in as anybody else from there.

New:
- The game in the same words: `Reach::ServerVersion`, `Problem::Crowd`, `Problem::ServerVersion`, and a game that the server does not take into the list. The game reads the same line `server` of launcher.ini (test `one_address_for_launcher_and_game`), and hosts a public game if "Show my games to everyone" is on. That switch now stands in Settings, "Playing together", too, and counts at once: before, one had to open a game in the launcher first.
- Without a server the settings say that there is none (test `without_a_server`).
- Whoever closed a game while a slow router was still being asked and opened the next one read "Conquest Rust is already open" for some seconds: the thread that waits for the router kept the game's addresses (`Inner::everybody` in `tunnel/src/host.rs`; tests `a_slow_router`, `the_invite_outlives_the_server`). It was in 0.2.0 too.
- A server name that leads nowhere counts as silent after 8 seconds. Before, a mistyped address showed "Getting the list" for ever (test `a_mistyped_address`).
- The report says whether a meeting server is set, not which.
- Tests: `a_public_game` (`tunnel/tests/list.rs`: hosted in a game, found in the list of three others, joined through the server); the rubbish tests know the server's new words.

## 2026-12-27, who can play

- Not only the one known Conquest.exe is accepted any more, but every one whose data is the same. Icons, code, build time, size and what only Windows reads may differ. The same for binkw32.dll. The rule and the words for a copy that does not fit are in the new crate `pe`, which is the game's own (`recomp/crates/pe`): copy it over whenever it changes there. Its two lists (`pe/src/*.txt`) are written by the recompiler and hold places and checksums, no byte of the game.
- The pages say what was found: a missing, empty, cut off or damaged file, a changed one, another version, a protected one. The size and the date that are needed are not named any more, they do not decide. A report holds the facts (sections, what differs).
- binkw32.dll of another version has a page of its own instead of the advice to install the game again.

## 2026-12-27, version 0.3.0

Laid together: the meeting server and 0.2.1 in one state (above, `merged` 3648992), who can play (above), the new look, and what follows here. The crates `tunnel` and `meet` are exactly those of `merged` 3648992, and the game uses the same.

- New look: paintings, letters, maps and logo are read from the player's own copy of the game while the launcher runs (`app/src/game_art`). Without the game files there is a plain dark look. `shots.rs` is gone.
- Settings, Display: "Black borders at the sides" (`picture` in conquest.ini: full, 21:9, 16:9) and "Frame rate of matches you host" (`match_rate`: 0 automatic, 25 as in 2009). `app/src/conquest.ini` has both as the game writes them (test `same_default_as_the_port`).
- A lock for test runs (`app/src/lock.rs`), with the words and rules of the game's own (`crates/runtime/src/online.rs`):
  - `CONQUEST_ONLINE=127.a.b.c`: everything only on this PC. No router is asked, the search asks only the addresses in `user/home.txt`, a meeting server only if its address is 127.x (`server` in launcher.ini).
  - `CONQUEST_QUIET` without that address, or any other `CONQUEST_ONLINE`: no socket at all. Host, Join and the search say that this PC is not connected to a network. `--connection-test` tries nothing.
  - With either of them the clipboard is the file `user/clipboard.txt`, and what would be opened in Windows (folders, web pages, the firewall page) is only written into `user/opened.txt`.
  - The game inherits both (test `the_lock_reaches_the_game`). Without them nothing is different.
- No test writes a made-up program any more (`why_it_did_not_start`).

## 2026-12-28, version 0.3.1

- The launcher can say that a newer version is out, but it is **asleep**: there is no page for it yet. Two empty addresses at the top of `app/src/newest.rs`; `docs/update-notice.md` (in the folder above) tells how to fill them in, what the text file looks like and what the players' PCs send. As long as they are empty nobody is asked, no thread starts, nothing is written and no page says a word about it; the program does not even contain WinHTTP (tests `asleep`, `asleep_without_a_page_for_newer_versions`, `on_a_hidden_desktop`).
- Filled in: one line on the first page with "Get it" (opens the built-in page) and "Later"; in Help "Look now" and the switch "Look for new versions". At most one question a day, only from the first page and never while a game or a connection is open. It never downloads or replaces a program.
  - `app/src/newest.rs` reads the file and compares versions, `app/src/web.rs` asks (WinHTTP, only https, also after being sent on; no cookies, no log-in; 10 seconds for all of it), `App::follow_newest` decides when.
  - The lock for test runs counts here too (`Mode::may_look`): a locked run asks nobody.
  - Plain http exists only in this crate's own unit tests, to made-up servers on 127.172.x.x (test `only_https`).
- `build.sh`: the crates that the game shares lie beside this folder since they are one copy. Their folder names of this PC came into the program, and the script stopped. They are taken out again.
- The tests of the report use a made-up name.
- The public list lets 0.3.0 and 0.3.1 join each other (`SAME_GAME` in `real_net.rs`): it knows only the number, and both have the same game. It is empty as long as there is no server.

## 2026-12-28, version 0.3.2

- "Play anyway" is the golden main button, after pasting an invite and on the page of a joined game.
- A battlefield whose files are there but have another size (another edition, or half copied) is no longer called missing: it says that the files are different, and with an invite the player decides (`Report::no_level`, `App::other_files`). Missing or empty files still block, and so does hosting.
- The pictures of the pages are also made for a screen of 1280 x 720 (`tests/pictures.rs`).
- `SAME_GAME` is empty: the game has a new fingerprint and plays only with 0.3.2.

## 2026-12-29, version 0.4.0

- Music in the launcher (`app/src/music.rs`): 17 long pieces, plain samples in the player's own `Audio/sound.pck`, one after another; setting "Music in the launcher" (`music` in `launcher.ini`, percent). Silent in tests, while minimised and while a game is open. The switch "Sound" is now "Sound in the game".
- The meeting server is known to the program: public games, and a way through it for those who cannot reach each other. Off switch "Use the meeting server" (`use_server = no` in `launcher.ini`, read by the game too).
- The game's own list shows only public games of the same version, and says once that their hosts are strangers.
- `SAME_GAME` stays empty: new fingerprint.

## 2026-12-30, version 0.4.1

- Nothing new in the launcher itself. The game has a new fingerprint (guards against damaged packets of a host), so it plays only with 0.4.1. `SAME_GAME` stays empty.
- 2026-12-30, main session: button "Update" (`update.rs`, `sign.mjs`, `tests/update.sh`): fetches the signed ZIP file of the newest release, changes the files and starts the new launcher; comes back to the old version if that one shows no window. Option "Smooth edges (anti-aliasing)" and "Sharpness of the shadows". Addresses with the new name of the repository.

## 2026-12-30, version 0.4.2

- The button "Update", the options for smoother edges and sharper shadows, the full name in the ZIP file. The game has a new fingerprint (`495bb51be328db18`: the graphics belong to its source, the way it plays is unchanged), so it plays only with 0.4.2. `SAME_GAME` stays empty.

## 2026-12-31, version 0.4.3

- Nothing new in the launcher itself. The game has a new fingerprint (`1538d89a116c961e`: two reported bugs and the black sheets at 4K), so it plays only with 0.4.3. `SAME_GAME` stays empty.

## 2026-12-31, version 0.5.0

- New page "Mods" in the settings: switches for the folders in `mods`, written to `conquest.ini`; the comparison of level files takes mods into account. The game also shows pictures of the controller's buttons and has a new fingerprint (6f7b7dfd94262055), so it plays only with 0.5.0. `SAME_GAME` stays empty.

## 2027-01-01, version 0.5.1

- Nothing new in the launcher itself. The game should now start with Proton's usual settings (issue 6), and its own list of online games shows those of 0.5.0 too. The way it plays is the same and it tells the fingerprint of 0.5.0 (6f7b7dfd94262055), so both versions play together: `SAME_GAME` holds both.

## 2027-01-01, version 0.5.2

- Nothing new in the launcher itself. In the game the pictures of the controller's buttons go at once when the player uses the keyboard or the mouse (issue 2). The way it plays is the same and it tells the fingerprint of 0.5.0 (6f7b7dfd94262055), so 0.5.0, 0.5.1 and 0.5.2 play together: `SAME_GAME` holds all three.

## 2027-01-01, version 0.5.3

- New under More, Controls: "Button pictures in the game" (`button_pictures` in conquest.ini): as your controller, Xbox or PlayStation. The game draws the PlayStation ones and looks which controller is behind the one that Windows knows; and the button pictures are no longer grey squares after a change of the resolution. The way it plays is the same and it tells the fingerprint of 0.5.0 (6f7b7dfd94262055), so 0.5.0 to 0.5.3 play together: `SAME_GAME` holds all four.
