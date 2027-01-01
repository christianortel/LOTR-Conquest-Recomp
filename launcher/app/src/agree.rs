//! What has to be the same on every PC of a match: the build of the game's program,
//! and the files of the battlefield. Both become short fingerprints that the launchers
//! compare before any game starts.
//!
//! Only two of the game's files decide anything in a match: `Levels/<name>.PAK` (all
//! objects, scripts, tables of attacks, animations and bodies of the level) and
//! `Levels/level_info.dat` (levels and modes). The others are pictures, sound, films,
//! texts and menus. A mod's files count instead of the game's, and so does a patch for a level
//! (`.PAK.mini`) where there is one.
//!
//! A fingerprint is computed when it is needed and remembered with the size and time
//! of its file in `user/launcher-checked.txt`, which can be deleted at any time.

use conquest_overlay::Active;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// Fingerprint of a battlefield's files.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    /// Being computed; the launcher is woken when it is there.
    Working,
    Known([u8; 8]),
    /// The files cannot be read, or nobody knows this battlefield.
    Unknown,
}

/// How a file looked when it was read: size and time of the last change.
type Stamp = (u64, u128);
type Entry = (Stamp, [u8; 8], u32);

pub struct Checker {
    program: PathBuf,
    notes: PathBuf,
    folder: Mutex<PathBuf>,
    mods: Mutex<Active>,
    known: Mutex<HashMap<String, Entry>>,
    /// Files being read by a thread, and those that could not be read.
    busy: Mutex<HashSet<String>>,
    failed: Mutex<HashMap<String, Stamp>>,
    wake: crate::Wake,
}

impl Checker {
    /// `program`: the game's program; `notes`: where to remember.
    pub fn new(program: PathBuf, notes: PathBuf, wake: crate::Wake) -> Self {
        let known = std::fs::read_to_string(&notes).unwrap_or_default().lines().filter_map(line).collect();
        Self { program, notes, folder: Mutex::default(), mods: Mutex::default(), known: Mutex::new(known), busy: Mutex::default(), failed: Mutex::default(), wake }
    }
    /// Where the game's files are.
    pub fn set_folder(&self, folder: &Path) { *self.folder.lock().unwrap() = folder.into(); }

    /// The mods that are on: the game reads their files instead.
    pub fn set_mods(&self, mods: Active) { *self.mods.lock().unwrap() = mods; }

    /// The build of the game's program, all 0 if there is none. Reads it if it is new,
    /// which takes a tenth of a second.
    pub fn program(&self) -> tunnel::Build {
        let known = stamp(&self.program).and_then(|s| self.known(&self.program, s).or_else(|| self.read(&self.program, s, build)));
        known.map_or(tunnel::Build::default(), |(id, made)| tunnel::Build { id, made })
    }

    /// Never waits: what is not known yet is computed beside.
    pub fn level(self: &Arc<Self>, map: &str) -> Level {
        // The name may come from another PC. Only names in the list become paths.
        let Some(map) = crate::maps::map(map) else { return Level::Unknown };
        let files = self.mods.lock().unwrap().level(&self.folder.lock().unwrap(), map.id);
        let mut whole = Sha256::new();
        let mut working = false;
        for path in files {
            let Some(s) = stamp(&path) else { return Level::Unknown };
            if self.failed.lock().unwrap().get(&name(&path)) == Some(&s) { return Level::Unknown; }
            match self.known(&path, s) {
                Some((id, _)) => whole.update(id),
                None => { working = true; self.beside(path, s); }
            }
        }
        if working { Level::Working } else { Level::Known(whole.finalize()[..8].try_into().expect("32 bytes")) }
    }

    fn known(&self, path: &Path, s: Stamp) -> Option<([u8; 8], u32)> {
        self.known.lock().unwrap().get(&name(path)).filter(|e| e.0 == s).map(|e| (e.1, e.2))
    }
    fn beside(self: &Arc<Self>, path: PathBuf, s: Stamp) {
        if !self.busy.lock().unwrap().insert(name(&path)) { return; }
        let me = self.clone();
        std::thread::spawn(move || {
            if me.read(&path, s, |p| Some((digest(p)?, 0))).is_none() { me.failed.lock().unwrap().insert(name(&path), s); }
            me.busy.lock().unwrap().remove(&name(&path));
            (me.wake)();
        });
    }
    fn read(&self, path: &Path, s: Stamp, how: impl Fn(&Path) -> Option<([u8; 8], u32)>) -> Option<([u8; 8], u32)> {
        let (id, made) = how(path)?;
        // Changed while it was read: the next question reads it again.
        if stamp(path) != Some(s) { return Some((id, made)); }
        let mut known = self.known.lock().unwrap();
        known.insert(name(path), (s, id, made));
        let mut lines: Vec<String> = known.iter().map(|(name, ((size, time), id, made))| format!("{size} {time} {} {made} {name}\r\n", hex(id))).collect();
        lines.sort();
        let text = "; Files the launcher has read already, so that it need not read them again. It can be deleted.\r\n".to_string() + &lines.concat();
        let _ = crate::ini::write(&self.notes, &text);
        Some((id, made))
    }
}

fn name(path: &Path) -> String { path.display().to_string().to_lowercase() }
pub fn hex(id: &[u8; 8]) -> String { id.iter().map(|b| format!("{b:02x}")).collect() }
fn unhex(text: &str) -> Option<[u8; 8]> { if text.len() == 16 && text.is_ascii() { u64::from_str_radix(text, 16).ok().map(u64::to_be_bytes) } else { None } }
fn line(l: &str) -> Option<(String, Entry)> {
    let mut words = l.splitn(5, ' ');
    let mut next = || words.next();
    let s = (next()?.parse().ok()?, next()?.parse().ok()?);
    let (id, made) = (unhex(next()?)?, next()?.parse().ok()?);
    Some((next()?.trim_end().to_string(), (s, id, made)))
}
fn stamp(path: &Path) -> Option<Stamp> {
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((m.len(), m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos()))
}
fn digest(path: &Path) -> Option<[u8; 8]> {
    let mut f = std::fs::File::open(path).ok()?;
    let (mut b, mut all) = (vec![0; 1 << 20], Sha256::new());
    loop {
        match f.read(&mut b) {
            Ok(0) => return all.finalize()[..8].try_into().ok(),
            Ok(n) => all.update(&b[..n]),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

/// The game's program carries this line; it also prints it if it is started with
/// `--fingerprint`. The launcher never does that: a program from before there was this
/// line would open the game. Behind the mark: the fingerprint, the time it was made in
/// seconds since 1970, both in hex.
const MARK: &[u8] = tunnel::Build::MARK.as_bytes();
fn build(path: &Path) -> Option<([u8; 8], u32)> {
    let b = std::fs::read(path).ok()?;
    let marked = (0..b.len()).filter(|&n| b[n] == b'C' && b[n..].starts_with(MARK)).find_map(|n| {
        let line = std::str::from_utf8(b.get(n..n + MARK.len() + 26)?).ok()?;
        tunnel::Build::from_line(line).map(|b| (b.id, b.made))
    });
    marked.or_else(|| {
        // Without the line only a program with the very same bytes is the same.
        let at = |o: usize| Some(u32::from_le_bytes(b.get(o..o + 4)?.try_into().ok()?));
        let made = at(0x3c).and_then(|pe| at((pe as usize).checked_add(8)?)).unwrap_or(0);
        Some((Sha256::digest(&b)[..8].try_into().ok()?, made))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::folder;
    use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

    fn checker(d: &Path) -> (Arc<Checker>, Arc<AtomicU32>) {
        let calls = Arc::new(AtomicU32::new(0));
        let n = calls.clone();
        let c = Checker::new(d.join("game.exe"), d.join("user/launcher-checked.txt"), Arc::new(move || { n.fetch_add(1, Relaxed); }));
        c.set_folder(d);
        (Arc::new(c), calls)
    }
    fn settled(c: &Arc<Checker>, map: &str) -> Level {
        for _ in 0..500 { match c.level(map) { Level::Working => std::thread::sleep(std::time::Duration::from_millis(5)), l => return l } }
        panic!("never known");
    }

    #[test]
    fn programs() {
        let d = folder("agree-programs");
        let (c, _) = checker(&d);
        assert_eq!(c.program(), tunnel::Build::default(), "no program");
        let exe = d.join("game.exe");
        // The mark alone, as in a program that only looks for it, is no fingerprint.
        let with = |line: &str| [&[0x4du8; 5000][..], b"CONQUEST-BUILD 1 \0\0CCCONQUEST-BUILD 1 xyz", line.as_bytes(), &[7; 900]].concat();
        std::fs::write(&exe, with("CONQUEST-BUILD 1 00000000deadbeef 6b49d200;")).unwrap();
        assert_eq!(c.program(), tunnel::Build { id: [0, 0, 0, 0, 0xde, 0xad, 0xbe, 0xef], made: 0x6b49_d200 });
        // Another file in its place is noticed at once.
        std::fs::write(&exe, with("CONQUEST-BUILD 1 00000000deadbee0 6b49d201; ")).unwrap();
        assert_eq!(c.program().id[7], 0xe0);
        // Without a line, or with a broken one, its bytes count, and its header's time.
        let mut old = with("CONQUEST-BUILD 1 0000000000000000 6b49d201;");
        old[0x3c..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        old[0x88..0x8c].copy_from_slice(&1234u32.to_le_bytes());
        std::fs::write(&exe, &old).unwrap();
        let a = c.program();
        assert!(a.id != [0; 8] && a.made == 1234);
        old.push(0);
        std::fs::write(&exe, &old).unwrap();
        assert!(c.program().id != a.id);
        for cut in ["", "MZ", "CONQUEST-BUILD 1 00"] { std::fs::write(&exe, cut).unwrap(); assert!(c.program().id != [0; 8]); }
    }

    #[test]
    fn battlefields() {
        let d = folder("agree-levels");
        std::fs::create_dir_all(d.join("Levels")).unwrap();
        let pak = d.join("Levels/Shire.PAK");
        std::fs::write(&pak, vec![5; 3_000_000]).unwrap();
        let (c, calls) = checker(&d);
        assert_eq!(c.level("Shire"), Level::Unknown, "the list of levels is missing");
        std::fs::write(d.join("Levels/level_info.dat"), b"list").unwrap();
        assert_eq!(c.level("Shire"), Level::Working);
        let Level::Known(first) = settled(&c, "shire") else { panic!() };
        for _ in 0..200 { if calls.load(Relaxed) == 2 { break; } std::thread::sleep(std::time::Duration::from_millis(5)); }
        assert_eq!(calls.load(Relaxed), 2, "woken once for each file");
        assert_eq!(c.level("Moria"), Level::Unknown);
        for bad in ["", "..\\Levels\\Shire", "Shire.PAK", "level_info"] { assert_eq!(c.level(bad), Level::Unknown, "{bad:?}"); }

        // The next launcher does not read them again.
        let (again, calls) = checker(&d);
        assert_eq!((again.level("Shire"), calls.load(Relaxed)), (Level::Known(first), 0));
        // One byte, same size.
        let mut b = vec![5; 3_000_000];
        b[2_999_999] = 6;
        std::fs::write(&pak, b).unwrap();
        assert!(matches!(settled(&again, "Shire"), Level::Known(x) if x != first));
        std::fs::write(&pak, vec![5; 3_000_000]).unwrap();
        assert_eq!(settled(&again, "Shire"), Level::Known(first));
        std::fs::write(d.join("Levels/level_info.dat"), b"lisp").unwrap();
        assert!(matches!(settled(&again, "Shire"), Level::Known(x) if x != first));
        // Mods: one that changes the level, and one that only looks different.
        for f in ["mods/a/Levels/Shire.PAK", "mods/b/Flash/x.dds"] { let p = d.join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, [5; 7]).unwrap(); }
        let plain = settled(&again, "Shire");
        again.set_mods(Active::read(&d, "b"));
        assert_eq!(settled(&again, "Shire"), plain);
        again.set_mods(Active::read(&d, "a | b"));
        assert!(matches!(settled(&again, "Shire"), Level::Known(x) if Level::Known(x) != plain));
        // What it remembered may be damaged.
        std::fs::write(d.join("user/launcher-checked.txt"), "1 2\n; x\n1 2 zz 4 name\n-1 5 0011223344556677 1 n\n1 2 \u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}\u{e4} 4 x").unwrap();
        assert!(checker(&d).0.known.lock().unwrap().is_empty());
    }
}
