<p align="center"><img src="docs/images/emblem.png" width="150" alt="A dark tower inside a golden ring"></p>

<h1 align="center">The Lord of the Rings: Conquest Recompilation</h1>

<p align="center">
  <b>The Lord of the Rings: Conquest (2009, PC) as a native Rust program, with online play and co-op again.</b><br>
  <sub>A free fan project, not made, supported or approved by Electronic Arts or the owners of The Lord of the Rings.</sub>
</p>

<p align="center">
  <img alt="Version 0.5.3" src="https://img.shields.io/badge/version-0.5.3-c9a227">
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-2b5797">
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-8a3b12">
  <a href="https://discord.gg/FnmYZBuXJg"><img alt="Discord" src="https://img.shields.io/badge/Discord-find%20a%20match-5865F2"></a>
  <img alt="Early version" src="https://img.shields.io/badge/state-early-555555">
</p>

<p align="center">
  <img src="docs/images/helms-deep.jpg" width="100%" alt="Uruk-hai storm the wall of Helm's Deep">
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#pictures">Pictures</a> ·
  <a href="#play">Play</a> ·
  <a href="https://discord.gg/FnmYZBuXJg">Discord</a> ·
  <a href="#build-it-yourself">Build it yourself</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#what-is-tested">What is tested</a>
</p>

## Features

- **Public matches.** Pick a match from the list and join, or open your own for everybody. No account needed.
- **Play with friends.** Host a battle, send the invite, play.
- **The campaign for two** over the internet.
- **A launcher** that finds your game, shows the battlefields, plays the music from your copy of the game and helps when something does not work.
- **Today's screens:** ultrawide up to 32:9, high frame rates, distant objects stay visible longer. Anti-aliasing and even sharper shadows if you want them; both are off at first.
- **Mods:** put a mod's folder into `mods` and switch it on in the launcher. Your game's own files are never changed. [How it works, and how to make one](docs/MODS.md).
- **Button pictures for controllers:** hints and battle screens show the Xbox or PlayStation buttons while you play with a controller. PlayStation controllers need Steam or a program like DS4Windows.
- **One click to update:** the launcher tells you about a new version and brings it when you press "Update".
- **The game you remember:** damage, speeds and the soldiers' decisions are meant to stay as in 2009.

Every difference from the original is listed in [Playing](docs/PLAYING.md#what-the-port-changes).

## Pictures

| | |
| :---: | :---: |
| <img src="docs/images/campaign.jpg" alt="Two players side by side on the wall of Helm's Deep"><br>**The campaign for two** | <img src="docs/images/minas-tirith.jpg" alt="A battle in Minas Tirith"><br>**Minas Tirith** |
| <img src="docs/images/pelennor-fields.jpg" alt="A battle on the Pelennor Fields"><br>**Pelennor Fields** | <img src="docs/images/weathertop.jpg" alt="A battle at Weathertop"><br>**Weathertop** |

<p align="center"><img src="docs/images/moria.jpg" width="70%" alt="Orcs in the Mines of Moria"><br><b>Moria</b></p>

<p align="center"><img src="docs/images/ultrawide.jpg" width="100%" alt="The game on a 32:9 screen"><br><b>Ultrawide, 3840 x 1080</b></p>

**The launcher**

| | |
| :---: | :---: |
| <img src="docs/images/launcher-home.jpg" alt="The launcher's first page"><br>**First page** | <img src="docs/images/launcher-join.jpg" alt="The list of public games"><br>**Join a public match** |
| <img src="docs/images/launcher-host.jpg" alt="Choosing a battlefield"><br>**Choose a battlefield** | <img src="docs/images/launcher-hosted-friends.jpg" alt="The waiting room with an invite"><br>**Invite your friends** |

<sub>The battles were captured in version 0.4.1 with test players. The names, the public games and the invite in these pictures are made up. The game's artwork belongs to its owners.</sub>

## Play

> [!IMPORTANT]
> You need your own copy of The Lord of the Rings: Conquest for Windows, installed. It is not included, and we cannot help you find one.
> **Not every copy works yet.** Only one edition has been tried, and an untouched disc copy probably does not work. The launcher looks at yours and tells you.

### Will my copy work?

| | |
| --- | --- |
| **Tested** | Windows version in English, `Conquest.exe` version 1.0.0.1, built on January 23, 2009. To see your version number: right-click `Conquest.exe`, Properties, Details. The launcher checks the date. |
| **Cannot be read yet** | A `Conquest.exe` that still has its copy protection, probably most original discs. So the version number alone is not enough. |
| **Not tried yet** | Other versions and languages |
| **Does not work** | Xbox 360, PlayStation 3 and Nintendo DS |

You do not have to guess: the launcher checks your copy first, tells you what it found, and changes nothing in your
game folder. If it says no, please [tell us what it says](https://github.com/christianortel/LOTR-Conquest-Recomp/issues). Every report helps to support more copies.

### Start

1. Download the ZIP from [Releases](https://github.com/christianortel/LOTR-Conquest-Recomp/releases) and unpack all of it into a new folder, not into Program Files.
2. Start `Conquest Launcher.exe`. It looks for your game; if it does not find it, show it the folder.
3. Choose "Play alone", "Host a game" or "Join a game". Everybody who plays together needs the same version (0.5.0 to 0.5.3 also fit together).
4. **Newer versions** come with the button "Update" in the launcher. Version 0.4.1 and older do not have it yet: download once more by hand, and unpack over the old files. Settings and saved games stay.

**Linux or Steam Deck?** There is no Linux version, but the Windows version runs in our tests with Wine. Since 0.5.1 it
should also start with Proton. We have not seen it on a real Linux PC or Steam Deck yet: [how to set it up](docs/LINUX.md).

**Windows says it protected your PC?** The programs are not signed, so Windows does not know them. Compare the
download with the SHA-256 in the release notes, or build it yourself. If you want to start it: "More info", then "Run anyway".
"Smart App Control" in Windows allows no exception for a single program. Do not switch your virus scanner off.

**Nobody in the list?** Open a public match yourself, others can join while you play. Or look for players on our [Discord](https://discord.gg/FnmYZBuXJg).

## Public matches and your privacy

> [!WARNING]
> **Public matches connect you with strangers.** The network code of the game is from 2009. We closed the holes we
> found, but somebody malicious may still crash your game, and we cannot rule out worse. Since version 0.4.1 more damaged data is stopped before it reaches the game. If that worries you, play
> by invite with people you know. There is no protection against cheating: the host's PC decides. Chat is not filtered.

- **Other players:** those you play with can find out your internet address. As the host you can hide yours:
  Settings, "Playing together", "Hide my address from guests". When you host, the launcher asks your router to open a port while you play.
- **Your matches are private** until you switch on "Show my game to everyone". The campaign is never listed.
- **Our small server** keeps the list, leads players to each other and carries the game for those who cannot reach
  each other directly. It sees your internet address and who plays with whom, not what you play or write. It
  forgets you when you disconnect and stores no list of players. It runs at Oracle Cloud in the USA; its name
  is kept at DuckDNS. You can do without it: Settings, "Use the meeting server".
- **GitHub** is asked once a day whether there is a new version. You can switch this off in Help. The new version is downloaded from there only when you press "Update"; the launcher checks that it is signed by this project.

**House rules for public matches:** no slurs, no harassment, no cheats. The host may remove anybody. Names of
matches that break this are taken out of the list. Tell us about them in the [issues](https://github.com/christianortel/LOTR-Conquest-Recomp/issues).

**Something went wrong?** In the launcher choose Help, "Save a report", read it, and [open an issue](https://github.com/christianortel/LOTR-Conquest-Recomp/issues/new/choose).

## Build it yourself

1. Read [how to build](docs/BUILD.md): what your PC needs, and which game files fit.
2. In Git Bash, with your game folder beside this one:
   ```bash
   bash build.sh
   bash launcher/build.sh
   ```
3. Put both programs into one folder and start `Conquest Launcher.exe`.

Controls and settings are in [Playing](docs/PLAYING.md).

## How it works

The recompiler reads the game's 32-bit program and translates each x86 function to a Rust function.
These are compiled to a native Windows program, together with a small runtime for the window, graphics,
sound and network. The original machine code is never run.

| Folder | What it is |
| --- | --- |
| [`crates/`](crates) | recompiler, runtime, changes to the game, connection between players, meeting server |
| [`launcher/`](launcher) | the launcher |
| [`compare/`](compare), [`tests/`](tests) | checks of the translation, and real games of several players on one PC |
| [`ghidra/`](ghidra) | exports from Ghidra what the recompiler needs |
| [`docs/`](docs) | [building](docs/BUILD.md), [playing](docs/PLAYING.md), [mods](docs/MODS.md), [developing](docs/DEVELOPING.md), [meeting server](docs/meeting-server.md) |

The game's program, its data and the code translated from it are not in this repository.

## What is tested

| Works in our tests | Not tested yet |
| --- | --- |
| Single player, films and menus | Windows 10 |
| Public list and joining through our server, over the internet | AMD and Intel graphics |
| The campaign for two, on one PC | Controllers other than an Xbox one, which a player has tried |
| Two players in two homes, over the internet (version 0.3.2) | An original disc, other languages |
| 12,583 instruction cases compared with a real CPU, without a difference | Full matches with 16 players |

What is new: [version history](launcher/CHANGES.md).

## About

- AI wrote much of the code and the texts.
- Our own code is free under the [MIT licence](LICENSE). It does not cover the game, or the game's code that is
  translated into the finished program. The libraries used are named in `Launcher licences.txt` in the download.
- Nobody earns money with this project.
- The Lord of the Rings: Conquest and its names, artwork and trademarks belong to their owners.
