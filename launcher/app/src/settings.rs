//! What the launcher remembers and what it changes for the game: its own
//! `user/launcher.ini`, the port's `conquest.ini` and the game's `pc.ini`.

use crate::ini::{self, Form};
use std::path::{Path, PathBuf};

/// The file as the port writes it (`crates/runtime/src/settings.rs`).
pub const PORT_DEFAULT: &str = include_str!("conquest.ini");

/// One of the three files, in memory as long as the launcher runs.
pub struct File {
    pub path: PathBuf,
    form: Form,
    text: String,
}
impl File {
    fn open(path: PathBuf, form: Form, default: impl FnOnce() -> String) -> Self {
        let text = ini::read(&path).unwrap_or_else(default);
        Self { path, form, text }
    }
    pub fn get(&self, key: &str) -> &str { ini::get(&self.text, key, self.form).unwrap_or("") }
    pub fn yes(&self, key: &str, default: bool) -> bool {
        match self.get(key) { "" => default, v => ["yes", "true", "on", "1"].iter().any(|y| v.eq_ignore_ascii_case(y)) }
    }
    pub fn number(&self, key: &str) -> Option<f64> { self.get(key).parse().ok() }
    /// Reads the file again first: the game or an editor may have changed it.
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        let known = self.refresh();
        self.text = ini::set(&self.text, key, value, self.form);
        // What is in a file that cannot be read would be lost.
        known && ini::write(&self.path, &self.text).is_ok()
    }
    /// False if there is a file that cannot be read now.
    pub fn refresh(&mut self) -> bool {
        match ini::load(&self.path) { Ok(Some(t)) => { self.text = t; true } Ok(None) => true, Err(_) => false }
    }
    pub fn text(&self) -> &str { &self.text }
}

pub struct Settings {
    pub own: File,
    pub port: File,
    pub game: File,
}

pub fn open(home: &Path, screen: (u32, u32, u32)) -> Settings {
    let user = home.join("user");
    Settings {
        own: File::open(user.join("launcher.ini"), Form::Equals, || "; What the launcher remembers. It can be deleted.\r\n".into()),
        port: File::open(home.join("conquest.ini"), Form::Equals, || PORT_DEFAULT.replace('\n', "\r\n")),
        game: File::open(user.join("The Lord of the Rings - Conquest/pc.ini"), Form::Space, || first_game_settings(screen)),
    }
}

/// As the port writes it at its first start (`first_settings` in `screen.rs`):
/// it does so only if there is no file yet, and a half one would be worse.
fn first_game_settings((w, h, rate): (u32, u32, u32)) -> String {
    let mut s = format!("[Display]\r\nWidth {w}\r\nHeight {h}\r\nRefresh {rate}\r\nVsync 1\r\nFullscreen 0\r\nWidescreen 1\r\n");
    for name in ["Texture", "Model", "Shadow", "Particle", "Shader", "Environment", "Lighting", "Culling", "Bloom", "CorpseCount"] { s += &format!("Perf_{name} 2\r\n"); }
    s + "Perf_CorpseLifetime 3\r\n"
}

/// Longest name of a player, as in the game.
pub const NAME: usize = 15;
/// What the game can show and use in a file name: letters, digits and a few signs.
pub fn clean_name(s: &str, most: usize) -> String {
    let good = |c: char| c.is_ascii_alphanumeric() || (c.is_alphabetic() && (c as u32) < 0x100) || " -_'".contains(c);
    let kept: String = s.chars().map(|c| if c == '\u{2019}' { '\'' } else { c }).filter(|c| good(*c)).collect();
    kept.trim_start().chars().take(most).collect()
}

/// Actions a controller button can be given to, with the button they have at
/// first (mapping "Default" in the input file of the game's Legal.PAK) and the name in
/// `conquest.ini`.
pub const PADS: [(&str, &str, &str); 11] = [
    ("Jump", "A", "Jump"),
    ("Use, mount, dismount", "RB", "Interact"),
    ("Light attack", "X", "MeleeAttack1"),
    ("Medium attack", "Y", "MeleeAttack2"),
    ("Heavy attack", "B", "MeleeAttack3"),
    ("Block, aim", "LT", "Block"),
    ("Special attacks (hold)", "LB", "MeleeModifier"),
    ("Throw, shoot", "RT", "Throw"),
    ("Camera to the front", "RS", "CenterCam"),
    ("Class and map", "Back", "KeyBack"),
    ("Pause", "Start", "UIPause"),
];
pub const BUTTONS: [&str; 16] = ["A", "B", "X", "Y", "LB", "RB", "LT", "RT", "LS", "RS", "Start", "Back", "Up", "Down", "Left", "Right"];

/// The button of every action in `PADS`.
pub fn pads(value: &str) -> [usize; 11] {
    std::array::from_fn(|n| {
        let own = value.split(',').filter_map(|p| p.split_once(':')).find(|p| p.0.trim().eq_ignore_ascii_case(PADS[n].2)).map(|p| p.1.trim());
        let index = |b: &str| BUTTONS.iter().position(|x| x.eq_ignore_ascii_case(b));
        own.and_then(index).or_else(|| index(PADS[n].1)).unwrap_or(0)
    })
}
/// Changes one of them; what the launcher does not know stays.
pub fn set_pad(value: &str, n: usize, button: usize) -> String {
    let mut parts: Vec<String> = value.split(',').map(str::trim).filter(|p| !p.is_empty() && !p.split(':').next().unwrap_or("").trim().eq_ignore_ascii_case(PADS[n].2)).map(String::from).collect();
    if BUTTONS[button] != PADS[n].1 { parts.push(format!("{}:{}", PADS[n].2, BUTTONS[button])); }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_default_as_the_port() {
        let port = include_str!("../../../crates/runtime/src/settings.rs").replace("\r\n", "\n");
        assert!(port.contains(&format!("\"\\\n{}\";", PORT_DEFAULT.replace("\r\n", "\n"))), "conquest.ini here and DEFAULT in the runtime differ");
        let screen = include_str!("../../../crates/runtime/src/screen.rs");
        for word in ["Fullscreen 0\\r\\nWidescreen 1", "\"Texture\", \"Model\", \"Shadow\", \"Particle\", \"Shader\", \"Environment\", \"Lighting\", \"Culling\", \"Bloom\", \"CorpseCount\"", "Perf_CorpseLifetime 3"] {
            assert!(screen.contains(word), "{word}");
        }
    }

    #[test]
    fn controller_buttons() {
        assert_eq!(pads("").map(|b| BUTTONS[b]), PADS.map(|p| p.1));
        let v = set_pad("Mystery:Q, jump : x", 0, BUTTONS.iter().position(|b| *b == "B").unwrap());
        assert_eq!(v, "Mystery:Q, Jump:B");
        assert_eq!(BUTTONS[pads(&v)[0]], "B");
        assert_eq!(set_pad(&v, 0, 0), "Mystery:Q");
        // Every name is one the port knows.
        let port = include_str!("../../../crates/mods/src/controls.rs");
        let list = PORT_DEFAULT;
        for p in PADS { assert!(port.contains(p.2) || list.contains(p.2), "{}", p.2); }
    }

    #[test]
    fn names() {
        assert_eq!(clean_name("  Bj\u{f6}rn\u{2019}s\n<x>\u{9f8d}: a very long name", 15), "Bj\u{f6}rn'sx a very");
        assert_eq!(clean_name("???", 15), "");
    }
}
