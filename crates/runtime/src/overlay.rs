//! The player's mods in the running game: which of their files it reads instead of its own.
//! They are looked for once, at the start. See conquest-overlay.

use crate::{game, log};
use conquest_overlay::{Active, FOLDER};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

static ACTIVE: OnceLock<Active> = OnceLock::new();
/// Begins the line of the log with the names of the mods that are on.
pub const ON: &str = "mods that are on: ";

pub fn load(home: &Path, line: &str) { let _ = ACTIVE.set(Active::read(home, line)); }
pub fn active() -> &'static Active {
    static NONE: OnceLock<Active> = OnceLock::new();
    ACTIVE.get().unwrap_or_else(|| NONE.get_or_init(Active::default))
}
/// For the log, as soon as there is one.
pub fn note() {
    let a = active();
    if !a.names.is_empty() { log(format!("{ON}{} ({} files)", a.names.join(", "), a.len())); }
    for n in &a.gone { log(format!("there is no mod {n} in the folder {FOLDER}")); }
}
/// What the game reads instead of a file, if a mod has it.
pub fn instead(path: &Path) -> Option<PathBuf> {
    let a = active();
    let name = path.to_str()?;
    // The game puts its folder before the name, mostly as Windows shortens it (THELOR~1).
    static DIRS: OnceLock<[String; 2]> = OnceLock::new();
    let dirs = DIRS.get_or_init(|| { let d = &game().dir; [d.to_string_lossy().into(), String::from_utf16_lossy(&crate::imports::short_name(d))] });
    let own = within(name, dirs);
    let Some((file, whose)) = a.find(own) else { return crate::buttons::file(own) };
    static SAID: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
    if SAID.lock().unwrap().get_or_insert_default().insert(file.into()) { log(format!("mod {whose}: {own} is read from {}", file.display())); }
    Some(file.into())
}
/// The name from the game's folder on, if it begins with that.
fn within<'a>(name: &'a str, dirs: &[String]) -> &'a str {
    let dir = dirs.iter().map(|d| d.trim_end_matches(['\\', '\0'])).find(|d| !d.is_empty() && name.get(..d.len()).is_some_and(|n| n.eq_ignore_ascii_case(d)) && name[d.len()..].starts_with(['\\', '/']));
    dir.map_or(name, |d| name[d.len()..].trim_start_matches(['\\', '/']))
}
#[test]
fn names_from_the_folder_on() {
    let dirs = ["C:\\The Game".to_string(), "C:\\THEGAM~1\0".to_string()];
    for (name, own) in [("c:\\thegam~1\\flash\\a.dds", "flash\\a.dds"), ("C:\\The Game/levels/b.pak", "levels/b.pak"), ("levels\\b.pak", "levels\\b.pak"), ("C:\\The Game 2\\levels\\b.pak", "C:\\The Game 2\\levels\\b.pak")] { assert_eq!(within(name, &dirs), own); }
}
