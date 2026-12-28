//! Whether two players have the same files for a battlefield. A host in here tells the same
//! fingerprint of his as one in a launcher (its `agree.rs`), and a guest in here compares it
//! before he goes in: of `Levels/<name>.PAK`, which has all objects, scripts and attacks of the
//! level, and of `Levels/level_info.dat`. The other files are pictures, sound, films and texts.

use crate::game;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub type Id = [u8; 8];
/// What a host tells while his files are still being read: guests wait for more.
pub const READING: Id = [0xfe; 8];
/// They cannot be read: nobody waits.
pub const CANNOT_SAY: Id = [0xff; 8];
/// Nothing was told, or there is no battlefield.
pub const NOT_TOLD: Id = [0; 8];

/// Size and time of the last change, of both files.
type Stamp = [(u64, u128); 2];
#[derive(Clone, Copy)]
enum Entry { Reading, Read(Stamp, Id) }
static KNOWN: Mutex<Option<HashMap<PathBuf, Entry>>> = Mutex::new(None);

fn stamp(path: &Path) -> Option<(u64, u128)> {
    let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
    Some((m.len(), m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos()))
}
/// The two files that count. The name may come from another PC, so it is only looked for among
/// those that are there and never becomes a path.
fn files(levels: &Path, map: &str) -> Option<[PathBuf; 2]> {
    let pak = std::fs::read_dir(levels).ok()?.flatten().map(|e| e.path()).find(|p| {
        let is = |part: Option<&std::ffi::OsStr>, what: &str| part.and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(what));
        is(p.extension(), "pak") && is(p.file_stem(), map)
    })?;
    Some([pak, levels.join("level_info.dat")])
}
fn short(all: Sha256) -> Id { let mut id = [0; 8]; id.copy_from_slice(&all.finalize()[..8]); id }
/// As the launcher does it: that of both files' fingerprints, one after the other.
fn read(files: &[PathBuf; 2]) -> Option<Id> {
    let mut whole = Sha256::new();
    for f in files { let mut one = Sha256::new(); one.update(std::fs::read(f).ok()?); whole.update(short(one)); }
    Some(short(whole))
}

/// This PC's fingerprint for a battlefield. Never waits: what is not known yet is read beside,
/// and `tell` is called when that is done.
pub fn of(map: &str, tell: fn()) -> Id { look(&game().dir.join("Levels"), map, tell) }
fn look(levels: &Path, map: &str, tell: fn()) -> Id {
    if map.is_empty() { return NOT_TOLD; }
    let Some(files) = files(levels, map) else { return CANNOT_SAY };
    let [Some(a), Some(b)] = [stamp(&files[0]), stamp(&files[1])] else { return CANNOT_SAY };
    let now = [a, b];
    let mut known = KNOWN.lock().unwrap();
    let known = known.get_or_insert_default();
    match known.get(&files[0]) {
        Some(Entry::Read(then, id)) if *then == now => return *id,
        Some(Entry::Reading) => return READING,
        _ => {}
    }
    known.insert(files[0].clone(), Entry::Reading);
    let name = files[0].clone();
    let work = move || {
        let id = read(&files).unwrap_or(CANNOT_SAY);
        if let Some(known) = KNOWN.lock().unwrap().as_mut() { known.insert(files[0].clone(), Entry::Read(now, id)); }
        tell();
    };
    if std::thread::Builder::new().name("level files".into()).spawn(work).is_ok() { return READING; }
    known.remove(&name);
    CANNOT_SAY
}

/// What a guest makes of the host's word: the same, others, or nobody knows yet. Whoever cannot
/// say it does not keep anybody out, as in the launcher.
pub fn same(theirs: Id, ours: Id) -> Option<bool> {
    match (theirs, ours) {
        (CANNOT_SAY | NOT_TOLD, _) | (_, CANNOT_SAY | NOT_TOLD) => Some(true),
        (READING, _) | (_, READING) => None,
        (a, b) => Some(a == b),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn settled(levels: &Path, map: &str) -> Id {
        for _ in 0..1000 { match look(levels, map, || {}) { READING => std::thread::sleep(std::time::Duration::from_millis(5)), id => return id } }
        panic!("never read");
    }
    #[test]
    fn the_same_as_the_launcher() {
        let d = std::env::temp_dir().join(format!("conquest-levels-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("Shire.PAK"), vec![5; 300_000]).unwrap();
        assert_eq!(look(&d, "Shire", || {}), CANNOT_SAY, "the list of levels is missing");
        std::fs::write(d.join("level_info.dat"), b"list").unwrap();
        let first = settled(&d, "shire");
        // Worked out as the launcher's agree.rs does it.
        let one = |b: &[u8]| Sha256::digest(b)[..8].to_vec();
        assert_eq!(first[..], one(&[one(&[5; 300_000]), one(b"list")].concat())[..]);
        for bad in ["..\\Shire", "Shire.PAK", "level_info", "*", "C:"] { assert_eq!(look(&d, bad, || {}), CANNOT_SAY, "{bad}"); }
        assert_eq!(look(&d, "", || {}), NOT_TOLD);
        // Another file in its place, of another size: time alone may be too coarse for a test.
        std::fs::write(d.join("Shire.PAK"), vec![5; 300_001]).unwrap();
        let other = settled(&d, "Shire");
        assert!(other != first);
        assert_eq!([same(first, first), same(first, other), same(READING, first), same(first, READING), same(NOT_TOLD, first), same(CANNOT_SAY, READING), same(first, CANNOT_SAY)],
            [Some(true), Some(false), None, None, Some(true), Some(true), Some(true)]);
        for f in ["Shire.PAK", "level_info.dat"] { let _ = std::fs::remove_file(d.join(f)); }
        let _ = std::fs::remove_dir(&d);
    }
}
