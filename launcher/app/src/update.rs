//! "Update": gets the newer version from the project's page, checks who made it, puts it in
//! the place of this one and starts it. Only when the player presses the button.
//!
//! `newest.txt` names the ZIP file, its size and its sum, and holds a signature over them. The
//! key for it is not on GitHub, so nobody who gets in there can hand something else to the
//! players: without a right signature nothing is downloaded.
//!
//! Then, so that no moment can leave the player without a launcher that starts:
//!   1. every new file is written beside its place as `<name>.new`,
//!   2. `user/updating.txt` names them all; each old one becomes `<name>.old` and the new one
//!      takes its place, the launcher last,
//!   3. the new launcher is started with `AFTER`. Once its window is there it deletes
//!      `updating.txt` (`arrived`). This one waits for that; if it does not come, everything
//!      goes back (`Swap::undo`).
//! If the PC goes off in between, the next start tidies up (`tidy`). Later versions have to
//! keep `AFTER`, `updating.txt` and `arrived`: older launchers wait for them.
//! `user` with the saved games and `conquest.ini` with the settings are never touched.

use crate::newest::{self, Version};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Tells the new launcher that this one still waits.
pub const AFTER: &str = "--after-update";
pub const LAUNCHER: &str = "Conquest Launcher.exe";
/// Whoever holds the other half of this key makes the updates (`launcher/sign.mjs`).
pub const KEY: &str = "b4453a6450c1dba403769facba00c2e29294ed2f8bbb92e52b6c959822b8eb2faf7e4f1d6b1decec5f42ab09ae7347b9993f2731731927d9e3ba8b7004686da8";
/// Largest download and largest content.
const MOST: usize = 150 << 20;
const MOST_INSIDE: usize = 400 << 20;
/// So long the new launcher may take until its window is there. Windows looks through a new
/// program first, and that can take a while.
const PATIENCE: Duration = Duration::from_secs(90);

/// What is to be downloaded, as `newest.txt` says it and the signature confirms.
#[derive(Clone, Debug, PartialEq)]
pub struct Package { pub version: Version, pub name: String, pub size: usize, pub sum: String }

/// What is signed: `launcher/sign.mjs` writes the same.
fn signed(version: &str, zip: &str) -> String { format!("conquest update 1\nversion {version}\nzip {zip}\n") }

/// The lines `version`, `zip` and `signature` of the file. Nothing: there is none for this
/// button, or somebody else wrote it.
pub fn package(file: &[u8], key: &str) -> Option<Package> {
    if file.len() > newest::MOST { return None; }
    let version = newest::read(file)?.version;
    let text = std::str::from_utf8(file).ok()?;
    let the = |key: &str| {
        let mut all = text.lines().filter_map(|l| l.trim().split_once(' ').filter(|(k, _)| *k == key));
        let (_, value) = all.next()?;
        all.next().is_none().then_some(value.trim())
    };
    let zip = the("zip")?;
    if !right(signed(&version.to_string(), zip).as_bytes(), &bytes(the("signature")?)?, &bytes(key)?) { return None; }
    let [name, size, sum] = zip.split(' ').collect::<Vec<_>>().try_into().ok()?;
    // It becomes a part of the address.
    let fine = name.ends_with(".zip") && name.len() <= 120 && !name.contains("..") && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._".contains(&b));
    let size = size.parse().ok().filter(|n| (1..=MOST).contains(n))?;
    (fine && sum.len() == 64).then(|| Package { version, name: name.into(), size, sum: sum.into() })
}
fn bytes(hex: &str) -> Option<Vec<u8>> {
    if !hex.is_ascii() || hex.len() % 2 != 0 { return None; }
    (0..hex.len() / 2).map(|n| u8::from_str_radix(&hex[2 * n..2 * n + 2], 16).ok()).collect()
}
fn sum(all: &[u8]) -> [u8; 32] { use sha2::Digest; sha2::Sha256::digest(all).into() }

/// ECDSA with P-256 and SHA-256, by Windows. `signature` is r and s, `key` x and y.
fn right(what: &[u8], signature: &[u8], key: &[u8]) -> bool {
    use windows_sys::Win32::Security::Cryptography::*;
    if signature.len() != 64 || key.len() != 64 { return false; }
    let mut blob = Vec::from(BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
    blob.extend(32u32.to_le_bytes());
    blob.extend(key);
    let digest = sum(what);
    unsafe {
        let (mut kind, mut public) = (std::ptr::null_mut(), std::ptr::null_mut());
        if BCryptOpenAlgorithmProvider(&mut kind, BCRYPT_ECDSA_P256_ALGORITHM, std::ptr::null(), 0) != 0 { return false; }
        let read = BCryptImportKeyPair(kind, std::ptr::null_mut(), BCRYPT_ECCPUBLIC_BLOB, &mut public, blob.as_ptr(), blob.len() as u32, 0) == 0;
        let good = read && BCryptVerifySignature(public, std::ptr::null(), digest.as_ptr(), 32, signature.as_ptr(), 64, 0) == 0;
        if read { BCryptDestroyKey(public); }
        BCryptCloseAlgorithmProvider(kind, 0);
        good
    }
}

/// The files of a ZIP file, without the one folder they lie in. Nothing if anything in it is
/// not as `launcher/pack.sh` makes it.
pub fn unpack(zip: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    let two = |at: usize| Some(u16::from_le_bytes(zip.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize);
    let four = |at: usize| Some(u32::from_le_bytes(zip.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize);
    let end = (0..=zip.len().checked_sub(22)?).rev().take(66_000).find(|&n| zip[n..].starts_with(b"PK\x05\x06"))?;
    let (count, mut at) = (two(end + 10)?, four(end + 16)?);
    let (mut all, mut left) = (Vec::<(String, Vec<u8>)>::new(), MOST_INSIDE);
    for _ in 0..count {
        if zip.get(at..at.checked_add(4)?)? != b"PK\x01\x02" { return None; }
        let (kind, packed, size, name, extra, words, from) = (two(at + 10)?, four(at + 20)?, four(at + 24)?, two(at + 28)?, two(at + 30)?, two(at + 32)?, four(at + 42)?);
        let path = std::str::from_utf8(zip.get(at + 46..at + 46 + name)?).ok()?;
        at += 46 + name + extra + words;
        if path.ends_with('/') { continue; }
        let name = path.split_once('/').map_or(path, |(_, n)| n);
        // Nothing that leads elsewhere, and nothing that belongs to the player.
        let lower = name.to_ascii_lowercase();
        let good = (1..=80).contains(&name.len()) && name.bytes().all(|b| b.is_ascii_alphanumeric() || b" -._".contains(&b)) && !name.starts_with([' ', '.']) && !name.ends_with([' ', '.']);
        if !good || ["user", "conquest.ini"].contains(&&*lower) || lower.ends_with(".old") || lower.ends_with(".new") || all.iter().any(|(n, _)| n.eq_ignore_ascii_case(name)) { return None; }
        left = left.checked_sub(size)?;
        if zip.get(from..from.checked_add(4)?)? != b"PK\x03\x04" { return None; }
        let start = from + 30 + two(from + 26)? + two(from + 28)?;
        let raw = zip.get(start..start.checked_add(packed)?)?;
        let file = match kind { 0 => raw.to_vec(), 8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, size).ok()?, _ => return None };
        if file.len() != size { return None; }
        all.push((name.into(), file));
    }
    // The launcher comes last: as long as it is the old one, `tidy` can bring the others back.
    let program = |n: &str| all.iter().any(|(name, f)| name == n && f.starts_with(b"MZ"));
    if !program(LAUNCHER) || !program(crate::game::PROGRAM) { return None; }
    all.sort_by_key(|(n, _)| n == LAUNCHER);
    Some(all)
}

/// Why it did not work. In every case the old version is there as before.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why { NoAnswer, NotSigned, Broken, NoPlace, InUse, NotStarted }
impl Why {
    pub fn text(self) -> &'static str {
        match self {
            Self::NoAnswer => "The download did not come through. Look whether you are online, and try again.",
            Self::NotSigned => "This version cannot be installed from here. You can get it from its page.",
            Self::Broken => "The download was damaged. Try again.",
            Self::NoPlace => "The launcher may not write to its folder, or the disk is full. Move the folder to one of your own, for example your documents, or get the new version from its page.",
            Self::InUse => "The game is still open, or another program holds its files. Close it and try again.",
            Self::NotStarted => "The new version did not start here, so the old one is back. A virus scanner may have stopped it.",
        }
    }
}

fn beside(home: &Path, name: &str, end: &str) -> PathBuf { home.join(format!("{name}{end}")) }
fn list(home: &Path) -> PathBuf { home.join("user").join("updating.txt") }
/// Virus scanners hold a new file for moments.
fn patiently(mut what: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let from = Instant::now();
    loop {
        match what() { Err(e) if e.kind() != std::io::ErrorKind::NotFound && from.elapsed() < Duration::from_secs(3) => std::thread::sleep(Duration::from_millis(100)), r => return r }
    }
}
fn away(file: &Path) -> std::io::Result<()> { patiently(|| match std::fs::remove_file(file) { Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()), r => r }) }

/// The new files are in their places, the old ones beside them.
pub struct Swap { home: PathBuf, names: Vec<String> }
impl Swap {
    pub fn make(home: &Path, files: &[(String, Vec<u8>)]) -> Result<Self, Why> {
        // Windows lets nobody write to a program that runs. This one is meant to.
        let game = home.join(crate::game::PROGRAM);
        if game.exists() && std::fs::OpenOptions::new().write(true).open(&game).is_err_and(|e| e.raw_os_error() == Some(32)) { return Err(Why::InUse); }
        let swap = Self { home: home.into(), names: files.iter().map(|f| f.0.clone()).collect() };
        let written = (|| {
            std::fs::create_dir_all(home.join("user"))?;
            for (name, file) in files {
                use std::io::Write;
                away(&beside(home, name, ".old"))?;
                let mut f = std::fs::File::create(beside(home, name, ".new"))?;
                f.write_all(file)?;
                f.sync_all()?;
            }
            std::fs::write(list(home), swap.names.join("\r\n"))
        })();
        if written.is_err() { swap.drop_new(); return Err(Why::NoPlace); }
        for name in &swap.names {
            let place = home.join(name);
            let moved = if place.exists() { patiently(|| std::fs::rename(&place, beside(home, name, ".old"))) } else { Ok(()) };
            if moved.and_then(|()| patiently(|| std::fs::rename(beside(home, name, ".new"), &place))).is_err() { swap.undo(); return Err(Why::InUse); }
        }
        Ok(swap)
    }
    fn drop_new(&self) {
        for name in &self.names { let _ = away(&beside(&self.home, name, ".new")); }
        let _ = away(&list(&self.home));
    }
    /// Puts every old file back. A file that was not there before goes.
    pub fn undo(&self) -> bool {
        let mut good = true;
        for name in self.names.iter().rev() {
            let (place, old, new) = (self.home.join(name), beside(&self.home, name, ".old"), beside(&self.home, name, ".new"));
            // With `.new` still there this file was not changed yet, or only half.
            if old.exists() { good &= away(&place).and_then(|()| patiently(|| std::fs::rename(&old, &place))).is_ok(); } else if !new.exists() && is_extra(name) { good &= away(&place).is_ok(); }
        }
        // Else the next start tries again.
        if good { self.drop_new(); }
        good
    }
}
/// Only of the programs it is certain that they were there: they are never deleted without an old one.
fn is_extra(name: &str) -> bool { name != LAUNCHER && name != crate::game::PROGRAM }

/// At the start of the launcher: an update that was cut off is finished or taken back.
pub fn tidy(home: &Path) {
    let Ok(names) = std::fs::read_to_string(list(home)) else { return };
    let names: Vec<String> = names.lines().filter(|n| !n.is_empty() && !n.contains(['/', '\\', ':'])).map(String::from).collect();
    // The launcher is the last one: with an old one beside it everything is new, and it runs.
    if beside(home, LAUNCHER, ".old").exists() && home.join(LAUNCHER).exists() { return arrived(home); }
    Swap { home: home.into(), names }.undo();
}
/// The window of the new launcher is there: the old one may go, and so may its files.
pub fn arrived(home: &Path) {
    let file = list(home);
    let Ok(names) = std::fs::read_to_string(&file) else { return };
    let _ = away(&file);
    let home = home.to_path_buf();
    std::thread::spawn(move || {
        // The old program can only be deleted when it has ended.
        let until = Instant::now() + Duration::from_secs(60);
        for name in names.lines().filter(|n| !n.is_empty() && !n.contains(['/', '\\', ':'])) {
            let old = beside(&home, name, ".old");
            while old.exists() && std::fs::remove_file(&old).is_err() && Instant::now() < until { std::thread::sleep(Duration::from_millis(250)); }
        }
    });
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Asking,
    /// So many of so many bytes.
    Loading(usize, usize),
    /// From here on nobody can stop it any more.
    Placing,
    Starting,
    /// The new launcher is there: this one can go.
    Done,
    Failed(Why),
}
/// An update that goes on beside the window.
#[derive(Clone)]
pub struct Job { step: Arc<Mutex<(Step, bool)>>, stopped: Arc<AtomicBool> }
impl Job {
    pub fn new() -> Self { Self { step: Arc::new(Mutex::new((Step::Asking, false))), stopped: Default::default() } }
    pub fn step(&self) -> Step { self.step.lock().unwrap().0 }
    pub fn set(&self, s: Step) { self.step.lock().unwrap().0 = s; }
    /// False: it is too late, the files are being changed.
    pub fn stop(&self) -> bool {
        let s = self.step.lock().unwrap();
        if matches!(s.0, Step::Placing | Step::Starting | Step::Done) { return false; }
        self.stopped.store(true, SeqCst);
        true
    }
    pub fn stopped(&self) -> bool { self.stopped.load(SeqCst) }
    /// The last moment at which it can be stopped.
    fn place(&self) -> bool {
        let mut s = self.step.lock().unwrap();
        if self.stopped() { return false; }
        s.0 = Step::Placing;
        true
    }
}
impl Default for Job { fn default() -> Self { Self::new() } }

/// Where it comes from, and who signs it.
#[derive(Clone)]
pub struct Source { pub file: String, pub zips: String, pub key: String }
impl Source {
    pub fn real() -> Self {
        // For `tests/update.sh`: a build that can only ask a server on this PC. It is never given
        // away: build.sh, install.sh and pack.sh refuse it.
        #[cfg(feature = "try-update")]
        if let Some((at, key)) = std::env::var("CONQUEST_TRY_UPDATE").ok().as_deref().and_then(|s| s.split_once('|')) { return Self { file: format!("{at}/newest.txt"), zips: at.into(), key: key.into() }; }
        Self { file: newest::FILE.into(), zips: newest::ZIPS.into(), key: KEY.into() }
    }
}

/// Does all of it on a thread of its own.
pub fn start(home: PathBuf, from: Source, wake: crate::Wake) -> Job {
    let job = Job::new();
    let own = job.clone();
    std::thread::spawn(move || {
        let end = run(&home, &from, &own, &wake).err().map_or(Step::Done, Step::Failed);
        own.set(end);
        wake();
    });
    job
}
fn run(home: &Path, from: &Source, job: &Job, wake: &crate::Wake) -> Result<(), Why> {
    let file = crate::web::get(&from.file, newest::MOST).ok_or(Why::NoAnswer)?;
    let p = package(&file, &from.key).filter(|p| p.version > Version::own()).ok_or(Why::NotSigned)?;
    let zip = load(&p, from, job, wake)?;
    let files = unpack(&zip).ok_or(Why::Broken)?;
    drop(zip);
    if !job.place() { return Err(Why::NoAnswer); }
    wake();
    let swap = Swap::make(home, &files)?;
    drop(files);
    job.set(Step::Starting);
    wake();
    let new = std::process::Command::new(home.join(LAUNCHER)).arg(AFTER).current_dir(home).spawn();
    if new.is_ok_and(|n| came(home, n, PATIENCE)) { return Ok(()); }
    swap.undo();
    Err(Why::NotStarted)
}
fn load(p: &Package, from: &Source, job: &Job, wake: &crate::Wake) -> Result<Vec<u8>, Why> {
    let mut shown = 0;
    let zip = crate::web::load(&format!("{}/v{}/{}", from.zips, p.version, p.name), p.size, &mut |n| {
        if n == 0 || n - shown > p.size / 200 { shown = n; job.set(Step::Loading(n, p.size)); wake(); }
        !job.stopped()
    }).ok_or(Why::NoAnswer)?;
    // The size and the sum are signed, so what fits them is what was meant.
    if zip.len() != p.size || bytes(&p.sum).as_deref() != Some(&sum(&zip)[..]) { return Err(Why::Broken); }
    Ok(zip)
}
/// Whether the new launcher says in time that it is there.
fn came(home: &Path, mut new: std::process::Child, patience: Duration) -> bool {
    let from = Instant::now();
    loop {
        if !list(home).exists() { return true; }
        // It ended, perhaps right after it was there.
        if !matches!(new.try_wait(), Ok(None)) { return !list(home).exists(); }
        if from.elapsed() > patience { let _ = new.kill(); let _ = new.wait(); return !list(home).exists(); }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::folder;

    // Made with `node sign.mjs` and a key that was thrown away.
    const TRY: &str = include_str!("../tests/update/key.txt");
    const FILE: &str = include_str!("../tests/update/newest.txt");
    const ZIP: &[u8] = include_bytes!("../tests/update/Try-9.9.9.zip");

    #[test]
    fn only_what_is_signed() {
        let key = TRY.trim();
        let p = package(FILE.as_bytes(), key).unwrap();
        assert_eq!((p.version.to_string().as_str(), p.name.as_str(), p.size), ("9.9.9", "Try-9.9.9.zip", ZIP.len()));
        assert_eq!(bytes(&p.sum).unwrap(), sum(ZIP));
        // Windows' line ends, and other words for the players.
        assert_eq!(package(FILE.replace('\n', "\r\n").as_bytes(), key), Some(p.clone()));
        assert_eq!(package(FILE.replace("words ", "words New: ").as_bytes(), key), Some(p.clone()));
        let digit = |s: &str| if s.starts_with('0') { "1" } else { "0" };
        let last = &FILE.trim_end()[FILE.trim_end().len() - 1..];
        for bad in [
            FILE.replace("version 9.9.9", "version 9.9.8"), FILE.replace("Try-9.9.9.zip", "Try-9.9.8.zip"), FILE.replace(&p.sum, &format!("{}{}", digit(&p.sum), &p.sum[1..])),
            FILE.replace(&format!(" {} ", p.size), &format!(" {} ", p.size + 1)), format!("{}{}\n", &FILE.trim_end()[..FILE.trim_end().len() - 1], digit(last)),
            FILE.lines().filter(|l| !l.starts_with("signature")).collect::<Vec<_>>().join("\n"), FILE.lines().filter(|l| !l.starts_with("zip")).collect::<Vec<_>>().join("\n"),
            format!("{FILE}zip other.zip 5 {}\n", p.sum), format!("{FILE}version 9.9.9\n"), format!("version 9.9.9\nzip {} {} {}\nsignature {}\n", p.name, p.size, p.sum, "0".repeat(128)), String::new(),
        ] { assert_eq!(package(bad.as_bytes(), key), None, "{bad}"); }
        // Somebody else's key, and the real one.
        for other in [KEY, "", "00", &"0".repeat(128), &"\u{e9}".repeat(64)] { assert_eq!(package(FILE.as_bytes(), other), None); }
        assert!(bytes(KEY).is_some_and(|k| k.len() == 64));
    }
    /// The real key is one, else no update would ever be taken.
    #[test]
    fn the_key_can_be_read() {
        use windows_sys::Win32::Security::Cryptography::*;
        let mut blob = Vec::from(BCRYPT_ECDSA_PUBLIC_P256_MAGIC.to_le_bytes());
        blob.extend(32u32.to_le_bytes());
        blob.extend(bytes(KEY).unwrap());
        unsafe {
            let (mut kind, mut public) = (std::ptr::null_mut(), std::ptr::null_mut());
            assert_eq!(BCryptOpenAlgorithmProvider(&mut kind, BCRYPT_ECDSA_P256_ALGORITHM, std::ptr::null(), 0), 0);
            assert_eq!(BCryptImportKeyPair(kind, std::ptr::null_mut(), BCRYPT_ECCPUBLIC_BLOB, &mut public, blob.as_ptr(), blob.len() as u32, 0), 0);
        }
    }
    #[test]
    fn unpacking() {
        let all = unpack(ZIP).unwrap();
        let names: Vec<&str> = all.iter().map(|f| f.0.as_str()).collect();
        assert!(names.len() == 3 && names[2] == LAUNCHER && names.contains(&"Conquest Rust.exe") && names.contains(&"READ ME FIRST.txt"), "{names:?}");
        assert!(all.iter().all(|(n, f)| f.starts_with(b"MZ") || n.ends_with(".txt")));
        // Cut off anywhere, or with any byte changed: an answer, never a crash.
        for n in 0..ZIP.len() { assert_eq!(unpack(&ZIP[..n]), None, "{n}"); }
        for n in 0..ZIP.len() { for b in [0, 0xff, ZIP[n] ^ 1] { let mut z = ZIP.to_vec(); z[n] = b; let _ = unpack(&z); } }
        // A name that leads elsewhere, and the player's own files. All of the same length.
        for name in ["../../AME FIRST.txt", "user\\ME FIRST.txt", "C:\\D ME FIRST.txt", "READ ME FIRST.old", "READ ME FIRST.new"] {
            let mut z = ZIP.to_vec();
            let (old, mut new) = (b"READ ME FIRST.txt", name.as_bytes().to_vec());
            new.truncate(old.len());
            while let Some(at) = z.windows(old.len()).position(|w| w == old) { z[at..at + old.len()].copy_from_slice(&new); }
            assert_eq!(unpack(&z), None, "{name}");
        }
    }

    fn names(home: &Path) -> Vec<String> { let mut all: Vec<String> = std::fs::read_dir(home).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect(); all.sort(); all }
    fn old(name: &str) -> PathBuf {
        let home = folder(name);
        std::fs::create_dir(home.join("user")).unwrap();
        for (n, t) in [(LAUNCHER, "old launcher"), ("Conquest Rust.exe", "old game"), ("conquest.ini", "mine"), ("user/save", "saved")] { std::fs::write(home.join(n), t).unwrap(); }
        home
    }
    fn new() -> Vec<(String, Vec<u8>)> { [("Conquest Rust.exe", "new game"), ("READ ME FIRST.txt", "new words"), (LAUNCHER, "new launcher")].map(|(n, t)| (n.into(), t.as_bytes().to_vec())).into() }
    fn text(home: &Path, name: &str) -> String { std::fs::read_to_string(home.join(name)).unwrap() }
    fn is_old(home: &Path) { assert_eq!((names(home), text(home, LAUNCHER), text(home, "Conquest Rust.exe"), text(home, "conquest.ini"), text(home, "user/save")), (vec![LAUNCHER.into(), "Conquest Rust.exe".into(), "conquest.ini".into(), "user".into()], "old launcher".into(), "old game".into(), "mine".into(), "saved".into())); assert!(!list(home).exists()); }
    fn is_new(home: &Path) {
        let from = Instant::now();
        while names(home).iter().any(|n| n.ends_with(".old")) && from.elapsed().as_secs() < 5 { std::thread::sleep(Duration::from_millis(20)); }
        assert_eq!((names(home).len(), text(home, LAUNCHER), text(home, "Conquest Rust.exe"), text(home, "READ ME FIRST.txt"), text(home, "conquest.ini"), text(home, "user/save")), (5, "new launcher".into(), "new game".into(), "new words".into(), "mine".into(), "saved".into()));
        assert!(!list(home).exists());
    }
    #[test]
    fn there_and_back() {
        let home = old("swap");
        let swap = Swap::make(&home, &new()).unwrap();
        assert!(list(&home).exists() && home.join("Conquest Launcher.exe.old").exists() && text(&home, LAUNCHER) == "new launcher");
        assert!(swap.undo());
        is_old(&home);
        Swap::make(&home, &new()).unwrap();
        arrived(&home);
        is_new(&home);
    }
    /// The PC goes off at any moment: the next start has the old version or the new one.
    #[test]
    fn cut_off_anywhere() {
        // Steps: three new files, the list, then two moves for each file that was there, one else.
        for step in 0..=9 {
            let home = old(&format!("cut-{step}"));
            let mut left = step;
            let mut go = || { let yes = left > 0; left -= yes as i32; yes };
            for (n, t) in new() { if go() { std::fs::write(beside(&home, &n, ".new"), t).unwrap(); } }
            if go() { std::fs::write(list(&home), new().iter().map(|f| f.0.clone()).collect::<Vec<_>>().join("\r\n")).unwrap(); }
            for (n, _) in new() {
                if home.join(&n).exists() && go() { std::fs::rename(home.join(&n), beside(&home, &n, ".old")).unwrap(); }
                if (beside(&home, &n, ".old").exists() || n.starts_with("READ")) && go() { std::fs::rename(beside(&home, &n, ".new"), home.join(&n)).unwrap(); }
            }
            tidy(&home);
            match step {
                // Before the list is there the files wait for the next try, and are in nobody's way.
                1..=3 => { assert_eq!(text(&home, LAUNCHER), "old launcher"); assert!(Swap::make(&home, &new()).unwrap().undo()); is_old(&home); }
                9 => is_new(&home),
                _ => is_old(&home),
            }
        }
    }
    #[test]
    fn a_file_in_use() {
        use std::os::windows::fs::OpenOptionsExt;
        let home = old("in-use");
        // As a program that runs: others may read it, nobody may write.
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(home.join("Conquest Rust.exe")).unwrap();
        assert_eq!(Swap::make(&home, &new()).err(), Some(Why::InUse));
        drop(held);
        is_old(&home);
        // The last one cannot be moved: the others go back.
        let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(home.join(LAUNCHER)).unwrap();
        assert_eq!(Swap::make(&home, &new()).err(), Some(Why::InUse));
        drop(held);
        is_old(&home);
        // Nowhere to write: a folder has the name of a new file.
        std::fs::create_dir(home.join("READ ME FIRST.txt.new")).unwrap();
        assert_eq!(Swap::make(&home, &new()).err(), Some(Why::NoPlace));
        std::fs::remove_dir(home.join("READ ME FIRST.txt.new")).unwrap();
        is_old(&home);
    }
    #[test]
    fn a_new_launcher_that_does_not_come() {
        let home = old("silent");
        std::fs::write(list(&home), "x").unwrap();
        let from = Instant::now();
        assert!(!came(&home, crate::tests::sleeper(&std::env::current_exe().unwrap()), Duration::from_millis(400)) && from.elapsed().as_secs() < 5);
        std::fs::remove_file(list(&home)).unwrap();
        let mut new = crate::tests::sleeper(&std::env::current_exe().unwrap());
        let id = new.id();
        assert!(new.try_wait().unwrap().is_none() && came(&home, new, Duration::from_secs(5)));
        crate::win::end_process(id);
    }
    #[test]
    fn stopping() {
        let j = Job::new();
        j.set(Step::Loading(1, 2));
        assert!(j.stop() && j.stopped() && !j.place());
        let j = Job::new();
        assert!(j.place() && !j.stop() && !j.stopped());
    }
}
