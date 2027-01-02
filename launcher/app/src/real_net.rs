//! The connection between the PCs: joins the launcher to the crate `tunnel`.

use crate::Wake;
use crate::agree::{Checker, Level};
use crate::game::Battle;
use crate::lock::Mode;
use crate::net::*;
use crate::parts::Kind;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

pub struct RealNet {
    /// Everything but the player's name, which may change between two games.
    settings: tunnel::Settings,
    /// Whether this run may use the network, and which part of it.
    lock: Mode,
    /// The launcher's own settings, for port and address.
    own: PathBuf,
    checker: Arc<Checker>,
    home: Option<tunnel::Home>,
    list: Option<tunnel::Public>,
    /// Games that are being closed: the router is told, which takes a moment.
    closing: Arc<Mutex<Vec<JoinHandle<()>>>>,
    /// For tests: whom to ask for games instead of the home network. In a locked run the
    /// addresses of this PC in `user/home.txt`, as in the game.
    pub ask: Option<Vec<SocketAddr>>,
}

impl RealNet {
    /// `key` tells this launcher from the others; `log` gets lines for a report.
    pub fn new(own: &Path, key: tunnel::Key, lock: Mode, wake: Wake, log: Arc<dyn Fn(&str) + Send + Sync>) -> Self {
        // The launcher's folder is the one above `user`.
        let user = own.parent().unwrap_or(Path::new(""));
        let checker = Self::checker(user, crate::game::PROGRAM, wake.clone());
        match lock { Mode::On => {} Mode::Off => log("a test run: this launcher uses no network"), Mode::Test(_) => log("a test run: everything stays on this PC") }
        let ask = matches!(lock, Mode::Test(_)).then(|| std::fs::read_to_string(user.join("home.txt")).unwrap_or_default().split_whitespace().filter_map(|a| a.parse().ok()).filter(|a: &SocketAddr| a.ip().is_loopback()).collect());
        let settings = tunnel::Settings { version: crate::VERSION.into(), key, notify: Some(wake), log: Some(log), ..lock.settings() };
        Self { settings, lock, own: own.into(), checker, home: None, list: None, closing: Arc::default(), ask }
    }
    fn checker(user: &Path, program: &str, wake: Wake) -> Arc<Checker> {
        let c = Arc::new(Checker::new(user.parent().unwrap_or(Path::new("")).join(program), user.join("launcher-checked.txt"), wake));
        // Known before somebody presses a button.
        let ahead = c.clone();
        std::thread::spawn(move || ahead.program());
        c
    }
    /// For tests: another name than `PROGRAM`, as in `game::Real::new`.
    pub fn program(&mut self, name: &str) {
        self.checker = Self::checker(self.own.parent().unwrap_or(Path::new("")), name, self.settings.notify.clone().unwrap_or(Arc::new(|| ())));
    }
    fn own(&self, key: &str) -> String {
        let text = crate::ini::read(&self.own).unwrap_or_default();
        crate::ini::get(&text, key, crate::ini::Form::Equals).unwrap_or("").to_string()
    }
    /// The meeting server: the player's, or the one this program comes with. None if the player wants none.
    fn server(&self) -> Option<String> {
        if self.own("use_server").eq_ignore_ascii_case("no") { return None; }
        tunnel::server_name(&self.own("server")).or_else(|| tunnel::server_name(tunnel::SERVER)).filter(|s| self.lock.may_ask(s))
    }
    /// The same words as on a PC without a network.
    fn open(&self) -> Result<(), Trouble> { if self.offline() { Err(trouble(&tunnel::Problem::NoNetwork)) } else { Ok(()) } }
    fn named(&self, name: &str) -> tunnel::Settings { tunnel::Settings { name: name.into(), build: Some(self.checker.program()), ..self.settings.clone() } }
    fn finish_closing(&self) {
        let all = std::mem::take(&mut *self.closing.lock().unwrap());
        for h in all { let _ = h.join(); }
    }
}
impl Drop for RealNet { fn drop(&mut self) { self.finish_closing(); } }

fn trouble(p: &tunnel::Problem) -> Trouble {
    use tunnel::Problem::*;
    let t = Trouble::new(&p.title(), &p.text(), matches!(p, NoAnswer | Full | Lost { .. } | OtherGame { .. } | OtherLauncher { .. } | PortInUse(_) | SecondCopy | NoNetwork | NoServer | Other(_)));
    Trouble { swap: *p == NoAnswer, ..t }
}
fn person(p: tunnel::Peer) -> Person {
    Person { id: p.id, you: p.you, name: p.name, doing: Doing::read(&p.status), delay: p.delay, loss: p.loss, silent: p.silent, by_server: p.road == Some(tunnel::Road::Relayed) }
}
/// Told to the guests while the host's files are still being read: they wait for it.
const READING: [u8; 8] = [0xfe; 8];
/// Told to them if the files cannot be read: nobody waits for more.
const CANNOT_SAY: [u8; 8] = [0xff; 8];
/// Nothing was told. So does a host in the game itself, without a launcher.
const NOT_TOLD: [u8; 8] = [0; 8];
/// The battle for the guests, with the fingerprint of its files.
fn game(b: &Battle, checker: &Arc<Checker>) -> tunnel::Game {
    let files = match checker.level(&b.map) { Level::Working => READING, Level::Known(id) => id, Level::Unknown => CANNOT_SAY };
    tunnel::Game { name: b.name.clone(), map: b.map.clone(), mode: b.mode.clone(), files }
}
fn battle(g: &tunnel::Game, most: usize) -> Battle {
    Battle { name: g.name.clone(), map: g.map.clone(), mode: g.mode.clone(), most: most as u32, ..Battle::default() }
}

impl Net for RealNet {
    fn host(&mut self, name: &str, b: &Battle, show: Shown) -> Result<Box<dyn Hosting>, Trouble> {
        self.open()?;
        self.finish_closing();
        let port: u16 = self.own("port").parse().unwrap_or(0);
        let by_hand = self.own("address").parse::<IpAddr>().ok().filter(|ip| self.lock == Mode::On && from_outside(*ip)).map(|ip| SocketAddr::new(ip, if port == 0 { tunnel::PORT } else { port }));
        let meet = self.server().map(|server| tunnel::Meet { server, hide: self.own("hide_address") == "yes" });
        let told = game(b, &self.checker);
        let more = tunnel::HostSettings { game: told.clone(), players: b.most as usize, at_home: show.at_home, ask_home: true, public: show.everybody, by_hand, meet, ..Default::default() };
        let host = tunnel::Host::start(tunnel::Settings { port, ..self.named(name) }, more).map_err(|p| trouble(&p))?;
        Ok(Box::new(RealHost { host: Some(host), closing: self.closing.clone(), checker: self.checker.clone(), battle: b.clone(), told }))
    }
    fn visit(&mut self, invite: &str, name: &str) -> Result<Box<dyn Visit>, Trouble> {
        self.open()?;
        self.finish_closing();
        Ok(Box::new(RealGuest(tunnel::Guest::look(invite, self.named(name)).map_err(|p| trouble(&p))?, None, self.checker.clone())))
    }
    fn listen(&mut self, on: bool) {
        let on = on && !self.offline();
        // Without a network there is nothing to hear, and nothing to say about it here.
        if on && self.home.is_none() { self.home = tunnel::Home::look(self.settings.clone(), self.ask.clone()).ok(); }
        if on && self.list.is_none() && let Some(s) = self.server() { self.list = tunnel::Public::look(self.settings.clone(), &s).ok(); }
        if !on { (self.home, self.list) = (None, None); }
    }
    fn near(&self) -> Vec<Near> {
        self.home.iter().flat_map(|h| h.games()).map(|g| Near { found: Found { battle: battle(&g.game, g.places), host: g.host, players: g.players as u32, delay: None, way: String::new() }, invite: g.invite, other_version: false }).collect()
    }
    fn public(&self) -> List {
        let Some(l) = &self.list else { return if self.has_server() { List::Looking } else { List::None } };
        let games: Vec<_> = l.games().into_iter().map(|g| Near { found: Found { battle: battle(&g.game, g.places), host: String::new(), players: g.players as u32, delay: None, way: String::new() }, invite: g.invite, other_version: other_version(&g.version, &self.settings.version) }).collect();
        match l.answers() { None => List::Looking, Some(false) => if l.other_version() { List::OtherVersion } else { List::Silent }, Some(true) => List::Games(games) }
    }
    fn has_server(&self) -> bool { self.server().is_some() }
    fn offline(&self) -> bool { self.lock == Mode::Off }
    fn folder(&mut self, folder: &Path) { self.checker.set_folder(folder); }
    fn mods(&mut self, mods: conquest_overlay::Active) { self.checker.set_mods(mods); }
    fn about(&self) -> String {
        let b = self.checker.program();
        if b.id == [0; 8] { "not there".into() } else { format!("{}, made on {}", crate::agree::hex(&b.id), crate::files::day(b.made)) }
    }
    fn read(&self, pasted: &str) -> Result<String, Trouble> {
        use tunnel::{Problem, Wrong};
        tunnel::Invite::read(pasted).map(|i| i.code()).map_err(|w| trouble(&match w { Wrong::NotACode => Problem::NotAnInvite, Wrong::Mistyped => Problem::Incomplete, Wrong::Newer => Problem::NewerInvite }))
    }
}

/// The public list names only the version. Versions whose game programs have the same fingerprint
/// as this one stand here, itself included: they play together. Whoever comes
/// is compared by the fingerprint itself in any case.
const SAME_GAME: &[&str] = &["0.5.0", "0.5.1", "0.5.2", "0.5.3"];
fn other_version(theirs: &str, ours: &str) -> bool { theirs != ours && ![theirs, ours].iter().all(|v| SAME_GAME.contains(v)) }
#[test]
fn the_list_joins_versions_that_fit() {
    for (theirs, ours, other) in [("0.3.2", "0.3.2", false), ("0.3.1", "0.3.2", true), ("0.3.2", "0.3.1", true), ("", "0.3.2", true), ("0.5.0", "0.5.1", false), ("0.5.1", "0.5.2", false), ("0.5.0", "0.5.2", false), ("0.5.2", "0.5.3", false), ("0.5.0", "0.5.3", false), ("0.4.3", "0.5.3", true)] {
        assert_eq!(other_version(theirs, ours), other, "{theirs} {ours}");
    }
}

struct RealHost {
    host: Option<tunnel::Host>,
    closing: Arc<Mutex<Vec<JoinHandle<()>>>>,
    checker: Arc<Checker>,
    battle: Battle,
    /// What the guests were told last.
    told: tunnel::Game,
}
impl RealHost {
    fn host(&self) -> &tunnel::Host { self.host.as_ref().expect("only taken when dropped") }
    /// The guests hear about another battle, and about its files as soon as they are known.
    fn tell_battle(&mut self) {
        let new = game(&self.battle, &self.checker);
        if new != self.told { self.host().set_game(new.clone()); self.told = new; }
    }
}
impl Drop for RealHost {
    fn drop(&mut self) {
        // Beside the window, which would stand still meanwhile.
        if let Some(h) = self.host.take() { self.closing.lock().unwrap().push(std::thread::spawn(move || h.stop())); }
    }
}
impl Hosting for RealHost {
    fn invite(&self) -> Option<String> { self.host().invite() }
    fn reach(&self) -> Reach {
        use tunnel::Reach::*;
        let r = self.host().reach();
        let (kind, help) = match r {
            Checking => (Kind::Wait, None),
            Part => (Kind::Warn, Some(Topic::Router)),
            r if r.good() => (Kind::Ok, None),
            Offline | ServerSilent | ServerVersion => (Kind::Warn, None),
            _ => (Kind::Warn, Some(Topic::Router)),
        };
        Reach { kind, title: r.title().into(), text: r.text().into(), help, home_only: matches!(r, HomeOnly | Shared | Second) }
    }
    fn guests(&self) -> Vec<Person> { self.host().peers().into_iter().filter(|p| p.id != 0).map(person).collect() }
    fn asking(&self) -> Vec<(u32, String)> { self.host().asking() }
    fn let_in(&mut self, id: u32) { self.host().let_in(id); }
    fn decline(&mut self, id: u32) { self.host().decline(id); }
    fn remove(&mut self, id: u32) { self.host().remove(id); self.host().new_invite(); }
    fn new_invite(&mut self) { self.host().new_invite(); }
    fn tell(&mut self, doing: Doing) { self.host().set_status(doing.text()); self.tell_battle(); }
    fn check_again(&mut self) { self.host().check_again(); }
    fn change(&mut self, b: &Battle) { self.battle = b.clone(); self.tell_battle(); }
    fn address(&self) -> String { self.host().game_net() }
    fn listed(&self) -> Option<bool> { self.host().listed() }
    fn failed(&self) -> Option<Trouble> { None }
    fn refused(&self) -> Vec<Trouble> { self.host().refused().into_iter().map(|r| Trouble::new(&r.title(), &r.text(), false)).collect() }
    fn forget_refused(&mut self) { self.host().forget_refused(); }
}

struct RealGuest(tunnel::Guest, Option<Trouble>, Arc<Checker>);
impl Visit for RealGuest {
    fn state(&self) -> Visiting {
        use tunnel::{Problem, State};
        if let Some(t) = &self.1 { return Visiting::Failed(t.clone()); }
        match self.0.state() {
            State::Looking => Visiting::Looking,
            State::Found => Visiting::Found,
            State::Entering => Visiting::Entering,
            State::In => Visiting::In,
            State::Silent(s) => Visiting::Silent(s),
            State::Ended(Problem::HostClosed { .. }) => Visiting::Closed,
            State::Ended(Problem::Removed { .. }) => Visiting::Removed,
            State::Ended(p) => Visiting::Failed(trouble(&p)),
        }
    }
    fn found(&self) -> Option<Found> {
        self.0.found().map(|f| Found { battle: battle(&f.game, f.places), host: f.host, players: f.players as u32, delay: f.delay, way: f.road.map_or("", |r| r.text()).into() })
    }
    fn asked(&self) -> bool { self.0.asked() }
    fn people(&self) -> Vec<Person> { self.0.peers().into_iter().map(person).collect() }
    fn files(&self) -> Files {
        let Some(g) = self.0.found().map(|f| f.game) else { return Files::Checking };
        match (g.files, self.2.level(&g.map)) {
            // The host cannot say, or this copy lacks the files, which is told elsewhere.
            (CANNOT_SAY | NOT_TOLD, _) | (_, Level::Unknown) => Files::Same,
            (READING, _) | (_, Level::Working) => Files::Checking,
            (theirs, Level::Known(ours)) => if theirs == ours { Files::Same } else { Files::Other },
        }
    }
    fn enter(&mut self) { self.1 = self.0.enter().err().map(|p| trouble(&p)); }
    fn tell(&mut self, doing: Doing) { self.0.set_status(doing.text()); }
    fn address(&self) -> String { self.0.game_net() }
    fn host_address(&self) -> String { self.0.host_address().to_string() }
}

/// The key by which hosts tell this launcher from others. Kept, so that a guest
/// gets the old place back after a break.
pub fn key(own: &Path) -> tunnel::Key {
    // A file that cannot be read now still holds the name and the old key: it stays.
    let Ok(text) = crate::ini::load(own) else { return tunnel::Key::new() };
    let text = text.unwrap_or_default();
    if let Some(k) = tunnel::Key::from_text(crate::ini::get(&text, "key", crate::ini::Form::Equals).unwrap_or("")) { return k; }
    let k = tunnel::Key::new();
    let _ = crate::ini::write(own, &crate::ini::set(&text, "key", &k.to_text(), crate::ini::Form::Equals));
    k
}
