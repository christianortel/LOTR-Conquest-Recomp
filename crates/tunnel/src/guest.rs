//! A guest's side: finds the host, and appears to the game as the host.
use crate::frames::*;
use crate::inside::{Alone, Inside};
use crate::invite::{Invite, Wrong};
use crate::link::Link;
use crate::meeting::{Meeting, by_server, channel};
use crate::problem::{Problem, later};
use crate::seal::{self, DEAD, Knock, Session};
use crate::shown::{Shown, is_goodbye, is_wish};
use crate::wire::{Wire, Wires};
use crate::{Game, LOST, Peer, Road, SILENT, Settings, Stop, now};
use meet::client::{Heard, Role, Status};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, RwLock};

/// How long the first search goes on.
const PATIENCE: u64 = 12_000;
/// A new knock after this time; until then the same one is repeated.
const KNOCK_EVERY: u64 = 2500;
/// So long the own game may say nothing, although it is in: it may load a level.
const LOADING: u64 = 60_000;
/// A direct way that loses this many percent is left, too.
const WORN: f32 = 20.0;
/// The same when the host is heard but answers no ping: then it does not hear this PC.
const UNHEARD: u64 = 5000;

/// The time in a knock, in microseconds. Each is later than the one before, also if
/// somebody or Windows puts the clock back meanwhile: the host ignores older ones.
fn stamp() -> u64 {
    static START: std::sync::OnceLock<(u64, std::time::Instant)> = std::sync::OnceLock::new();
    let (clock, since) = START.get_or_init(|| (std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64), std::time::Instant::now()));
    clock + since.elapsed().as_micros() as u64
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Trying all addresses of the invite.
    Looking,
    /// The host has answered; `found` tells about the game. Nobody is in yet.
    Found,
    /// `enter` was called. Stays like this while all places are taken, and goes on
    /// by itself when one becomes free, or while the host has to say yes (`asked`).
    Entering,
    /// The game's packets flow.
    In,
    /// In, but no sign of life from the host for so many seconds. Goes back to `In`
    /// if the connection comes back.
    Silent(u32),
    Ended(Problem),
}

/// What the invite leads to.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The host's name.
    pub host: String,
    pub game: Game,
    pub players: usize,
    pub places: usize,
    /// There and back, in milliseconds.
    pub delay: Option<u32>,
    /// In percent.
    pub loss: f32,
    pub road: Option<Road>,
}
impl Found {
    pub fn full(&self) -> bool { self.players >= self.places }
    /// In words for the player.
    pub fn quality(&self) -> &'static str {
        match self.delay {
            None => "Measuring the connection",
            Some(d) if d <= 60 && self.loss < 2.0 => "Good connection",
            Some(d) if d <= 130 && self.loss < 5.0 => "Playable connection",
            Some(_) => "Slow connection",
        }
    }
}

/// Whether an address from an invite or from a host may be tried. For a test on one PC
/// the outside world must stay out of it; otherwise nobody else decides what is sent
/// to the programs on this PC.
pub(crate) fn allowed(s: &Settings, to: IpAddr) -> bool {
    match s.outside {
        crate::Outside::Only(ip) if ip.is_loopback() => to.is_loopback(),
        crate::Outside::Through(_) => true,
        _ => !to.is_loopback(),
    }
}

/// The game in the own server list, and what the game wants.
#[derive(Default)]
struct List {
    /// The game's first packet lets the player in, its goodbye out again.
    by_itself: bool,
    /// `reserve`: until then the place is kept for the game although it says nothing.
    kept: u64,
    /// What the host's game says of itself, and when that came.
    shown: Option<(Shown, u64)>,
    /// The host tells whether its game is open. Older ones do not.
    told: bool,
    /// The first packet, until the host has made a place.
    held: Option<Vec<u8>>,
    /// The game's newest packet.
    active: u64,
}
struct Now { state: State, host: String, about: Option<About>, you: u32, lines: Vec<Line>, status: String, wants_in: bool, asked: bool, since: u64, told_status: bool }
/// The search for a better way than the present one.
#[derive(Default)]
struct Ways { punched: Vec<SocketAddr>, tries: u32, next: u64, /** Since when the direct way is used. */ since: u64, /** No direct way before this time, and how often one was bad. */ not_before: u64, bad: u32, /** The way in use when it was last looked at. */ used: Option<SocketAddr> }

struct Inner {
    s: Settings,
    wires: Wires,
    host: [u8; 32],
    secret: seal::Secret,
    /// From the invite, and those the host has told since.
    addresses: Mutex<Vec<SocketAddr>>,
    /// Nothing is sent there: it would reach every PC of a network.
    everybody: Vec<IpAddr>,
    ways: Mutex<Ways>,
    knocks: Mutex<Vec<Knock>>,
    /// The newest last. The one before it still receives what was on its way.
    links: RwLock<Vec<Arc<Link>>>,
    inside: Mutex<Option<(Arc<Inside>, Alone)>>,
    list: Mutex<List>,
    now: Mutex<Now>,
    stop: Stop,
}

/// A connection to a host, or the attempt. Ends with `stop` or when it is dropped.
pub struct Guest { inner: Arc<Inner> }

impl Guest {
    /// Starts looking for the host of this invite. Returns at once; an error means
    /// that the text is no usable invite or that this PC has no free port.
    pub fn look(invite: &str, s: Settings) -> Result<Self, Problem> {
        let i = Invite::read(invite).map_err(|w| match w { Wrong::NotACode => Problem::NotAnInvite, Wrong::Mistyped => Problem::Incomplete, Wrong::Newer => Problem::NewerInvite })?;
        let mut wires = Wires::open(&s.outside, s.port, 0)?;
        let may = s.clone();
        // The server need not know who asks: a key only for this time.
        wires.1 = i.server.map(|name| Meeting::new(name, seal::Key::new().private(), Role::Guest { host: i.host, tag: meet::words::tag(&i.secret) }, move |ip| allowed(&may, ip)));
        let everybody = if matches!(s.outside, crate::Outside::Everywhere) { crate::addresses::everybody(&crate::addresses::mine()) } else { Vec::new() };
        let addresses: Vec<SocketAddr> = i.addresses.into_iter().filter(|a| allowed(&s, a.ip()) && !everybody.contains(&a.ip())).collect();
        let inner = Arc::new(Inner {
            wires, host: i.host, secret: i.secret, addresses: Mutex::new(addresses), everybody, ways: Mutex::default(), knocks: Mutex::default(), links: RwLock::default(), inside: Mutex::default(), list: Mutex::default(),
            now: Mutex::new(Now { state: State::Looking, host: String::new(), about: None, you: 0, lines: Vec::new(), status: String::new(), wants_in: false, asked: false, since: now(), told_status: false }),
            stop: Stop::default(), s,
        });
        let new = Self { inner };
        for w in new.inner.wires.0.clone() {
            let me = new.inner.clone();
            crate::thread("tunnel outside", move || me.listen(&*w))?;
        }
        let me = new.inner.clone();
        crate::thread("tunnel clock", move || me.clock())?;
        Ok(new)
    }
    pub fn state(&self) -> State { self.inner.now.lock().unwrap().state.clone() }
    /// The host's player has been asked whether this one may come in, and has not
    /// answered yet: this is somebody from the home network without the invite.
    pub fn asked(&self) -> bool { let n = self.inner.now.lock().unwrap(); n.asked && n.state == State::Entering }
    /// What was found, from `State::Found` on. Kept up to date.
    pub fn found(&self) -> Option<Found> {
        let link = self.inner.link();
        let (delay, loss) = link.as_ref().map_or((None, 0.0), |l| l.health());
        let road = link.map(|l| self.inner.road(l.session.to()));
        let n = self.inner.now.lock().unwrap();
        n.about.as_ref().map(|a| Found { host: n.host.clone(), game: a.game.clone(), players: a.players.into(), places: a.most.into(), delay, loss, road })
    }
    /// Shows the host in the game's own server list, under `Local::others`. The game's
    /// first packet to it does what `enter` does, its goodbye what `leave` does.
    pub fn show(&self) -> Result<(), Problem> { self.inner.list.lock().unwrap().by_itself = true; self.open() }
    /// Out of the game, but still connected.
    pub fn leave(&self) { self.inner.leave(); }
    /// The game wants in or is in.
    pub fn busy(&self) -> bool { self.inner.now.lock().unwrap().wants_in }
    /// The game does not find the host any more: its address becomes free.
    pub(crate) fn hide(&self) { if let Some(x) = self.inner.inside.lock().unwrap().take() { x.0.close(); } }
    /// A packet as if the game had just sent it here.
    pub(crate) fn from_game(&self, packet: &[u8]) { self.inner.from_game(packet); }
    /// Answers a search of `age` milliseconds ago once more. False: the host's game has said nothing yet.
    pub(crate) fn search_again(&self, question: &[u8], age: u64) -> bool { self.inner.answer(question, age) }
    /// What `enter` does, for a game in the list: asks for a place before the game itself
    /// knocks, and keeps it for so many milliseconds until it does.
    pub(crate) fn reserve(&self, ms: u64) { self.inner.list.lock().unwrap().kept = now() + ms; self.inner.want_in(); }
    /// Whether the host's game answers searches, so that one can join it. None: not known.
    pub(crate) fn is_open(&self) -> Option<bool> { let l = self.inner.list.lock().unwrap(); l.told.then(|| l.shown.is_some_and(|s| s.1 + 8000 > now())) }
    /// The player wants in. May be called at once, before the host is found.
    pub fn enter(&self) -> Result<(), Problem> { self.open()?; self.inner.want_in(); Ok(()) }
    fn open(&self) -> Result<(), Problem> {
        let i = &self.inner;
        let mut inside = i.inside.lock().unwrap();
        if inside.is_none() {
            let (new, alone) = crate::inside::take_places(&i.s, i.s.local.others)?;
            let me = Arc::downgrade(i);
            new.carry(move |packet| if let Some(me) = me.upgrade() { me.from_game(packet); })?;
            *inside = Some((new, alone));
        }
        Ok(())
    }
    /// Everybody in the game, the host first. Empty until `State::In`.
    pub fn peers(&self) -> Vec<Peer> {
        let road = self.inner.link().map(|l| self.inner.road(l.session.to()));
        let n = self.inner.now.lock().unwrap();
        n.lines.iter().map(|l| Peer {
            id: l.id, you: l.id == n.you, name: l.name.clone(), status: l.status.clone(), address: (l.id == 0).then_some(self.inner.s.local.others),
            delay: (l.delay != u16::MAX).then_some(l.delay.into()), loss: l.loss.into(), silent: l.silent.into(), road: road.filter(|_| l.id == 0),
        }).collect()
    }
    /// What this player does, for the others' lists.
    pub fn set_status(&self, status: &str) {
        let mut n = self.inner.now.lock().unwrap();
        let new = clean(status, STATUS_LEN);
        if n.status != new { n.status = new; n.told_status = false; }
    }
    /// The value of CONQUEST_NET for the game: its own address, and the host's, so
    /// that the game's server list finds the host.
    pub fn game_net(&self) -> String { format!("{},{}", self.inner.s.local.game, self.inner.s.local.others) }
    /// The host as the game sees it: CONQUEST_START="join <this>".
    pub fn host_address(&self) -> Ipv4Addr { self.inner.s.local.others }
    pub fn stop(self) { drop(self); }
}
impl Drop for Guest {
    fn drop(&mut self) {
        let i = &self.inner;
        i.stop.now();
        if let Some(l) = i.link() { for _ in 0..3 { l.send(&i.wires, &[BYE, LEFT]); std::thread::sleep(std::time::Duration::from_millis(5)); } }
        if let Some(m) = &i.wires.1 { m.with(&i.wires, |c| c.bye()); }
        i.wires.close();
        if let Some(x) = i.inside.lock().unwrap().take() { x.0.close(); }
    }
}

impl Inner {
    fn may(&self, to: IpAddr) -> bool { allowed(&self.s, to) && !self.everybody.contains(&to) }
    fn link(&self) -> Option<Arc<Link>> { self.links.read().unwrap().last().cloned() }
    fn is_in(&self) -> bool { matches!(self.now.lock().unwrap().state, State::In | State::Silent(_)) }
    fn want_in(&self) {
        let mut n = self.now.lock().unwrap();
        if n.wants_in { return; }
        n.wants_in = true;
        if n.state == State::Found { n.state = State::Entering; }
        drop(n);
        self.stop.poke();
        self.s.changed();
    }
    fn leave(&self) {
        { let mut l = self.list.lock().unwrap(); (l.held, l.kept) = (None, 0); }
        let mut n = self.now.lock().unwrap();
        if !n.wants_in { return; }
        n.wants_in = false;
        if matches!(n.state, State::Entering | State::In | State::Silent(_)) { n.state = State::Found; }
        drop(n);
        self.stop.poke();
        self.s.changed();
    }
    /// A search is answered here: it costs the host nothing, however often it is repeated.
    fn answer(&self, question: &[u8], age: u64) -> bool {
        let delay = self.link().and_then(|l| l.health().0);
        let answer = {
            let n = self.now.lock().unwrap();
            let l = self.list.lock().unwrap();
            match (&n.about, l.shown) { (Some(a), Some((s, at))) if at + 8000 > now() && !matches!(n.state, State::Silent(_) | State::Ended(_)) => s.answer(question, age, delay, self.s.local.game_port, &a.game.name), _ => None }
        };
        let Some(a) = answer else { return false };
        if let Some(i) = &*self.inside.lock().unwrap() { i.0.give(SEARCH, &a); }
        true
    }
    /// First byte: from which port of the game.
    fn from_game(&self, packet: &[u8]) {
        if packet[0] == SEARCH && self.answer(&packet[1..], 0) { return; }
        if packet[0] == PLAY {
            let inside = self.is_in();
            let mut l = self.list.lock().unwrap();
            l.active = now();
            // It repeats this every second, five times; so the last one is enough.
            if l.by_itself && is_wish(&packet[1..]) && !inside { l.held = Some(packet.to_vec()); drop(l); return self.want_in(); }
        }
        if !self.is_in() { return; }
        if let Some(l) = self.link() { l.send(&self.wires, packet); }
        if packet[0] == PLAY && is_goodbye(&packet[1..]) && self.list.lock().unwrap().by_itself { self.leave(); }
    }
    fn set(&self, state: State) {
        let mut n = self.now.lock().unwrap();
        if n.state == state || matches!(n.state, State::Ended(_)) { return; }
        n.state = state;
        n.since = now();
        drop(n);
        self.s.changed();
    }
    fn end(&self, why: Problem) {
        // Without names: these lines may go into a report.
        self.s.say(format!("ended: {}", why.kind()));
        self.set(State::Ended(why));
        if let Some(x) = self.inside.lock().unwrap().take() { x.0.close(); }
    }

    fn listen(&self, wire: &dyn Wire) {
        crate::hurry();
        let (mut b, mut plain) = ([0u8; 2048], [0u8; 2048]);
        while let Ok((n, from)) = wire.receive(&mut b) {
            if self.stop.is() { break; }
            let p = &b[..n];
            let Some(m) = self.wires.1.as_ref().filter(|m| m.is(from)) else { self.packet(p, from, &mut plain); continue };
            match m.heard(&self.wires, p) {
                Heard::Packet { .. } => self.packet(&p[meet::seal::FROM..], by_server(0), &mut plain),
                Heard::Peer { at, .. } if self.may(at.ip()) => self.maybe(at),
                // The host can be reached by it from now on.
                Heard::News => { if m.ready() && self.link().is_none_or(|l| l.silence() > SILENT) { self.knock(false); } self.s.changed(); }
                _ => {}
            }
        }
    }
    fn packet(&self, p: &[u8], from: SocketAddr, plain: &mut [u8]) {
        match p.first() {
            Some(&seal::DATA) => {
                let link = Session::number(p).and_then(|n| self.links.read().unwrap().iter().find(|l| l.session.here == n).cloned());
                if let Some(link) = link && let Some(n) = link.session.open(p, from, plain) { self.said(&link, from, seal::Session::count(p), plain[0], &plain[1..n]); }
            }
            Some(&seal::WELCOME) => self.welcome(p, from),
            Some(&seal::REFUSAL) => {
                let why = self.knocks.lock().unwrap().iter().find_map(|k| k.refusal(p, &self.host));
                match why {
                    // A late one, while the connection has come back by itself.
                    Some(_) if self.link().is_some_and(|l| l.silence() <= SILENT) => {}
                    Some(seal::OLD_INVITE) => self.end(Problem::OldInvite),
                    Some(_) => self.end(Problem::OtherLauncher { host: String::new(), newer: p[1] > seal::VERSION }),
                    None => {}
                }
            }
            _ => {}
        }
    }

    fn welcome(&self, p: &[u8], from: SocketAddr) {
        // The first answer wins: it came the fastest way.
        let mut knocks = self.knocks.lock().unwrap();
        let Some((session, said)) = knocks.iter_mut().find_map(|k| k.welcome(p, from)) else { return };
        knocks.clear();
        drop(knocks);
        let Some(w) = Welcome::read(&said) else { return };
        self.now.lock().unwrap().host = w.name.clone();
        // As at the host: he may be one who lets everybody in.
        let own = clean(&self.s.version, 32);
        let differs = match (self.s.build, w.build) {
            (Some(yours), Some(theirs)) if theirs.id != yours.id => Some(Problem::OtherGame { host: w.name.clone(), theirs, yours }),
            (Some(_), Some(_)) => None,
            (Some(_), None) => Some(Problem::OtherLauncher { host: w.name.clone(), newer: false }),
            (None, _) if w.version == own => None,
            (None, theirs) => Some(Problem::OtherLauncher { host: w.name.clone(), newer: theirs.is_some() || later(&w.version, &own) }),
        };
        match w.verdict {
            Verdict::Come => if let Some(why) = differs { return self.end(why); },
            Verdict::Removed => return self.end(Problem::Removed { host: w.name }),
            Verdict::Version => return self.end(differs.unwrap_or(Problem::OtherLauncher { host: w.name, newer: true })),
            Verdict::Full => return self.end(Problem::Full),
            Verdict::Crowd => return self.end(Problem::Crowd),
            Verdict::Declined => return self.end(Problem::Declined { host: w.name }),
        }
        self.s.say(format!("the host has answered ({:?}{})", self.road(from), if from.is_ipv6() && channel(from).is_none() { ", IPv6" } else { "" }));
        let link = Arc::new(Link::new(session));
        let mut links = self.links.write().unwrap();
        links.push(link.clone());
        while links.len() > 2 { links.remove(0); }
        drop(links);
        self.now.lock().unwrap().told_status = false;
        // Tells the host that its answer has arrived.
        link.tick(&self.wires);
    }

    fn said(&self, link: &Arc<Link>, from: SocketAddr, count: u64, kind: u8, body: &[u8]) {
        link.settled.store(1, std::sync::atomic::Ordering::Relaxed);
        if !link.allows(kind) { return; }
        match kind {
            // In the game itself the list is answered here (`answer`): what the host says for it is dropped.
            SEARCH if self.s.inside.is_some() => {}
            PLAY | SEARCH => if self.is_in() && let Some(i) = &*self.inside.lock().unwrap() { i.0.give(kind, body); },
            PING | PONG => link.heard(&self.wires, kind, body),
            // The host's own attempt has come through, perhaps from a port that nobody
            // could know: back there it goes, too.
            TRY => { link.tried(); if channel(from).is_none() { self.maybe(from); link.send_to(&self.wires, from, &[TRY]); } },
            TRIED => {
                link.tried();
                let (now, new) = (self.road(link.session.to()), self.road(from));
                if new != Road::Relayed && (crate::now() >= self.ways.lock().unwrap().not_before || link.session.quiet() > DEAD) && (now == Road::Relayed || new == Road::Home && now != Road::Home) {
                    link.session.choose(from);
                    link.fresh_way();
                    self.ways.lock().unwrap().since = crate::now();
                    self.s.say(format!("now {new:?}"));
                    // The host follows the newest packet.
                    link.send(&self.wires, &[PING]);
                    self.s.changed();
                }
            }
            BYE => {
                let host = self.now.lock().unwrap().host.clone();
                self.end(match body.first() { Some(&REMOVED) => Problem::Removed { host }, Some(&CHANGED) => Problem::OldInvite, Some(&FULL) => Problem::Full, Some(&DECLINED) => Problem::Declined { host }, Some(&CROWD) => Problem::Crowd, _ => Problem::HostClosed { host } });
            }
            ABOUT => {
                let Some(a) = About::read(body) else { return };
                // The host may have moved; its old addresses stay worth a try.
                if !a.addresses.is_empty() {
                    let mut all = self.addresses.lock().unwrap();
                    let before = all.len();
                    for x in &a.addresses { if !all.contains(x) && crate::invite::can_be_a_pc(x) && self.may(x.ip()) && self.wires.0.iter().any(|w| w.reaches(*x)) { all.push(*x); } }
                    let new_ones = all.len() > before;
                    while all.len() > 16 { all.remove(0); }
                    drop(all);
                    if new_ones { self.ways.lock().unwrap().tries = 0; }
                }
                let mut n = self.now.lock().unwrap();
                if !link.describes(count) { return; }
                let entered = a.entered;
                let new = n.about.as_ref() != Some(&a);
                n.about = Some(a);
                let state = if entered && n.wants_in { State::In } else if n.wants_in { State::Entering } else { State::Found };
                drop(n);
                let inside = state == State::In;
                self.set(state);
                if inside && let Some(p) = self.list.lock().unwrap().held.take() { link.send(&self.wires, &p); }
                if new { self.s.changed(); }
            }
            LISTED => { let mut l = self.list.lock().unwrap(); (l.told, l.shown) = (true, Shown::read(body).map(|s| (s, now()))); }
            ASKED => {
                let new = body.first() == Some(&1);
                // The host may take his time: who has picked the game in the list waits as long.
                if new { let mut l = self.list.lock().unwrap(); if l.kept > 0 { l.kept = l.kept.max(now() + crate::games::KEPT); } }
                if std::mem::replace(&mut self.now.lock().unwrap().asked, new) != new { self.s.changed(); }
            }
            ROSTER => if let Some((you, lines)) = read_roster(body) {
                let mut n = self.now.lock().unwrap();
                (n.you, n.lines) = (you, lines);
                drop(n);
                self.s.changed();
            },
            _ => {}
        }
    }

    fn knock(&self, new: bool) {
        let mut knocks = self.knocks.lock().unwrap();
        if new || knocks.is_empty() {
            // The time makes a recorded knock worthless.
            let hello = Hello { time: stamp(), run: self.s.key.run, name: self.s.name.clone(), version: clean(&self.s.version, 32), build: self.s.build };
            knocks.push(Knock::new(&self.s.key, &self.host, &self.secret, &hello.write()));
            // A late answer to an earlier one is still good.
            if knocks.len() > 3 { knocks.remove(0); }
        }
        let packet = knocks.last().unwrap().packet.clone();
        drop(knocks);
        let last = self.link().map(|l| l.session.to());
        let mut all = self.addresses.lock().unwrap().clone();
        if let Some(l) = last && !all.contains(&l) && channel(l).is_none() { all.push(l); }
        if self.wires.1.as_ref().is_some_and(|m| m.ready()) { all.push(by_server(0)); }
        for a in all { self.wires.send(a, &packet); }
    }

    fn road(&self, to: SocketAddr) -> Road { Road::of(to, self.ways.lock().unwrap().punched.contains(&to)) }
    /// The host may be reached there.
    fn maybe(&self, at: SocketAddr) {
        let mut w = self.ways.lock().unwrap();
        // The server asks both sides again now and then, for the case that a router has changed its mind.
        if w.tries > 10 { (w.tries, w.next) = (0, 0); }
        if self.addresses.lock().unwrap().contains(&at) || w.punched.contains(&at) { return; }
        w.punched.push(at);
        if w.punched.len() > 8 { w.punched.remove(0); }
        (w.tries, w.next) = (0, 0);
    }
    /// From the server's way to a direct one, from any to the one at home, and back
    /// to the server's when the direct one breaks.
    fn find_a_way(&self, link: &Link, t: u64) {
        let Some(m) = &self.wires.1 else { return };
        let mut to = link.session.to();
        // The guest has followed the host to a new address: that way has not failed to answer yet.
        if self.ways.lock().unwrap().used.replace(to).is_some_and(|u| u != to) { link.fresh_way(); link.send(&self.wires, &[PING]); }
        let worn = link.worn() >= WORN;
        if channel(to).is_none() && (link.session.quiet() > DEAD || link.unheard() > UNHEARD || worn) && m.ready() {
            self.s.say(if worn { "the direct way loses too much" } else { "the direct way is broken" });
            // Single packets get through a bad way, too. Each time it is tried again later: if
            // the trouble is this home's own line, the server's way is no better.
            let mut w = self.ways.lock().unwrap();
            if t > w.since + 60_000 && !worn { w.bad = 0; }
            w.not_before = t + (if worn { 60_000 } else { 5000 } << w.bad.min(4));
            w.bad += 1;
            link.session.hold(w.not_before);
            drop(w);
            to = by_server(0);
            self.ways.lock().unwrap().used = Some(to);
            link.session.choose(to);
            link.fresh_way();
            link.send(&self.wires, &[PING]);
            self.ways.lock().unwrap().tries = 0;
            self.s.changed();
        }
        let now = self.road(to);
        let mut w = self.ways.lock().unwrap();
        if t < w.next || now != Road::Relayed && w.tries > 10 { return; }
        let all: Vec<SocketAddr> = self.addresses.lock().unwrap().iter().chain(&w.punched).copied().filter(|a| *a != to && (now == Road::Relayed || now != Road::Home && Road::of(*a, false) == Road::Home)).collect();
        w.tries += 1;
        // Both sides' packets have to cross: many at first.
        w.next = t + if w.tries <= 15 { 200 } else { 5000 };
        drop(w);
        for a in all { link.send_to(&self.wires, a, &[TRY]); }
    }

    fn clock(&self) {
        // It shares locks with the threads that carry packets: if it had to wait for the
        // processor while it holds one, they would wait too.
        crate::hurry();
        let (mut next_new, mut next_same, mut repeat) = (0, 0, 0);
        let (mut next_enter, mut next_poke) = (0, 0);
        let mut any = false;
        loop {
            let t = now();
            let link = self.link();
            let silence = link.as_ref().map_or(u64::MAX, |l| l.silence());
            if let Some(l) = &link { l.tick(&self.wires); self.find_a_way(l, t); }
            if let Some(m) = &self.wires.1 {
                if m.tick(&self.wires) { self.s.changed(); }
                if silence > 1500 && silence < u64::MAX && t >= next_poke { next_poke = t + 1000; m.with(&self.wires, |c| c.poke()); }
            }
            let (state, since, wants_in, host) = { let n = self.now.lock().unwrap(); (n.state.clone(), n.since, n.wants_in, n.host.clone()) };
            for t in self.wires.trouble() { self.s.say(t); }
            if let State::Ended(_) = state { break; }
            // Looking for the host: at the beginning, and again when it is silent.
            if silence > SILENT {
                if t >= next_new { self.knock(true); (next_new, repeat, next_same) = (t + KNOCK_EVERY, 1, t + 200); any = true; }
                else if t >= next_same { self.knock(false); repeat += 1; next_same = t + 200 * repeat * repeat; }
            } else { next_new = 0; }
            match state {
                State::Looking if t > since + PATIENCE => {
                    let nowhere = matches!(self.s.outside, crate::Outside::Everywhere) && crate::addresses::mine().is_empty();
                    let other = self.wires.1.as_ref().is_some_and(|m| m.status() == Status::Other);
                    let no_server = self.addresses.lock().unwrap().is_empty() && self.wires.1.as_ref().is_some_and(|m| !matches!(m.status(), Status::Ready(_)));
                    self.end(if any && nowhere { Problem::NoNetwork } else if no_server && other { Problem::ServerVersion } else if no_server { Problem::NoServer } else { Problem::NoAnswer });
                }
                State::In | State::Silent(_) if silence > SILENT => self.set(State::Silent((silence / 1000) as u32)),
                State::Silent(_) => self.set(State::In),
                _ => {}
            }
            if link.is_some() && silence > LOST { self.end(Problem::Lost { host }); }
            if let Some(l) = &link && silence < SILENT {
                // Repeated until the host's next description says that it is so. A
                // break may have cost the place too.
                let entered = self.now.lock().unwrap().about.as_ref().is_some_and(|a| a.entered);
                // The game gives up after five wishes, and may end without a goodbye.
                let gone = { let l = self.list.lock().unwrap(); l.by_itself && t > l.kept.max(l.active + if entered { LOADING } else { 4000 }) };
                if wants_in && gone { self.leave(); continue; }
                if !wants_in && entered && t >= next_enter { l.send(&self.wires, &[LEAVE]); next_enter = t + 300; }
                if wants_in && !entered && t >= next_enter { l.send(&self.wires, &[ENTER]); next_enter = t + 300; }
                let mut n = self.now.lock().unwrap();
                if entered && !n.told_status { n.told_status = true; let s = n.status.clone(); drop(n); for _ in 0..2 { l.send(&self.wires, &Write::kind(STATUS).text(&s, STATUS_LEN).0); } }
            }
            if self.stop.wait(50) { break; }
        }
        // Over: nothing more is received or sent.
        self.wires.close();
    }
}
