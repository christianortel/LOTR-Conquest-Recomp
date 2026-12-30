//! Joining from the game's own list of games, without the launcher. In it stand the
//! game of an invite that the player has copied, the games in the home network, and
//! those of a public list. `mods::joining` says when the list is open and what is
//! picked, and shows what `news` says.
//!
//! All of it happens on a thread of its own, one thing after the other. Before the
//! list is opened for the first time there is no such thread, and nothing is open.

use crate::online::{self, Mode};
use crate::{clipboard, game, hosting, levels, log, net};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
pub use tunnel::NOT_OPEN;
use tunnel::{Entry, Games, Invite, Problem, Settings, Source, State, Wrong};

/// What the game's list needs to show a map and a mode (see `tunnel::Describe`).
pub type Words = Arc<dyn Fn(&tunnel::Game) -> Option<[u32; 3]> + Send + Sync>;
/// A game that is open to everybody: its name, map and mode, players, places, invite.
type Public = (tunnel::Game, usize, usize, String);

/// A test may also have such a list in a file of its user folder: name, map, mode, players,
/// places and invite, with tabs between them.
fn pretended() -> Vec<Public> {
    let Mode::Test(_) = online::mode() else { return Vec::new() };
    let text = std::fs::read_to_string(game().user.join("public.txt")).unwrap_or_default();
    text.lines().filter_map(|l| {
        let w: Vec<&str> = l.split('\t').collect();
        let [name, map, mode, players, places, invite] = w[..] else { return None };
        Some((tunnel::Game { name: name.into(), map: map.into(), mode: mode.into(), ..Default::default() }, players.parse().ok()?, places.parse().ok()?, invite.into()))
    }).collect()
}
/// Whom to ask for games at home. None: the home network. A test asks only the addresses
/// of this PC in `home.txt`.
fn ask() -> Option<Vec<SocketAddr>> {
    let Mode::Test(_) = online::mode() else { return None };
    let text = std::fs::read_to_string(game().user.join("home.txt")).unwrap_or_default();
    Some(text.split_whitespace().filter_map(|a| a.parse().ok()).filter(|a: &SocketAddr| a.ip().is_loopback()).collect())
}

enum Order { Open(String, Words), Refresh, Close, Pick(u32, Ipv4Addr), Cancel, Room(Sender<()>), Look }
static ORDERS: OnceLock<Sender<Order>> = OnceLock::new();
fn order(o: Order) { if let Some(orders) = ORDERS.get() { let _ = orders.send(o); } }
/// A look is waiting already: one is enough for all that is new. Else somebody in the
/// home network who keeps changing what he says could put thousands before the player's pick.
static NEWS: AtomicBool = AtomicBool::new(false);
fn look_soon() { if !NEWS.swap(true, Relaxed) { order(Order::Look); } }

/// The list opens; the player goes by `profile` if he has not chosen a name.
pub fn open(profile: String, words: Words) {
    if online::mode() == Mode::Off { return; }
    ORDERS.get_or_init(|| {
        let (send, orders) = channel();
        if let Err(e) = std::thread::Builder::new().name(THREAD.into()).spawn(move || work(orders)) { log(format!("no thread for joining: {e}")); }
        send
    });
    board(|b| *b = Board { pick: b.pick + 1, ..Board::default() });
    order(Order::Open(profile, words));
}
/// The player wants to see what is new: he may have copied an invite meanwhile.
pub fn refresh() { order(Order::Refresh); }
pub fn close() { order(Order::Close); }
/// He has picked the game at this address.
pub fn pick(address: Ipv4Addr) {
    let pick = board(|b| { b.pick += 1; b.answer = None; b.pick });
    order(Order::Pick(pick, address));
}
/// He does not want to wait for it any longer.
pub fn cancel() {
    board(|b| { b.pick += 1; b.answer = None; });
    order(Order::Cancel);
}
/// Leaves the game and the list, because this PC hosts from now on or the program
/// ends. Waits for that, but not for ever.
pub fn finish() {
    // If the connection itself has failed, this is its own thread.
    if ORDERS.get().is_none() || std::thread::current().name() == Some(THREAD) { return; }
    let (done, wait) = channel();
    order(Order::Room(done));
    let _ = wait.recv_timeout(Duration::from_millis(500));
}
const THREAD: &str = "joining";

// ---- what the player reads ----

/// What stands in the list for the game of an invite, until its host has answered. In
/// the column for the map the game puts a word of its own for these signs.
fn row(name: &str) -> tunnel::Game { tunnel::Game { name: name.into(), map: if name == LOOKING { NOT_OPEN } else { UNKNOWN }.into(), ..Default::default() } }
pub const UNKNOWN: &str = "-";
const LOOKING: &str = "Your invite";
fn unanswered(p: &Problem) -> &'static str {
    match p {
        Problem::OldInvite => "Your invite: not valid",
        Problem::OtherGame { .. } | Problem::OtherLauncher { .. } | Problem::ServerVersion => "Your invite: other version",
        _ => "Your invite: no answer",
    }
}
const FULL: &str = "This game is full.";
const ENDED: &str = "This game has ended.";
const SILENT: &str = "The host does not answer. Ask if the game is still open.";
const NOT_LET_IN: &str = "The host has not let you in yet. Ask for an invite.";
const OTHER_FILES: &str = "Your files for this battlefield are not the host's. Both need the same.";
/// With the invite of a friend he may try it, but only the launcher asks him.
const MAY_TRY: &str = "Your game files differ from the host's. The launcher lets you play anyway.";
fn other_files(e: &Entry) -> &'static str { if e.source == Source::Public { OTHER_FILES } else { MAY_TRY } }
const NOT_YET: &str = "The host has not opened the game yet. Try again in a moment.";
fn why(p: &Problem) -> &'static str {
    match p {
        Problem::Full => FULL,
        Problem::HostClosed { .. } => ENDED,
        Problem::NoAnswer => SILENT,
        Problem::OldInvite => "This invite is no longer valid. Ask the host for a new one.",
        Problem::OtherGame { .. } | Problem::OtherLauncher { .. } => "You and the host have different versions. Both need the newest one.",
        Problem::Removed { .. } => "The host has removed you from this game.",
        Problem::Declined { .. } => "The host did not let you in.",
        // The library says it only of an invite that leads here by the server alone.
        Problem::NoServer => "The meeting server does not answer. Try again in a few minutes.",
        Problem::ServerVersion => "The meeting server needs another version. Get the newest Conquest Rust.",
        Problem::Crowd => "Too many players from your home are in this game. Ask the host for an invite.",
        Problem::Lost { .. } => "The connection to the host is lost.",
        Problem::NoNetwork => "This PC is not connected to a network.",
        Problem::Incomplete => "The invite you copied is not complete. Copy it again.",
        Problem::NewerInvite => "The invite you copied needs a newer version of Conquest Rust.",
        Problem::NotAnInvite | Problem::PortInUse(_) | Problem::SecondCopy | Problem::Other(_) => "This did not work. Please try again.",
    }
}

/// The same for the public games, which are missing then. Nothing is said if there is no server.
fn no_public(p: &tunnel::Public) -> Option<&'static str> { (p.answers() == Some(false)).then(|| if p.other_version() { LIST_VERSION } else { LIST_SILENT }) }
const LIST_VERSION: &str = "No public games: the meeting server needs another version of Conquest Rust.";
/// Told once, as in the launcher, before he picks one.
const STRANGERS: &str = "Public games are listed too. They are open to strangers: read about the risk in the launcher, Join a game.";
const LIST_SILENT: &str = "No public games: the meeting server does not answer. Invites may still work.";

/// Why this PC has left a game by itself. The game only sees that its connection is lost: its box
/// asks here for the real reason. Without a box he reads it when the list opens again.
static LEFT: Mutex<Option<&'static str>> = Mutex::new(None);
pub fn left() -> Option<&'static str> { LEFT.lock().unwrap().take() }

/// What the game asks for once per picture while the list is open.
#[derive(Default)]
pub struct News {
    /// The list is ready: it wants the game's question.
    pub ask: bool,
    pub answer: Option<Answer>,
    /// To be shown in a box.
    pub message: Option<&'static str>,
    /// Games that are over. The game itself would keep them in its list.
    pub gone: Vec<Ipv4Addr>,
}
/// The delay to the host at this address, there and back in milliseconds, or 0.
pub fn delay(address: Ipv4Addr) -> u32 { board(|b| b.delays.iter().find(|d| d.0 == address).map_or(0, |d| d.1)) }
/// What has become of a pick.
pub enum Answer { In(Ipv4Addr), Failed(&'static str) }
/// `pick` counts picks and changes of mind: what is about an earlier one is no news.
#[derive(Default)]
struct Board { pick: u32, ask: bool, answer: Option<Answer>, message: Option<&'static str>, gone: Vec<Ipv4Addr>, delays: Vec<(Ipv4Addr, u32)> }
fn board<T>(f: impl FnOnce(&mut Board) -> T) -> T {
    static BOARD: Mutex<Option<Board>> = Mutex::new(None);
    f(BOARD.lock().unwrap().get_or_insert_default())
}
fn hash(text: &str) -> u64 { use std::hash::{DefaultHasher, Hash, Hasher}; let mut h = DefaultHasher::new(); text.hash(&mut h); h.finish() }
/// Not just a sentence with the name of the game in it, but an invite that is damaged.
fn like_an_invite(text: &str) -> bool {
    text.to_ascii_uppercase().match_indices("CONQUEST").any(|(at, word)| text.as_bytes()[at + word.len()..].iter().take_while(|b| b.is_ascii_alphanumeric()).count() >= 40)
}
/// `free`: a message could be shown now.
pub fn news(free: bool) -> News {
    board(|b| News { ask: std::mem::take(&mut b.ask), answer: b.answer.take(), message: if free { b.message.take() } else { None }, gone: b.gone.clone() })
}

// ---- the thread ----

struct Pick { number: u32, address: Ipv4Addr, since: Instant, full: Option<Instant>, inside: Option<Instant> }
/// An invite, its place in the list, and what stands there until its host has answered:
/// nothing, if it is not the one that the player has just copied. Since when it has failed.
struct Followed { address: Ipv4Addr, code: String, name: &'static str, failed: Option<Instant>, tries: u32 }
/// Then it is tried again: perhaps the host was not quite ready. After two such tries only
/// once a minute, and not for ever: an invite can name any address, and nobody is to get
/// packets without end because somebody else has copied it.
const TRY_AGAIN: Duration = Duration::from_secs(15);
const RARELY: Duration = Duration::from_secs(60);
const TRIES: u32 = 7;
/// So many games of the public list: the game shows 32, and there are others.
const OF_PUBLIC: usize = 20;
struct List { games: Games, settings: Settings, public: Option<tunnel::Public>, open: bool, followed: Vec<Followed>, pick: Option<Pick>, seen: Vec<Ipv4Addr> }
/// What outlasts the list: invites that have led to a game, those whose game is over, a
/// damaged one that the player has been told about (only its hash), and those that led to a match at first:
/// for a campaign that follows it the host has another one.
#[derive(Default)]
struct Memory { good: Vec<String>, over: Vec<String>, spoiled: u64, matches: Vec<String>, campaigns: Vec<Campaign>, /** What he has read of the public list that is not there: once is enough. */ no_public: Option<&'static str>, /** He knows that the hosts of public games are strangers. */ strangers: bool }
/// A campaign for two that was open: its invite works on when the host opens it again
/// (`campaign`). Its place in the list, and when it was looked for last.
struct Campaign { code: String, address: Ipv4Addr, tried: Instant, tries: u32 }
/// So often a campaign is looked for again: its host was there once, so longer than an invite.
const CAMPAIGN_TRIES: u32 = 30;

/// Found once: the host has said how many places there are.
fn found(e: &Entry) -> bool { e.places > 0 }
/// No game to join any more. Why an invite has led nowhere stays in the list, and so does
/// a game that has refused the player.
fn over(e: &Entry) -> bool {
    match &e.state {
        Some(State::Ended(Problem::HostClosed { .. } | Problem::Removed { .. })) => true,
        Some(State::Ended(_)) => e.source == Source::Invite && found(e),
        _ => false,
    }
}

/// Why the clipboard is read: the list opens, he has copied something, or he wants to see
/// what is new.
#[derive(Clone, Copy, PartialEq)]
enum Why { Opened, Copied, Asked }

impl List {
    /// As the launcher joins, with the same settings.
    fn start(profile: &str, words: Words) -> Result<Self, Problem> {
        let base = match online::mode() {
            // In this program the places are only names: there may be more than in a test with sockets.
            Mode::Test(first) => { let mut s = Settings::on_this_pc(first); s.local.places = 60; s }
            _ => Settings::default(),
        };
        let file = hosting::file();
        let settings = Settings {
            name: hosting::name(hosting::get(&hosting::read(&file), "name").unwrap_or(""), profile), version: hosting::VERSION.into(), build: hosting::build(), inside: net::connect_inside(), key: hosting::key(&file),
            notify: Some(Arc::new(look_soon)), log: Some(Arc::new(|line: &str| log(format!("connection: {line}")))), ..base
        };
        Ok(Self { games: Games::open(settings.clone(), words)?, settings, public: None, open: false, followed: Vec::new(), pick: None, seen: Vec::new() })
    }
    fn shown(&mut self, on: bool) {
        self.open = on;
        if !on { self.give_up(); }
        self.seen.clear();
        // Whoever looks at the list is in no game, also if that has ended without a goodbye.
        if on { for e in self.games.all().iter().filter(|e| matches!(e.state, Some(State::In | State::Entering | State::Silent(_)))) { self.games.leave(e.address); } }
        self.public = None;
        if on && let Some(server) = online::server() {
            // The library that looks for games does not need the game itself.
            match tunnel::Public::look(Settings { inside: None, ..self.settings.clone() }, &server) {
                Ok(p) => self.public = Some(p),
                Err(p) => log(format!("joining: no public list: {}", p.kind())),
            }
        }
        if let Err(p) = self.games.search_home(on, ask()) { log(format!("joining: no search at home: {}", p.kind())); }
    }
    /// Follows the invite that the player has copied, and those that were good before.
    fn follow(&mut self, m: &mut Memory, why_now: Why) {
        // An invite that he copies again is one that he wants to try again.
        let by_hand = why_now != Why::Opened;
        let mut all: Vec<(String, bool)> = m.good.iter().map(|g| (g.clone(), false)).collect();
        for c in &mut m.campaigns {
            if self.followed.iter().any(|f| f.code == c.code) { continue; }
            self.games.forget(c.address);
            (c.tried, c.tries) = (Instant::now(), 0);
            if !m.good.contains(&c.code) { all.push((c.code.clone(), false)); }
        }
        if let Some(text) = clipboard::invite() {
            match Invite::read(&text) {
                Ok(i) => {
                    let code = i.code();
                    if by_hand { m.over.retain(|o| *o != code); }
                    if !m.over.contains(&code) { all.retain(|a| a.0 != code); all.push((code, true)); }
                }
                Err(Wrong::NotACode) => {}
                // Once is enough, unless he asks again.
                Err(w) => if like_an_invite(&text) && (why_now == Why::Asked || m.spoiled != hash(&text)) {
                    log("joining: the copied invite is damaged");
                    board(|b| b.message = Some(why(&if w == Wrong::Newer { Problem::NewerInvite } else { Problem::Incomplete })));
                    m.spoiled = hash(&text);
                },
            }
        }
        for (code, copied) in all {
            let now = self.games.all();
            let failed = |f: &Followed| now.iter().find(|e| e.address == f.address).is_none_or(|e| matches!(e.state, Some(State::Ended(_))));
            if self.followed.iter().any(|f| f.code == code && !(by_hand && failed(f))) { continue; }
            // One invite without a game in the list is enough: the newest.
            if copied { for f in self.followed.extract_if(.., |f| failed(f)) { self.games.forget(f.address); } }
            // A game that this PC has just hosted may hold some of the places for two more seconds.
            let Some(address) = (0..20).find_map(|_| self.games.invite(&code).ok()) else { log("joining: the invite could not be followed"); continue };
            let name = if copied { LOOKING } else { "" };
            if copied { self.games.call(address, row(name)); }
            self.followed.push(Followed { address, code, name, failed: None, tries: 0 });
        }
    }
    fn picked(&mut self, number: u32, address: Ipv4Addr) {
        self.give_up();
        log("joining: a game is picked");
        self.pick = Some(Pick { number, address, since: Instant::now(), full: None, inside: None });
        if let Err(p) = self.games.join(address) { self.answer(Err(why(&p))); }
    }
    fn give_up(&mut self) { if let Some(p) = self.pick.take() { log("joining: given up"); self.games.leave(p.address); } }
    fn answer(&mut self, how: Result<(), &'static str>) {
        let Some(p) = self.pick.take() else { return };
        log(format!("joining: after {} ms: {}", p.since.elapsed().as_millis(), how.err().unwrap_or("there is a place")));
        if how.is_err() { self.games.leave(p.address); }
        board(|b| if b.pick == p.number { b.answer = Some(how.map_or_else(Answer::Failed, |()| Answer::In(p.address))); });
    }
    fn look(&mut self, m: &mut Memory) {
        if self.open {
            // Those with free places come first. Another version could not be joined.
            let mut all: Vec<Public> = self.public.iter().flat_map(|p| p.games()).filter(|g| g.version == self.settings.version).map(|g| (g.game, g.players, g.places, g.invite)).collect();
            all.extend(pretended());
            all.truncate(OF_PUBLIC);
            self.games.public(&all);
            // What the player does himself comes first.
            if self.pick.is_none() && let Some(line) = self.public.as_ref().and_then(no_public).filter(|l| m.no_public != Some(*l))
                && board(|b| { let free = b.answer.is_none() && b.message.is_none(); if free { b.message = Some(line); } free }) {
                m.no_public = Some(line);
                log(format!("joining: no public list: the server {}", if line == LIST_VERSION { "is of another version" } else { "does not answer" }));
            }
            if !m.strangers && !all.is_empty() && self.pick.is_none() { m.strangers = board(|b| { let free = b.answer.is_none() && b.message.is_none(); if free { b.message = Some(STRANGERS); } free }); }
            // He has gone to his friend's message and come back.
            if clipboard::changed() { self.follow(m, Why::Copied); }
            // The host may have opened his campaign again.
            for c in &mut m.campaigns {
                if c.tries >= CAMPAIGN_TRIES || c.tried.elapsed() < if c.tries < 2 { TRY_AGAIN } else { RARELY } || self.followed.iter().any(|f| f.code == c.code) { continue; }
                self.games.forget(c.address);
                c.tried = Instant::now();
                c.tries += 1;
                if let Ok(address) = self.games.invite(&c.code) { self.followed.push(Followed { address, code: c.code.clone(), name: "", failed: None, tries: 0 }); }
            }
        }
        let open = self.open;
        let all = self.games.all();
        let games = &self.games;
        self.followed.retain_mut(|f| {
            let Some(e) = all.iter().find(|e| e.address == f.address) else { return false };
            if found(e) && !m.good.contains(&f.code) { m.good.push(f.code.clone()); }
            // Between two games the host names no mode.
            match e.game.mode.as_str() {
                "" => {}
                "Campaign" if found(e) && !m.matches.contains(&f.code) => match m.campaigns.iter_mut().find(|c| c.code == f.code) {
                    Some(c) => (c.address, c.tries) = (f.address, 0),
                    None => m.campaigns.push(Campaign { code: f.code.clone(), address: f.address, tried: Instant::now(), tries: 0 }),
                },
                _ => if found(e) && !m.matches.contains(&f.code) && !m.campaigns.iter().any(|c| c.code == f.code) { m.matches.push(f.code.clone()); },
            }
            let end = match &e.state { Some(State::Ended(p)) => Some(p), _ => None };
            if end.is_some() && (found(e) || f.name.is_empty()) {
                m.good.retain(|g| *g != f.code);
                // A host makes a new invite for each game, but not for each campaign.
                if let Some(Problem::Removed { .. } | Problem::OldInvite) = end { m.campaigns.retain(|c| c.code != f.code); }
                match m.campaigns.iter_mut().find(|c| c.code == f.code) {
                    Some(c) => c.tried = Instant::now(),
                    None => if let Some(Problem::HostClosed { .. } | Problem::Removed { .. } | Problem::OldInvite) = end { m.over.push(f.code.clone()); },
                }
                if !found(e) { games.forget(f.address); }
                return false;
            }
            if f.name.is_empty() { return true; }
            match (end, f.failed) {
                (Some(p), None) => { (f.name, f.failed) = (unanswered(p), Some(Instant::now())); games.call(f.address, row(f.name)); }
                (Some(Problem::NoAnswer | Problem::NoNetwork), Some(t)) if open && f.tries < TRIES && t.elapsed() > if f.tries < 2 { TRY_AGAIN } else { RARELY } => { f.failed = None; f.tries += 1; games.again(f.address); }
                _ => {}
            }
            true
        });
        let there: Vec<Ipv4Addr> = all.iter().filter(|e| !over(e)).map(|e| e.address).collect();
        for a in &there { if !self.seen.contains(a) { self.seen.push(*a); } }
        let gone: Vec<Ipv4Addr> = self.seen.iter().filter(|a| !there.contains(a)).copied().collect();
        // Less than one is none for the game.
        let delays = all.iter().filter_map(|e| Some((e.address, e.delay?.max(1)))).collect();
        board(|b| (b.gone, b.delays) = (gone, delays));
        // A host in the game may choose the battlefield when others are there already, and another
        // one after it.
        if !self.open && self.pick.is_none() {
            for e in all.iter().filter(|e| e.state == Some(State::In) && levels::same(e.game.files, levels::of(&e.game.map, look_soon)) == Some(false)) {
                log(format!("joining: other files for {} than the host has: out of the game", e.game.map));
                // First the reason: the box may come at once.
                *LEFT.lock().unwrap() = Some(other_files(e));
                self.games.leave(e.address);
            }
        }
        let Some(p) = &mut self.pick else { return };
        let Some(e) = all.iter().find(|e| e.address == p.address) else { return self.answer(Err(ENDED)) };
        // All places are taken: the library would wait for one. What it knows may be a moment old.
        let full = e.state == Some(State::Entering) && e.players >= e.places;
        if !full { p.full = None; }
        // An older host does not tell whether his game is open: the game itself will find out.
        let inside = e.state == Some(State::In) && match e.open { Some(open) => open, None => p.inside.get_or_insert_with(Instant::now).elapsed().as_millis() > 1500 };
        // A host in a launcher may have to say yes first, and he may be in a battle.
        let late = p.since.elapsed().as_secs() >= if e.asked { 90 } else { 15 };
        // With other files the two games would not show the same battle.
        let same = levels::same(e.game.files, levels::of(&e.game.map, look_soon));
        match &e.state {
            _ if inside && same == Some(false) => { let why = other_files(e); self.answer(Err(why)) },
            _ if inside && (same == Some(true) || late) => self.answer(Ok(())),
            _ if inside => {}
            Some(State::Ended(p)) => self.answer(Err(why(p))),
            _ if full && p.full.get_or_insert_with(Instant::now).elapsed().as_millis() > 1200 => self.answer(Err(FULL)),
            Some(State::In) if late => self.answer(Err(NOT_YET)),
            _ if late => self.answer(Err(if e.asked { NOT_LET_IN } else { SILENT })),
            _ => {}
        }
    }
}

fn work(orders: Receiver<Order>) {
    let (mut list, mut memory): (Option<List>, Memory) = Default::default();
    // The list is open, but there is nothing behind it yet: it is tried again each second.
    let mut wanted: Option<(String, Words)> = None;
    loop {
        if let Some((profile, words)) = &wanted {
            match List::start(profile, words.clone()) {
                Ok(l) => { list = Some(l); wanted = None; }
                Err(p) => log(format!("joining: no list: {}", p.kind())),
            }
            if let Some(l) = &mut list { l.shown(true); l.follow(&mut memory, Why::Opened); board(|b| b.ask = true); l.look(&mut memory); }
        }
        let wait = if wanted.is_some() { Some(Duration::from_secs(1)) } else { list.as_ref().map(|l| Duration::from_millis(if l.pick.is_some() { 100 } else { 1000 })) };
        let next = match wait { Some(t) => orders.recv_timeout(t), None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        match next {
            Ok(Order::Open(profile, words)) => match &mut list {
                Some(l) => { l.shown(true); l.follow(&mut memory, Why::Opened); board(|b| b.ask = true); }
                None => { wanted = Some((profile, words)); continue; }
            },
            Ok(Order::Refresh) => if let Some(l) = &mut list { l.follow(&mut memory, Why::Asked); },
            Ok(Order::Close) => { wanted = None; if let Some(l) = &mut list { l.shown(false); } }
            Ok(Order::Pick(number, address)) => match &mut list { Some(l) => l.picked(number, address), None => board(|b| b.answer = Some(Answer::Failed(ENDED))) },
            Ok(Order::Cancel) => if let Some(l) = &mut list { l.give_up(); },
            Ok(Order::Room(done)) => {
                wanted = None;
                // The others are told beside this thread: a goodbye takes some milliseconds.
                if list.take().is_some_and(|l| l.games.all().iter().any(|e| e.state.is_some())) { std::thread::sleep(Duration::from_millis(60)); }
                let _ = done.send(());
            }
            Ok(Order::Look) => NEWS.store(false, Relaxed),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if let Some(l) = &mut list { l.look(&mut memory); }
        if list.as_ref().is_some_and(|l| l.open) { board(|b| if b.message.is_none() { b.message = left(); }); }
        // Nobody looks at it, and the game is not connected through it.
        if list.as_ref().is_some_and(|l| !l.open && l.games.with_current(|_| ()).is_none()) { list = None; }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn damaged_or_just_talk() {
        assert!(!like_an_invite("Conquest is back and here is the link to the game that we all have been waiting for"));
        assert!(!like_an_invite("CONQUEST") && !like_an_invite(""));
        let code = Invite { host: [7; 32], secret: [9; 16], addresses: vec![], server: None }.code();
        assert!(like_an_invite(&code) && like_an_invite(&format!("come and play: {}...", &code[..60].to_lowercase())));
    }
    /// The game's box shows about 80 letters in a line, and only plain ones.
    #[test]
    fn what_the_box_says() {
        let host = String::new;
        for p in [Problem::Full, Problem::HostClosed { host: host() }, Problem::NoAnswer, Problem::OldInvite, Problem::NoServer, Problem::Declined { host: host() }, Problem::OtherLauncher { host: host(), newer: true }, Problem::OtherGame { host: host(), theirs: Default::default(), yours: Default::default() }, Problem::Removed { host: host() },
            Problem::Lost { host: host() }, Problem::NoNetwork, Problem::Incomplete, Problem::NewerInvite, Problem::NotAnInvite, Problem::SecondCopy, Problem::Other(host()), Problem::Crowd, Problem::ServerVersion] {
            assert!(why(&p).is_ascii() && why(&p).len() <= 80 && unanswered(&p).len() <= 28, "{p:?}");
        }
        for l in [NOT_YET, NOT_LET_IN, OTHER_FILES, MAY_TRY, LIST_VERSION, LIST_SILENT] { assert!(l.is_ascii() && l.len() <= 80, "{l}"); }
        assert_eq!((row(LOOKING).map.as_str(), row(unanswered(&Problem::NoAnswer)).map.as_str()), (NOT_OPEN, UNKNOWN));
    }
}
