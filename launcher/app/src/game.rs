//! Starts the game and follows what it does.
//!
//! The launcher tells it by environment variables what to do. The game writes a
//! short line into a file whenever something changes, and its end is known from
//! its exit code. If the launcher ends first, the game simply goes on.

use crate::maps;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};

pub const PROGRAM: &str = "Conquest Rust.exe";

/// What is played, as the host chose it.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Battle {
    pub name: String,
    /// Name of the level's files, `Map::id`.
    pub map: String,
    /// `Mode::id`.
    pub mode: String,
    /// Places in the game, the host's included.
    pub most: u32,
    /// Only for the host's own game: `rules::words`.
    pub rules: String,
}
impl Battle {
    pub fn place(&self) -> String { maps::name_of(&self.map) }
    /// Both campaigns are for two players; only the game itself hosts them.
    pub fn is_campaign(&self) -> bool { self.mode == "Campaign" }
    pub fn kind(&self) -> String { maps::Mode::from_id(&self.mode).map_or(self.mode.clone(), |m| m.name().into()) }
    /// Both in one line. Who hosts in the game itself may still be choosing.
    pub fn line(&self) -> String {
        if self.map.is_empty() { return "The host is choosing the battle".into(); }
        [self.place(), self.kind()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(", ")
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Start {
    Alone,
    Host(Battle),
    /// The address under which this PC's game reaches the host.
    Join(String),
}

/// What the game said last.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// It has not said anything yet.
    Starting,
    Menu,
    /// It is getting ready to host.
    Hosting,
    Joining,
    Loading(String),
    Playing(u32, u32),
    Left(String),
    Error(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum End {
    /// Closed by the player.
    Closed,
    /// The game went out by itself and said why.
    Over(String),
    /// It never came as far as its window; it has shown a message itself.
    NotStarted,
    Crashed(Cause),
}
/// What the log says about a crash, as far as it helps the player.
#[derive(Clone, Debug, PartialEq)]
pub enum Cause { Unknown, Graphics, Files(String) }

pub trait Games {
    fn start(&mut self, how: &Start, name: &str, net: &str) -> Result<(), String>;
    /// `Some` while it runs.
    fn said(&mut self) -> Option<Said>;
    /// Whether it still runs from before this launcher was opened. Asked once.
    fn runs_already(&mut self) -> bool { false }
    /// Once after it has ended.
    fn ended(&mut self) -> Option<End>;
    fn show(&mut self) -> bool;
    fn close(&mut self);
}

/// Everything but letters, digits and a few signs as %XX, so that one line can
/// hold names with spaces.
pub fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._'".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
pub fn decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let code = (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    // Names come from other PCs: nothing in them may end a line.
    String::from_utf8_lossy(&out).chars().filter(|c| !c.is_control()).collect()
}

/// A name in the letters the game's font has: "Bj\u{f6}rn" as "Bjorn", not as "Bjrn".
pub fn plain_letters(name: &str) -> String {
    name.chars().map(|c| match c {
        '\u{2019}' => "'".into(), '\u{aa}' => "a".into(), '\u{b5}' => "u".into(), '\u{ba}' => "o".into(),
        '\u{c0}'..='\u{c5}' => "A".into(), '\u{c6}' => "Ae".into(), '\u{c7}' => "C".into(), '\u{c8}'..='\u{cb}' => "E".into(), '\u{cc}'..='\u{cf}' => "I".into(),
        '\u{d0}' => "D".into(), '\u{d1}' => "N".into(), '\u{d2}'..='\u{d6}' | '\u{d8}' => "O".into(), '\u{d9}'..='\u{dc}' => "U".into(), '\u{dd}' => "Y".into(), '\u{de}' => "Th".into(),
        '\u{df}' => "ss".into(), '\u{e6}' => "ae".into(), '\u{f0}' => "d".into(), '\u{fe}' => "th".into(), '\u{ff}' => "y".into(),
        // The small ones lie 0x20 after the big ones.
        '\u{e0}'..='\u{fd}' if c != '\u{f7}' => plain_letters(&char::from(c as u8 - 0x20).to_string()).to_ascii_lowercase(),
        c => c.to_string(),
    }).collect()
}

/// The variables the game gets; `None` takes one away that the launcher has itself.
pub fn variables(how: &Start, name: &str, net: &str, state: &Path) -> Vec<(&'static str, Option<String>)> {
    let start = match how {
        Start::Alone => None,
        Start::Host(b) => Some(format!("host map={} mode={} players={} name={} {}", encode(&b.map), b.mode, b.most, encode(&plain_letters(&b.name)), b.rules).trim_end().into()),
        Start::Join(address) => Some(format!("join {address}")),
    };
    let online = start.is_some();
    vec![
        ("CONQUEST_NET", online.then(|| net.to_string())),
        ("CONQUEST_START", start),
        ("CONQUEST_NAME", online.then(|| encode(&plain_letters(name)))),
        ("CONQUEST_STATE", Some(state.display().to_string())),
    ]
}

/// The last line that is complete. A program may be writing the next one.
/// While the game goes out it still names what it leaves behind, so the reason
/// for its end counts more than what follows, unless it is in the menu again.
pub fn read_state(text: &str) -> Option<Said> {
    let whole = text.rfind('\n').map_or(text, |end| &text[..end]);
    let mut last = None;
    for said in whole.lines().filter_map(line) {
        if !matches!(last, Some(Said::Left(_) | Said::Error(_))) || said == Said::Menu { last = Some(said); }
    }
    last
}
fn line(l: &str) -> Option<Said> {
    let (word, rest) = l.trim().split_once(' ').unwrap_or((l.trim(), ""));
    let rest = rest.trim();
    Some(match word {
        "menu" => Said::Menu,
        "hosting" => Said::Hosting,
        "joining" => Said::Joining,
        "loading" => Said::Loading(decode(rest)),
        "playing" => { let (n, most) = rest.split_once('/')?; Said::Playing(n.trim().parse().ok()?, most.trim().parse().ok()?) }
        "left" => Said::Left(decode(rest)),
        "error" => Said::Error(decode(rest)),
        _ => return None,
    })
}

/// The game reports a crash with this code itself; Windows uses the high ones.
const STOPPED: u32 = 70;
/// What the game says when the player pressed "Exit" in it.
const BY_PLAYER: &str = "You left the game.";
pub fn judge(code: u32, said: &Said, log: &str) -> End {
    // A game that ran may end with a 1 as well.
    if code == 1 && *said == Said::Starting { return End::NotStarted; }
    if code != STOPPED && code < 0xc000_0000 {
        return match said { Said::Left(why) | Said::Error(why) if why != BY_PLAYER && !why.is_empty() => End::Over(why.clone()), _ => End::Closed };
    }
    // The same marks as in the game's own message (start.rs there).
    let after = |mark: &str| log.lines().rev().find_map(|l| l.split_once(mark)).map(|p| p.1.to_string());
    let why = after("FATAL: ").unwrap_or_default();
    End::Crashed(if why.contains("Direct3D cannot show") { Cause::Graphics }
        else if let Some(f) = after("  files that end too early: ").or_else(|| after("  could not be read: ").map(|f| f.split(" (error ").next().unwrap_or_default().to_string())) { Cause::Files(f.split(", ").take(3).collect::<Vec<_>>().join(", ")) }
        else { Cause::Unknown })
}

/// Why Windows did not start the program, in words that help.
pub fn not_started(e: &std::io::Error) -> String {
    match e.raw_os_error().unwrap_or(0) {
        2 | 3 => format!("\u{201c}{PROGRAM}\u{201d} is not in the launcher\u{2019}s folder. If you opened the launcher inside a ZIP file, unpack the whole file first. If the program was there before, your virus scanner may have removed it."),
        // Not allowed, by the rights of the folder, a virus scanner, a rule or Smart App Control.
        5 | 225 | 226 | 1260 | 4551 => format!("Windows or your virus scanner does not allow \u{201c}{PROGRAM}\u{201d}. Look there for a message about it."),
        11 | 193 | 216 => format!("\u{201c}{PROGRAM}\u{201d} is damaged. Get Conquest Rust again."),
        740 => format!("\u{201c}{PROGRAM}\u{201d} is set to run as administrator. Right-click it, choose Properties, then Compatibility, and switch that off."),
        n => format!("Windows could not start \u{201c}{PROGRAM}\u{201d} (error {n})."),
    }
}

/// The real game beside the launcher.
pub struct Real {
    home: PathBuf,
    program: String,
    wake: crate::Wake,
    running: Option<Running>,
    end: Option<End>,
    /// Waits for a game that was told to close.
    closing: Option<std::thread::JoinHandle<()>>,
}
struct Running {
    pid: u32,
    state: PathBuf,
    code: Arc<Mutex<Option<u32>>>,
    /// Text in the file when it was read last.
    said: Said,
}
impl Real {
    /// `program` is `PROGRAM`, except in tests.
    pub fn new(home: PathBuf, program: &str, wake: crate::Wake) -> Self { Self { home, program: program.into(), wake, running: None, end: None, closing: None } }
    fn state(&self) -> PathBuf { self.home.join("user/launcher-state.txt") }
    /// Which process the game is, for a launcher that is opened while it runs.
    fn note(&self) -> PathBuf { self.home.join("user/launcher-game.txt") }
    /// It inherits all other variables of the launcher: `CONQUEST_ONLINE` and
    /// `CONQUEST_QUIET` lock the game as well (`lock.rs`).
    fn command(&self, how: &Start, name: &str, net: &str, state: &Path) -> Command {
        let mut c = Command::new(self.home.join(&self.program));
        c.current_dir(&self.home);
        for (key, value) in variables(how, name, net, state) {
            match value { Some(v) => c.env(key, v), None => c.env_remove(key) };
        }
        c
    }
    fn follow(&mut self, pid: u32, mut ended: impl FnMut() -> Option<u32> + Send + 'static) {
        let (code, file) = (Arc::new(Mutex::new(None)), self.state());
        self.running = Some(Running { pid, state: file.clone(), code: code.clone(), said: Said::Starting });
        self.end = None;
        let wake = self.wake.clone();
        std::thread::spawn(move || {
            let mut seen = None;
            loop {
                if let Some(n) = ended() { *code.lock().unwrap() = Some(n); wake(); return; }
                // Asking for the file's time costs less than a network answer.
                let now = std::fs::metadata(&file).ok().map(|m| (m.len(), m.modified().ok()));
                if now != seen { seen = now; wake(); }
                std::thread::sleep(std::time::Duration::from_millis(200));
            }
        });
    }
}
impl Games for Real {
    fn start(&mut self, how: &Start, name: &str, net: &str) -> Result<(), String> {
        if self.running.is_some() { return Err("The game is running already.".into()); }
        let user = self.home.join("user");
        let _ = std::fs::create_dir_all(&user);
        let state = self.state();
        let _ = std::fs::remove_file(&state);
        let mut child = self.command(how, name, net, &state).spawn().map_err(|e| not_started(&e))?;
        let pid = child.id();
        crate::win::may_come_to_front(pid);
        if let Some(p) = crate::win::Process::open(pid, &self.home.join(&self.program)) { let _ = std::fs::write(self.note(), format!("{pid} {}", p.born())); }
        self.follow(pid, move || match child.try_wait() {
            Ok(Some(status)) => Some(status.code().unwrap_or(0) as u32),
            Err(_) => Some(0),
            Ok(None) => None,
        });
        Ok(())
    }
    fn runs_already(&mut self) -> bool {
        let Ok(text) = std::fs::read_to_string(self.note()) else { return false };
        let found = text.trim().split_once(' ').and_then(|(pid, born)| {
            let (pid, born) = (pid.parse().ok()?, born.parse::<u64>().ok()?);
            Some((pid, crate::win::Process::open(pid, &self.home.join(&self.program)).filter(|p| p.born() == born && p.ended().is_none())?))
        });
        let Some((pid, p)) = found else { let _ = std::fs::remove_file(self.note()); return false };
        self.follow(pid, move || p.ended());
        true
    }
    fn said(&mut self) -> Option<Said> {
        let r = self.running.as_mut()?;
        if let Some(said) = std::fs::read(&r.state).ok().and_then(|b| read_state(&String::from_utf8_lossy(&b))) { r.said = said; }
        let code = *r.code.lock().unwrap();
        if let Some(code) = code {
            let log = std::fs::read(self.home.join("user/conquest.log")).unwrap_or_default();
            self.end = Some(judge(code, &r.said, &String::from_utf8_lossy(&log)));
            let _ = std::fs::remove_file(&r.state);
            self.running = None;
            let _ = std::fs::remove_file(self.note());
            return None;
        }
        Some(r.said.clone())
    }
    fn ended(&mut self) -> Option<End> { self.end.take() }
    fn show(&mut self) -> bool { self.running.as_ref().is_some_and(|r| crate::win::show_window_of(r.pid)) }
    fn close(&mut self) {
        let Some(r) = &self.running else { return };
        // Without a window yet, or if it does not answer, there is only the hard way.
        if !crate::win::close_window_of(r.pid) { crate::win::end_process(r.pid); return; }
        self.closing = Some(end_after(std::time::Duration::from_secs(10), r.pid, r.code.clone()));
    }
}
/// The launcher may close right after the game was told to: a game that hangs must not
/// stay behind without a window.
impl Drop for Real {
    fn drop(&mut self) { if let Some(t) = self.closing.take() { let _ = t.join(); } }
}
/// Ends the game the hard way if it has not ended by itself in this time.
fn end_after(time: std::time::Duration, pid: u32, code: Arc<Mutex<Option<u32>>>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let end = std::time::Instant::now() + time;
        while std::time::Instant::now() < end {
            if code.lock().unwrap().is_some() { return; }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        if code.lock().unwrap().is_none() { crate::win::end_process(pid); }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_survive_the_way_to_the_game() {
        for s in ["Anna\u{2019}s game", "100 % fun", "a=b c\\d\"", "Bj\u{f6}rn", ""] {
            assert!(encode(s).bytes().all(|b| b.is_ascii_graphic()), "{}", encode(s));
            assert_eq!(decode(&encode(s)), s);
        }
        assert_eq!(decode("100%"), "100%");
        assert_eq!(decode("%zz%4"), "%zz%4");
        assert_eq!(decode("a%0Ab"), "ab");
    }

    #[test]
    fn only_network_games_switch_the_network_on() {
        let get = |how: &Start| variables(how, "Anna B", "127.0.0.1", Path::new("s.txt"));
        assert_eq!(get(&Start::Alone).iter().filter(|v| v.1.is_some()).map(|v| v.0).collect::<Vec<_>>(), ["CONQUEST_STATE"]);
        let battle = Battle { name: "Anna\u{2019}s game".into(), map: "Helm'sDeep".into(), mode: "teamdm".into(), most: 8, rules: "win=50 time=0".into() };
        let v = get(&Start::Host(battle));
        assert_eq!(v[0].1.as_deref(), Some("127.0.0.1"));
        assert_eq!(v[1].1.as_deref(), Some("host map=Helm'sDeep mode=teamdm players=8 name=Anna's%20game win=50 time=0"));
        assert_eq!(v[2].1.as_deref(), Some("Anna%20B"));
        assert_eq!(get(&Start::Join("127.0.1.1".into()))[1].1.as_deref(), Some("join 127.0.1.1"));
    }

    #[test]
    fn letters_of_the_game() {
        assert_eq!(plain_letters("Bj\u{f6}rn \u{c5}se Zo\u{eb} Fran\u{e7}ois Stra\u{df}e \u{d8}yvind \u{f1}\u{fd}\u{ff}\u{f8} 1-_'"), "Bjorn Ase Zoe Francois Strasse Oyvind nyyo 1-_'");
        assert!((0x20u8..=0xff).filter(|b| crate::settings::clean_name(&char::from(*b).to_string(), 9) != "").all(|b| plain_letters(&char::from(b).to_string()).bytes().all(|b| b.is_ascii_graphic())));
    }

    #[test]
    fn a_battle_in_one_line() {
        let line = |map: &str, mode: &str| Battle { map: map.into(), mode: mode.into(), ..Battle::default() }.line();
        assert_eq!([line("Shire", "conquest"), line("Shire", ""), line("", "")], ["The Shire, Conquest", "The Shire", "The host is choosing the battle"]);
    }

    #[test]
    fn state_file() {
        assert_eq!(read_state(""), None);
        assert_eq!(read_state("menu"), Some(Said::Menu));
        assert_eq!(read_state("menu\nloading Helm'sDeep\nplay"), Some(Said::Loading("Helm'sDeep".into())));
        assert_eq!(read_state("menu\r\nplaying 3/8\r\n"), Some(Said::Playing(3, 8)));
        assert_eq!(read_state("left the%20host%20left\n"), Some(Said::Left("the host left".into())));
        assert_eq!(read_state("playing 2/8\nleft The%20match%20is%20over.\nplaying 1/8\nloading Shire\n"), Some(Said::Left("The match is over.".into())));
        assert_eq!(read_state("error x\nmenu\nloading Shire\n"), Some(Said::Loading("Shire".into())));
        assert_eq!(read_state("nonsense\n"), None);
    }

    /// Not a test: a program that does not end, for the tests below and in `win.rs`.
    #[test]
    #[ignore]
    fn sleeper() { std::thread::sleep(std::time::Duration::from_secs(60)); }

    #[test]
    fn a_game_that_hangs() {
        let start = || crate::tests::sleeper(&std::env::current_exe().unwrap());
        let ms = std::time::Duration::from_millis;
        let mut child = start();
        end_after(ms(300), child.id(), Arc::default()).join().unwrap();
        assert!((0..200).any(|_| { std::thread::sleep(ms(20)); child.try_wait().unwrap().is_some() }), "it is still there");
        // One that has ended by itself is not waited for; and nobody else gets its number.
        let mut child = start();
        let t = std::time::Instant::now();
        end_after(ms(20_000), child.id(), Arc::new(Mutex::new(Some(0)))).join().unwrap();
        assert!(t.elapsed() < ms(5000) && child.try_wait().unwrap().is_none());
        child.kill().unwrap();
    }

    /// The launcher was closed and opened again while the game went on.
    #[test]
    fn a_game_from_before() {
        let (d, me) = (crate::tests::folder("before"), std::env::current_exe().unwrap());
        std::fs::create_dir_all(d.join("user")).unwrap();
        let real = || Real::new(d.clone(), me.to_str().unwrap(), Arc::new(|| ()));
        let mut child = crate::tests::sleeper(&me);
        let born = crate::win::Process::open(child.id(), &me).unwrap().born();
        let note = |born: u64| std::fs::write(d.join("user/launcher-game.txt"), format!("{} {born}", child.id())).unwrap();
        // Another program that has got the same number since.
        note(born + 1);
        assert!(born > 0 && !real().runs_already() && !real().runs_already());
        note(born);
        assert!(crate::win::Process::open(child.id(), Path::new("C:\\Windows\\explorer.exe")).is_none());
        let mut r = real();
        assert!(r.runs_already() && r.start(&Start::Alone, "Anna", "").is_err());
        std::fs::write(d.join("user/launcher-state.txt"), "menu\n").unwrap();
        assert_eq!(r.said(), Some(Said::Menu));
        child.kill().unwrap();
        child.wait().unwrap();
        assert!((0..200).any(|_| { std::thread::sleep(std::time::Duration::from_millis(20)); r.said().is_none() }), "nobody noticed the end");
        assert!(r.ended().is_some() && !d.join("user/launcher-game.txt").exists());
    }

    /// Not tests: a launcher that starts this program once more as its game, and that game.
    #[test]
    #[ignore]
    fn locked_launcher() {
        let me = std::env::current_exe().unwrap();
        for how in [Start::Alone, Start::Join("127.162.100.2".into())] {
            let mut c = Real::new(std::env::temp_dir(), me.to_str().unwrap(), Arc::new(|| ())).command(&how, "Anna", "127.162.100.2", Path::new("state.txt"));
            print!("{}", String::from_utf8_lossy(&c.args(["--exact", "game::tests::locked_game", "--ignored", "--nocapture"]).output().unwrap().stdout));
        }
    }
    #[test]
    #[ignore]
    fn locked_game() { println!("game: {:?} {:?} {}", std::env::var("CONQUEST_ONLINE").ok(), std::env::var("CONQUEST_QUIET").ok(), std::env::var("CONQUEST_NET").is_ok()); }
    #[test]
    fn the_lock_reaches_the_game() {
        let said = |online: Option<&str>, quiet: Option<&str>| {
            let mut c = Command::new(std::env::current_exe().unwrap());
            for (key, value) in [("CONQUEST_ONLINE", online), ("CONQUEST_QUIET", quiet)] { match value { Some(v) => c.env(key, v), None => c.env_remove(key) }; }
            let out = c.args(["--exact", "game::tests::locked_launcher", "--ignored", "--nocapture"]).output().unwrap().stdout;
            String::from_utf8_lossy(&out).lines().filter_map(|l| l.split_once("game: ")).map(|l| l.1.trim().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(said(Some("127.162.100.1"), Some("1")), ["Some(\"127.162.100.1\") Some(\"1\") false", "Some(\"127.162.100.1\") Some(\"1\") true"]);
        assert_eq!(said(None, Some("1")), ["None Some(\"1\") false", "None Some(\"1\") true"]);
        assert_eq!(said(None, None), ["None None false", "None None true"]);
    }

    #[test]
    fn why_it_did_not_start() {
        let d = crate::tests::folder("start");
        let wake: crate::Wake = Arc::new(|| ());
        // Not called .exe: virus scanners do not like made-up programs.
        let start = || Real::new(d.clone(), "none.dat", wake.clone()).start(&Start::Alone, "Anna", "").unwrap_err();
        assert!(start().contains("ZIP file"));
        // Windows' answer to a damaged download, as it really is.
        std::fs::write(d.join("none.dat"), b"no program").unwrap();
        assert!(start().contains("is damaged"), "{}", start());
    }

    #[test]
    fn why_it_ended() {
        let (silent, menu) = (Said::Starting, Said::Menu);
        assert_eq!(judge(0, &silent, ""), End::Closed);
        assert_eq!(judge(1, &silent, ""), End::NotStarted);
        assert_eq!(judge(1, &menu, ""), End::Closed);
        assert_eq!(judge(61536, &menu, "x"), End::Closed);
        assert_eq!(judge(0, &Said::Left("You left the game.".into()), ""), End::Closed);
        assert_eq!(judge(0, &Said::Left("The match is over.".into()), ""), End::Over("The match is over.".into()));
        assert_eq!(judge(1, &Said::Error("The host does not answer.".into()), ""), End::Over("The host does not answer.".into()));
        assert_eq!(judge(70, &Said::Left("The match is over.".into()), ""), End::Crashed(Cause::Unknown));
        assert_eq!(judge(70, &menu, "[1] FATAL: read from 0"), End::Crashed(Cause::Unknown));
        assert_eq!(judge(70, &menu, "[1] FATAL: Direct3D cannot show pictures any more"), End::Crashed(Cause::Graphics));
        // Written like this by the port (UNREAD in system.rs there).
        assert_eq!(judge(70, &menu, "[1]   could not be read: D:\\Conquest\\audio\\sound.pck (error 1117)\n[1] FATAL: x"), End::Crashed(Cause::Files("D:\\Conquest\\audio\\sound.pck".into())));
        assert_eq!(judge(0xc000_0005, &menu, "  files that end too early: levels/moria.bin, levels/shire.bin\n[1] FATAL: x"), End::Crashed(Cause::Files("levels/moria.bin, levels/shire.bin".into())));
    }
}
