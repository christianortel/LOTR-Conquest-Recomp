# The word about a newer version

The launcher can tell players that a newer version is out. **Today it is asleep:** there is no
page and no server for it. It asks nobody, starts no thread for it, writes nothing down, and no
page of the launcher has a word about it. The finished program does not even contain the part
of Windows that could ask (WinHTTP); the test `on_a_hidden_desktop` checks that.

It only tells. It never downloads or replaces a program.

## Switching it on

Do this **before** a version is given to strangers: a launcher that went out asleep never asks,
and its players will not hear of the next version.

1. Put a small text file and a page for the download on the web, both with https. With releases
   on GitHub the addresses always lead to the newest release:
   - text file: `https://github.com/<name>/<project>/releases/latest/download/newest.txt`
   - page: `https://github.com/<name>/<project>/releases/latest`
   The project has to be public, and `newest.txt` has to be attached to **every** release. A
   release marked as "pre-release" or a draft does not count as the latest.
2. Write the two addresses into `launcher/app/src/newest.rs`: `FILE` and `PAGE`. Both or none; a
   test refuses anything else. These are the only places. They are fixed in the program: a player
   gets a new address only with a new version, so choose one that can stay.
3. Change `launcher/README.md` ("What is not there yet") and the privacy page, see below.
4. Build as always (`launcher/build.sh`). The launcher gets about 22 KB larger.

The daily question is then on unless a player switches it off. Whoever wants it the other way
round changes `true` in `App::looks` (`app/src/app.rs`).

## The text file

```
version 0.3.2
together 0.3.1
words Fixes a crash with many soldiers.
```

- `version`: the newest version, three numbers. Needed.
- `together`: the oldest version that can still play with it. Players with an older one read that
  they need the new version to play with people who have it. May be left out.
  It is right if both games have the same fingerprint:
  `grep -aoE "CONQUEST-BUILD [0-9]+ [0-9a-f]{16}" "Conquest Rust.exe"`. If the fingerprint is
  new, `together` is the same as `version`.
- `words`: one sentence for players, at most 120 letters. May be left out. **No link:** if there
  is a `/`, `\`, `@` or a dot or colon inside a word, no word of it is shown (numbers like 0.3.2
  and 20:15 are fine). Signs that not every player can see are taken out.
- Other lines are ignored, so that later launchers can know more.
- Plain text (UTF-8), at most 2048 bytes. If a number is odd, a line stands there twice, or
  `together` is higher than `version`, the whole file counts as no news.

Change the file last, when the download is really there. To take a word back, put the old number
into the file: on the next day the line is gone.

## What the players see

- On the first page one line: "Version 0.3.2 is out: Fixes a crash with many soldiers." "Get it"
  opens the page in the browser, always the built-in address. "Later" hides the line until the
  file names another version that is newer than the player's own. If the version is needed for playing together, the line says so, and
  "Later" hides it only until the next start.
- In Help, below "You have version ...": what is known, "Look now", and the switch "Look for new
  versions".
- If the page does not answer, nothing is said, except after "Look now".

The page should say how to change versions: close the game and the launcher, unpack the new ZIP
file, and take the folder `user` along (saved games and settings).

## What the players' PCs send

One question a day (GET, https), only when the first page is open and no game or connection is,
and never before the first start is finished. `Look now` asks at once. It holds:

- the internet address of the PC, as with every web page,
- the name `Conquest Launcher` (User-Agent) and the address of the file.

Nothing else: no version, no name, no number for this player, no cookies, no log-in. If the page
sends the launcher on to another server (GitHub does, twice), that one sees the same. At most five
times, and only with https. The whole question ends after 10 seconds. Windows checks the
certificate and uses the proxy of the PC, if there is one.

Sentence for the privacy page: "Once a day the launcher asks <company> for a small text file, to
see whether there is a new version. <Company> sees your internet address. You can switch this off
in Help."

`launcher.ini` remembers `newest_asked` (the day), `newest` (what the file said, if it is newer),
`newest_later` and `look_for_new`.

## Testing it

- The file: `NEWEST_FILE=<full path of newest.txt> cargo test --lib my_file -- --ignored --nocapture`
  in `launcher` prints what a player would read, or fails if no launcher would take the file.
- The whole: fill in the addresses, build, start the launcher in a new folder and press Help,
  "Look now". To see the line before there is a newer version, write a higher number into the
  file. To be asked again on the same day, delete the line `newest_asked` in `user/launcher.ini`.
- **Not in a locked run:** with `CONQUEST_QUIET` or `CONQUEST_ONLINE` nobody is asked, and "Look
  now" says that the page did not answer.
- Not tested so far, because it needs a real page: a good answer over https with a real
  certificate, and the way through GitHub's servers. Try both before the first release.
- Tests: `app/src/newest.rs` (file, versions), `app/src/web.rs` (real questions to made-up servers
  on this PC, 127.172.1.x; plain http exists only there), `app/tests/newest.rs` (asleep, only
  https), `app/tests/journeys.rs` (once a day, Later, needed, locked, while playing).
