# Linux and Steam Deck

There is no Linux version. The Windows version runs through Proton, which comes with Steam, or through Wine.

> [!NOTE]
> **We have not seen it run on a real Linux PC or a Steam Deck yet.** With Proton's usual settings, 0.5.0 stopped
> at the start with "cannot reserve the game's address range", and older versions probably do too. Version 0.5.1
> repairs this. In Wine 10, in the same memory mode as Proton, we
> saw the game start and play in Training, in a Linux system inside Windows. Everything else in the table below
> was tested with version 0.4.2 and Wine's own usual mode.
> The steps in Steam below are the usual ones for Windows games, but we have not
> gone through them with this one. If you try it, please [tell us how it went](#tell-us-how-it-went).

## What you need

- Version 0.5.1 or newer from [Releases](https://github.com/christianortel/LOTR-Conquest-Recomp/releases).
- Your own copy of the game for Windows, already installed. [Not every copy works](../README.md#will-my-copy-work).
  If it is installed on a Windows PC, copy its whole folder over. Nothing else from that PC is needed.
- Steam. On a Steam Deck it is already there.

## Set it up

On a Steam Deck, do this in desktop mode: Steam button, Power, Switch to Desktop.

1. Make a folder in your home folder, for example `Games`. Unpack the whole ZIP there, and put the game's folder
   beside it under exactly this name:
   ```
   Games/
     The Lord of the Rings Conquest Recompilation 0.5.2/     from the ZIP
       Conquest Launcher.exe
       Conquest Rust.exe
     The Lord of the Rings Conquest/                         your game
       Conquest.exe
       Levels, Audio, Flash, Video ...
   ```
   With this name the launcher finds the game by itself.
2. In Steam choose **Games**, **Add a Non-Steam Game to My Library**, **Browse**, and pick `Conquest Launcher.exe`.
   If you do not see it, let the window show all files. Then press **Add Selected Programs**.
3. Right-click the new entry in your library: **Properties**, **Compatibility**. Tick the box that forces a
   compatibility tool and choose the newest Proton with a number. Newer versions of Steam may do this by themselves.
4. Press **Play**. The first start takes longer. Type the name that others will see, and choose "Play alone" to
   try it.

Always start the launcher, not `Conquest Rust.exe`.

**On a Steam Deck** the launcher needs a pointer: use the touch screen or the right trackpad. Steam button + X opens
the keyboard. Try the game with the "Gamepad" layout in Steam's controller settings.

**Keep both folders on the internal drive at first.** Proton may not see an SD card or a second drive.

### Without Steam

With Wine 10 or newer that can run both 32-bit and 64-bit programs, open a terminal in the program's folder:

```bash
wine "Conquest Launcher.exe"
```

## What works

| Worked in our test with Wine | Not tried yet |
| --- | --- |
| The launcher, and its button "Update" | Proton started by Steam |
| Films, menus, a battle in Training | Steam Deck, or any real Linux PC |
| Music, and the keyboard in the menus | A controller; the mouse in a battle |
| The picture with Wine's own graphics and with DXVK, which Proton uses too | How fast it runs: our test system was too slow to tell |
| Smooth edges and the sharpest shadows, with DXVK | The campaign for two |
| Online battles, also between Windows and Wine | Online play with a real Linux PC |

Players on Linux and Windows can play together. Everybody needs the same version (0.5.0, 0.5.1 and 0.5.2 also fit
together).

## If it does not work

- **The launcher does not find the game.** Compare the folder's name with the one above, or press "Choose the folder".
  Your Linux files are on drive `Z:`, for example `Z:\home\deck\Games`.
- **"cannot reserve the game's address range".** If it says `0x400000` and your version is older than 0.5.1,
  press "Update" in the launcher. Otherwise please send us the whole message.
- **It is slow.** In the launcher choose Settings, Display: smooth edges "Off", shadows "Normal". Do not host while
  it is slow: a slow PC slows the match for everybody, also as a guest.
- **No picture, or a wrong one.** Try another version of Proton. Then try this in the entry's **Properties**, **Launch
  Options**. It draws with OpenGL and is usually slower:
  ```
  PROTON_USE_WINED3D=1 %command%
  ```
- **Nobody can join you.** If your system has a firewall, let UDP port 2350 through. Or let somebody else host.
- **You removed the entry from Steam.** Your saved games are safe: they are in the folder `user` beside the launcher.

## Tell us how it went

Good or bad, every report helps. Open an [issue](https://github.com/christianortel/LOTR-Conquest-Recomp/issues) or
write on our [Discord](https://discord.gg/FnmYZBuXJg):

- your system (for example Steam Deck, or Ubuntu with its version) and graphics card
- the version of Proton or Wine
- how far you got: launcher, menus, a battle, an online match; mouse or controller; how smooth it was

If something failed, add two files. Read them first: what you put there is public.

- **The launcher's report:** Help, "Save a report". It says it is on your desktop, but with Proton that is a desktop of
  its own. Look for a file that starts with `Conquest report` in `steamapps/compatdata` in Steam's folder.
- **Proton's log:** put `PROTON_LOG=1 %command%` into **Launch Options** and start again. The file `steam-` with a
  number, ending in `.log`, is then in your home folder. It can contain your user name.
