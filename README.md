<h1 align="center">Conquest Recompilation</h1>

<p align="center">
  <b>The Lord of the Rings: Conquest (2009, PC) as a native Rust program, with online play and co-op again.</b><br>
  <sub>A free fan project, not made, supported or approved by Electronic Arts or the owners of The Lord of the Rings.</sub>
</p>

<p align="center">
  <img alt="Version 0.3.2" src="https://img.shields.io/badge/version-0.3.2-c9a227">
  <img alt="Windows 10 and 11" src="https://img.shields.io/badge/Windows-10%20%7C%2011-2b5797">
  <img alt="Written in Rust" src="https://img.shields.io/badge/written%20in-Rust-8a3b12">
  <img alt="Early version" src="https://img.shields.io/badge/state-early-555555">
</p>

<p align="center">
  <img src="docs/images/campaign.jpg" width="100%" alt="Two players defend the wall of Helm's Deep in the campaign">
</p>

<p align="center">
  <a href="#features">Features</a> ·
  <a href="#pictures">Pictures</a> ·
  <a href="#play">Play</a> ·
  <a href="#build-it-yourself">Build it yourself</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="#what-is-tested">What is tested</a>
</p>

## Features

- **Play online again.** Host a battle, send the invite, play. No account needed.
- **The campaign for two** over the internet.
- **A launcher** that finds your game, shows the battlefields and helps when something does not work.
- **Today's screens:** ultrawide up to 32:9, high frame rates, sharper shadows, distant objects stay visible longer.
- **The game you remember:** damage, speeds and the soldiers' decisions are meant to stay as in 2009.

Every difference from the original is listed in [Playing](docs/PLAYING.md#what-the-port-changes).

## Pictures

| | |
| :---: | :---: |
| <img src="docs/images/launcher-home.jpg" alt="The launcher's first page"><br>**The launcher** | <img src="docs/images/launcher-host.jpg" alt="Choosing a battlefield"><br>**Choose a battlefield** |
| <img src="docs/images/launcher-hosted-friends.jpg" alt="The waiting room with an invite"><br>**Invite your friends** | <img src="docs/images/helms-deep.jpg" alt="Fighting on the wall of Helm's Deep"><br>**Helm's Deep** |

<p align="center"><img src="docs/images/weathertop.jpg" width="70%" alt="A soldier at Weathertop at sunset"><br><b>Weathertop</b></p>

<sub>The names and the invite in these pictures are made up. The game's artwork belongs to its owners.</sub>

## Play

> [!IMPORTANT]
> You need your own copy of The Lord of the Rings: Conquest for Windows, installed. It is not included, and we cannot help you find one.
> **Not every copy works yet.** Only one edition has been tried, and an untouched disc copy probably does not work. The launcher looks at yours and tells you.

1. Download the ZIP from [Releases](https://github.com/christianortel/conquest-recomp/releases) and unpack all of it into a new folder, not into Program Files.
2. Start `Conquest Launcher.exe`. It looks for your game; if it does not find it, show it the folder.
3. Choose "Play alone", "Host a game" or "Join a game". Everybody who plays together needs the same version.

**Windows says it protected your PC?** The programs are not signed, so Windows does not know them. Compare the
download with the SHA-256 in the release notes, or build it yourself. Do not switch your virus scanner off.

**Your internet address:** players connect directly to each other, so those you play with can find out yours.
Send invites only to people you know. When you host, the launcher asks
your router to open a port while you play. No server of ours is involved, and there is no public list of games yet.

**Something went wrong?** In the launcher choose Help, "Save a report", read it, and [open an issue](https://github.com/christianortel/conquest-recomp/issues/new/choose).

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
| [`docs/`](docs) | [building](docs/BUILD.md), [playing](docs/PLAYING.md), [developing](docs/DEVELOPING.md), [meeting server](docs/meeting-server.md) |

The game's program, its data and the code translated from it are not in this repository.

## What is tested

| Works in our tests | Not tested yet |
| --- | --- |
| Single player, films and menus | Windows 10 |
| Matches with up to three players, on one PC | AMD and Intel graphics |
| The campaign for two, on one PC | A real controller |
| One campaign mission between two homes (version 0.2.1) | An original disc, other languages |
| 12,583 instruction cases compared with a real CPU, without a difference | More than two homes |

What is new: [version history](launcher/CHANGES.md).

## About

- AI wrote much of the code and the texts.
- Our own code is free under the [MIT licence](LICENSE). It does not cover the game, or the game's code that is
  translated into the finished program. The libraries used are named in `Launcher licences.txt` in the download.
- Nobody earns money with this project.
- The Lord of the Rings: Conquest and its names, artwork and trademarks belong to their owners.
