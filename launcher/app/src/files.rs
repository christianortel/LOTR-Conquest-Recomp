//! Finds the player's copy of the game and checks it by names and sizes, and its
//! two programs by their content. Only reads, never changes anything there.

use crate::list::FILES;
use conquest_pe::{BINK, CONQUEST, Misfit, Needs, Why};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub use conquest_pe::day;

pub const PROGRAM: &str = "Conquest.exe";
/// These two may differ between copies, as long as what the port needs of them is
/// the same. The port asks in the same way (`start.rs`) and says the same words.
const PROGRAMS: [(&str, &str); 2] = [(PROGRAM, CONQUEST), ("binkw32.dll", BINK)];
/// Files of Microsoft that the game loads and Windows does not have by itself.
const DIRECTX: [&str; 2] = ["d3dx9_38.dll", "xinput1_3.dll"];

#[derive(Debug, Clone, PartialEq)]
pub enum Fault {
    Missing,
    Size { is: u64, should: u64 },
    /// One of the two programs, which the port cannot use.
    Program(Misfit),
    /// Windows does not let this user read it.
    Locked,
}
pub type Faults = Vec<(&'static str, Fault)>;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub folder: PathBuf,
    /// Without these the port does not start.
    pub needed: Faults,
    /// Without these single battlefields cannot be played.
    pub levels: Faults,
    /// Films and sound: the game runs without them.
    pub rest: Faults,
    pub directx: Vec<&'static str>,
    /// Programs that are another copy than the known one and fit all the same, and
    /// what is different.
    pub odd: Vec<(&'static str, String)>,
}
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict { NotHere, Locked, Unusable, Broken, Incomplete, DirectX, Complete }

impl Report {
    pub fn verdict(&self) -> Verdict {
        match self.needed.iter().find(|f| f.0 == PROGRAM).map(|f| &f.1) {
            Some(Fault::Missing) => Verdict::NotHere,
            _ if self.needed.iter().any(|f| f.1 == Fault::Locked) => Verdict::Locked,
            _ if self.misfit().is_some() => Verdict::Unusable,
            _ if !self.needed.is_empty() => Verdict::Broken,
            _ if !self.directx.is_empty() => Verdict::DirectX,
            _ if !self.levels.is_empty() || !self.rest.is_empty() => Verdict::Incomplete,
            _ => Verdict::Complete,
        }
    }
    /// Why one of the two programs cannot be used.
    pub fn misfit(&self) -> Option<&Misfit> { self.needed.iter().find_map(|f| if let Fault::Program(m) = &f.1 { Some(m) } else { None }) }
    /// Whether the game starts with these files.
    pub fn playable(&self) -> bool { matches!(self.verdict(), Verdict::Complete | Verdict::Incomplete) }
    /// Whether a level can be played: its two files are whole.
    pub fn has_level(&self, level: &str) -> bool { self.faults_of(level).next().is_none() }
    /// Whether it has none at all. Files of another size may be those of another edition: with a
    /// friend that is for trying, see `App::other_files`.
    pub fn no_level(&self, level: &str) -> bool { self.faults_of(level).any(|f| !matches!(f, Fault::Size { is: 1.., .. })) }
    fn faults_of(&self, level: &str) -> impl Iterator<Item = &Fault> {
        let stem = |f: &str| f.rsplit_once('/').and_then(|p| p.1.rsplit_once('.')).map(|p| p.0.to_ascii_lowercase());
        let level = level.to_ascii_lowercase();
        self.levels.iter().filter(move |f| stem(f.0).as_ref() == Some(&level)).map(|f| &f.1)
    }
}

fn size(p: &Path) -> Option<u64> { std::fs::metadata(p).ok().filter(|m| m.is_file()).map(|m| m.len()) }
/// The build that the port was made from, for the words about others.
pub fn known_time(program: &str) -> u32 {
    let needs = PROGRAMS.iter().find(|p| p.0 == program).map(|p| needs(p.1));
    needs.map_or(0, |n| n.time)
}
fn needs(list: &str) -> Needs { Needs::read(list).expect("a test of that crate reads both") }

pub fn check(folder: &Path, system: &[PathBuf]) -> Report {
    let mut r = Report { folder: folder.into(), ..Default::default() };
    let shaders = |n: &str| n.starts_with("Shaders_PC_");
    // One of the three packs is enough: the game takes the one for the graphics
    // card, or another.
    let one_pack = FILES.iter().any(|f| shaders(f.0) && size(&folder.join(f.0)) == Some(f.1));
    for &(name, should) in FILES {
        let path = folder.join(name);
        let program = PROGRAMS.iter().find(|p| p.0 == name);
        let fault = match program {
            Some(p) => match conquest_pe::look(&path, &needs(p.1)) {
                Ok(fit) => {
                    if !fit.odd.is_empty() { r.odd.push((name, fit.odd.join(", "))); }
                    continue;
                }
                Err(m) if m.why == Why::Missing => Fault::Missing,
                Err(m) if m.why == Why::Locked => Fault::Locked,
                Err(m) => Fault::Program(m),
            },
            None => match size(&path) {
                None => Fault::Missing,
                Some(is) if is != should => Fault::Size { is, should },
                _ => continue,
            },
        };
        let low = name.to_ascii_lowercase();
        let menu = ["levels/legal.", "levels/shell.", "levels/level_info."].iter().any(|p| low.starts_with(p));
        let list = if program.is_some() || menu || low.ends_with(".gfx") || shaders(name) && !one_pack { &mut r.needed }
            else if low.starts_with("levels/") { &mut r.levels }
            else { &mut r.rest };
        list.push((name, fault));
    }
    r.directx = DIRECTX.into_iter().filter(|f| !system.iter().any(|d| d.join(f).is_file())).collect();
    r
}

/// Where the port itself looks, in its order.
pub fn port_places(home: &Path, given: &str) -> Vec<PathBuf> {
    const NAME: &str = "The Lord of the Rings Conquest";
    let given = given.trim_matches('"');
    if !given.is_empty() { return vec![home.join(given)]; }
    vec![home.to_path_buf(), home.join("game"), home.join(NAME), home.join("..").join(NAME)]
}

/// A folder without "x\..\" in it and without the mark Windows puts before long ones.
pub fn plain(p: &Path) -> PathBuf {
    let p = std::path::absolute(p).unwrap_or_else(|_| p.into());
    let mut out = PathBuf::new();
    for part in p.components() {
        if part == std::path::Component::ParentDir { out.pop(); } else { out.push(part); }
    }
    out
}

/// The folder the player meant: people also choose one above or inside it.
pub fn meant(chosen: &Path) -> PathBuf {
    let has = |d: &Path| d.join(PROGRAM).is_file();
    if has(chosen) { return chosen.into(); }
    if let Some(up) = chosen.parent().filter(|d| has(d)) { return up.into(); }
    find(&[chosen.into()], 2, &Mutex::default()).into_iter().next().unwrap_or_else(|| chosen.into())
}

/// Where to look on this PC, the likely places first.
pub fn usual_places(home: &Path) -> Vec<(PathBuf, u32)> {
    let mut all = vec![(home.join(".."), 2)];
    for v in ["ProgramFiles(x86)", "ProgramFiles"] {
        let Some(p) = std::env::var_os(v).map(PathBuf::from) else { continue };
        for sub in ["EA GAMES", "EA Games", "Electronic Arts", "Pandemic Studios"] { all.push((p.join(sub), 2)); }
        all.push((p, 2));
    }
    for d in crate::win::drives() { all.push((d, 3)); }
    if let Some(p) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        for sub in ["Downloads", "Desktop", "Documents", "Games"] { all.push((p.join(sub), 3)); }
    }
    all
}

/// Folders with the game's program below `roots`, at most `depth` deep. `now`
/// says where the search is.
pub fn find(roots: &[PathBuf], depth: u32, now: &Mutex<PathBuf>) -> Vec<PathBuf> {
    let (mut found, mut level) = (vec![], roots.to_vec());
    for step in 0..=depth {
        let mut next = vec![];
        for d in level {
            *now.lock().unwrap() = d.clone();
            if size(&d.join(PROGRAM)).is_some() { found.push(d); continue; }
            if step == depth { continue; }
            // Links are not followed, they can lead in circles; nor is Windows' own folder.
            let folders = std::fs::read_dir(&d).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir()));
            next.extend(folders.filter(|e| !["windows", "$recycle.bin", "winsxs", "node_modules"].iter().any(|n| e.file_name().eq_ignore_ascii_case(n))).map(|e| e.path()));
        }
        level = next;
    }
    found
}

/// Looks where the port does and then in `places`. The first copy that can be played wins, else
/// the first one of any kind.
pub fn search(home: &Path, given: &str, places: &[(PathBuf, u32)], system: &[PathBuf], now: &Mutex<PathBuf>) -> Option<Report> {
    let mut first = None;
    let mut seen = Vec::new();
    let mut look = |d: PathBuf| {
        let d = plain(&d);
        if seen.contains(&d) || !d.join(PROGRAM).is_file() { return None; }
        seen.push(d.clone());
        let r = check(&d, system);
        // What is missing from Microsoft is missing for every copy.
        if r.playable() || r.verdict() == Verdict::DirectX { return Some(r); }
        first.get_or_insert(r);
        None
    };
    for d in port_places(home, given).into_iter().chain(port_places(home, "")) {
        if let Some(r) = look(d) { return Some(r); }
    }
    for (place, depth) in places {
        for d in find(&[place.clone()], *depth, now) {
            if let Some(r) = look(d) { return Some(r); }
        }
    }
    first
}

/// A size as people say it.
pub fn megabytes(n: u64) -> String {
    match n { 0..10_000 => format!("{n} bytes"), 10_000..1_000_000 => format!("{} KB", n / 1000), 1_000_000..2_000_000_000 => format!("{} MB", n / 1_000_000), _ => format!("{:.1} GB", n as f64 / 1e9) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::folder;

    /// Not a test: what the launcher says about folders, for example those that it may not read.
    /// FOLDERS="C:\one;D:\two" cargo test -- --ignored --nocapture what_is_this
    #[test]
    #[ignore]
    fn what_is_this() {
        for f in std::env::var("FOLDERS").unwrap_or_default().split(';') {
            let r = check(Path::new(f), &[]);
            println!("{f}: {:?} {:?} {:?}", r.verdict(), r.odd, r.misfit().map(|m| m.to_string()));
        }
    }

    #[test]
    fn copies_that_lack_something() {
        let d = folder("files");
        let sys = [d.join("sys")];
        assert_eq!(check(&d, &sys).verdict(), Verdict::NotHere);
        // Nothing here begins like a program: virus scanners do not like made-up ones. Those that
        // are cut off or changed are tried in memory (`pe/src/tests.rs`).
        for (bytes, why) in [(&b""[..], Why::Empty), (b"hello", Why::NoProgram)] {
            std::fs::write(d.join(PROGRAM), bytes).unwrap();
            let r = check(&d, &sys);
            assert_eq!((r.verdict(), r.misfit().map(|m| m.why)), (Verdict::Unusable, Some(why)));
            assert_eq!(r.directx, DIRECTX);
            // The other program is looked for as well, and is an ordinary missing file.
            assert_eq!(r.needed[1], ("binkw32.dll", Fault::Missing));
        }
    }

    #[test]
    fn what_a_program_that_does_not_fit_means() {
        let other = |name: &str, why: Why| Fault::Program(Misfit { file: name.into(), why, facts: String::new() });
        let r = |needed: Faults| Report { needed, ..Default::default() };
        assert_eq!(r(vec![(PROGRAM, other(PROGRAM, Why::Protected))]).verdict(), Verdict::Unusable);
        assert_eq!(r(vec![("binkw32.dll", other("binkw32.dll", Why::OtherBuild { time: 5 }))]).misfit().unwrap().file, "binkw32.dll");
        assert_eq!(r(vec![("binkw32.dll", Fault::Missing)]).verdict(), Verdict::Broken);
        assert_eq!(r(vec![("binkw32.dll", Fault::Locked)]).verdict(), Verdict::Locked);
        assert_eq!(r(vec![(PROGRAM, Fault::Missing), ("binkw32.dll", Fault::Locked)]).verdict(), Verdict::NotHere);
        assert_eq!((day(known_time(PROGRAM)).as_str(), known_time("none")), ("23 January 2009", 0));
        assert!(PROGRAMS.iter().all(|p| needs(p.1).file == p.0 && FILES.iter().any(|f| f.0 == p.0)));
    }

    #[test]
    fn finds_the_folder_people_mean() {
        let d = folder("meant");
        let game = d.join("Games/Conquest");
        std::fs::create_dir_all(game.join("Levels")).unwrap();
        std::fs::write(game.join(PROGRAM), b"hello").unwrap();
        for chosen in [game.clone(), game.join("Levels"), d.join("Games"), d.clone()] { assert_eq!(meant(&chosen), game); }
        assert_eq!(meant(&d.join("Games/Conquest/Levels/none")), d.join("Games/Conquest/Levels/none"));
        assert_eq!(plain(&game.join("../Conquest/Levels/..")), game);
        assert_eq!(search(&d.join("Games/Launcher"), "", &[(d.join("Games/Launcher/.."), 2)], &[], &Mutex::default()).map(|r| r.folder), Some(game));
    }

    #[test]
    fn which_battlefields_are_whole() {
        let r = Report { levels: vec![("Levels/Helm'sDeep.BIN", Fault::Missing)], ..Default::default() };
        assert!(!r.has_level("Helm'sDeep") && r.has_level("Moria"));
        assert!(r.no_level("Helm'sDeep") && !r.no_level("Moria"));
        let sized = |is| Report { levels: vec![("Levels/Moria.PAK", Fault::Size { is, should: 9 })], ..Default::default() };
        assert!(!sized(8).has_level("moria") && !sized(8).no_level("Moria") && sized(0).no_level("Moria"));
        assert_eq!(r.verdict(), Verdict::Incomplete);
        for m in crate::maps::MAPS { assert!(FILES.iter().any(|f| f.0 == format!("Levels/{}.BIN", m.id)), "{}", m.id); }
    }
}
