# Working on the project

## How it works

| Crate | Job |
| --- | --- |
| `pe` | Reads the executable |
| `recompiler` | Finds functions, works out flags and registers, emits Rust |
| `cpu` | The meaning of each x86 instruction, with 80-bit x87 numbers |
| `link` | What generated code may call |
| `runtime` | Maps the image, binds imports, window, graphics, sound and file changes, crash reports |
| `mods` | The port's changes to the game: `Conquest.txt` (addresses) and Rust functions |
| `overlay` | Mods: which of their files the game reads instead of its own, for game and launcher |
| `tunnel` | The connection between the players: invites, encryption, getting through routers |
| `meet` | The meeting server (`conquest-meet`) and how to talk to it: [docs/meeting-server.md](meeting-server.md) |
| `conformance` | Runs game instructions on the real CPU and in Rust, and compares |
| `testpack` | Makes small stand-in files, to test start-up without the game's data |

The program is 32-bit and maps the game's data at its original address, so
Direct3D 9, DirectInput and Win32 are called directly. The original machine code
is mapped without execute permission: only the Rust version ever runs.
That address range is an empty first section of the program itself, so nothing
of the system can lie there (Wine's stacks did, with Proton).

The executable's entry point is a stub that loads a third-party `1911.dll`. The
recompiled game starts at the original entry point (`0x0060F8E7`) instead, and
that file is never loaded.

Two players need the same game program: a fingerprint of everything it is made
from (`CONQUEST-BUILD` in the program) is compared before anybody gets in.

## Kept off on purpose

The makers' own servers (they are gone), registry writes, `1911.dll`, and file
changes outside `user/`.

## Work on it

```
bash dev.sh            # translate and build quickly into generated/dev
bash run.sh 60 40      # run the newest build for 60 seconds, silent; show 40 lines of generated/run.txt
bash check.sh          # compare translated instructions with this PC's CPU
bash test.sh           # compare small C++ programs, native and recompiled
bash video.sh          # decode the logo films and compare their checksums
bash decompile.sh ADDR # Ghidra's C for the function at an address
bash build.sh          # the player's program into dist, without folder names of this PC
bash install.sh        # says how to put a tested pair of programs into Play
bash tests/install.sh  # tries that on made-up folders
bash tests/together/all.sh # real copies of the finished game play together, unseen, see its README
```

**Version.** The number stands twice: in `Cargo.toml` for the game and in
`launcher/Cargo.toml` for the launcher. `build.sh` and a test stop if they differ.

**Fingerprint.** Two players can only play together if their games have the same
fingerprint. It is made of all sources of the game's program, so every change to
`crates/{cpu,link,pe,overlay,runtime,mods,tunnel,meet}` or to the translation gives a new one;
a new version number alone does not. `build.sh` prints it. Where a program is proven to
play exactly like an earlier one, `crates/recompiler/src/game_build.rs` has an entry
that keeps the earlier fingerprint, and says when an entry may be added.

What a PC needs to build all this: [docs/BUILD.md](BUILD.md).

| Variable | Effect |
| --- | --- |
| `CONQUEST_QUIET=1` | no message boxes; sound is made as usual, but every buffer plays at volume zero (`run.sh` sets it) |
| `CONQUEST_SHOW=1` | show the window of a quiet run; without it nobody sees it, and it takes neither keyboard nor mouse |
| `CONQUEST_ANYWAY=1` | start although files are missing (`run.sh` sets it) |
| `CONQUEST_PICTURES=2,10` | write `user/picture-2.png` after 2 seconds, and so on |
| `CONQUEST_SIZE=3840x1080` | draw at this size whatever the monitor is |
| `CONQUEST_PEEK=cd7fa8+5554` | print game variables whenever one changes; `+` follows a pointer |
| `CONQUEST_READS=1`, `CONQUEST_TRACE_CALLS=1` | log file reads, or every system call (some 20000 lines a second) |
| `CONQUEST_PLAY="3 UIAccept, 9 size 1920 1080, 20 close"` | press keys, move the mouse, change the resolution or close the window at given times; `pad:` before an action presses the controller's button for it (`crates/mods/src/play.rs`) |
| `CONQUEST_SOUND=none`, `CONQUEST_SOUND=fails` | as if there were no sound device, or as if the game's sound system did not start |
| `CONQUEST_ROOM=100` | room for 100 objects and effects with shader values of their own per frame instead of 2048, to see what the port does when it gets short |
| `CONQUEST_ONLINE=127.a.b.c` | play together, but only on this PC and at this address (for tests); `off`: no network at all. A quiet run without an address uses no network either |
| `CONQUEST_CHECK=1` | check the translated memory and mathematical routines, and with the game's own functions what the port changes for high frame rates; then exit |
