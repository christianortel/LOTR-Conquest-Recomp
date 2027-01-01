//! The player's mods: folders in `mods`, beside the programs, with files that are read instead
//! of the game's own. The game's folder itself is never changed.
//!
//! - `mods/Autumn in the Shire/mod.ini`: its name and who made it; may be left out
//! - `mods/Autumn in the Shire/Levels/Shire.BIN`: read instead of `Levels/Shire.BIN`
//!
//! The game reads the files through this crate and the launcher shows and compares them with it,
//! so both always mean the same file. Which mods are on is `mods =` in conquest.ini, with | between
//! the folders' names, a sign no folder can have. If two bring the same file, the last one counts.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

pub const FOLDER: &str = "mods";
pub const ABOUT: &str = "mod.ini";
/// The folders of the game whose files can be replaced. Programs are in none of them.
const PARTS: [&str; 4] = ["levels", "flash", "audio", "video"];
/// A folder somebody put here by mistake, such as a whole drive, must not stop the game.
const MOST_FILES: usize = 20_000;
const DEEPEST: usize = 8;

/// A file's name as it is compared: from the game's folder on, small letters, only `\`.
fn key(name: &str) -> String { name.replace('/', "\\").to_lowercase() }
/// Whether the game can read a file of this name from a mod.
fn counts(key: &str) -> bool {
    match key.split_once('\\') {
        Some((part, rest)) => PARTS.contains(&part) && !rest.is_empty() && !rest.ends_with("\\desktop.ini") && !["desktop.ini", "thumbs.db"].contains(&rest),
        None => key.starts_with("shaders_pc_") && key.ends_with(".bin"),
    }
}
/// Whether everybody in a match needs the same one: what decides in a level, and the list of levels.
fn decides(key: &str) -> bool { key == "levels\\level_info.dat" || (key.starts_with("levels\\") && (key.ends_with(".pak") || key.ends_with(".pak.mini"))) }

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mod {
    /// Name of its folder, which is also what conquest.ini has.
    pub folder: String,
    pub name: String,
    pub author: String,
    pub version: String,
    pub about: String,
    /// The files that count, by the name in the game's folder.
    files: BTreeMap<String, PathBuf>,
    /// How many others there are, apart from texts and pictures about the mod.
    pub useless: usize,
}
impl Mod {
    pub fn is_empty(&self) -> bool { self.files.is_empty() }
    pub fn len(&self) -> usize { self.files.len() }
    /// Whether it changes more than what this player sees and hears.
    pub fn decides(&self) -> bool { self.files.keys().any(|k| decides(k)) }
    /// How many of its files are levels, menus and pictures, sounds, films.
    pub fn parts(&self) -> [usize; 4] { PARTS.map(|p| self.files.keys().filter(|k| k.split('\\').next() == Some(p) || (p == "flash" && !k.contains('\\'))).count()) }
    /// Files that both have.
    pub fn shared(&self, other: &Mod) -> usize { self.files.keys().filter(|k| other.files.contains_key(*k)).count() }

    fn read(path: &Path) -> Option<Mod> {
        let folder = path.file_name()?.to_str()?.to_string();
        if folder.starts_with('.') || folder.contains('|') { return None; }
        let mut m = Mod { name: folder.clone(), folder, ..Mod::default() };
        let base = inner(path);
        let mut left = MOST_FILES;
        collect(&base, "", DEEPEST, &mut left, &mut m);
        if let Ok(text) = std::fs::read(base.join(ABOUT)).or_else(|_| std::fs::read(path.join(ABOUT))) {
            let text = String::from_utf8_lossy(&text[..text.len().min(10_000)]).into_owned();
            let get = |name: &str, most: usize| {
                let value = text.trim_start_matches('\u{feff}').lines().filter_map(|l| l.split_once('=')).find(|(k, _)| k.trim().eq_ignore_ascii_case(name)).map_or("", |(_, v)| v.trim());
                value.chars().filter(|c| !c.is_control() && *c != '*').take(most).collect::<String>().trim().to_string()
            };
            (m.author, m.version, m.about) = (get("author", 40), get("version", 12), get("about", 200));
            let name = get("name", 48);
            if !name.is_empty() { m.name = name; }
        }
        Some(m)
    }
}
/// Unpacked ZIPs often have one more folder in them than they should.
fn inner(path: &Path) -> PathBuf {
    let mut at = path.to_path_buf();
    for _ in 0..3 {
        let all: Vec<_> = std::fs::read_dir(&at).into_iter().flatten().flatten().collect();
        let name = |e: &std::fs::DirEntry| e.file_name().to_string_lossy().into_owned();
        if all.iter().any(|e| PARTS.contains(&name(e).to_lowercase().as_str()) || counts(&key(&name(e)))) { return at; }
        let folders: Vec<_> = all.iter().filter(|e| e.path().is_dir() && !name(e).starts_with(['.', '_'])).collect();
        let [only] = folders[..] else { return path.into() };
        at = only.path();
    }
    path.into()
}
fn collect(at: &Path, before: &str, deep: usize, left: &mut usize, m: &mut Mod) {
    for e in std::fs::read_dir(at).into_iter().flatten().flatten() {
        if *left == 0 { return; }
        *left -= 1;
        let Ok(name) = e.file_name().into_string() else { m.useless += 1; continue };
        let (path, k) = (e.path(), key(&format!("{before}{name}")));
        let Ok(about) = std::fs::metadata(&path) else { continue };
        if about.is_dir() { if deep > 0 { collect(&path, &format!("{k}\\"), deep - 1, left, m); } }
        // An empty file is a download that failed: the game's own is better.
        else if counts(&k) && about.len() > 0 { m.files.insert(k, path); }
        else if !(before.is_empty() && [".txt", ".md", ".ini", ".png", ".jpg", ".url"].iter().any(|end| k.ends_with(end))) { m.useless += 1; }
    }
}

/// All mods there are, by name.
pub fn all(home: &Path) -> Vec<Mod> {
    let mut all: Vec<Mod> = std::fs::read_dir(home.join(FOLDER)).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).filter_map(|e| Mod::read(&e.path())).collect();
    all.sort_by_key(|m| (m.name.to_lowercase(), m.folder.to_lowercase()));
    all
}
/// The folders' names in the line of conquest.ini.
pub fn chosen(line: &str) -> Vec<String> { line.split('|').map(str::trim).filter(|n| !n.is_empty()).map(String::from).collect() }
/// The line with one of them switched on, as the last, or off.
pub fn with(line: &str, folder: &str, on: bool) -> String {
    let mut list = chosen(line);
    list.retain(|n| n.to_lowercase() != folder.to_lowercase());
    if on { list.push(folder.into()); }
    list.join(" | ")
}

/// The files of all mods that are on.
#[derive(Clone, Debug, Default)]
pub struct Active {
    files: HashMap<String, (PathBuf, usize)>,
    /// Names of the mods, in the order they count.
    pub names: Vec<String>,
    /// Folders that conquest.ini names and that are not there.
    pub gone: Vec<String>,
}
impl Active {
    pub fn read(home: &Path, line: &str) -> Active {
        let mut a = Active::default();
        for folder in chosen(line) {
            // Only the name of a folder in there, never a way out of it.
            let plain = !folder.contains(['/', '\\', ':']) && !folder.starts_with('.');
            let path = home.join(FOLDER).join(&folder);
            match plain.then(|| Mod::read(&path)).flatten().filter(|_| path.is_dir()) {
                Some(m) => {
                    a.files.extend(m.files.into_iter().map(|(k, p)| (k, (p, a.names.len()))));
                    a.names.push(m.name);
                }
                None => a.gone.push(folder),
            }
        }
        a
    }
    pub fn is_empty(&self) -> bool { self.files.is_empty() }
    pub fn len(&self) -> usize { self.files.len() }
    /// The file to read instead of `name`, which counts from the game's folder, and whose it is.
    pub fn find(&self, name: &str) -> Option<(&Path, &str)> {
        if self.files.is_empty() { return None; }
        let k = key(name);
        self.files.get(k.trim_start_matches(".\\")).map(|(p, n)| (p.as_path(), self.names[*n].as_str()))
    }
    /// As `find`, or the game's own file.
    pub fn path(&self, game: &Path, name: &str) -> PathBuf { self.find(name).map_or_else(|| game.join(name), |f| f.0.into()) }
    /// The files that have to be the same on every PC for a battlefield. `level`: as its file is
    /// called, without the ending. The third one is a patch, which hardly any copy has: one that
    /// has none gets the same fingerprint as ever.
    pub fn level(&self, game: &Path, level: &str) -> Vec<PathBuf> {
        let mut files = vec![self.path(game, &format!("Levels\\{level}.PAK")), self.path(game, "Levels\\level_info.dat")];
        files.extend(Some(self.path(game, &format!("Levels\\{level}.PAK.mini"))).filter(|p| p.is_file()));
        files
    }
    /// The mods' level files.
    pub fn levels(&self) -> impl Iterator<Item = (&str, &Path)> { self.files.iter().filter(|(k, _)| k.starts_with("levels\\") && (k.ends_with(".pak") || k.ends_with(".bin"))).map(|(k, f)| (k.as_str(), f.0.as_path())) }
    /// Whether any of them changes more than what this player sees and hears.
    pub fn decides(&self) -> bool { self.files.keys().any(|k| decides(k)) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn home(name: &str, files: &[&str]) -> PathBuf {
        let d = std::env::temp_dir().join(format!("conquest-overlay-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        for f in files {
            let (f, text) = f.split_once('=').unwrap_or((f, "x"));
            let p = d.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text.replace(';', "\n").replace(':', "=")).unwrap();
        }
        d
    }

    #[test]
    fn what_a_mod_brings() {
        let d = home("brings", &[
            "mods/b/mod.ini=\u{feff}Name: Autumn **Shire**;AUTHOR:Anna;version : 1.2;about:Leaves.", "mods/b/LEVELS/Shire.BIN", "mods/b/flash/sub/A.dds", "mods/b/readme.txt", "mods/b/Conquest.exe", "mods/b/Flash/empty.dds=",
            "mods/A/Levels/moria.pak", "mods/A/Shaders_PC_nvidia.bin", "mods/A/Levels/desktop.ini",
            "mods/zip/Cool Mod/Cool Mod 2/Audio/x.bnk", "mods/zip/Cool Mod/Cool Mod 2/mod.ini=name:Cool", "mods/.hidden/Levels/a.pak", "mods/loose.txt", "mods/none/other/x.bin",
        ]);
        let all = all(&d);
        let seen: Vec<_> = all.iter().map(|m| (m.folder.as_str(), m.name.as_str(), m.len(), m.useless, m.decides(), m.parts())).collect();
        assert_eq!(seen, [("A", "A", 2, 1, true, [1, 1, 0, 0]), ("b", "Autumn Shire", 2, 2, false, [1, 1, 0, 0]), ("zip", "Cool", 1, 0, false, [0, 0, 1, 0]), ("none", "none", 0, 1, false, [0; 4])]);
        assert_eq!((all[1].author.as_str(), all[1].version.as_str(), all[1].about.as_str()), ("Anna", "1.2", "Leaves."));
        assert!(super::all(&d.join("nowhere")).is_empty());
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn the_last_one_counts() {
        let d = home("last", &["mods/one/Levels/Shire.PAK", "mods/one/Flash/a.dds", "mods/two/levels/shire.pak", "game/Levels/Shire.PAK", "game/Levels/level_info.dat", "outside/Levels/Shire.PAK"]);
        let game = d.join("game");
        let a = Active::read(&d, "one | Two|gone|..\\outside|../outside|.|C:x");
        assert_eq!((a.names.len(), a.gone.len(), a.len(), a.decides()), (2, 5, 2, true));
        assert_eq!(a.find("LEVELS/shire.pak").unwrap().1, a.names[1]);
        assert_eq!(a.find(".\\flash\\A.dds").unwrap().1, "one");
        for no in ["flash\\b.dds", "..\\flash\\a.dds", "", "shire.pak"] { assert!(a.find(no).is_none(), "{no}"); }
        let level = a.level(&game, "Shire");
        assert!(level.len() == 2 && level[0].starts_with(d.join("mods")) && level[1] == game.join("Levels\\level_info.dat"));
        // Without mods it is the game's own, and a patch beside it counts.
        let none = Active::read(&d, "");
        assert!(none.is_empty() && !none.decides() && none.level(&game, "Shire") == [game.join("Levels\\Shire.PAK"), game.join("Levels\\level_info.dat")]);
        std::fs::write(game.join("Levels/Shire.PAK.mini"), "x").unwrap();
        assert_eq!(none.level(&game, "Shire").len(), 3);
        let _ = std::fs::remove_dir_all(d);
    }

    #[test]
    fn switching() {
        assert_eq!(with("", "a b", true), "a b");
        assert_eq!(with("a | B |c", "b", true), "a | c | b");
        assert_eq!(with("a | B |c", "b", false), "a | c");
        assert_eq!(with(" | ", "x", false), "");
    }
}
