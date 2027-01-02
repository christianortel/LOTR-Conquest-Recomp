# Mods

A mod is a folder with files that the game reads instead of its own. Your copy of the game is never
changed: switch the mod off, and everything is as before.

## Use a mod

1. Start the launcher and open **Settings**, **Mods**, **Open the folder**.
2. Unpack the mod and put its folder in there.
3. Press **Look again** and switch the mod on. It counts from the next start of the game.

- **If two mods change the same file,** the one you switched on last counts. The launcher tells you.
- **In a match** everybody needs the same mods if they change levels. The launcher says so beside such a
  mod, and compares the level files before a match. Pictures, sounds and films may differ.
- **If the game crashes,** switch your mods off first.
- Only use mods from people you trust. A mod has no program in it, and programs in its folder are never
  started. But the game is from 2009 and does not check its files well: a broken file can crash it, and
  a malicious one may do worse.

Without the launcher: write the names of the folders into `conquest.ini`, for example
`mods = Autumn | Quiet horns`.

## Make a mod

Make a folder in `mods`, beside `Conquest Launcher.exe`. Inside, use the same folders and names as in
the folder of the game. Capital letters do not matter.

```
mods/
  Autumn in the Shire/
    mod.ini
    Levels/Shire.BIN
    Flash/loadscreen_shire.dds
```

`mod.ini` is for the launcher, and you can leave it out:

```
name = Autumn in the Shire
author = Your name
version = 1.0
about = Golden leaves and a low sun.
```

### What can be replaced

| Folder | What is in it | In a match |
| --- | --- | --- |
| `Flash` | loading pictures (`loadscreen_<level>.dds`, 1024 x 2048, DXT1), the mouse pointer, fonts and message boxes (`.gfx`) | may differ |
| `Video` | films (`.bik`, Bink 1) | may differ |
| `Audio` | all sounds in one archive, `sound.pck` (Wwise) | may differ |
| `Levels/<level>.BIN` | pictures and models of a level | may differ |
| `Levels/<level>.PAK` | objects, scripts, attacks and animations of a level | everybody needs it |
| `Levels/level_info.dat` | the list of levels and modes | everybody needs it |

Files in other places do not count, and neither do empty ones.

### Files the game looks for, but does not have

The game of 2009 asks for more files than it came with. A mod can bring them:

- **Single banks of sounds:** `Audio/English(US)/<bank>.bnk`, for example `UI.bnk` or `Music.bnk`. You do
  not need to copy the archive of 2 GB for one sound.
- **Patches for a level:** `Levels/<level>.PAK.mini` and `Levels/<level>.BIN.mini`. The game loads them after
  the level itself. A patch of the `.PAK` counts when level files are compared. We know that the game
  loads them, but have not yet made one that changes single things.

- **Pictures of controller buttons:** `Flash/UI_button_A.dds`, and the same for `B`, `X`, `Y`, `LB`, `RB`, `LT`,
  `RT`, `LS`, `RS`, `LSD`, `RSD` (a stick pressed down) and `Start`. They appear in hints, on the screens of a
  battle and in the pause menu while you play with a controller. Without a mod you see the Xbox pictures that
  are in your own copy of the game, or with a PlayStation controller those that the port draws itself. A mod's
  pictures are shown for every controller. They are DXT5 without mipmaps, of the same size as the game's:
  32 x 32 for `A`, `B`, `X`, `Y`, `LS` and `RS`, 64 x 32 for `LB`, `RB`, `LT` and `RT`, 64 x 64 for the rest.
  We tried it with one picture, `A`.
- **The same for message boxes:** `Flash/UI_button_A.tga.dds`, `UI_button_B.tga.dds` and `UI_button_X.tga.dds`.
  The game asks for them at every start. We have not yet tried where it shows them.

### Find out what happens

`user/conquest.log` has every file the game asks for, and a line for each one that came from a mod:

```
mod Autumn in the Shire: flash\loadscreen_shire.dds is read from ...
```

### What we do not have yet

- A tool that unpacks and packs `.PAK` and `.BIN` files.
- New levels. The game can load more than its own, but we have not tried it.

Please do not put files of the game itself on the internet as a mod. Share what you made.
