//! The port's own settings, in `conquest.ini` beside the program. What the game
//! has a menu for (resolution, vertical sync, quality) stays in its `pc.ini`.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// Frames per second if neither the screen nor the player sets a limit. The
/// game's own was 125. Its physics divide each frame into steps, which should
/// not get shorter than a millisecond or two; see timing.md.
pub const UNSYNCED: u32 = 240;

pub struct Settings {
    pub game_folder: Option<PathBuf>,
    /// 0: the screen's with vertical sync, `UNSYNCED` without.
    pub fps_limit: u32,
    /// Steps, and so pictures, per second of a match over the network, if this copy is the host.
    /// 0: as many as the screen shows.
    pub match_rate: u32,
    /// Widest shape of the whole picture, as width over height; the rest of the screen is black.
    pub picture: f64,
    pub anisotropy: u32,
    /// 0: none, 1: in the finished picture; 3 and 4: the scene is drawn 1.5 and 2 times as large.
    pub antialiasing: u32,
    /// Width of a shadow tile: 2048, 3072 or 4096.
    pub shadows: u32,
    pub detail: f32,
    pub view: f64,
    /// Widest shape of the HUD, as width over height.
    pub hud: f32,
    pub lock_pointer: bool,
    pub background_sound: bool,
    pub sound: bool,
    pub language: String,
    /// Other controller buttons: name of the action, number of the button (0 if
    /// there is none of that name).
    pub controller: Vec<(String, u32)>,
    /// Pictures of the controller's buttons: 0 those of the one that is used, 1 Xbox, 2 PlayStation.
    pub button_pictures: u32,
    /// The mods that are on, as conquest-overlay reads them.
    pub mods: String,
}

/// In the order of the game's samples, from 1 on; 9 to 16 are the sticks.
const BUTTONS: [&str; 24] = ["up", "down", "left", "right", "y", "a", "x", "b", "", "", "", "", "", "", "", "", "lt", "lb", "ls", "rt", "rb", "rs", "start", "back"];

const DEFAULT: &str = "\
; Settings of the Conquest port. Resolution, vertical sync and quality are in the
; game's own options. Delete this file to get the defaults back.

; Folder with the game's files (levels, audio, flash, video ...).
; Empty: the folder of this program, or the one given on the command line.
game_folder =

; Highest number of frames per second, 30 to 1000. 0 leaves it to the screen with
; vertical sync, and means 240 without it: far more only heats the graphics card,
; and above 500 the game's physics become inexact.
fps_limit = 0

; Matches and the campaign for two, when you are the host: steps and pictures per
; second for all players, 36, 40, 48, 60, 72, 90, 100, 120 or 144. 0 takes what your
; screen shows. If somebody's computer or connection cannot keep up, the match goes to
; fewer by itself. 25 is the original game: always 25, and slower on a slow computer.
match_rate = 0

; On a screen wider than that: full uses all of it, 21:9 and 16:9 show a picture of this
; shape in the middle and black at its sides. For the resolution of your screen, not in
; the game's own full screen.
picture = full

; Texture sharpness at an angle: 1 (as in the original), 2, 4, 8 or 16.
anisotropy = 16

; Smooth edges, which the original does not have: off, fast (in the finished picture, for every
; graphics card), better and best (the scene is drawn 1.5 and 2 times as large and shrunk; best
; is four times the work for the graphics card).
antialiasing = off

; Sharpness of the shadows: 2048, 3072 or 4096. The original has 1024.
shadows = 2048

; How far away models keep their detail: 1 is the original on a 16:9 screen, 2 is
; twice as far. 0.5 to 4.
detail = 2

; Field of view: 1 is the original, 0.8 to 1.3 makes sense.
field_of_view = 1

; Health, map and messages on very wide screens: centre or edges.
hud = centre

; Keep the mouse pointer inside the game's window while it is active.
lock_pointer = yes

sound = yes
; Go on playing sound while another window is active.
background_sound = no

; English, French, German, Italian, Spanish ... if the game's files have it.
language = English

; Other controller buttons for single actions; the game's own menu changes only
; keys. For example: controller = Jump:X, MeleeAttack1:A
; Actions: Jump, Interact, MeleeAttack1 (light), MeleeAttack2 (medium),
; MeleeAttack3 (heavy), MeleeModifier (special), Block, Throw, CenterCam, KeyBack
; (class and map screen), UIPause.
; Buttons: A B X Y LB RB LT RT LS RS Start Back Up Down Left Right.
controller =

; Pictures of the controller's buttons: auto (those of the controller you use), xbox or
; playstation.
button_pictures = auto

; Mods that are on: names of folders in the folder mods, with | between them. If two
; bring the same file, the last one counts. The launcher has switches for them.
mods =
";

static SETTINGS: OnceLock<Settings> = OnceLock::new();

pub fn settings() -> &'static Settings {
    SETTINGS.get_or_init(|| parse(""))
}

fn parse(text: &str) -> Settings {
    let get = |key: &str| {
        text.lines().filter(|l| !l.trim_start().starts_with(';')).filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim().eq_ignore_ascii_case(key)).map(|(_, v)| v.trim()).filter(|v| !v.is_empty())
    };
    let number = |key: &str, default: f64, low: f64, high: f64| get(key).and_then(|v| v.parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(default).clamp(low, high);
    let yes = |key: &str, default: bool| get(key).map_or(default, |v| matches!(v.to_ascii_lowercase().as_str(), "yes" | "true" | "on" | "1"));
    let fps = number("fps_limit", 0.0, 0.0, 1000.0) as u32;
    Settings {
        game_folder: get("game_folder").map(|v| PathBuf::from(v.trim_matches('"'))),
        fps_limit: if fps == 0 { 0 } else { fps.max(30) },
        match_rate: match number("match_rate", 0.0, 0.0, 144.0) as u32 { 0 => 0, n => n.max(10) },
        picture: match get("picture") { Some("21:9") => 64.0 / 27.0, Some("16:9") => 16.0 / 9.0, _ => f64::INFINITY },
        anisotropy: number("anisotropy", 16.0, 1.0, 16.0) as u32,
        antialiasing: match get("antialiasing").unwrap_or("").to_ascii_lowercase().as_str() { "fast" => 1, "better" => 3, "best" => 4, _ => 0 },
        shadows: match number("shadows", 2048.0, 0.0, 9999.0) as u32 { 4096.. => 4096, 3072.. => 3072, _ => 2048 },
        detail: number("detail", 2.0, 0.5, 4.0) as f32,
        view: number("field_of_view", 1.0, 0.7, 1.5),
        hud: if get("hud").is_some_and(|v| v.eq_ignore_ascii_case("edges")) { f32::INFINITY } else { 16.0 / 9.0 },
        lock_pointer: yes("lock_pointer", true),
        background_sound: yes("background_sound", false),
        sound: yes("sound", true),
        language: get("language").unwrap_or("English").to_string(),
        controller: get("controller").unwrap_or("").split(',').filter_map(|pair| {
            let (action, button) = pair.split_once(':')?;
            let n = BUTTONS.iter().position(|b| !b.is_empty() && b.eq_ignore_ascii_case(button.trim()));
            Some((action.trim().to_string(), n.map_or(0, |n| n as u32 + 1)))
        }).collect(),
        button_pictures: match get("button_pictures").unwrap_or("").to_ascii_lowercase().as_str() { "xbox" => 1, "playstation" => 2, _ => 0 },
        mods: get("mods").unwrap_or("").to_string(),
    }
}

/// The lines about newer settings, for the end of a file that does not name them, not even
/// behind a `;`. Everything before stays byte for byte. Not for a file with two bytes per letter.
fn missing(file: &[u8]) -> Option<String> {
    let named = |l: &[u8], key: &str| {
        let l = l.trim_ascii_start();
        l.strip_prefix(b";").unwrap_or(l).trim_ascii_start().get(..key.len()).is_some_and(|w| w.eq_ignore_ascii_case(key.as_bytes()))
    };
    if file.contains(&0) { return None; }
    let end = if file.ends_with(b"\n") || file.is_empty() { "" } else { "\n" };
    let about: String = ["picture", "antialiasing", "shadows", "button_pictures", "mods"].iter().filter(|key| !file.split(|&b| b == b'\n').any(|l| named(l, key)))
        .filter_map(|key| DEFAULT.split("\n\n").find(|p| p.contains(&format!("\n{key} =")))).map(|p| format!("\n{}\n", p.trim_end())).collect();
    if about.is_empty() { return None; }
    let lines = end.to_string() + &about;
    // As the rest of the file ends its lines.
    let plain = file.contains(&b'\n') && !file.windows(2).any(|w| w == b"\r\n");
    Some(if plain { lines } else { lines.replace('\n', "\r\n") })
}

/// Reads the file, writing one with the defaults first if there is none.
pub fn load(folder: &Path) {
    let path = folder.join("conquest.ini");
    if !path.exists() { let _ = std::fs::write(&path, DEFAULT.replace('\n', "\r\n")); }
    // Older editors save it in the computer's own code page.
    let old = |mut b: Vec<u8>| {
        b.retain(|&c| c != 0);
        b.push(0);
        unsafe { crate::imports::text(b.as_ptr()) }
    };
    let read = std::fs::read(&path);
    // A file of an older version: the player who only knows this file would never learn of the line.
    if let Some(new) = read.as_ref().ok().and_then(|b| missing(b)) {
        let _ = std::fs::OpenOptions::new().append(true).open(&path).and_then(|mut f| std::io::Write::write_all(&mut f, new.as_bytes()));
    }
    let text = read.map(|b| String::from_utf8(b).unwrap_or_else(|e| old(e.into_bytes()))).unwrap_or_default();
    let _ = SETTINGS.set(parse(text.trim_start_matches('\u{feff}')));
}

#[cfg(test)]
mod tests {
    use super::{missing, parse};
    #[test]
    fn a_file_of_an_older_version() {
        // As 0.3.0 left it: all lines but these.
        let about = super::DEFAULT.split("\n\n").find(|p| p.contains("\npicture")).unwrap();
        let old = ["picture", "antialiasing", "shadows", "button_pictures", "mods"].iter().fold(super::DEFAULT.to_string(), |t, k| { let p = super::DEFAULT.split("\n\n").find(|p| p.contains(&format!("\n{k} ="))).unwrap(); t.replace(&format!("{p}\n\n"), "").replace(&format!("\n\n{p}"), "\n") }).replace("sound = yes", "sound = no").replace('\n', "\r\n");
        assert!(["picture =", "antialiasing =", "shadows =", "button_pictures =", "mods ="].iter().all(|k| !old.contains(k)));
        let new = old.clone() + &missing(old.as_bytes()).unwrap();
        assert!(new.contains(&about.replace('\n', "\r\n")) && !new.replace("\r\n", "").contains(['\r', '\n']));
        assert!(parse(&new).picture.is_infinite() && !parse(&new).sound);
        // Once only, and never where the player has a line of his own.
        for has in [&new[..], super::DEFAULT, "picture = 16:9\nantialiasing = fast\nshadows = 4096\nbutton_pictures = xbox\nmods = a", "a = 1\r\n  Picture=21:9\r\n; Antialiasing = x\r\nShadows=1\r\nBUTTON_PICTURES=auto\r\n;mods ="] { assert_eq!(missing(has.as_bytes()), None, "{has}"); }
        assert!(missing(b"; picture = 21:9\nshadows = 1\n").is_some_and(|t| t.contains("antialiasing = off") && !t.contains("picture =") && !t.contains("shadows =")));
        assert_eq!(missing(b"s\0o\0u\0n\0d\0"), None);
        // The end of the last line may be missing, and some editors write other ends.
        assert!(missing(b"fps_limit = 75").unwrap().starts_with("\r\n\r\n; On a screen"));
        assert!(missing(b"fps_limit = 75\n").unwrap().starts_with("\n; On a screen"));
    }
    #[test]
    fn defaults_come_from_the_written_file() {
        let (a, b) = (parse(super::DEFAULT), parse(""));
        assert_eq!((a.fps_limit, a.match_rate, a.picture, (a.anisotropy, a.antialiasing, a.shadows), a.detail, a.view, a.hud, a.lock_pointer, a.background_sound, a.sound, a.language, a.game_folder),
                   (b.fps_limit, b.match_rate, b.picture, (b.anisotropy, b.antialiasing, b.shadows), b.detail, b.view, b.hud, b.lock_pointer, b.background_sound, b.sound, b.language, b.game_folder));
    }
    #[test]
    fn odd_values_stay_in_range() {
        let s = parse("fps_limit = 5\nAnisotropy=99\ndetail = x\nfield_of_view = nan\nhud = Edges\n;sound = no\nlock_pointer = No\ngame_folder = \"C:\\a b\"");
        assert_eq!((s.fps_limit, s.anisotropy, s.detail, s.view), (30, 16, 2.0, 1.0));
        assert_eq!((parse("fps_limit = 0").fps_limit, parse("fps_limit = 700").fps_limit), (0, 700));
        assert_eq!((parse("match_rate = 72").match_rate, parse("match_rate = 5").match_rate, parse("match_rate = 25").match_rate, parse("match_rate = 999").match_rate), (72, 10, 25, 144));
        assert_eq!(["16:9", "21:9", "full", "4:3"].map(|p| parse(&format!("picture = {p}")).picture), [16.0 / 9.0, 64.0 / 27.0, f64::INFINITY, f64::INFINITY]);
        assert_eq!(["off", "Fast", "better", "best", "8x", ""].map(|v| parse(&format!("antialiasing = {v}")).antialiasing), [0, 1, 3, 4, 0, 0]);
        assert_eq!(["1024", "2048", "3000", "3072", "4096", "99999", "x"].map(|v| parse(&format!("shadows = {v}")).shadows), [2048, 2048, 2048, 3072, 4096, 4096, 2048]);
        assert!(s.hud.is_infinite() && s.sound && !s.lock_pointer);
        assert_eq!(s.game_folder.unwrap().to_str(), Some("C:\\a b"));
        assert_eq!(parse("controller = Jump:X, block : lt, Throw:Q, nonsense").controller, [("Jump".to_string(), 7), ("block".to_string(), 17), ("Throw".to_string(), 0)]);
        assert!(parse(super::DEFAULT).controller.is_empty());
        assert_eq!([super::DEFAULT, "button_pictures = Xbox", "button_pictures = playstation", "button_pictures = x"].map(|t| parse(t).button_pictures), [0, 1, 2, 0]);
    }
}
