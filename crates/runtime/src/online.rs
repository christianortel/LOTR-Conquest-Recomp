//! What the launcher asks for, and what it learns from the game.

use std::io::Write;
use std::net::Ipv4Addr;
use std::sync::{Mutex, OnceLock};

/// Whether friends can come in from other PCs without the launcher.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// This program opens nothing: a launcher carries the packets, or nobody does.
    Off,
    /// The player's own game. The network is used from when he hosts until he leaves.
    On,
    /// A test: the same, but nothing leaves this PC. The first of its 64 addresses.
    Test(Ipv4Addr),
}
/// The one place that decides about it: by `CONQUEST_NET` (a launcher has started the
/// game), `CONQUEST_ONLINE` (`off`, or an address 127.x.x.x for a test) and
/// `CONQUEST_QUIET` (a run that nobody sees: off, unless the address is given).
pub fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let given = |name| std::env::var_os(name).map(|v| v.to_string_lossy().into_owned());
        let (mode, why) = decide(given("CONQUEST_NET").is_some(), given("CONQUEST_ONLINE").as_deref(), given("CONQUEST_QUIET").is_some());
        crate::log(format!("online play inside the game: {why}"));
        mode
    })
}
fn decide(launcher: bool, wish: Option<&str>, quiet: bool) -> (Mode, &'static str) {
    if launcher { return (Mode::Off, "off, a launcher carries the packets"); }
    let Some(wish) = wish else { return if quiet { (Mode::Off, "off in a test run") } else { (Mode::On, "possible; nothing is open before a game is hosted or the list of games is opened") } };
    if wish.trim().eq_ignore_ascii_case("off") { return (Mode::Off, "off, as CONQUEST_ONLINE says"); }
    // Hosting uses this address and the 18 after it, the list of games up to 63.
    let all = |a: &Ipv4Addr| a.is_loopback() && Ipv4Addr::from(u32::from(*a).saturating_add(63)).is_loopback();
    match wish.trim().parse().ok().filter(all) {
        Some(first) => (Mode::Test(first), "a test on this PC only; nothing is open before a game is hosted or the list of games is opened"),
        None => (Mode::Off, "off: CONQUEST_ONLINE is neither off nor an address of this PC (127.x.x.x)"),
    }
}
/// The meeting server that has the public list: the player's own (`server` in launcher.ini),
/// or the one that this program knows. A test asks only one on this PC, in
/// `CONQUEST_ONLINE_SERVER`.
pub fn server() -> Option<String> {
    match mode() {
        Mode::Off => None,
        Mode::On => entered(&crate::hosting::read(&crate::hosting::file())),
        Mode::Test(_) => std::env::var("CONQUEST_ONLINE_SERVER").ok().filter(|s| of_this_pc(s)).and_then(|s| tunnel::server_name(&s)),
    }
}
/// The player types it once, in the launcher's settings; its file is `text`. There he can also
/// do without any (`use_server = no`), the one that this program knows included.
fn entered(text: &str) -> Option<String> {
    if crate::hosting::get(text, "use_server").is_some_and(|u| u.eq_ignore_ascii_case("no")) { return None; }
    crate::hosting::get(text, "server").and_then(tunnel::server_name).or_else(|| tunnel::server_name(tunnel::SERVER))
}
fn of_this_pc(server: &str) -> bool { server.trim().split(':').next().and_then(|a| a.parse::<Ipv4Addr>().ok()).is_some_and(|a| a.is_loopback()) }
/// In a test a pretended router on this PC can be asked: `CONQUEST_ROUTER=127.0.0.9 1900 5351`,
/// its address and its ports for UPnP and NAT-PMP. Any other address is refused.
pub fn router(me: Ipv4Addr) -> Option<tunnel::RouterPlace> {
    let text = std::env::var("CONQUEST_ROUTER").ok()?;
    let mut w = text.split_whitespace();
    let at = w.next()?.parse::<Ipv4Addr>().ok().filter(|a| a.is_loopback() && me.is_loopback())?;
    Some(tunnel::RouterPlace::pretend(at, w.next()?.parse().ok()?, w.next()?.parse().ok()?, me))
}

/// Text with spaces and other signs, as one word: `%20` for a space.
pub fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.'/".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
pub fn decode(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), Vec::new(), 0);
    while i < b.len() {
        let code = (b[i] == b'%').then(|| s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())).flatten();
        out.push(code.unwrap_or(b[i]));
        i += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// `CONQUEST_START`: a game to host, or the address of one to join.
#[derive(Debug, PartialEq)]
pub enum Start { Host { map: String, mode: String, players: u32, name: String, rules: Rules }, Join(String, Option<Side>) }
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum Side { Good, Evil }
/// What a host can choose for a match. What is not named stays as it was set
/// last in the game's own "Setup"; the ranges are those of that page.
#[derive(Debug, PartialEq, Default)]
pub struct Rules {
    /// Computer soldiers: 0 for none, else how many may live per side. `u32::MAX`: as many as the map has.
    pub soldiers: Option<u32>,
    /// 0 easy, 1 normal, 2 difficult.
    pub skill: Option<u32>,
    /// Points, rings or kills to win, depending on the mode.
    pub win: Option<u32>,
    /// Minutes, 0 for no limit.
    pub time: Option<u32>,
    /// Who may be a hero: 0 the best, 1 anybody by chance, 2 nobody.
    pub heroes: Option<u32>,
    /// Whether the sides are kept equally strong.
    pub balance: Option<bool>,
    pub side: Option<Side>,
    /// The same as `win` for the modes of the battles that follow the first.
    pub points: Option<u32>,
    pub rings: Option<u32>,
    pub kills: Option<u32>,
    /// The battles that follow the first: map and mode.
    pub then: Vec<(String, String)>,
    /// After the last battle the first one comes again.
    pub again: bool,
    /// So many players must have chosen a side before a battle begins (the game's own number is 2).
    pub wait: Option<u32>,
}
/// The game's own list takes no more than this.
const BATTLES: usize = 100;
fn side(word: &str) -> Option<Side> {
    match word { "good" => Some(Side::Good), "evil" => Some(Side::Evil), _ => None }
}
fn number(word: &str, from: u32, to: u32) -> Option<u32> {
    word.parse().ok().filter(|n| (from..=to).contains(n))
}
/// `None` for anything it does not know: rather no game than another one than was asked for.
pub fn parse(text: &str) -> Option<Start> {
    let mut words = text.split_whitespace();
    let kind = words.next()?;
    let address = if kind == "join" { Some(words.next()?.to_string()) } else { None };
    let mut values = words.map(|w| w.split_once('=').map(|(key, value)| (key, decode(value))));
    if let Some(address) = address {
        return values.try_fold(None, |_, w| match w? { ("team", v) => side(&v).map(Some), _ => None }).map(|side| Start::Join(address, side));
    }
    if kind != "host" { return None; }
    let (mut map, mut mode, mut players, mut name) = (String::new(), "conquest".to_string(), 16, "Conquest".to_string());
    let mut r = Rules::default();
    for w in values {
        let (key, value) = w?;
        match key {
            "map" => map = value,
            "mode" => mode = value,
            "players" => players = number(&value, 2, 16)?,
            "name" => name = value,
            "soldiers" => r.soldiers = Some(match &*value { "off" => 0, "on" => u32::MAX, n => number(n, 0, 64)? }),
            "skill" => r.skill = Some(["easy", "normal", "difficult"].iter().position(|s| *s == value)? as u32),
            "win" => r.win = Some(value.parse().ok()?),
            "time" => r.time = Some(number(&value, 0, 60)?),
            "heroes" => r.heroes = Some(["best", "random", "off"].iter().position(|s| *s == value)? as u32),
            "balance" => r.balance = Some(match &*value { "on" => true, "off" => false, _ => return None }),
            "team" => r.side = Some(side(&value)?),
            "points" => r.points = Some(number(&value, 100, 1000)?),
            "rings" => r.rings = Some(number(&value, 1, 15)?),
            "kills" => r.kills = Some(number(&value, 10, 100)?),
            "next" => r.then.push(value.rsplit_once(':').filter(|(map, mode)| !map.is_empty() && !mode.is_empty()).map(|(map, mode)| (map.into(), mode.into()))?),
            "loop" => r.again = match &*value { "on" => true, "off" => false, _ => return None },
            "wait" => r.wait = Some(number(&value, 0, 16)?),
            _ => return None,
        }
    }
    let most = match &*mode { "conquest" => 100..=1000, "ctr" => 1..=15, _ => 10..=100 };
    if map.is_empty() || r.then.len() >= BATTLES || r.win.is_some_and(|n| !most.contains(&n)) { return None; }
    Some(Start::Host { map, mode, players, name, rules: r })
}

/// Whether a launcher started the game and waits for what `say` tells.
pub fn heard() -> bool {
    static HEARD: OnceLock<bool> = OnceLock::new();
    *HEARD.get_or_init(|| std::env::var_os("CONQUEST_STATE").is_some())
}
/// Tells the launcher: adds a line to the file `CONQUEST_STATE` names, if it is news.
pub fn say(line: &str) {
    static SAID: Mutex<(Option<std::fs::File>, String)> = Mutex::new((None, String::new()));
    let Ok(mut said) = SAID.lock() else { return };
    // After its end a game has nothing more to tell, though its states still change.
    if said.1 == line || ["left ", "error "].iter().any(|end| said.1.starts_with(end)) { return; }
    crate::log(format!("state: {line}"));
    if said.1.is_empty() { said.0 = std::env::var_os("CONQUEST_STATE").and_then(|f| std::fs::File::create(f).ok()); }
    // One call, so that a reader never sees half a line.
    if let Some(file) = &mut said.0 { let _ = file.write_all(format!("{line}\n").as_bytes()); }
    said.1 = line.to_string();
}

/// What the others see: the name from the launcher in letters the game has.
pub fn player_name() -> String {
    clean(&decode(&std::env::var("CONQUEST_NAME").unwrap_or_default()))
}
fn clean(name: &str) -> String {
    let name: String = name.chars().filter(|c| (' '..='~').contains(c)).collect();
    let name: String = name.trim().chars().take(20).collect();
    if name.is_empty() { "Player".into() } else { name.trim_end().into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switches() {
        let is = |launcher, wish, quiet| decide(launcher, wish, quiet).0;
        let test = Mode::Test(Ipv4Addr::new(127, 114, 1, 1));
        assert_eq!(is(false, None, false), Mode::On);
        assert_eq!(is(false, None, true), Mode::Off);
        assert_eq!((is(false, Some("127.114.1.1"), true), is(false, Some(" 127.114.1.1 "), false)), (test, test));
        // A launcher started the game: never two connections.
        for wish in [None, Some("127.114.1.1"), Some("off")] { assert_eq!((is(true, wish, false), is(true, wish, true)), (Mode::Off, Mode::Off)); }
        for wish in ["off", "OFF", "", "on", "1", "192.168.1.2", "0.0.0.0", "::1", "127.114.1", "127.255.255.193", "128.0.0.1"] { assert_eq!((is(false, Some(wish), false), is(false, Some(wish), true)), (Mode::Off, Mode::Off), "{wish}"); }
    }
    #[test]
    fn servers() {
        assert!(of_this_pc("127.110.1.1") && of_this_pc(" 127.110.1.1:2370"));
        for s in ["", "meet.example.org", "192.168.1.2:2370", "127.0.0.1.example.org", "[::1]:5"] { assert!(!of_this_pc(s), "{s}"); }
        // As the launcher writes it (app/tests/journeys.rs, one_address_for_launcher_and_game).
        assert_eq!(entered("; What the launcher remembers. It can be deleted.\r\nname = Anna\r\nserver = Meet.example.org:2371\r\nshow_all = yes\r\n").as_deref(), Some("Meet.example.org:2371"));
        // Else the one that this program comes with, if there is one.
        for text in ["", "name = Anna\r\n", "server =\r\n", "server = nonsense\r\n", "; server = meet.example.org\r\n"] { assert_eq!(entered(text), tunnel::server_name(tunnel::SERVER), "{text:?}"); }
        assert!(tunnel::SERVER.is_empty() || tunnel::server_name(tunnel::SERVER).as_deref() == Some(tunnel::SERVER), "a clean name");
        // It is somewhere else, so a test never asks it.
        assert!(!of_this_pc(tunnel::SERVER));
        for text in ["use_server = no\r\n", "server = meet.example.org\r\nuse_server = No\r\n"] { assert_eq!(entered(text), None, "{text:?}"); }
        assert_eq!(entered("use_server = yes\r\nserver = meet.example.org\r\n").as_deref(), Some("meet.example.org"));
    }
    #[test]
    fn words() {
        for s in ["", "Helm'sDeep", "Anna\u{2019}s game", "100% = all, \n?"] {
            assert_eq!(decode(&encode(s)), s);
            assert!(encode(s).bytes().all(|b| b.is_ascii_graphic()));
        }
        assert_eq!(decode("%zz%4"), "%zz%4");
        assert_eq!(clean("  Zo\u{eb} the Brave and Bold One"), "Zo the Brave and Bol");
        assert_eq!(clean("\u{44f}"), "Player");
    }
    #[test]
    fn starts() {
        let host = |map: &str, mode: &str, players, name: &str, rules| Some(Start::Host { map: map.into(), mode: mode.into(), players, name: name.into(), rules });
        assert_eq!(parse("host map=Helm'sDeep mode=teamdm players=8 name=My%20game"), host("Helm'sDeep", "teamdm", 8, "My game", Rules::default()));
        assert_eq!(parse("host map=Moria"), host("Moria", "conquest", 16, "Conquest", Rules::default()));
        assert_eq!(parse("host map=Moria soldiers=12 skill=difficult win=500 time=20 heroes=off balance=off team=evil"), host("Moria", "conquest", 16, "Conquest",
            Rules { soldiers: Some(12), skill: Some(2), win: Some(500), time: Some(20), heroes: Some(2), balance: Some(false), side: Some(Side::Evil), ..Rules::default() }));
        assert_eq!(parse("host map=Moria mode=ctr win=3 soldiers=on heroes=best"), host("Moria", "ctr", 16, "Conquest", Rules { soldiers: Some(u32::MAX), win: Some(3), heroes: Some(0), ..Rules::default() }));
        assert_eq!(parse("host map=Moria next=Helm'sDeep:teamdm next=Moria:ctr loop=on wait=1 rings=3 kills=20"), host("Moria", "conquest", 16, "Conquest", Rules {
            then: vec![("Helm'sDeep".into(), "teamdm".into()), ("Moria".into(), "ctr".into())], again: true, wait: Some(1), rings: Some(3), kills: Some(20), ..Rules::default() }));
        assert_eq!(parse(&format!("host map=Moria{}", " next=Moria:ctr".repeat(100))), None);
        assert_eq!(parse("join 127.0.1.1"), Some(Start::Join("127.0.1.1".into(), None)));
        assert_eq!(parse("join 127.0.1.1 team=good"), Some(Start::Join("127.0.1.1".into(), Some(Side::Good))));
        for bad in ["", "join", "join 127.0.1.1 team=red", "join 127.0.1.1 sky=blue", "host", "host mode=ctr", "host map=Moria players=1", "host map=Moria players=17", "host map=Moria sky=blue", "host map=Moria soldiers",
            "host map=Moria soldiers=65", "host map=Moria win=50", "host map=Moria mode=ctr win=16", "host map=Moria mode=teamdm win=5", "host map=Moria time=61", "host map=Moria heroes=no", "host map=Moria next=Moria", "host map=Moria next=:ctr", "host map=Moria loop=yes", "host map=Moria wait=17", "play"] { assert_eq!(parse(bad), None, "{bad}"); }
    }
}
