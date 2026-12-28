# Tests with real copies of the game

These scripts start two to four real copies of the finished game on one PC and
let them play together. The programs are exactly those that players get. Nobody
sees or hears a run, and nothing leaves the PC.

```
bash tests/together/all.sh                          # the two programs in Play: 6 to 11 minutes
bash tests/together/all.sh <folder with both> host  # other programs, only one part
OLD=<older Conquest Rust.exe> bash tests/together/all.sh   # "single" compares with it
```

The last lines are one per part, for example:

```
PASS     host      00:25:49  180 s: RESULT: PASS
FAIL     battle    00:27:03   41 s: RESULT: FAIL, 1 of the checks
```

The exit code is 0 only if all have passed. Then look at some of the sheets of
pictures (`runs/<part>/sheet*.png`): a script sees that a picture is not black,
only a person sees that it is right.

## What each part proves

| Part | Script | What it proves | Alone it takes |
| --- | --- | --- | --- |
| host | `host.sh` | A battle hosted in the game itself. Its menus open a lobby and an invite. One friend pastes it in the lobby, another while the battle runs. All are in one battle, in the same armies in every copy, and are told when the host ends it | 3 min |
| campaign | `campaign.sh` | The campaign for two, hosted in the game itself. The friend follows into the first mission by himself, both get through its film into the fight, on the same side | 5 min |
| battle | `battle.sh` | A battle hosted by the launcher. Both games start by themselves, both players choose a side and fight, the host ends it | 1 min |
| single | `single.sh` | One player alone: menus, Training level, a step and a blow, no connection. Beside an older program: it opens the same files and is not much slower | 2 min |
| window | `window.sh` | The finished launcher itself on a hidden desktop: its window, the keyboard, a second start, rest, a clean end | 0.5 min |
| other | `other.sh`, not in `all.sh` | Guests whose level files differ. One in the game's own list has to leave when the host chooses that battlefield, and reads the real reason first; one with the launcher stays, reads it there, and the host is told. Copies 2 GB of game files into `runs/` once | 4 min |

Each script runs alone too: `bash host.sh <game program>`. What can be set stands
at its top (`journey.sh` for host and campaign), for example
`FRIENDS="lobby lobby match"` for three friends, `END=kill` for a host whose PC
fails, or `GUESTS=Ben,Cleo` for a battle with two friends.

In all matches also: every program ends by itself without an error in its log,
the last pictures are not black, and no invite stands in a log.

## What is needed

- Windows with Git for Windows: its `bash`, `perl`, `sha256sum` and `ps`, and
  Windows' own PowerShell for the sheets of pictures. Node is not needed.
- Rust with the MSVC build tools, for the helper program and the launcher's test.
  Builds use only crates that cargo already has. On a new PC say once
  `CARGO_NET_OFFLINE=false`. The first build takes about 4 minutes more.
- The player's own game files in `The Lord of the Rings Conquest` beside the
  source, or `GAME_DIR=<folder>`. They are only read.
- The finished programs in `Play` beside the source, or their folder as the first
  argument. They are copied, never started there.
- About 1 GB of memory for each copy of the game.

More that can be set stands at the top of `lib.sh`.

## Rules the scripts keep

- **The player goes first.** While a `Conquest Rust.exe` or `Conquest Launcher.exe`
  runs that is no copy of a test, nothing is started, and a run under way is
  stopped within 3 seconds. The result is then `STOPPED`, exit code 3: it says
  nothing about the programs, so run it again. Copies in another test folder
  count as the player's too, unless `TEST_COPIES=<folder>` names it.
- **Only what they started is stopped**, by its process number, also when a script
  is interrupted.
- **Only this PC.** All addresses begin with 127, and game, launcher and
  connection refuse everything else in a test run. Two people who test at the
  same time need different ones: `NET=127.<number>`.
- **Places.** At most `PAIRS` (2) matches run at once, over all copies of this
  source on the PC; the next one waits. More, and matches fail because the PC is
  slow. With `PAIRS=1` all parts take 11 minutes, with 2 about 6. The places are
  folders in `conquest-places` in the folder for temporary files; one that a
  killed test left behind is taken back.
- **Results** go to `runs/`, which git ignores. A new run of a part replaces the
  last one; `NAME=<name>` keeps it apart. They hold copies of the programs,
  pictures of the game and invites (worthless once the host is closed). Delete
  them when you like.

## When something fails

`runs/<part>/result.txt` has every check with its second. Then:

| Line | Look at |
| --- | --- |
| the host reaches his lobby, the Training level opens | The keys are pressed at fixed times. On a busy PC the menus come too late; the script has then tried once more, slower. Try `PACE=200`. If the sheets show another menu than expected, the menus have changed |
| ... pasted it, is in the host's game and waits | `<friend>/<friend>/friend.log`: everything his launcher said and showed. The lines with `TOLD` are repeated in the result |
| the battle opens | `host/log.txt`: the last `open levels\...` and `play ...` lines |
| ... was in the battle with everybody | `friend.log`, lines `his game says`, and his game's log in `log.txt` |
| the same players in the same armies | Both lists stand in the line. Different ones mean two battles, not one |
| ended by itself | `stopped after ... seconds` means it hung |
| no error in the log | The line before it shows the first error |
| it opens the same files | `diff` of the `open` lines of `old/log.txt` and `new/log.txt`; right after a change that opens a file, this is expected |

That the scripts can fail is part of the proof. Both of these must end in `FAIL`,
within 2 minutes (`GUEST` needs a program with another CONQUEST-BUILD number):

```
NAME=other-version GUEST=<older Conquest Rust.exe> bash host.sh
NAME=wrong-invite INVITE=<clipboard.txt of an earlier run> bash host.sh
```

## Files

| File | |
| --- | --- |
| `all.sh` | runs the parts |
| `lib.sh` | shared: the player goes first, places, checks, building the helper |
| `real.sh` | one program, unseen, in a folder of its own, with a time limit |
| `journey.sh` | shared by host and campaign: a host in the menus, friends with an invite |
| `friend/` | `friend.exe`: the launcher's own code without its window. It plays the friends, and the host of `battle.sh`. Its orders and options stand at the top of `main.rs` |
| `profile/` | the host's user folder: a new profile "Anna", in which no campaign was played. No vertical sync, for the friends too: with it a PC whose monitor is switched off gives the games only 30 pictures a second, matches fall from 144 to 25 steps, and `single` compares nothing |
| `peek.pl` | who was in a copy's memory |
| `away.ps1` | minimizes the window of a running copy and puts it back, or holds the copy up; `SYNC=Anna AWAY=60 BUSY=yes bash battle.sh` shows whether a match keeps its steps while nobody sees the host's window |
| `sheet.ps1` | several pictures on one sheet |
| `more/do-txt.patch` | not used here, see below |

`friend.exe` is built from the launcher in this source, whichever programs are
tested. It gets the game program that is tested and compares versions as the
launcher does. When the launcher's own functions change, `friend/src` may have to
follow.

## Not taken over

These tools made the versions up to 0.3.0. They are not in the source, and nothing
here needs them.

What there is of them as text lies in `more/not-adapted`, for whoever needs the idea
again: written for the source between 0.2.0 and 0.2.1, it no longer fits as it is.

These need help built into the game, which must never be in a program for players:

| Tool | What it was for |
| --- | --- |
| do.txt | Orders to a running game: keys, pictures, questions about its memory. Kept as `more/do-txt.patch` for `crates/`: lay it on with `git apply` in a copy of the source, build, set `CONQUEST_REMOTE=1`. It changes the CONQUEST-BUILD number, so such a program plays only with itself. Checked: it fits this source and passes the type check. Not checked: a run |
| duel | Two copies walk to each other and fight by themselves, and write place, health and score of both players, to compare the two memories |
| camp | Campaign missions in minutes: completes objectives, compares timers, lives and objectives of both copies |
| crowd | More than 150 soldiers alive at once, and how full the stores for their poses are, for the crash repaired in 0.3.0 |
| strange | Objects of an unknown kind for the guard that keeps the game from crashing on them |
| late, scenefix | A friend's word about a film comes too late, on purpose, with and without the repair |
| lab | Damage and running speed at 25 and at 144 steps a second; a PC that is too slow |
| chaos, loss | Spoiled, made-up and lost packets of the other side |
| `other.sh` | A friend whose level files differ, with and without "Play anyway" |

These work from outside:

| Tool | What it was for |
| --- | --- |
| line, relay | A line between two copies with delay, loss and breaks |
| router | A pretended router on this PC that notes what it is asked for |
| blast | Floods of made-up packets against the game and the launcher |
| `second.sh`, `follow.sh`, `lobby.sh` | Two matches in a row; the first versions of joining from the lobby |
| `arrows.sh` | Volleys of arrows in the campaign while both players are kept alive from outside, for a lost connection in 0.2.1 |
| `other-battle.sh`, `other-camp.sh` | A friend with another game folder, whose files differ: "Play anyway" in a battle and in the campaign |
| `walk.sh` | Clicks through all pages of the finished launcher and watches its connections. The test itself is in the source: `a_walk` in `launcher/app/tests/program.rs`; only the lists of clicks are missing |
| `w.sh`, `mis.sh` | First start of the launcher in odd folders and with missing game files; the campaign with a friend of another version (here: `GUEST=.. bash campaign.sh`) |
| `shape.sh` | Pictures at 3840x1080, whole, 21:9 and 16:9 |
| `brake.js`, `memwatch.sh` | Fewer places when memory gets short; memory over long matches |
| `allchecks.sh` | `test.sh`, `video.sh`, `check.sh` and all `cargo test` in a row |
