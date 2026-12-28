//! Several games side by side in the game's own server list, for a game that has this
//! library inside (`Settings::inside`). Each gets an address of its own. Those from the
//! home network and the public list are only described there; the connection is made
//! when the game sends its first packet to that address. Only an invite, which says
//! nothing about the game, is followed at once.
use crate::frames::{PLAY, SEARCH};
use crate::guest::{Guest, State};
use crate::inside::Inside;
use crate::invite::Invite;
use crate::shown::{Shown, is_wish};
use crate::{Game, Home, Problem, Settings, Stop, now};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, Weak};

/// The game's own words for a map and a mode: hash of the mode's text, of the map's
/// file name and of the map's text. None: this game does not have them.
pub type Describe = Arc<dyn Fn(&Game) -> Option<[u32; 3]> + Send + Sync>;
/// `Describe` gets this instead of a map when the host is there, but not his game.
pub const NOT_OPEN: &str = "?";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source { Invite, Home, Public }

/// A game to join. In the game's list it stands under `address`.
#[derive(Debug, Clone)]
pub struct Entry {
    pub address: Ipv4Addr,
    pub source: Source,
    pub game: Game,
    pub players: usize,
    pub places: usize,
    /// There and back, in milliseconds. None: not known yet.
    pub delay: Option<u32>,
    /// Whether the host's game can be joined now. None: not known, it may be worth a try.
    pub open: Option<bool>,
    /// The host's player has been asked and has to say yes first: `state` stays
    /// `Entering` for as long as he takes.
    pub asked: bool,
    pub state: Option<State>,
}

struct Item { host: [u8; 32], address: Ipv4Addr, source: Source, invite: String, game: Game, players: usize, places: usize, delay: Option<u32>, probe: Probe, seen: u64, ended: Option<u64>, how: How }
enum How { Described(Arc<Inside>), Connected(Arc<Guest>) }
/// A short connection to a game of the public list, only to learn its delay: nobody else can tell it.
enum Probe { Since(u64), Runs(u64, Guest) }
/// So many at once, each for so long at most, and again after so many milliseconds.
const PROBES: usize = 4;
const PROBE: u64 = 4000;
const PROBE_EVERY: u64 = 60_000;
/// A place that `join` has got waits so long for the game's first packet.
pub(crate) const KEPT: u64 = 30_000;

/// The list of games. The game's `GamePort` in `Settings::inside` is needed.
pub struct Games { inner: Arc<Inner> }
struct Inner {
    s: Settings,
    describe: Describe,
    home: Mutex<Option<Home>>,
    items: Mutex<Vec<Item>>,
    /// The game's last search: its list takes answers to it at any later time too.
    question: Mutex<Option<(Vec<u8>, u64)>>,
    last_place: Mutex<u32>,
    /// Hears the searches, also while no game is known.
    ear: Arc<Inside>,
    stop: Stop,
}
/// More than the game's list can show (32) are of no use.
const MOST: usize = 32;

impl Games {
    pub fn open(s: Settings, describe: Describe) -> Result<Self, Problem> {
        if s.inside.is_none() { return Err(Problem::Other("The list of games needs the game in the same program.".into())); }
        // Behind the address that stands for all guests of a host.
        let ear = Inside::open(&s, Ipv4Addr::from(u32::from(s.local.everybody()) + 1)).map_err(|_| Problem::SecondCopy)?;
        let inner = Arc::new(Inner { ear, s, describe, home: Mutex::default(), items: Mutex::default(), question: Mutex::default(), last_place: Mutex::new(u32::MAX), stop: Stop::default() });
        let me = Arc::downgrade(&inner);
        inner.ear.carry(move |p| if p[0] == SEARCH && let Some(me) = me.upgrade() && me.question.lock().unwrap().replace((p[1..].to_vec(), now())).is_none() { me.stop.poke(); })?;
        let new = Self { inner };
        let me = new.inner.clone();
        crate::thread("tunnel games", move || while !me.stop.wait(1000) { me.tick(); })?;
        Ok(new)
    }
    /// While the page with the list is open: searches the home network. `ask`: as in `Home::look`.
    pub fn search_home(&self, on: bool, ask: Option<Vec<SocketAddr>>) -> Result<(), Problem> {
        let mut h = self.inner.home.lock().unwrap();
        if !on { *h = None; } else if h.is_none() { *h = Some(Home::look(self.inner.s.clone(), ask)?); }
        Ok(())
    }
    /// Follows an invite. The game stands in the list as soon as the host has answered.
    pub fn invite(&self, text: &str) -> Result<Ipv4Addr, Problem> {
        let i = Invite::read(text).map_err(|w| match w { crate::Wrong::NotACode => Problem::NotAnInvite, crate::Wrong::Mistyped => Problem::Incomplete, crate::Wrong::Newer => Problem::NewerInvite })?;
        self.inner.put(i.host, Source::Invite, i.code(), Game::default(), 0, 0, None)
    }
    /// The public list as it is now: the game, players, places and invite of each.
    pub fn public(&self, all: &[(Game, usize, usize, String)]) {
        let mut there = Vec::new();
        for (game, players, places, invite) in all { if let Ok(i) = Invite::read(invite) { there.push(i.host); let _ = self.inner.put(i.host, Source::Public, i.code(), game.clone(), *players, *places, None); } }
        // What is not in it any more is over.
        for i in self.inner.items.lock().unwrap().iter_mut().filter(|i| i.source == Source::Public && !there.contains(&i.host)) { i.seen = 0; }
    }
    /// What the list shows of an invite's game as long as its host has not answered.
    pub fn call(&self, address: Ipv4Addr, game: Game) {
        for i in self.inner.items.lock().unwrap().iter_mut().filter(|i| i.address == address) { i.game = game.clone(); }
        self.inner.stop.poke();
    }
    /// The player has chosen this game: connects, and asks for a place before the game
    /// itself does. `all` tells how far that is; from `State::In` on the game may send its
    /// first packet. A game that has ended is looked for again.
    pub fn join(&self, address: Ipv4Addr) -> Result<(), Problem> {
        let g = {
            let mut items = self.inner.items.lock().unwrap();
            let i = items.iter_mut().find(|i| i.address == address).ok_or(Problem::HostClosed { host: String::new() })?;
            if !matches!(&i.how, How::Connected(g) if !matches!(g.state(), State::Ended(_))) { self.inner.follow(i)?; }
            let How::Connected(g) = &i.how else { return Ok(()) };
            g.clone()
        };
        // Not while the list is locked: whoever hears of it may ask for the list at once.
        g.reserve(KEPT);
        Ok(())
    }
    /// Looks once more for the host of a game whose connection has ended.
    pub fn again(&self, address: Ipv4Addr) {
        if let Some(i) = self.inner.items.lock().unwrap().iter_mut().find(|i| i.address == address && i.ended()) { let _ = self.inner.follow(i); }
    }
    /// He has changed his mind, or there is no place: out again. The game stays in the list.
    pub fn leave(&self, address: Ipv4Addr) {
        let g = self.inner.items.lock().unwrap().iter().find(|i| i.address == address).and_then(|i| match &i.how { How::Connected(g) => Some(g.clone()), _ => None });
        let Some(g) = g else { return };
        g.leave();
        drop(g);
        // Refused: another version, or no answer. But the game is there.
        let mut items = self.inner.items.lock().unwrap();
        if let Some(i) = items.iter_mut().find(|i| i.address == address) && i.source != Source::Invite && i.ended() && !i.over() { let _ = self.inner.back(i); }
    }
    /// Takes a game out of the list.
    pub fn forget(&self, address: Ipv4Addr) {
        let mut items = self.inner.items.lock().unwrap();
        if let Some(n) = items.iter().position(|i| i.address == address) { items.remove(n).end(); }
    }
    pub fn all(&self) -> Vec<Entry> {
        self.inner.items.lock().unwrap().iter().map(Item::entry).collect()
    }
    /// The connection the game uses now, for the list of players and messages.
    pub fn with_current<T>(&self, look: impl FnOnce(&Guest) -> T) -> Option<T> {
        let g = self.inner.items.lock().unwrap().iter().find_map(|i| match &i.how { How::Connected(g) if g.busy() => Some(g.clone()), _ => None });
        g.map(|g| look(&g))
    }
}
impl Drop for Games {
    fn drop(&mut self) {
        self.inner.stop.now();
        self.inner.ear.close();
        *self.inner.home.lock().unwrap() = None;
        for i in std::mem::take(&mut *self.inner.items.lock().unwrap()) { i.end(); }
    }
}
impl Item {
    fn ended(&self) -> bool { matches!(&self.how, How::Connected(g) if matches!(g.state(), State::Ended(_))) }
    /// By the host's own word there is nothing to join any more.
    fn over(&self) -> bool { matches!(&self.how, How::Connected(g) if matches!(g.state(), State::Ended(Problem::HostClosed { .. } | Problem::Removed { .. } | Problem::OldInvite))) }
    fn entry(&self) -> Entry {
        let mut e = Entry { address: self.address, source: self.source, game: self.game.clone(), players: self.players, places: self.places, delay: self.delay, open: None, asked: false, state: None };
        if let How::Connected(g) = &self.how {
            (e.state, e.open, e.asked) = (Some(g.state()), g.is_open(), g.asked());
            if let Some(f) = g.found() { (e.game, e.players, e.places, e.delay) = (f.game, f.players, f.places, f.delay.or(self.delay)); }
        }
        e
    }
    /// Beside the caller: a goodbye takes some milliseconds, and he may be the game.
    fn end(self) {
        if let Probe::Runs(_, g) = self.probe { aside(g); }
        self.how.end();
    }
}
/// Without a thread for it the caller says the goodbye after all.
fn aside(g: impl Send + 'static) { let _ = crate::thread("tunnel end", move || drop(g)); }
impl How { fn end(self) { match self { How::Described(i) => i.close(), How::Connected(g) => { g.hide(); aside(g); } } } }
impl Item {
    /// One step towards the delay. `free`: a new probe may begin. True: one is under way.
    fn probe(&mut self, s: &Settings, free: bool) -> bool {
        match &self.probe {
            Probe::Runs(t, g) => {
                let delay = g.found().and_then(|f| f.delay);
                if delay.is_none() && now() < t + PROBE && !matches!(g.state(), State::Ended(_)) { return true; }
                self.delay = delay;
                if let Probe::Runs(_, g) = std::mem::replace(&mut self.probe, Probe::Since(now())) { aside(g); }
            }
            Probe::Since(t) if free && now() > t + if self.delay.is_some() { PROBE_EVERY } else { PROBE_EVERY / 4 } => {
                // As somebody else each time: hosts need not know who looks at the list, and this
                // connection is in nobody's way if the player joins meanwhile. Without a name:
                // then the host does not hear that somebody with another version could not join.
                let s = Settings { name: String::new(), key: crate::Key::new(), notify: None, log: None, ..s.clone() };
                self.probe = Guest::look(&self.invite, s).map_or(Probe::Since(now()), |g| Probe::Runs(now(), g));
                return matches!(self.probe, Probe::Runs(..));
            }
            _ => {}
        }
        false
    }
}

impl Inner {
    fn put(self: &Arc<Self>, host: [u8; 32], source: Source, invite: String, game: Game, players: usize, places: usize, delay: Option<u32>) -> Result<Ipv4Addr, Problem> {
        let mut items = self.items.lock().unwrap();
        // A step that was under way when the list was closed.
        if self.stop.is() { return Err(Problem::Other(String::new())); }
        if let Some(i) = items.iter_mut().find(|i| i.host == host) {
            if source == Source::Invite {
                i.source = source;
                // It stands in the list already: there it stays, but the invite knows more ways.
                if i.ended() || matches!(i.how, How::Described(_)) { (i.invite, i.seen) = (invite, now()); self.follow(i)?; }
            // At home the way is shorter than by the public list.
            } else if source == Source::Home || i.source == Source::Public {
                // The host has ended his game, and this is his next one; or the connection was lost, and
                // whoever wanted to know has seen it.
                if i.ended() && if i.over() { i.invite != invite } else { i.ended.is_some_and(|t| now() > t + 2000) } { self.back(i)?; i.source = source; }
                (i.invite, i.game, i.players, i.places, i.seen) = (invite, game, players, places, now());
                i.delay = delay.or(i.delay);
                if i.source != Source::Invite { i.source = source; }
            }
            return Ok(i.address);
        }
        // Each needs an address of its own.
        if items.len() >= MOST.min(self.s.local.places.into()) {
            // An invite is a wish of its own; and the games at home come before those of strangers.
            let last = |s: Source| items.iter().rposition(|i| i.source == s && matches!(i.how, How::Described(_)));
            let Some(n) = (match source { Source::Invite => last(Source::Public).or_else(|| last(Source::Home)), Source::Home => last(Source::Public), Source::Public => None }) else { return Err(Problem::Full) };
            items.remove(n).end();
        }
        let address = {
            let mut last = self.last_place.lock().unwrap();
            let l = &self.s.local;
            // Another one each time: the game may still remember the last one's packets.
            loop { *last = last.wrapping_add(1) % u32::from(l.places); let a = Ipv4Addr::from(u32::from(l.others) + *last); if items.iter().all(|i| i.address != a) { break a; } }
        };
        let how = if source == Source::Invite { How::Connected(self.connect(&invite, address)?) } else { How::Described(self.described(address, host)?) };
        items.push(Item { host, address, source, invite, game, players, places, delay, probe: Probe::Since(0), seen: now(), ended: None, how });
        drop(items);
        // The game's list hears of it at once.
        self.stop.poke();
        self.s.changed();
        Ok(address)
    }
    fn connect(&self, invite: &str, address: Ipv4Addr) -> Result<Arc<Guest>, Problem> {
        let g = Guest::look(invite, Settings { local: crate::Local { others: address, ..self.s.local }, ..self.s.clone() })?;
        g.show()?;
        Ok(Arc::new(g))
    }
    fn described(self: &Arc<Self>, address: Ipv4Addr, host: [u8; 32]) -> Result<Arc<Inside>, Problem> {
        let i = Inside::open(&self.s, address).map_err(|_| Problem::SecondCopy)?;
        let me: Weak<Self> = Arc::downgrade(self);
        i.carry(move |p| if let Some(me) = me.upgrade() { me.from_game(&host, p) })?;
        Ok(i)
    }
    fn from_game(self: &Arc<Self>, host: &[u8; 32], packet: &[u8]) {
        let mut items = self.items.lock().unwrap();
        let Some(i) = items.iter_mut().find(|i| i.host == *host) else { return };
        if !matches!(i.how, How::Described(_)) { return; }
        if packet[0] == SEARCH { self.answer(&i.entry(), &packet[1..], 0); }
        if packet[0] == PLAY && is_wish(&packet[1..]) {
            // Else the game asks again in a second.
            if self.follow(i).is_err() { return; }
            let How::Connected(g) = &i.how else { return };
            let g = g.clone();
            drop(items);
            g.from_game(packet);
            self.s.changed();
        }
    }
    /// From a connection that has ended back to a description.
    fn back(self: &Arc<Self>, i: &mut Item) -> Result<(), Problem> {
        if let How::Connected(g) = &i.how { g.hide(); }
        let new = How::Described(self.described(i.address, i.host)?);
        std::mem::replace(&mut i.how, new).end();
        i.ended = None;
        Ok(())
    }
    /// From a description, or a connection that has ended, to a connection.
    fn follow(self: &Arc<Self>, i: &mut Item) -> Result<(), Problem> {
        match &i.how { How::Described(way) => way.close(), How::Connected(old) => old.hide() }
        match self.connect(&i.invite, i.address) {
            Ok(g) => {
                let old = std::mem::replace(&mut i.how, How::Connected(g));
                // A description is closed already, and its address is the connection's now.
                if matches!(old, How::Connected(_)) { old.end(); }
                i.ended = None;
                Ok(())
            }
            Err(p) => {
                self.s.say(format!("no connection to a game of the list: {}", p.kind()));
                if matches!(i.how, How::Described(_)) { i.how = How::Described(self.described(i.address, i.host)?); }
                Err(p)
            }
        }
    }
    /// In the words of this PC's game, for a game that cannot answer by itself.
    fn answer(&self, e: &Entry, q: &[u8], age: u64) {
        let not_open = (e.open == Some(false)).then(|| Game { map: NOT_OPEN.into(), ..e.game.clone() });
        let Some([mode_text, map, map_text]) = (self.describe)(not_open.as_ref().unwrap_or(&e.game)) else { return };
        let s = Shown { players: e.players.min(16) as u32, places: e.places.min(16) as u32, mode_text, map, map_text, add_ons: 0 };
        // Without a delay the game's list shows that it does not know it.
        if let Some(a) = s.answer(q, age, e.delay, self.s.local.game_port, &e.game.name) && let Some(g) = &self.s.inside { g.put(true, e.address, &a); }
    }
    fn tick(self: &Arc<Self>) {
        let near = self.home.lock().unwrap().as_ref().map(|h| h.games()).unwrap_or_default();
        for g in near { if let Ok(i) = Invite::read(&g.invite) { let _ = self.put(i.host, Source::Home, g.invite, g.game, g.players, g.places, g.delay); } }
        let q = self.question.lock().unwrap().clone();
        let mut items = self.items.lock().unwrap();
        let (mut n, mut probes, mut fewer) = (0, 0, false);
        while n < items.len() {
            let i = &mut items[n];
            if i.source == Source::Public && matches!(i.how, How::Described(_)) && i.probe(&self.s, probes < PROBES) { probes += 1; }
            let old = now() > i.seen + 10_000;
            let gone = match &i.how {
                // The home network has a memory of its own.
                How::Described(_) => old || i.source == Source::Home && now() > i.seen + 2500,
                // Its end stays readable for a moment; why an invite leads nowhere, for longer.
                How::Connected(g) => match g.state() {
                    State::Ended(_) if i.source == Source::Invite && g.found().is_none() => false,
                    State::Ended(_) => now() > *i.ended.get_or_insert_with(now) + 10_000,
                    _ => i.source != Source::Invite && !g.busy() && old,
                },
            };
            if gone { items.remove(n).end(); fewer = true; continue; }
            // The game's list shows what is new although it does not ask again.
            if let Some((q, at)) = &q {
                let age = now().saturating_sub(*at).max(1);
                let (itself, e) = (matches!(&i.how, How::Connected(g) if g.search_again(q, age)), i.entry());
                let over = matches!(&i.how, How::Connected(g) if g.found().is_some() && matches!(g.state(), State::Silent(_) | State::Ended(_)));
                if !itself && !over && !e.game.name.is_empty() { self.answer(&e, q, age); }
            }
            n += 1;
        }
        drop(items);
        // Whoever hears it may ask for the list at once.
        if fewer { self.s.changed(); }
    }
}
