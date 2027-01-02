# How to build "Conquest Rust"

Two programs come out: `Conquest Rust.exe` (the game, 32-bit) and
`Conquest Launcher.exe` (64-bit). All commands are for Git Bash, in this folder
(`recomp`).

## 1. What a PC needs

The versions are those of the PC where 0.5.2 was built. Newer ones will probably
do, except where it says so.

| Needed | Version used | Where from |
| --- | --- | --- |
| Windows 10 or 11, 64-bit, 16 GB of memory, 20 GB free | Windows 11 | |
| Git for Windows (with Git Bash) | 2.56.1 | git-scm.com |
| Visual Studio Build Tools, "Desktop development with C++" with a Windows SDK | 2022 17.14, MSVC 14.44, SDK 10.0.26100 | visualstudio.microsoft.com |
| Rust, with the 32-bit target: `rustup target add i686-pc-windows-msvc` | 1.101.0 | rustup.rs |
| Your own game files | see 3 | |
| Only without `analysis`: Ghidra and a JDK | Ghidra 12.2, JDK 25.0.5 | ghidra-sre.org, adoptium.net |

**After a change of the Rust version** run `bash check.sh`, `bash test.sh` and
`bash video.sh` before you trust a program: 1.100.1 translates one kind of
expression wrongly for 32-bit programs (the `cpu` crate avoids it).

The Rust libraries come from crates.io at the first build, in exactly the versions
of the four `Cargo.lock` files. The tests need some more than the programs. To get all at
once, so that everything works without the internet afterwards:

```
cargo fetch --locked --target x86_64-pc-windows-msvc --target i686-pc-windows-msvc
( cd launcher && cargo fetch --locked --target x86_64-pc-windows-msvc )
( cd compare && cargo fetch --locked --target x86_64-pc-windows-msvc )
( cd tests/together/friend && cargo fetch --locked --target x86_64-pc-windows-msvc )
```

## 2. The folders

```
<any folder>
  recomp                          this source
  analysis                        what Ghidra found out about the game, and notes
  The Lord of the Rings Conquest  your installed game, only read, never changed
  Play                            the finished programs, saved games, settings
  For your friend                 the files that friends get
```

No folder above them may have an apostrophe in its name (`O'Neil`): Git Bash cannot give such
names to Windows programs.

`launcher/dist` also gets the two text files for players. `Play` and `For your friend` are only needed for `install.sh`. Another place for the
game or the analysis: `GAME_DIR=... ANALYSIS_DIR=... bash build.sh`.

## 3. The game's own programs

The recompiler reads `Conquest.exe` and `binkw32.dll` out of the game's folder. It
never starts them. This source was made with these two; others were not tried:

| File | SHA-256 |
| --- | --- |
| `Conquest.exe` | `71a64ec42c83244b471f269d8c86904a0ea9368a5630f26568bc2dbb5e82bb84` |
| `binkw32.dll` | `1ba84b170efba8fb99b48e2ac0ded52d14b9f6ce657b65748e9a8385c3ab51bb` |

If `analysis` is missing, Ghidra has to look at them first (about 5 minutes). Unpack Ghidra
and the JDK anywhere and say where they are, with your own folders:

```
export GHIDRA_HOME="/c/tools/ghidra_12.2_PUBLIC"
export JAVA_HOME="/c/tools/jdk-25.0.5.1+2"
bash ghidra/export.sh
```

If it fails, start it again: it makes only what is missing. For this game the result is, to
the last byte, that of the first time (`functions.tsv`, `switches.tsv`, `strings.tsv`).

## 4. Build

```
bash build.sh             # the game      -> dist/Conquest Rust.exe               about 5 minutes
bash launcher/build.sh    # the launcher  -> launcher/dist/Conquest Launcher.exe  about 2 minutes
```

`build.sh` prints the version, the SHA-256 and the **fingerprint**. Two players can
only play together if their games have the same fingerprint. For 0.5.0, 0.5.1 and 0.5.2 it is
`6f7b7dfd94262055`. If yours is another one, something
that belongs to the game has changed; then everybody needs the new program.

Two builds of the same source are not the same byte for byte (they contain the
time of the build). The fingerprint is the same.

The meeting server is a program of its own:
`cargo build --profile server -p conquest-meet` makes `target/server/conquest-meet.exe`,
see [meeting-server.md](meeting-server.md).

## 5. Test

| Command | What it proves | Time |
| --- | --- | --- |
| `bash check.sh 60` | the translated instructions do what this PC's processor does | 2 min |
| `bash test.sh` | small C++ programs give the same results native and translated | 2 min |
| `bash video.sh` | the logo films are decoded correctly | 1 min |
| `cargo test -p conquest-tunnel -p conquest-meet -p conquest-pe -p conquest-recompiler` | the connection, the meeting server, the check of the game's files | 17 min |
| `cargo test -p conquest-overlay` | which files of a mod count | 1 s |
| `bash tests/mods.sh <game program>` | mods in the real game: a picture, a bank of sounds, a film, a level, a patch | 2 min |
| `bash tests/hints.sh <game program>` | the hints change at once between keyboard and controller: one, four together, one that stops the game | 2 min |
| `MODS=yes bash tests/together/other.sh <game program>` | a guest whose mod changes the level is told so | 4 min |
| `cd launcher && cargo test` | the launcher, with a pretended game | some minutes |
| `bash tests/together/all.sh <folder with both programs>` | real copies of the finished game play together, unseen, on this PC only | 6 to 11 min |

`tests/together` wants both programs in one folder: `mkdir -p ../try && cp dist/*.exe
launcher/dist/*.exe ../try`, then `bash tests/together/all.sh ../try`. On a new PC say once
`export CARGO_NET_OFFLINE=false` before it, unless you have fetched all libraries (1).

Do not start two builds of the game at once: they write the same `generated`.

## 6. Put it into Play

```
mkdir -p ../Play "../For your friend"
bash install.sh <SHA-256 of the game> <SHA-256 of the launcher>
```

Give the sums of the two programs you have **tested**. It refuses any others, and
it refuses while one of the programs runs. The old files stay in `backup`; saved
games and settings are never touched.

Back to an older pair: copy its files from `backup` into a new folder under their plain
names (`Conquest Rust.exe`, `Conquest Launcher.exe`, `Launcher licences.txt`,
`READ ME FIRST.txt`) and give that folder as the third argument. Without the two texts
the newer ones stay.

## 7. A new version

1. Raise the number in `Cargo.toml` **and** `launcher/Cargo.toml` (`build.sh` stops
   if they differ), and number and day in `launcher/for-players/READ ME FIRST.txt`.
   The next build writes the number into the `Cargo.lock` files too: commit them. Those of
   `compare` and `tests/together/friend` follow only at a build there, or with
   `( cd compare && cargo update --workspace )` and `( cd tests/together/friend && cargo update --workspace )`.
   If the fingerprint stays the same, write both numbers into `SAME_GAME` in
   `launcher/app/src/real_net.rs` and in `crates/runtime/src/hosting.rs`, and say in `launcher/README.md` (twice) and `READ ME FIRST.txt`
   that the two versions fit together. If it is a new one, empty that list and take the words out.
2. Write what is new into `launcher/CHANGES.md`.
3. If a library was added or changed: `bash notices/notices.sh . <any folder>` lists
   whose work is in the programs; `launcher/for-players/Launcher licences.txt` must name
   all of it.
4. Build, test, commit, install.
5. The ZIP file and the signed `newest.txt`: `launcher/pack.sh`. For the line in the launcher and
   its button "Update": [update-notice.md](update-notice.md).

## 8. History and backup

```
git config user.name "Conquest Rust" && git config user.email conquest-rust@localhost    # once, in a new copy
git add -A && git commit      # save a step
bash backup.sh                # one ZIP with source, history, analysis and programs
```

`backup.sh` uploads nothing. Copy the ZIP to a USB stick or another PC. It holds
translated code of the game, so it is for you alone.

**Before the source is ever shown to others:** do not publish this history. It has
the work log and notes about people in it. `git archive -o source.zip HEAD` makes a
copy of the files without the history, the work log and the notes; look through it
before you give it away. Whether it may be published at all is a question for a
lawyer: see "Going public - the list.md".
