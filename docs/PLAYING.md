# Playing: files, changes and controls

"Conquest Launcher.exe" and "Conquest Rust.exe" belong into one folder. The
launcher finds the game's files; without it, write their folder after
`game_folder =` in `conquest.ini`, which the first start creates beside the
program. `The Lord of the Rings Conquest` next to the program's folder is found
without that.

The game needs its **complete** installation: `levels`, `audio`, `flash`,
`video` and `Shaders_PC_*.bin`. A message names files that are missing or empty
before the game starts, and a level's file that ends too early when the game gets
to that place. Saved games and settings go to `user` beside the program, never
into the game's folder, so the program needs a folder it may write to (not
Program Files). It also needs Microsoft's DirectX 9 runtime (`d3dx9_38.dll`, in
the "DirectX End-User Runtimes (June 2010)"); without it a message says so.

## What the port changes

| | Original | Here |
| --- | --- | --- |
| Window | framed, a bit smaller than the monitor | borderless in the middle of the monitor if a frame would not fit, else framed; the picture has exactly the chosen size, in real pixels on scaled desktops |
| First start | 800 x 600 | the monitor's own size and refresh rate |
| Wide screens (21:9, 32:9) | grass gets shorter or disappears, shadows are blurry, models lose detail early | grass, shadows and detail about as on 16:9; HUD in the middle or at the edges |
| Narrow screens (16:10, 4:3) | the sides of the view are cut off, the menus' film is stretched, other films have grey strips above and below | as wide as on 16:9, with more to see above and below; films undistorted, strips black; the loading screen also fills 16:10 |
| Films | keep the shape of the first resolution | fitted again after a change |
| Mouse | sampled about 64 times a second, two cameras depend on the frame rate | read for every frame, same speed at any frame rate; pointer stays in the window |
| Frame rate | at most 125, some movements depend on it | the monitor's with vertical sync, 240 without, or a limit of your own; mouse and cameras corrected, except the camera that follows a projectile and the mouse smoothing slider |
| Black picture after a cut scene | above 66 frames per second the black fade never goes away | it is gone after 1.5 seconds at any frame rate |
| Cut scenes' fade-in | cut short from about 60 frames per second on | runs to its end at any frame rate |
| Turning, sprint, falling | rounded in every frame: the faster the picture, the further the player stops short of the direction; from 330 frames per second the sprint meter stands still, from 512 nobody starts to fall | the same at any frame rate |
| Sensitivity | the main menu's slider changes only left and right | both directions, with mouse and controller |
| Picture | shadow tiles of 1024, plain texture filter, no anti-aliasing | 2048 (up to 4096), anisotropic filter up to 16x; anti-aliasing if you switch it on: `antialiasing` and `shadows` in `conquest.ini`, or the launcher's Settings, Display |
| Distant objects | fade out | at twice the distance; if a scene is too full for that, at the original's until the next level |
| "Play as hero?" | only the left and right arrow keys answer | A (yes) and D (no) too while you are dead, and at any time the key of the class and map screen (yes) |
| Controller buttons | cannot be changed | `controller =` in `conquest.ini` |
| Button pictures | none: hints name only keys and mouse buttons | while you play with a controller, hints and battle screens show its buttons, with the Xbox pictures from your own copy, or PlayStation ones drawn by the port; with keyboard and mouse as in 2009 |
| Mods | files in the game's folder have to be replaced | folders in `mods`, switched on in the launcher ([Mods](MODS.md)) |
| Graphics driver restarts | freezes or crashes | waits up to 10 seconds for it, then stops with a message |
| Starting again right after closing | "Another copy of the game is already running" for some seconds at times | starts; the message comes only while a copy's window is open |
| Matches over the network | 25 steps per second | up to the host's screen rate (144); soldiers' decisions, damage and speeds stay as they were; `match_rate = 25` gives the old rate |
| Finding each other | the makers' servers, switched off long ago | invites, games in the home network, and a list of public matches kept by a small meeting server |
| More than about 150 soldiers alive | a list overruns, the game may crash | the list is longer |
| Closing the window while a level loads | waits for the level | ends after 5 seconds at the latest |
| Sound that cannot start | ends in a crash | the game runs without sound |

Keyboard and mouse are part of the original game and are set in its own menu;
controllers work through XInput. Options of the port are explained in
`conquest.ini`; resolution, vertical sync and quality are in the game's menu.

## Controls

These are the defaults of the game's own file (`input-pc.txt` in `Levels/Legal.PAK`); other
copies of the game may have others. **The game's key menu shows the real ones** and can change the
keys of the first part of the table; `controller =` in `conquest.ini` changes the button of
an action by the name in the last column, for example `controller = Jump:X, MeleeAttack1:A`.

| What it does | Key, mouse | Controller | Name |
| --- | --- | --- | --- |
| Move | W A S D | left stick | |
| Jump; on a horse: spur it | Space | A | `Jump` |
| Use, mount, dismount | E | RB | `Interact` |
| Light attack; on a horse: strike to the left | left button | X | `MeleeAttack1` |
| Medium attack; on a horse: strike ahead | middle button; on foot also R | Y | `MeleeAttack2` |
| Heavy attack; on a horse: strike to the right | right button | B | `MeleeAttack3` |
| Ranged classes: special 1, 2, 3 | F, middle button, right button | X, Y, B | the three above |
| Block; ranged classes: aim | Ctrl | LT | `Block` |
| Special attacks: hold it and attack | Shift | LB | `MeleeModifier` |
| Throw | F | RT | `Throw` |
| Ranged classes: shoot | left button | RT | `Throw` |
| Siege weapons: fire, second shot, aim | left, middle, right button | A, RT, LT | `Jump`, `Throw`, `Block` |
| Turn the camera to the front; hold: camera further away | C | press the right stick | `CenterCam` |
| Class and map screen, where you also choose where to appear | Tab | Back | `KeyBack` |
| **Not in the game's key menu:** | | | |
| Look around | mouse | right stick | |
| Pages of the map screen: objectives, scores | left arrow, right arrow | LB, RB | |
| Pause | Esc | Start | `UIPause` |
| "Play as hero?": yes, no | left arrow, right arrow; see above | D-pad left, right | |
| Quick reactions in a fight (quick-time events) | left button, right button | | |
| Menus: choose, accept, back | arrow keys or mouse, Enter, Esc | D-pad, A, B | |
| Skip a film | Enter, Esc, left button | A, Start | |
