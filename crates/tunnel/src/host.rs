//! The host's side: lets guests in, and appears to the game as all of them.
use crate::addresses::{Mine, at_home, by_vpn, is_public, is_shared, mine, own_home, useful};
use crate::frames::*;
use crate::home;
use crate::inside::{Alone, Inside};
use crate::invite::{Invite, MOST_ADDRESSES};
use meet::limit::{Bucket, Buckets};
use crate::link::Link;
use crate::meeting::{Meeting, by_server, channel};
use crate::problem::{Problem, Reach, Refused, Why, later};
use crate::router::{Closed, Opened, RouterPlace, Way};
use crate::shown::{Shown, question};
use crate::seal::{self, Secret, Session, Visitor, random};
use crate::wire::{Wire, Wires};
use crate::{Game, LOST, MOST_PLAYERS, Outside, PORT, Peer, Road, SILENT, Settings, Stop, now};
use meet::client::{Heard, Role, Status};
use meet::words::{How, Listed};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Mutex, RwLock, Weak};

/// What only the host decides.
pub struct HostSettings {
    pub game: Game,
    /// Places in the game, the host's included: 2 to 16.
    pub players: usize,
    /// People in the same home network find the game without an invite.
    pub at_home: bool,
    /// They have to ask (`Host::asking`): nobody gets in before the host has said yes.
    /// Without this they come in at once, as in a game that hosts by itself, where
    /// nobody would see the question.
    pub ask_home: bool,
    /// Ask the router to let friends in.
    pub ask_router: bool,
    /// The host's address on the internet with the port that is open by hand, if
    /// the player has typed one.
    pub by_hand: Option<SocketAddr>,
    /// Where the router is asked. For tests.
    pub router: RouterPlace,
    /// Further ways to open the port.
    pub ways: Vec<Box<dyn Way>>,
    /// The server that leads friends here whose way nobody else opens.
    pub meet: Option<Meet>,
    /// Everybody can find the game in the server's list and join without an invite.
    pub public: bool,
    /// The secret of an earlier invite (`Invite::read`) that is to lead here: the game is
    /// opened again for the same friends, with the same `Settings::key` and port.
    pub secret: Option<Secret>,
}
/// A meeting server for a game.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Meet {
    /// "meet.example.org" or with a port.
    pub server: String,
    /// Nobody but the server learns this PC's address: all packets go through it.
    pub hide: bool,
}
impl Default for HostSettings {
    fn default() -> Self { Self { game: Game::default(), players: 8, at_home: true, ask_home: false, ask_router: true, by_hand: None, router: RouterPlace::default(), ways: Vec::new(), meet: None, public: false, secret: None } }
}

fn most(players: usize) -> usize { players.clamp(2, MOST_PLAYERS + 1) }
/// Room for people who only look at the game before they join.
const LOOKERS: usize = 8;
/// So many of them from one address, else one person could take all of it.
const LOOKERS_OF_ONE: usize = 4;
/// So many players from one home come in by the public list; in large games up to a quarter.
const STRANGERS_OF_ONE: usize = 2;
/// Earlier secrets that are remembered: for four and more changes of the invite.
const SECRETS: usize = 32;
/// So many addresses are greeted at the same time (`Host::expect`).
const EXPECTED: usize = 64;
/// People who could not join: so many are remembered, and so long.
const REFUSED: usize = 8;
const REFUSED_FOR: u64 = 600_000;
/// So long the invite waits for the router at most; and so long if there is one that
/// answers, only slowly: without its address the invite is good at home only.
const PATIENCE: u64 = 8000;
const PATIENCE_SLOW: u64 = 20_000;
/// The same when the meeting server already leads friends here: the address in the invite
/// is then only for the case that the server is gone one day.
const SHORT_PATIENCE: u64 = 3000;
/// So many places anybody gets at one address on the internet, and up to half of all:
/// enough for a home with several friends, and one guest alone cannot keep all others out.
const PLACES_EACH: usize = 4;

/// A launcher's public key and its number of this run (`Key::run`).
type Who = ([u8; 32], u64);

/// Somebody with an open connection.
struct Member {
    id: u32,
    key: [u8; 32],
    run: AtomicU64,
    name: String,
    /// The newest last. The one before it still receives what was on its way.
    links: RwLock<Vec<Arc<Link>>>,
    /// Is in the game: has a place, and an address for it.
    inside: Mutex<Option<Arc<Inside>>>,
    entered: AtomicBool,
    /// Wants in, but all places are taken, or the host has not said yes yet.
    waits: AtomicBool,
    /// Has no invite, only what everybody in the home network is told: the host has
    /// to say yes first.
    stranger: AtomicBool,
    /// Has found the game in the public list.
    listed: AtomicBool,
    /// Where he came from first, as `sender` says it.
    home: IpAddr,
    status: Mutex<String>,
    was_silent: AtomicBool,
    /// Going in and out makes work here: not faster than this allows.
    back_from: AtomicU64,
    punch: Mutex<Punch>,
}
/// The search for a direct way to a guest who comes through the meeting server.
#[derive(Default)]
struct Punch { at: Option<SocketAddr>, until: u64, next: u64, asked: u32, ask: u64 }
impl Member {
    fn link(&self) -> Arc<Link> { self.links.read().unwrap().last().unwrap().clone() }
    /// The server says from which home somebody comes, by a number that stays the same, also
    /// after its restart. On a direct way it says nothing: there the first word counts.
    fn home(&self) -> IpAddr { let to = self.link().session.to(); if channel(to).is_some() { sender(to.ip()) } else { self.home } }
    fn asks(&self) -> bool { self.stranger.load(Relaxed) && self.waits.load(Relaxed) && !self.entered.load(Relaxed) }
}
/// The member who knocks here again. The same key in another run is the same person
/// only if nothing is heard of the first one: then the launcher was started again.
/// Else two friends have the same copy of the program.
fn known<'a>(members: &'a [Arc<Member>], who: &Who) -> Option<&'a Arc<Member>> {
    let mut same = members.iter().filter(|m| m.key == who.0);
    same.clone().find(|m| m.run.load(Relaxed) == who.1).or_else(|| same.find(|m| m.link().silence() > SILENT))
}
/// Who shares this with others shares it with himself: a home has a whole block of
/// the newer addresses, so there the block counts.
fn sender(ip: IpAddr) -> IpAddr {
    // Who comes by the meeting server: the first half of the channel is the home's number.
    if let Some(c) = channel((ip, 1).into()) { return by_server(c & 0xFFFF_0000).ip(); }
    match ip { IpAddr::V6(v6) => std::net::Ipv6Addr::from(u128::from(v6) >> 64 << 64).into(), v4 => v4 }
}
/// Has knocked rightly; becomes a member with the first sealed packet, which shows
/// that the answer reached somebody who could read it.
struct Waiting { link: Arc<Link>, who: Who, name: String, opens: Opens, answer: Vec<u8>, born: u64 }
#[derive(Clone)]
enum Route { Waiting([u8; 16]), Member(Arc<Member>, Arc<Link>) }

/// Whether the PC is in another network now: whoever came in from outside came by the
/// old one. (Windows changes some IPv6 addresses every day; that proves nothing.)
fn moved(old: &[Mine], new: &[Mine]) -> bool {
    let v4 = |all: &[Mine]| all.iter().filter(|m| m.ip.is_ipv4()).cloned().collect::<Vec<_>>();
    v4(old) != v4(new)
}
/// What a secret is good for.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Opens {
    /// The invite's.
    Door,
    /// For the home network only. It is told to everybody there who asks, so it opens
    /// nothing by itself: with it one can look, and ask the host.
    Home,
    /// Everybody finds it in the public list.
    List,
    /// From before the invite was changed. Only for those who are in: they need it
    /// to come back after a break.
    Nothing,
}
struct Door {
    /// The newest last.
    secrets: Vec<(Secret, Opens)>,
    waiting: HashMap<[u8; 16], Waiting>,
    /// The time in the newest knock of each guest. An older one is a repetition.
    knocks: HashMap<Who, u64>,
    /// Whom the host has sent away, with the secrets of that time: those let him in no
    /// more. Who gets a newer invite from the host may come again.
    removed: HashMap<[u8; 32], Vec<Secret>>,
    /// Homes of those who came from the public list and were removed. A new key costs
    /// nothing; so nobody from there comes in by the list again. With the invite they do.
    removed_homes: HashSet<IpAddr>,
    /// People from the home network to whom the host has said yes, or no.
    let_in: HashSet<[u8; 32]>,
    declined: HashSet<[u8; 32]>,
    senders: Buckets<IpAddr>,
    all: Bucket,
    /// The same for knocks with an earlier secret, so that they are in nobody's way.
    late: Buckets<IpAddr>,
    next_id: u32,
}
impl Door {
    fn secret(&self, what: Opens) -> Secret { self.secrets.iter().rfind(|s| s.1 == what).unwrap().0 }
}
#[derive(Default)]
struct Ways { opened: Option<Opened>, closed: Option<Closed>, by_hand: Option<SocketAddr> }

/// After so many questions in a row without an answer, half a minute apart, another
/// way to open the port is tried.
const UNANSWERED: u32 = 3;
/// A router that answers but just now opens nothing (it is busy, or the answer got
/// lost) has not closed what it opened before. Only another address outside means that
/// the old one is of no use.
fn still_open(before: &Opened, now: &Closed) -> bool {
    now.outside.is_none_or(|o| before.addresses.iter().any(|a| a.ip() == IpAddr::V4(o)))
}

struct Inner {
    s: Settings,
    wires: Wires,
    ask_router: bool,
    at_home: AtomicBool,
    ask_home: bool,
    public: AtomicBool,
    hide: bool,
    /// The invite needs no address, as the server knew this PC when it was first shown.
    by_server: std::sync::OnceLock<bool>,
    /// The server has been silent for long: from then on the invite holds addresses too.
    alone: AtomicBool,
    places: AtomicUsize,
    game: Mutex<Game>,
    status: Mutex<String>,
    /// Stands for all guests together: the game calls its answers to a search out.
    /// Held by the `Host` alone: the thread that waits for a slow router outlives it by
    /// seconds, and must not keep the game's addresses from the next game.
    everybody: Weak<Inside>,
    /// The number in our own searches, what the game answered last, and when.
    number: u32,
    listed: Mutex<Option<(Shown, u64)>>,
    door: Mutex<Door>,
    members: Mutex<Vec<Arc<Member>>>,
    routes: RwLock<HashMap<u32, Route>>,
    ways: Mutex<Ways>,
    mine: Mutex<Vec<Mine>>,
    proven: AtomicBool,
    /// Since when the router is being asked, whether there is one that answers, and
    /// whether an invite was ever shown.
    asked: AtomicU64,
    answers: AtomicBool,
    shown: AtomicBool,
    /// The game's address that was given out last.
    last_place: Mutex<u32>,
    /// Everybody should hear soon what has changed.
    news: AtomicBool,
    greetings: Mutex<VecDeque<(SocketAddr, u64)>>,
    refused: AtomicU64,
    /// Who could not join because of another version, with the key if it is known, and when.
    turned_away: Mutex<Vec<(Option<[u8; 32]>, u64, Refused)>>,
    stop: Stop,
}

/// A game that others can join. Ends with `stop` or when it is dropped.
pub struct Host { inner: Arc<Inner>, router: Mutex<Option<std::thread::JoinHandle<()>>>, everybody: Arc<Inside>, _alone: Alone }

impl Host {
    pub fn start(mut s: Settings, h: HostSettings) -> Result<Self, Problem> {
        let (everybody, alone) = crate::inside::take_places(&s, s.local.everybody())?;
        let port = if s.port == 0 && !matches!(s.outside, Outside::Only(_)) { PORT } else { s.port };
        // Whoever has typed an address has opened just this port in the router: on
        // another one nobody from outside would arrive, and nobody would know why.
        // An earlier invite leads to its own port only, too: another one is the last resort.
        let open = |last| Wires::open(&s.outside, port, if last && h.by_hand.is_none() { 3 } else { 0 });
        let mut wires = open(false);
        // The port of a game that was closed just now is free after a moment.
        for n in 0..10 {
            if !matches!(wires, Err(Problem::PortInUse(_))) { break; }
            std::thread::sleep(std::time::Duration::from_millis(30));
            wires = open(n == 9);
        }
        let mut wires = wires?;
        let normal = matches!(s.outside, Outside::Everywhere);
        let hide = h.meet.as_ref().is_some_and(|m| m.hide);
        let mut secrets = fresh();
        if let Some(secret) = h.secret { secrets[0].0 = secret; }
        // By the usual key whoever has met this host before, and then not hidden, would know
        // whose game it is. Only an earlier invite brings its own key back.
        if hide { s.key = s.key.hidden(&secrets[0].0); }
        if let Some(m) = h.meet {
            let name = crate::meeting::server_name(&m.server).ok_or(Problem::NoServer)?;
            let may = s.clone();
            wires.1 = Some(Meeting::new(name, s.key.private(), Role::Host { tags: Vec::new(), public: None }, move |ip| crate::guest::allowed(&may, ip)));
        }
        let ask_router = !hide && (h.ask_router && (normal || h.router != RouterPlace::default()) || !h.ways.is_empty());
        let inner = Arc::new(Inner {
            wires, ask_router, at_home: h.at_home.into(), ask_home: h.ask_home, public: h.public.into(), hide, by_server: Default::default(), alone: false.into(), places: most(h.players).into(), game: Mutex::new(h.game), status: Mutex::default(), everybody: Arc::downgrade(&everybody), number: seal::number(), listed: Mutex::default(),
            door: Mutex::new(Door { secrets: secrets.into(), waiting: HashMap::new(), knocks: HashMap::new(), removed: HashMap::new(), removed_homes: HashSet::new(), let_in: HashSet::new(), declined: HashSet::new(), senders: Buckets::new(20.0, 40.0, 1024), all: Bucket::new(100.0, 200.0), late: Buckets::new(2.0, 10.0, 256), next_id: 1 }),
            members: Mutex::default(), routes: RwLock::default(), ways: Mutex::new(Ways { by_hand: h.by_hand.filter(|_| !hide), ..Ways::default() }), mine: Mutex::new(if normal { mine() } else { Vec::new() }),
            proven: false.into(), asked: now().into(), answers: false.into(), shown: false.into(), last_place: Mutex::new(u32::MAX), news: false.into(), greetings: Mutex::default(), refused: AtomicU64::new(0), turned_away: Mutex::default(), stop: Stop::default(), s,
        });
        // If something fails from here on, its end cleans up.
        let new = Self { inner: inner.clone(), router: Mutex::default(), everybody, _alone: alone };
        for w in inner.wires.0.clone() {
            let me = inner.clone();
            crate::thread("tunnel outside", move || me.listen(&*w))?;
        }
        let me = Arc::downgrade(&inner);
        new.everybody.carry(move |packet| if let Some(me) = me.upgrade() {
            // The answer to our own question; the guests' games never ask here.
            if packet[0] == SEARCH && let Some(s) = Shown::from_answer(&packet[1..], me.number) {
                let old = me.listed.lock().unwrap().replace((s, now()));
                if old.is_none_or(|o| o.0 != s) { me.told(); }
                return;
            }
            let all: Vec<_> = me.members.lock().unwrap().iter().filter(|m| m.entered.load(Relaxed)).cloned().collect();
            for m in all { m.link().send(&me.wires, packet); }
        })?;
        inner.register();
        let me = inner.clone();
        crate::thread("tunnel clock", move || me.clock())?;
        if ask_router {
            let me = inner.clone();
            let mut ways = if h.ask_router && (normal || h.router != RouterPlace::default()) { h.router.ways() } else { Vec::new() };
            ways.extend(h.ways);
            *new.router.lock().unwrap() = Some(crate::thread("tunnel router", move || me.router(ways))?);
        }
        inner.s.say(format!("hosting on port {}, {} places", inner.wires.port(), inner.places()));
        Ok(new)
    }

    /// The invite to send to friends. None while `reach` is Checking (8 seconds at most,
    /// 20 with a slow router): it would lack the most important address. It may change later, for
    /// example when the provider gives this PC a new address; copies of the old one
    /// go on working as long as one of their addresses does.
    pub fn invite(&self) -> Option<String> { self.inner.invite() }
    pub fn reach(&self) -> Reach { self.inner.reach() }
    /// Asks the router again; `reach` is Checking meanwhile. The invite stays.
    pub fn check_again(&self) {
        self.inner.look_around();
        if self.inner.reach() != Reach::Checking { self.inner.shown.store(true, Relaxed); }
        self.inner.ways.lock().unwrap().closed = None;
        self.inner.asked.store(now(), Relaxed);
        self.inner.stop.poke();
        self.inner.s.changed();
    }
    /// The address on the internet as the player has typed it, with an open port.
    pub fn set_by_hand(&self, address: Option<SocketAddr>) { self.inner.ways.lock().unwrap().by_hand = address.filter(|_| !self.inner.hide); self.inner.told(); }
    /// This PC's address at home and its port, for a port forwarding by hand.
    pub fn by_hand(&self) -> Option<SocketAddr> {
        let mine = self.inner.mine.lock().unwrap();
        mine.iter().find(|m| m.ip.is_ipv4() && m.router.is_some()).map(|m| SocketAddr::new(m.ip, self.inner.wires.port()))
    }
    /// The port towards the others: the wanted one, or one of the three after it.
    pub fn port(&self) -> u16 { self.inner.wires.port() }

    /// The host first, then everybody who is in the game.
    pub fn peers(&self) -> Vec<Peer> { self.inner.peers() }
    /// Who had the invite and could not join, the newest last. They are forgotten after
    /// ten minutes, or when they come in after all.
    pub fn refused(&self) -> Vec<Refused> { self.inner.turned_away.lock().unwrap().iter().filter(|r| now() < r.1 + REFUSED_FOR).map(|r| r.2.clone()).collect() }
    /// The player has seen it.
    pub fn forget_refused(&self) { self.inner.turned_away.lock().unwrap().clear(); }
    /// Sends somebody away; this launcher does not get in again by this invite, nor from
    /// the home network or the public list, only by a new invite (`new_invite`) that the
    /// host sends him. Who has the invite can still come back with another launcher.
    pub fn remove(&self, id: u32) {
        let Some(m) = self.inner.members.lock().unwrap().iter().find(|m| m.id == id).cloned() else { return };
        let mut d = self.inner.door.lock().unwrap();
        let secrets = d.secrets.iter().map(|s| s.0).collect();
        if d.removed.len() >= 1024 { d.removed.clear(); }
        d.removed.insert(m.key, secrets);
        d.let_in.remove(&m.key);
        let home = m.listed.load(Relaxed).then(|| m.home());
        d.removed_homes.extend(home);
        // Also not by a connection that was prepared before.
        d.waiting.retain(|_, w| w.who.0 != m.key && !(w.opens == Opens::List && Some(sender(w.link.session.to().ip())) == home));
        drop(d);
        self.inner.s.say(format!("player {id} removed by the host"));
        self.inner.dismiss(&m, Some(REMOVED));
    }
    /// From now on only the new invite lets people in. Who is in the game stays and
    /// can come back after a break; who has only looked at it needs the new one.
    pub fn new_invite(&self) { self.change_invite(None); }
    /// The same, with the secret of an earlier invite, as `HostSettings::secret`. If this host
    /// hides, the invite is another one all the same: the server knows this game by the key
    /// that it was opened with.
    pub fn change_invite(&self, secret: Option<Secret>) {
        let mut d = self.inner.door.lock().unwrap();
        let mut new = fresh();
        if let Some(s) = secret { d.secrets.retain(|o| o.0 != s); new[0].0 = s; }
        for s in &mut d.secrets { s.1 = Opens::Nothing; }
        d.secrets.extend(new);
        let old = d.secrets.len().saturating_sub(SECRETS);
        d.secrets.drain(..old);
        let members = self.inner.members.lock().unwrap().clone();
        d.waiting.retain(|_, w| known(&members, &w.who).is_some_and(|m| m.entered.load(Relaxed)));
        drop(d);
        // The host's list does not show them, so nobody would notice who waits there.
        // Who asks at home is shown, and does not need the invite.
        for m in members.iter().filter(|m| !m.entered.load(Relaxed) && !m.asks()) { self.inner.dismiss(m, Some(CHANGED)); }
        self.inner.told();
    }
    /// People from the home network who want to join and wait for `let_in` or
    /// `decline`: number and name.
    pub fn asking(&self) -> Vec<(u32, String)> { self.inner.members.lock().unwrap().iter().filter(|m| m.asks()).map(|m| (m.id, m.name.clone())).collect() }
    fn who_asks(&self, id: u32) -> Option<Arc<Member>> { self.inner.members.lock().unwrap().iter().find(|m| m.id == id && m.asks()).cloned() }
    /// Lets somebody in who asks. Holds as long as this game: after a break this
    /// launcher is not asked about again, unless it was removed.
    pub fn let_in(&self, id: u32) {
        let Some(m) = self.who_asks(id) else { return };
        self.inner.door.lock().unwrap().let_in.insert(m.key);
        m.stranger.store(false, Relaxed);
        self.inner.s.say(format!("player {id} may come in"));
        // If all places are taken, his launcher goes on asking for one.
        self.inner.enter(&m);
        let link = m.link();
        for _ in 0..3 { link.send(&self.inner.wires, &[ASKED, 0]); }
        link.send(&self.inner.wires, &self.inner.about(m.entered.load(Relaxed)).write());
        self.inner.told();
    }
    /// Says no. This launcher cannot ask again; with the invite it gets in.
    pub fn decline(&self, id: u32) {
        let Some(m) = self.who_asks(id) else { return };
        let mut d = self.inner.door.lock().unwrap();
        d.declined.insert(m.key);
        d.waiting.retain(|_, w| w.who.0 != m.key || w.opens != Opens::Home);
        drop(d);
        self.inner.s.say(format!("player {id} may not come in"));
        self.inner.dismiss(&m, Some(DECLINED));
    }
    /// Places in the game from now on, the host's included. Who is in stays in.
    pub fn set_places(&self, players: usize) { self.inner.places.store(most(players), Relaxed); self.inner.told(); }
    pub fn set_game(&self, game: Game) { *self.inner.game.lock().unwrap() = game; self.inner.told(); }
    /// What the host's player does, for the others' lists.
    pub fn set_status(&self, status: &str) {
        let new = clean(status, STATUS_LEN);
        let mut now = self.inner.status.lock().unwrap();
        if *now == new { return; }
        *now = new;
        drop(now);
        self.inner.told();
    }
    pub fn set_at_home(&self, on: bool) { self.inner.at_home.store(on, Relaxed); }
    /// In the public list, or out of it. Who has come from there stays.
    pub fn set_public(&self, on: bool) { self.inner.public.store(on, Relaxed); self.inner.told(); }
    /// Whether everybody can see the game in the server's list. False: there is no more room in it.
    pub fn listed(&self) -> Option<bool> {
        if !self.inner.public.load(Relaxed) { return None; }
        match self.inner.wires.1.as_ref()?.status() { Status::Ready(How::Fine) => Some(true), Status::Ready(How::Unlisted) => Some(false), _ => None }
    }

    /// The value of CONQUEST_NET for the game: its own address, and the one for
    /// everybody, so that its answer reaches the guests' server lists.
    pub fn game_net(&self) -> String { format!("{},{}", self.inner.s.local.game, self.inner.s.local.everybody()) }

    /// Opens the way for a guest whose address somebody else has found out: both
    /// sides must send at the same time to get through two ordinary routers. For a
    /// meeting server; nothing uses it yet.
    pub fn expect(&self, guest: SocketAddr) {
        let mut g = self.inner.greetings.lock().unwrap();
        g.retain(|x| x.0 != guest);
        // Each one costs packets: nobody may make the host send to half the world.
        if g.len() < EXPECTED { g.push_back((guest, now() + 10_000)); }
    }

    /// Says goodbye to everybody and closes the router. Takes up to two seconds,
    /// longer only if the router hangs (then it goes on in the background).
    pub fn stop(self) { drop(self); }
}
impl Drop for Host {
    fn drop(&mut self) {
        let i = &self.inner;
        i.stop.now();
        for _ in 0..3 {
            for m in i.members.lock().unwrap().iter() { m.link().send(&i.wires, &[BYE, CLOSED]); }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        if let Some(m) = &i.wires.1 { m.with(&i.wires, |c| c.bye()); }
        i.wires.close();
        self.everybody.close();
        for m in i.members.lock().unwrap().drain(..) { if let Some(x) = m.inside.lock().unwrap().take() { x.close(); } }
        i.routes.write().unwrap().clear();
        if let Some(t) = self.router.lock().unwrap().take() {
            let end = now() + 2000;
            while !t.is_finished() && now() < end { std::thread::sleep(std::time::Duration::from_millis(10)); }
        }
        // The threads that read there hold them for a moment more.
        let end = now() + 300;
        while Arc::strong_count(&self.everybody) > 1 && now() < end { std::thread::sleep(std::time::Duration::from_millis(1)); }
        i.s.say("hosting ended");
    }
}

fn fresh() -> [(Secret, Opens); 3] { [(random(), Opens::Door), (random(), Opens::Home), (random(), Opens::List)] }

impl Inner {
    /// Something that the launcher and the guests should know.
    fn told(&self) { self.news.store(true, Relaxed); self.s.changed(); }
    fn places(&self) -> usize { self.places.load(Relaxed) }

    // ------------------------------------------------ how others reach this PC

    /// Only those where the way in is open, as far as this PC can know.
    fn open_addresses(&self) -> Vec<SocketAddr> {
        let port = self.wires.port();
        let ways = self.ways.lock().unwrap();
        let mine = self.mine.lock().unwrap();
        let own = mine.iter().filter(|m| m.ip.is_ipv4() && is_public(m.ip) && m.router.is_some()).map(|m| SocketAddr::new(m.ip, port));
        let mut all: Vec<SocketAddr> = Vec::new();
        for a in ways.by_hand.into_iter().chain(ways.opened.iter().flat_map(|o| o.addresses.clone())).chain(own) { if !all.contains(&a) && all.len() < MOST_ADDRESSES { all.push(a); } }
        all
    }
    fn addresses(&self) -> Vec<SocketAddr> {
        let port = self.wires.port();
        let ways = self.ways.lock().unwrap();
        let opened = ways.opened.iter().flat_map(|o| o.addresses.clone());
        // The router says where it is even if it opens nothing. If the player has
        // opened the port by hand, this is all that is needed.
        let router = ways.closed.and_then(|c| c.outside).filter(|&a| !is_shared(a)).map(|a| SocketAddr::from((a, port)));
        let own: Vec<IpAddr> = match &self.s.outside { Outside::Only(ip) => vec![*ip], _ => useful(&self.mine.lock().unwrap()) };
        let mut all: Vec<SocketAddr> = Vec::new();
        for a in ways.by_hand.into_iter().chain(opened).chain(router).chain(own.into_iter().map(|ip| SocketAddr::new(ip, port))) {
            if !all.contains(&a) && all.len() < MOST_ADDRESSES { all.push(a); }
        }
        all
    }
    fn invite(&self) -> Option<String> {
        if !self.shown.load(Relaxed) && self.reach() == Reach::Checking { return None; }
        self.shown.store(true, Relaxed);
        let secret = self.door.lock().unwrap().secret(Opens::Door);
        let by_server = !self.alone.load(Relaxed) && *self.by_server.get_or_init(|| self.meets());
        // The invite outlives the server if somebody can come in without it.
        let addresses = if self.hide { Vec::new() } else if by_server { self.open_addresses() } else { self.addresses() };
        Some(Invite { host: self.s.key.public, secret, addresses, server: self.wires.1.as_ref().map(|m| m.name.clone()) }.code())
    }
    /// The meeting server leads guests here.
    fn meets(&self) -> bool { self.wires.1.as_ref().is_some_and(|m| m.ready()) }
    fn reach(&self) -> Reach {
        let Some(m) = &self.wires.1 else { return self.direct_reach() };
        // Why the server does not help.
        let without = if m.status() == Status::Other { Reach::ServerVersion } else { Reach::ServerSilent };
        let checking = now() < self.asked.load(Relaxed) + PATIENCE;
        match m.status() {
            Status::Ready(h) if h.good() => if self.hide { Reach::Hidden } else if !self.shown.load(Relaxed) && self.waits_for_router(SHORT_PATIENCE) { Reach::Checking } else { Reach::Server },
            Status::Asking if checking => Reach::Checking,
            // An invite without an address leads nowhere now, even if the router is open.
            _ if self.hide || self.by_server.get() == Some(&true) && !self.alone.load(Relaxed) && self.open_addresses().is_empty() => without,
            _ => match self.direct_reach() { Reach::HomeOnly | Reach::Shared | Reach::Second => without, r => r },
        }
    }
    fn waits_for_router(&self, most: u64) -> bool {
        let w = self.ways.lock().unwrap();
        self.ask_router && w.opened.is_none() && w.closed.is_none() && now() < self.asked.load(Relaxed) + most
    }
    /// Without the server.
    fn direct_reach(&self) -> Reach {
        if self.proven.load(Relaxed) { return Reach::Proven; }
        let ways = self.ways.lock().unwrap();
        let mine = self.mine.lock().unwrap();
        if by_vpn(&mine) { return Reach::Vpn; }
        let open = |v6: bool| ways.opened.as_ref().is_some_and(|o| o.addresses.iter().any(|a| a.is_ipv6() == v6));
        if open(false) || mine.iter().any(|m| m.ip.is_ipv4() && is_public(m.ip) && m.router.is_some()) { return Reach::Internet; }
        if ways.by_hand.is_some() { return Reach::ByHand; }
        let patience = if self.answers.load(Relaxed) { PATIENCE_SLOW } else { PATIENCE };
        if self.ask_router && ways.opened.is_none() && ways.closed.is_none() && now() < self.asked.load(Relaxed) + patience { return Reach::Checking; }
        if open(true) { return Reach::Part; }
        if mine.is_empty() && matches!(self.s.outside, Outside::Everywhere) { return Reach::Offline; }
        match ways.closed.and_then(|c| c.outside) {
            // Such addresses are given out by another router, mostly the provider's box at home.
            Some(a) if a.is_private() => Reach::Second,
            Some(a) if is_shared(a) => Reach::Shared,
            _ => Reach::HomeOnly,
        }
    }
    /// Tells the server which secrets lead here, and what stands in the public list.
    fn register(&self) {
        let Some(m) = &self.wires.1 else { return };
        let d = self.door.lock().unwrap();
        let tags = d.secrets.iter().rev().filter(|s| s.1 != Opens::Home).take(meet::words::MOST_TAGS).map(|s| meet::words::tag(&s.0)).collect();
        let secret = d.secret(Opens::List);
        drop(d);
        let public = self.public.load(Relaxed).then(|| {
            let a = self.about(false);
            Listed { name: clean(&a.game.name, 32), map: clean(&a.game.map, 32), mode: clean(&a.game.mode, 32), version: clean(&self.s.version, 32), players: a.players, places: a.most, host: self.s.key.public, secret }
        });
        m.with(&self.wires, |c| c.set(Role::Host { tags, public }));
    }
    /// Notices a new address of this PC.
    fn look_around(&self) -> bool {
        if !matches!(self.s.outside, Outside::Everywhere) { return false; }
        let new = mine();
        let mut old = self.mine.lock().unwrap();
        if *old == new { return false; }
        if moved(&old, &new) { self.proven.store(false, Relaxed); }
        *old = new;
        drop(old);
        self.s.say("the addresses of this PC have changed");
        self.told();
        true
    }
    fn router(&self, mut ways: Vec<Box<dyn Way>>) {
        // Which way has opened the port, how long it stays open, and where this PC was.
        let mut open: Option<(usize, u64, Vec<Mine>)> = None;
        // So often in a row the router has not answered it.
        let mut unanswered = 0;
        while !self.stop.is() {
            let here = self.mine.lock().unwrap().clone();
            // All look side by side; the first that finds something opens the port.
            // The others then need not go on.
            self.answers.store(false, Relaxed);
            let done = AtomicBool::new(false);
            let result: Mutex<(Option<(usize, Opened)>, Closed, bool)> = Mutex::default();
            let ask = |k: usize, w: &mut Box<dyn Way>| {
                    let over = || self.stop.is() || done.load(Relaxed);
                    if !w.look(&over) { return; }
                    self.answers.store(true, Relaxed);
                    let mut r = result.lock().unwrap();
                    r.2 = true;
                    if over() { return; }
                    match w.open(self.wires.port()) {
                        Ok(o) => { self.s.say(format!("{} has opened the port for {} seconds", w.name(), o.seconds)); r.0 = Some((k, o)); done.store(true, Relaxed); }
                        Err(c) => {
                            self.s.say(format!("{} answers but opens nothing{}", w.name(), if c.outside.is_some_and(is_shared) { ": shared address" } else { "" }));
                            r.1.outside = r.1.outside.or(c.outside);
                        }
                    }
            };
            // Who has opened the port keeps it open. Another way might get another
            // port, and then the invite that friends already have leads nowhere.
            let first = open.as_ref().map(|o| o.0);
            if let Some(k) = first { ask(k, &mut ways[k]); }
            unanswered = if first.is_none() || done.load(Relaxed) { 0 } else { unanswered + 1 };
            // Questions get lost. What was opened stays open for its time, and a
            // silence of some seconds is no reason to go another way.
            let before = self.ways.lock().unwrap().opened.clone();
            let kept = |now_is: &Closed| before.as_ref().is_some_and(|b| still_open(b, now_is)) && open.as_ref().is_some_and(|(_, until, there)| now() < *until && *there == here);
            let waits = (1..UNANSWERED).contains(&unanswered) && kept(&result.lock().unwrap().1);
            if !done.load(Relaxed) && !waits {
                let ask = &ask;
                // A way without a thread counts as one that does not answer.
                std::thread::scope(|s| for (k, w) in ways.iter_mut().enumerate().filter(|w| Some(w.0) != first) { let _ = std::thread::Builder::new().stack_size(crate::STACK).spawn_scoped(s, move || ask(k, w)); });
            }
            let (opened, closed, found) = result.into_inner().unwrap();
            if !found { self.s.say("no router answers"); }
            if opened.is_none() && kept(&closed) {
                self.s.changed();
                self.stop.wait(30_000);
                continue;
            }
            open = opened.as_ref().map(|(k, o)| (*k, now() + u64::from(o.seconds) * 1000, here));
            let opened = opened.map(|o| o.1);
            // Often enough to notice within minutes that the provider has given this
            // home a new address. The player can ask at any time (`check_again`).
            let pause = opened.as_ref().map_or(600, |o| (o.seconds / 2).min(300));
            let mut w = self.ways.lock().unwrap();
            let news = w.opened != opened;
            w.closed = opened.is_none().then_some(closed);
            w.opened = opened;
            drop(w);
            if news { self.told(); } else { self.s.changed(); }
            self.stop.wait(u64::from(pause) * 1000);
        }
        for w in &mut ways { w.close(); }
    }

    // ------------------------------------------------ packets from outside

    fn listen(self: &Arc<Self>, wire: &dyn Wire) {
        crate::hurry();
        let (mut b, mut plain) = ([0u8; 2048], [0u8; 2048]);
        while let Ok((n, from)) = wire.receive(&mut b) {
            if self.stop.is() { break; }
            let p = &b[..n];
            let Some(m) = self.wires.1.as_ref().filter(|m| m.is(from)) else {
                // Else anybody could ask one address after the other whether this host is there.
                if !self.hide || self.at_home.load(Relaxed) && self.is_own_home(from.ip()) { self.packet(p, from, &mut plain); }
                continue
            };
            match m.heard(&self.wires, p) {
                Heard::Packet { channel } => self.packet(&p[meet::seal::FROM..], by_server(channel), &mut plain),
                Heard::Peer { channel, at } if !self.hide && crate::guest::allowed(&self.s, at.ip()) => {
                    let way = by_server(channel);
                    let members = self.members.lock().unwrap().clone();
                    if let Some(m) = members.iter().find(|m| m.link().session.to() == way) { let mut p = m.punch.lock().unwrap(); (p.at, p.until, p.next) = (Some(at), now() + 3000, 0); }
                }
                Heard::News => self.s.changed(),
                _ => {}
            }
        }
    }
    fn packet(self: &Arc<Self>, p: &[u8], from: SocketAddr, plain: &mut [u8]) {
        // While the game is not there, what guests say to it at 127.0.0.1:2350 ends
        // at this program's own port and would look like somebody at home.
        if let IpAddr::V4(ip) = from.ip() && ip.is_loopback() && (matches!(self.s.outside, Outside::Everywhere) || (self.s.local.others..=self.s.local.everybody()).contains(&ip)) { return; }
        match p.first() {
            Some(&seal::DATA) => {
                let Some(route) = Session::number(p).and_then(|n| self.routes.read().unwrap().get(&n).cloned()) else { return };
                let (member, link) = match route {
                    Route::Member(m, l) => (Some(m), l),
                    Route::Waiting(knock) => (None, match self.door.lock().unwrap().waiting.get(&knock) { Some(w) => w.link.clone(), None => return }),
                };
                let Some(n) = link.session.open(p, from, plain) else { return };
                let Some(member) = member.or_else(|| self.come_in(&link)) else { return };
                if plain[0] == TRY { link.tried(); if link.allows(TRY) { link.send_to(&self.wires, from, &[TRIED]); } return; }
                self.said(&member, &link, plain[0], &plain[1..n]);
            }
            Some(&seal::KNOCK) => self.knock(p, from),
            Some(&home::QUESTION) => if p.len() == home::LENGTH && self.at_home.load(Relaxed) && self.is_own_home(from.ip()) && self.door.lock().unwrap().senders.take(sender(from.ip()), now()) {
                let home = self.door.lock().unwrap().secret(Opens::Home);
                // Here the address is the one that the question reached.
                let code = Invite { host: self.s.key.public, secret: home, addresses: Vec::new(), server: None }.code();
                if let Some(a) = home::answer(p, &self.s.name, &self.about(false), &code) { self.wires.send(from, &a); }
            },
            _ => {}
        }
    }
    fn is_home(&self, who: IpAddr) -> bool { at_home(&self.mine.lock().unwrap(), who) }
    fn is_own_home(&self, who: IpAddr) -> bool { own_home(&self.mine.lock().unwrap(), who) }

    fn knock(&self, p: &[u8], from: SocketAddr) {
        let host = &self.s.key.public;
        if !seal::is_knock(host, p) { return; }
        let t = now();
        let id: [u8; 16] = p[p.len() - 16..].try_into().unwrap();
        let mut d = self.door.lock().unwrap();
        if !d.senders.take(sender(from.ip()), t) { return; }
        // The same knock again, by another way or because the answer got lost.
        if let Some(w) = d.waiting.get(&id) { self.wires.send(from, &w.answer); return; }
        if p[1] != seal::VERSION {
            self.wires.send(from, &seal::refusal(host, p, seal::OTHER_LAUNCHER));
            drop(d);
            self.turn_away(None, String::new(), Why::OtherLauncher { newer: p[1] > seal::VERSION });
            return;
        }
        let refuse = || { self.refused.fetch_add(1, Relaxed); self.wires.send(from, &seal::refusal(host, p, seal::OLD_INVITE)); };
        let Some((secret, opens)) = d.secrets.iter().rev().find(|s| seal::knows(&s.0, p)).copied() else { return refuse() };
        let late = opens == Opens::Nothing || opens == Opens::Home && !self.is_own_home(from.ip()) || opens == Opens::List && (!self.public.load(Relaxed) || channel(from).is_none());
        // The arithmetic costs a tenth of a millisecond: only for those who know a
        // secret, and not for all of them at once.
        if !(if late { d.late.take(sender(from.ip()), t) } else { d.all.take(t) }) { return; }
        let Some(v) = Visitor::new(&self.s.key, &secret, p) else { return };
        let Some(hello) = Hello::read(&v.hello) else { return };
        let who = (v.key, hello.run);
        let (room, member, crowd) = { let m = self.members.lock().unwrap(); (self.room(&m, from.ip(), opens).is_some(), known(&m, &who).cloned(), opens == Opens::List && self.crowd(&m, sender(from.ip()))) };
        if late && !member.as_ref().is_some_and(|m| m.entered.load(Relaxed)) { return refuse(); }
        if d.knocks.get(&who).is_some_and(|&last| hello.time <= last) { return; }
        if d.knocks.len() >= 1024 { d.knocks.clear(); }
        d.knocks.insert(who, hello.time);
        let own = clean(&self.s.version, 32);
        let differs = match (self.s.build, hello.build) {
            (Some(yours), Some(theirs)) if theirs.id != yours.id => Some(Why::OtherGame { theirs, yours }),
            (Some(_), Some(_)) => None,
            // It would let everybody in.
            (Some(_), None) => Some(Why::OtherLauncher { newer: false }),
            // Who does not know the build of the own game can only go by the version.
            (None, _) if hello.version == own => None,
            (None, theirs) => Some(Why::OtherLauncher { newer: theirs.is_some() || later(&hello.version, &own) }),
        };
        let removed = d.removed.get(&v.key).is_some_and(|then| opens != Opens::Door || then.contains(&secret)) || opens == Opens::List && member.is_none() && d.removed_homes.contains(&sender(from.ip()));
        let verdict = if removed { Verdict::Removed } else if opens == Opens::Home && d.declined.contains(&v.key) { Verdict::Declined } else if differs.is_some() { Verdict::Version } else if member.is_none() && crowd { Verdict::Crowd } else if member.is_none() && !room { Verdict::Full } else { Verdict::Come };
        // A launcher from before there were builds tells its player "You have <its version>,
        // <host> has <this>".
        let version = if verdict == Verdict::Version && hello.build.is_none() && hello.version == own { "a newer version".into() } else { own };
        let key = v.key;
        let Some((session, answer)) = v.welcome(&Welcome { verdict, name: called(clean(&self.s.name, 32)), version, build: self.s.build }.write(), from) else { return };
        self.wires.send(from, &answer);
        if verdict != Verdict::Come {
            self.s.say(format!("not let in: {verdict:?}"));
            drop(d);
            // Without a name he only looks at the list of games, and tries again every minute.
            // And who comes from the public list is nobody whom the host could send a version.
            if verdict == Verdict::Version && opens != Opens::List && !hello.name.is_empty() && let Some(why) = differs { self.turn_away(Some(key), hello.name, why); }
            return;
        }
        if d.waiting.len() >= 64 && let Some(oldest) = d.waiting.iter().min_by_key(|w| w.1.born).map(|w| *w.0) { d.waiting.remove(&oldest); }
        self.routes.write().unwrap().insert(session.here, Route::Waiting(id));
        d.waiting.insert(id, Waiting { link: Arc::new(Link::new(session)), who, name: called(hello.name), opens, answer, born: t });
    }

    /// Who has to go so that one more can look at the game: `Some(None)` if nobody has
    /// to, `None` if there is no room. The oldest goes, but nobody who waits for a place.
    /// Whoever comes without the invite takes no room from those who have it.
    fn room(&self, members: &[Arc<Member>], from: IpAddr, opens: Opens) -> Option<Option<Arc<Member>>> {
        let look: Vec<_> = members.iter().filter(|m| !m.entered.load(Relaxed)).collect();
        let same: Vec<_> = look.iter().copied().filter(|m| sender(m.link().session.to().ip()) == sender(from)).collect();
        let who = if same.len() >= LOOKERS_OF_ONE { same } else if members.len() >= self.places() + LOOKERS { look } else { return Some(None) };
        let without = |m: &Member| m.stranger.load(Relaxed) || m.listed.load(Relaxed);
        let goes = |m: &Member| if self.ask_home && opens == Opens::Home || opens == Opens::List { without(m) && !m.waits.load(Relaxed) } else { without(m) || !m.waits.load(Relaxed) };
        who.into_iter().find(|m| goes(m)).map(|m| Some(m.clone()))
    }

    /// Remembers for the host that somebody could not join. Not while the door is locked:
    /// whoever hears of it may ask at once.
    fn turn_away(&self, key: Option<[u8; 32]>, name: String, why: Why) {
        let new = Refused { name, why };
        let mut all = self.turned_away.lock().unwrap();
        let known = all.iter().any(|r| r.0 == key && r.2 == new && now() < r.1 + REFUSED_FOR);
        all.retain(|r| r.0 != key);
        if all.len() >= REFUSED { all.remove(0); }
        all.push((key, now(), new));
        drop(all);
        // Whoever tries again and again does not make the window busy.
        if !known { self.s.changed(); }
    }

    /// The first sealed packet of somebody who has knocked.
    fn come_in(&self, link: &Arc<Link>) -> Option<Arc<Member>> {
        let mut d = self.door.lock().unwrap();
        let id = *d.waiting.iter().find(|w| Arc::ptr_eq(&w.1.link, link))?.0;
        let w = d.waiting.remove(&id)?;
        let mut members = self.members.lock().unwrap();
        let here = w.link.session.here;
        let mut gone = None;
        let m = if let Some(m) = known(&members, &w.who).cloned() {
            // The same launcher again, after a break or from another address.
            m.run.store(w.who.1, Relaxed);
            // He was sent the invite meanwhile.
            match w.opens {
                Opens::Home | Opens::Nothing => {}
                // Who asked at home has found the game in the public list, too.
                Opens::List => if m.stranger.swap(false, Relaxed) { m.listed.store(true, Relaxed); }
                Opens::Door => { m.stranger.store(false, Relaxed); m.listed.store(false, Relaxed); }
            }
            self.s.say(format!("player {} is connected again", m.id));
            let mut links = m.links.write().unwrap();
            links.push(w.link.clone());
            while links.len() > 2 { let old = links.remove(0); self.routes.write().unwrap().remove(&old.session.here); }
            drop(links);
            m
        } else {
            // Several may have knocked for the last place.
            let Some(room) = self.room(&members, w.link.session.to().ip(), w.opens) else {
                let why = if w.opens == Opens::List && self.crowd(&members, sender(w.link.session.to().ip())) { CROWD } else { FULL };
                for _ in 0..3 { w.link.send(&self.wires, &[BYE, why]); }
                self.routes.write().unwrap().remove(&here);
                return None
            };
            if let Some(o) = &room { members.retain(|m| !Arc::ptr_eq(m, o)); }
            gone = room;
            let stranger = self.ask_home && w.opens == Opens::Home && !d.let_in.contains(&w.who.0);
            let m = Arc::new(Member { stranger: stranger.into(), listed: (w.opens == Opens::List).into(), home: sender(w.link.session.to().ip()), id: d.next_id, key: w.who.0, run: w.who.1.into(), name: w.name, links: RwLock::new(vec![w.link.clone()]), inside: Mutex::default(), entered: false.into(), waits: false.into(), status: Mutex::default(), was_silent: false.into(), back_from: AtomicU64::new(0), punch: Mutex::default() });
            d.next_id += 1;
            // By a newer invite: sent for again.
            d.removed.remove(&w.who.0);
            self.s.say(format!("player {} looks at the game", m.id));
            members.push(m.clone());
            m
        };
        self.routes.write().unwrap().insert(here, Route::Member(m.clone(), w.link));
        // With the right version now; a new copy of the program may have a new key.
        self.turned_away.lock().unwrap().retain(|r| r.0 != Some(m.key) && r.2.name != m.name);
        drop((members, d));
        if let Some(o) = gone { self.s.say(format!("player {} has only looked, and makes room", o.id)); self.dismiss(&o, Some(FULL)); }
        let from = m.link().session.to().ip();
        // The way in works from outside: worth knowing for the next one.
        if is_public(from) && !self.is_home(from) && !self.proven.swap(true, Relaxed) { self.s.say("reached from outside"); }
        self.told();
        Some(m)
    }

    fn said(self: &Arc<Self>, m: &Arc<Member>, link: &Arc<Link>, kind: u8, body: &[u8]) {
        link.settled.store(1, Relaxed);
        if !link.allows(kind) { return; }
        match kind {
            PLAY | SEARCH => if m.entered.load(Relaxed) && let Some(i) = &*m.inside.lock().unwrap() { i.give(kind, body); },
            PING | PONG => link.heard(&self.wires, kind, body),
            // The goodbye of an earlier connection may come after the new one.
            BYE => if Arc::ptr_eq(link, &m.link()) { self.s.say(format!("player {} has left", m.id)); self.dismiss(m, None); }
            ENTER => {
                if !m.waits.swap(true, Relaxed) && m.asks() { self.s.say(format!("player {} asks to join, from the home network", m.id)); self.news.store(true, Relaxed); }
                self.enter(m);
                link.send(&self.wires, &self.about(m.entered.load(Relaxed)).write());
                if m.asks() { link.send(&self.wires, &[ASKED, 1]); }
            }
            LEAVE => {
                // He does not ask any more either.
                if m.asks() { self.news.store(true, Relaxed); }
                m.waits.store(false, Relaxed);
                if m.entered.swap(false, Relaxed) {
                    m.back_from.store(now() + 500, Relaxed);
                    if let Some(i) = m.inside.lock().unwrap().take() { i.close(); }
                    self.s.say(format!("player {} has left the game", m.id));
                    self.told();
                }
            }
            STATUS => if m.entered.load(Relaxed) {
                let new = Read(body).text(STATUS_LEN).unwrap_or_default();
                let mut old = m.status.lock().unwrap();
                // The clock tells it: nobody can wake this PC's program all the time.
                if *old != new { *old = new; self.news.store(true, Relaxed); }
            }
            _ => {}
        }
    }

    /// Gives a guest a place and an address for the game, if one is free.
    fn enter(self: &Arc<Self>, m: &Arc<Member>) {
        let members = self.members.lock().unwrap();
        // `members` stays locked: two at once must not get the last place.
        if m.stranger.load(Relaxed) || m.entered.load(Relaxed) || now() < m.back_from.load(Relaxed) || !members.iter().any(|o| Arc::ptr_eq(o, m)) || self.taken(&members) >= self.places() { return; }
        if m.listed.load(Relaxed) && self.crowd(&members, m.home()) {
            drop(members);
            self.s.say(format!("player {} comes from the list, and there are enough from this home", m.id));
            return self.dismiss(m, Some(CROWD));
        }
        if self.near(&members, m) >= (self.places() / 2).max(PLACES_EACH) { return; }
        let l = &self.s.local;
        let mut last = self.last_place.lock().unwrap();
        for k in 0..u32::from(l.places) {
            let place = last.wrapping_add(1 + k) % u32::from(l.places);
            // An address that something else on this PC has is skipped.
            let Ok(inside) = Inside::open(&self.s, Ipv4Addr::from(u32::from(l.others) + place)) else { continue };
            *last = place;
            let (me, to) = (Arc::downgrade(self), m.clone());
            if inside.carry(move |packet| if let Some(me) = me.upgrade() { to.link().send(&me.wires, packet); }).is_err() { break; }
            *m.inside.lock().unwrap() = Some(inside);
            m.entered.store(true, Relaxed);
            self.s.say(format!("player {} is in, place {place}", m.id));
            drop((members, last));
            self.told();
            return;
        }
        self.s.say("no address is free for a player");
    }
    /// How many others have a place who came from the same address or home as this one. At
    /// home there is no limit; the server first says only that they come from one home, and
    /// a moment later they have a way of their own.
    fn near(&self, members: &[Arc<Member>], m: &Member) -> usize {
        let at = |m: &Member| m.link().session.to().ip();
        let outside = |at: IpAddr| at.is_loopback() || !self.is_home(at);
        let (here, home) = (at(m), m.home());
        if !outside(here) { return 0; }
        members.iter().filter(|o| o.entered.load(Relaxed) && outside(at(o)) && (sender(at(o)) == sender(here) || o.home() == home) && !(o.key == m.key && o.link().silence() > SILENT)).count()
    }
    /// One home must not take a public game's places from everybody else.
    fn crowd(&self, members: &[Arc<Member>], home: IpAddr) -> bool { members.iter().filter(|m| m.entered.load(Relaxed) && m.listed.load(Relaxed) && m.home() == home).count() >= STRANGERS_OF_ONE.max(self.places() / 4) }
    fn taken(&self, members: &[Arc<Member>]) -> usize { 1 + members.iter().filter(|m| m.entered.load(Relaxed)).count() }

    fn dismiss(&self, m: &Arc<Member>, why: Option<u8>) {
        self.members.lock().unwrap().retain(|o| !Arc::ptr_eq(o, m));
        // Three times: there is no answer to it.
        if let Some(why) = why { for _ in 0..3 { m.link().send(&self.wires, &[BYE, why]); } }
        // The server need not pass on anything of him any more.
        if let (Some(s), Some(c)) = (&self.wires.1, channel(m.link().session.to())) { s.with(&self.wires, |x| x.drop_guest(c)); }
        self.routes.write().unwrap().retain(|_, r| !matches!(r, Route::Member(o, _) if Arc::ptr_eq(o, m)));
        m.entered.store(false, Relaxed);
        if let Some(i) = m.inside.lock().unwrap().take() { i.close(); }
        self.told();
    }

    // ------------------------------------------------ regularly

    fn about(&self, entered: bool) -> About {
        let players = self.taken(&self.members.lock().unwrap()) as u8;
        // Only who is in the game learns about further addresses of the host.
        About { game: self.game.lock().unwrap().clone(), players, most: self.places() as u8, entered, addresses: if entered && !self.hide { self.addresses() } else { Vec::new() } }
    }
    fn peers(&self) -> Vec<Peer> {
        let host = Peer { id: 0, you: true, name: called(clean(&self.s.name, 32)), status: self.status.lock().unwrap().clone(), address: None, delay: None, loss: 0.0, silent: 0, road: None };
        let members = self.members.lock().unwrap();
        std::iter::once(host).chain(members.iter().filter(|m| m.entered.load(Relaxed)).map(|m| {
            let link = m.link();
            let (delay, loss) = link.health();
            let silence = link.silence();
            Peer { id: m.id, you: false, name: m.name.clone(), status: m.status.lock().unwrap().clone(), address: m.inside.lock().unwrap().as_ref().map(|i| i.address), delay, loss, silent: if silence < SILENT { 0 } else { (silence / 1000) as u32 }, road: Some(self.road(m)) }
        })).collect()
    }
    fn road(&self, m: &Member) -> Road { let to = m.link().session.to(); Road::of(to, m.punch.lock().unwrap().at == Some(to)) }
    /// Both sides send to each other at the same moment; the guest takes the way that
    /// has opened.
    fn punch(&self, m: &Member, link: &Link, t: u64) {
        let Some(s) = self.wires.1.as_ref().filter(|_| !self.hide) else { return };
        let mut p = m.punch.lock().unwrap();
        match channel(link.session.to()) {
            Some(c) => if t >= p.ask {
                p.asked += 1;
                p.ask = t + match p.asked { 1..=2 => 2000, 3..=5 => 15_000, _ => 60_000 };
                s.with(&self.wires, |x| x.punch(c));
            },
            None => (p.asked, p.ask) = (0, 0),
        }
        if let Some(at) = p.at && t < p.until && t >= p.next { p.next = t + 200; link.send_to(&self.wires, at, &[TRY]); }
    }
    fn clock(&self) {
        // It shares locks with the threads that carry packets: if it had to wait for the
        // processor while it holds one, they would wait too.
        crate::hurry();
        let (mut next_list, mut next_news, mut next_look) = (0, 0, now() + 10_000);
        let (mut warned, mut next_ask, mut next_question) = (0, 0, 0);
        let mut met = now();
        while !self.stop.wait(50) {
            let t = now();
            let members = self.members.lock().unwrap().clone();
            for m in &members {
                let link = m.link();
                link.tick(&self.wires);
                // Both learn the other's address by it: not before he has joined.
                if m.entered.load(Relaxed) { self.punch(m, &link, t); }
                let silence = link.silence();
                let silent = silence > SILENT;
                if m.was_silent.swap(silent, Relaxed) != silent {
                    self.s.say(format!("player {} is {}", m.id, if silent { "silent" } else { "back" })); self.told();
                    // Perhaps it is this home that has a new address.
                    if silent && t > next_ask { next_ask = t + 60_000; self.stop.poke(); if let Some(s) = &self.wires.1 { s.with(&self.wires, |c| c.poke()); } }
                }
                if silence > LOST { self.s.say(format!("player {} is lost", m.id)); self.dismiss(m, None); }
            }
            // What the game says of itself changes with every map and player.
            if t >= next_question { next_question = t + 2000; if let Some(e) = self.everybody.upgrade() { e.give(SEARCH, &question(self.number)); } }
            // Not at every change: one guest could make the host send without end.
            if t >= next_list || t >= next_news && self.news.load(Relaxed) {
                self.news.store(false, Relaxed);
                // Asked again only now: somebody who came in since the list above would
                // else wait two seconds for his first word, and his news were forgotten.
                let members = self.members.lock().unwrap().clone();
                next_news = t + 500;
                next_list = t + 2000;
                self.register();
                let lines: Vec<Line> = self.peers().into_iter().map(|p| Line { id: p.id, name: p.name, status: p.status, delay: p.delay.map_or(u16::MAX, |d| d.min(9999) as u16), loss: p.loss.round() as u8, silent: p.silent.min(255) as u8 }).collect();
                // A game that says nothing any more is over, or loads a map; one in the menus is
                // not open yet. The others hear that, too.
                let shown = self.listed.lock().unwrap().filter(|s| s.1 + 8000 > t).map_or(vec![LISTED], |s| [&[LISTED][..], &s.0.write()].concat());
                for m in &members {
                    let entered = m.entered.load(Relaxed);
                    let link = m.link();
                    link.send(&self.wires, &self.about(entered).write());
                    if entered { link.send(&self.wires, &write_roster(&lines, m.id)); }
                    link.send(&self.wires, &shown);
                }
                // The delays in the list change all the time.
                if !members.is_empty() { self.s.changed(); }
            }
            if let Some(s) = &self.wires.1 && s.tick(&self.wires) { self.s.changed(); }
            // Friends who get the invite now need another way. It stays like this: the invite must not change all the time.
            if self.wires.1.as_ref().is_none_or(|m| !matches!(m.status(), Status::Silent | Status::Other)) { met = t; } else if t > met + 20_000 && !self.alone.swap(true, Relaxed) { self.told(); }
            if t >= next_look { next_look = t + 10_000; if self.look_around() { self.stop.poke(); } }
            let mut d = self.door.lock().unwrap();
            if d.waiting.values().any(|w| t > w.born + 10_000) || self.routes.read().unwrap().len() > 200 {
                d.waiting.retain(|_, w| t <= w.born + 10_000);
                let waiting: HashSet<[u8; 16]> = d.waiting.keys().copied().collect();
                self.routes.write().unwrap().retain(|_, r| !matches!(r, Route::Waiting(k) if !waiting.contains(k)));
            }
            drop(d);
            for t in self.wires.trouble() { self.s.say(t); }
            let refused = self.refused.load(Relaxed);
            if refused > warned { self.s.say(format!("{} knocks with an old invite", refused - warned)); warned = refused; }
            let mut g = self.greetings.lock().unwrap();
            g.retain(|x| x.1 > t);
            // Sent in the rhythm of the clock, slow enough for nobody to mind.
            if (t / 50).is_multiple_of(8) { for x in g.iter() { self.wires.send(x.0, &[seal::GREETING]); } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seal::{Key, Knock};
    use std::net::UdpSocket;
    use std::time::Duration;

    /// A guest with a program of his own that does what it likes.
    struct Raw { u: UdpSocket, key: Key, invite: Invite }
    impl Raw {
        fn new(host: &Host, at: [u8; 4]) -> Self {
            let u = UdpSocket::bind((Ipv4Addr::from(at), 0)).unwrap();
            u.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            Self { u, key: Key::new(), invite: Invite::read(&host.invite().unwrap()).unwrap() }
        }
        fn knock(&self) -> Option<Session> {
            static T: AtomicU64 = AtomicU64::new(1);
            let hello = Hello { time: T.fetch_add(1, Relaxed), run: self.key.run, name: "Eve".into(), version: String::new(), build: Some(crate::Build::default()) }.write();
            let mut k = Knock::new(&self.key, &self.invite.host, &self.invite.secret, &hello);
            self.u.send_to(&k.packet, self.invite.addresses[0]).unwrap();
            let mut b = [0; 2048];
            while let Ok((n, from)) = self.u.recv_from(&mut b) { if let Some((s, _)) = k.welcome(&b[..n], from) { return Some(s); } }
            None
        }
        fn say(&self, s: &Session, plain: &[u8]) {
            let mut b = [0; 1400];
            let n = s.seal(plain, &mut b);
            self.u.send_to(&b[..n], self.invite.addresses[0]).unwrap();
        }
    }
    fn ping() -> Vec<u8> { Write::kind(PING).u64(1).u64(1).u64(1).0 }
    fn soon(what: &str, mut so: impl FnMut() -> bool) { for _ in 0..200 { if so() { return; } std::thread::sleep(Duration::from_millis(10)); } panic!("{what}"); }
    fn wait(ms: u64) { std::thread::sleep(Duration::from_millis(ms)); }
    fn members(h: &Host) -> usize { h.inner.members.lock().unwrap().len() }

    #[test]
    fn another_network() {
        let m = |ip: &str| Mine { ip: ip.parse().unwrap(), prefix: 24, router: None, out: false };
        let home = [m("192.168.1.5"), m("2a02:1::5")];
        assert!(!moved(&home, &[m("192.168.1.5"), m("2a02:1::6")]));
        assert!(moved(&home, &[m("10.0.0.7"), m("2a02:1::5")]) && moved(&home, &[]));
    }

    #[test]
    fn a_busy_router() {
        let o = Opened { addresses: vec!["203.0.113.5:2350".parse().unwrap()], seconds: 3600 };
        let c = |a: Option<[u8; 4]>| Closed { outside: a.map(Ipv4Addr::from) };
        assert!(still_open(&o, &c(None)) && still_open(&o, &c(Some([203, 0, 113, 5]))));
        assert!(!still_open(&o, &c(Some([203, 0, 113, 6]))) && !still_open(&o, &c(Some([100, 64, 0, 1]))));
    }

    #[test]
    fn not_everybody_is_expected() {
        let h = Host::start(Settings::on_this_pc(Ipv4Addr::new(127, 83, 6, 1)), HostSettings::default()).unwrap();
        // To addresses of this PC where nobody listens.
        for k in 0..500u16 { h.expect(SocketAddr::from(([127, 83, 6, 60], 20_000 + k % 100))); }
        let g = h.inner.greetings.lock().unwrap();
        assert_eq!((g.len(), g.iter().map(|x| x.0).collect::<HashSet<_>>().len()), (EXPECTED, EXPECTED));
    }

    /// A launcher from before there were builds of the game: it stays outside, its player
    /// reads something that makes sense, and the host learns why nobody came.
    #[test]
    fn an_old_launcher() {
        let h = Host::start(Settings { version: "1.0".into(), build: Some(crate::Build::default()), ..Settings::on_this_pc(Ipv4Addr::new(127, 83, 7, 1)) }, HostSettings::default()).unwrap();
        let eve = Raw::new(&h, [127, 83, 7, 40]);
        for round in 1..4 {
            let hello = Hello { time: round, run: 1, name: "Eve".into(), version: "1.0".into(), build: None }.write();
            let mut k = Knock::new(&eve.key, &eve.invite.host, &eve.invite.secret, &hello);
            eve.u.send_to(&k.packet, eve.invite.addresses[0]).unwrap();
            let mut b = [0; 2048];
            let (n, from) = eve.u.recv_from(&mut b).unwrap();
            let (session, said) = k.welcome(&b[..n], from).unwrap();
            // The bytes that it knows: verdict, name, version.
            assert_eq!(said[..1 + 4 + 16], *[&[2u8, 6][..], b"Player", &[15], b"a newer version"].concat().get(..21).unwrap());
            // It is not told to come, and gets nowhere if it does.
            eve.say(&session, &[ENTER]);
            wait(50);
            assert_eq!((members(&h), h.peers().len()), (0, 1));
        }
        assert_eq!(h.refused(), [Refused { name: "Eve".into(), why: Why::OtherLauncher { newer: false } }], "once, not three times");
        println!("{}. {}", h.refused()[0].title(), h.refused()[0].text());
        // The next launcher after this one speaks in another way.
        let mut p = Knock::new(&eve.key, &eve.invite.host, &eve.invite.secret, b"?").packet;
        p[1] = seal::VERSION + 1;
        let end = p.len() - 16;
        let again = seal::check(&eve.invite.host, &p[..end]);
        p[end..].copy_from_slice(&again);
        eve.u.send_to(&p, eve.invite.addresses[0]).unwrap();
        soon("told", || h.refused().len() == 2);
        assert_eq!((h.refused()[1].title(), h.refused()[1].why), ("Somebody could not join".into(), Why::OtherLauncher { newer: true }));
        h.forget_refused();
        assert!(h.refused().is_empty());
        // The first one with a new launcher and the same game program.
        eve.say(&eve.knock().unwrap(), &[ENTER]);
        soon("in", || h.peers().len() == 2);
    }

    /// A host that does not know the build of its game: the version decides, so that a
    /// launcher from before there were builds comes in.
    #[test]
    fn only_a_version() {
        let h = Host::start(Settings { version: "1.0".into(), ..Settings::on_this_pc(Ipv4Addr::new(127, 83, 8, 1)) }, HostSettings::default()).unwrap();
        for (n, (version, build, why)) in [("1.0", None, None), ("1.0", Some(crate::Build { id: [7; 8], made: 9 }), None), ("0.9", None, Some(false)), ("1.0.1", None, Some(true)), ("", Some(crate::Build::default()), Some(true))].into_iter().enumerate() {
            let eve = Raw::new(&h, [127, 83, 8, 40 + n as u8]);
            let mut k = Knock::new(&eve.key, &eve.invite.host, &eve.invite.secret, &Hello { time: 1, run: 1, name: format!("Eve {n}"), version: version.into(), build }.write());
            eve.u.send_to(&k.packet, eve.invite.addresses[0]).unwrap();
            let mut b = [0; 2048];
            let (n, from) = eve.u.recv_from(&mut b).unwrap();
            let w = Welcome::read(&k.welcome(&b[..n], from).unwrap().1).unwrap();
            assert_eq!((w.verdict, w.version.as_str(), w.build), (if why.is_some() { Verdict::Version } else { Verdict::Come }, "1.0", None), "{version} {build:?}");
            assert_eq!(h.refused().pop().map(|r| r.why), why.map(|newer| Why::OtherLauncher { newer }));
            h.forget_refused();
        }
    }

    /// Knocks a second time in advance, and comes in by that when he is removed.
    #[test]
    fn a_second_door() {
        let h = Host::start(Settings::on_this_pc(Ipv4Addr::new(127, 83, 1, 1)), HostSettings::default()).unwrap();
        let eve = Raw::new(&h, [127, 83, 1, 40]);
        let first = eve.knock().unwrap();
        eve.say(&first, &[ENTER]);
        soon("in", || h.peers().len() == 2);
        wait(3);
        let second = eve.knock().unwrap();
        h.remove(h.peers()[1].id);
        for _ in 0..5 { eve.say(&second, &ping()); eve.say(&second, &[ENTER]); eve.say(&first, &[ENTER]); wait(20); }
        assert_eq!((members(&h), h.peers().len()), (0, 1), "removed is removed");
    }

    /// Whom the host has removed needs a new invite: the old one does not do, not even
    /// when it is in force again, nor the way by the home network.
    #[test]
    fn removed_until_a_new_invite() {
        let old: Secret = [7; 16];
        let h = Host::start(Settings::on_this_pc(Ipv4Addr::new(127, 83, 1, 60)), HostSettings { secret: Some(old), ..Default::default() }).unwrap();
        let mut eve = Raw::new(&h, [127, 83, 1, 61]);
        let into = |eve: &Raw, n: usize| { let Some(way) = eve.knock() else { return false }; for _ in 0..10 { eve.say(&way, &[ENTER]); wait(20); if h.peers().len() == n { return true; } } false };
        assert!(into(&eve, 2));
        h.remove(h.peers()[1].id);
        soon("out", || h.peers().len() == 1);
        assert!(!into(&eve, 2), "the same invite");
        h.new_invite();
        assert!(!into(&eve, 2), "the old one");
        eve.invite = Invite::read(&h.invite().unwrap()).unwrap();
        assert!(into(&eve, 2), "the new one");
        h.remove(h.peers()[1].id);
        soon("out again", || h.peers().len() == 1);
        h.change_invite(Some(old));
        eve.invite = Invite::read(&h.invite().unwrap()).unwrap();
        assert_eq!(eve.invite.secret, old);
        assert!(!into(&eve, 2), "the first one, in force again");
    }

    /// One guest with a new key for every connection: the others still find a place.
    #[test]
    fn one_who_wants_all_places() {
        let h = Host::start(Settings::on_this_pc(Ipv4Addr::new(127, 83, 86, 1)), HostSettings { players: 16, ..HostSettings::default() }).unwrap();
        let greedy: Vec<Raw> = (0..15).map(|_| Raw::new(&h, [127, 83, 86, 40])).collect();
        let hold = |from: usize| for r in &greedy[from..] { if let Some(s) = r.knock() { for _ in 0..3 { r.say(&s, &[ENTER]); wait(5); } } };
        // At most four of one address may look at the game at the same time: so in turns.
        for _ in 0..3 { hold(0); }
        wait(100);
        assert_eq!(h.peers().len(), 1 + 8, "half of 16 places");
        let ben = Raw::new(&h, [127, 83, 86, 41]);
        ben.say(&ben.knock().unwrap(), &[ENTER]);
        soon("Ben is in", || h.peers().len() == 10);
    }

    /// The goodbye of an old connection comes after the new one has been opened.
    #[test]
    fn a_late_goodbye() {
        let h = Host::start(Settings::on_this_pc(Ipv4Addr::new(127, 83, 2, 1)), HostSettings::default()).unwrap();
        let anna = Raw::new(&h, [127, 83, 2, 40]);
        let first = anna.knock().unwrap();
        anna.say(&first, &[ENTER]);
        soon("in", || h.peers().len() == 2);
        wait(3);
        let second = anna.knock().unwrap();
        anna.say(&second, &ping());
        wait(100);
        anna.say(&first, &[BYE, LEFT]);
        wait(100);
        assert_eq!(h.peers().len(), 2);
        anna.say(&second, &[BYE, LEFT]);
        soon("gone", || h.peers().len() == 1);
    }

    /// Anna's launcher crashes and is started again: the same person in her old place.
    #[test]
    fn started_again() {
        let h = Host::start(Settings::on_this_pc(Ipv4Addr::new(127, 83, 4, 1)), HostSettings::default()).unwrap();
        let mut anna = Raw::new(&h, [127, 83, 4, 40]);
        anna.say(&anna.knock().unwrap(), &[ENTER]);
        soon("in", || h.peers().len() == 2);
        let address = h.peers()[1].address;
        anna.key = Key::from_text(&anna.key.to_text()).unwrap();
        wait(3300);
        let s = anna.knock().unwrap();
        for _ in 0..3 { anna.say(&s, &[ENTER]); wait(30); }
        assert_eq!((h.peers().len(), h.peers()[1].address, h.peers()[1].silent), (2, address, 0));
    }

    /// Many who had an invite once knock without end. Friends still get in at once,
    /// and nobody gets more back than he has sent.
    #[test]
    fn old_friends() {
        let h = Host::start(Settings::on_this_pc(Ipv4Addr::new(127, 83, 5, 1)), HostSettings::default()).unwrap();
        let old: Vec<Raw> = (0..60).map(|k| Raw::new(&h, [127, 83, 5, 100 + k])).collect();
        h.new_invite();
        let stop = Arc::new(AtomicBool::new(false));
        let s = stop.clone();
        let noise = std::thread::spawn(move || {
            let (mut out, mut back, mut b) = (0, 0, [0; 2048]);
            for r in &old { r.u.set_nonblocking(true).unwrap(); }
            for k in 0.. {
                if s.load(Relaxed) { break; }
                // Half of them never knew any secret, only the host's key.
                let secret = |n| if n % 2 == 0 { old[0].invite.secret } else { [n as u8; 16] };
                for (n, r) in old.iter().enumerate() {
                    let p = Knock::new(&r.key, &r.invite.host, &secret(n), &Hello { time: k, run: 1, name: "x".into(), version: String::new(), build: None }.write()).packet;
                    if r.u.send_to(&p, r.invite.addresses[0]).is_ok() { out += p.len(); }
                    while let Ok((n, _)) = r.u.recv_from(&mut b) { back += n; }
                }
                wait(5);
            }
            (out, back)
        });
        wait(1500);
        let mut slowest = 0;
        for n in 0..10 {
            let t = now();
            let g = crate::Guest::look(&h.invite().unwrap(), Settings::on_this_pc(Ipv4Addr::new(127, 83, 5, 40))).unwrap();
            soon("found", || g.state() == crate::State::Found);
            slowest = slowest.max(now() - t);
            assert!(slowest < 1000, "{n}");
        }
        stop.store(true, Relaxed);
        let (out, back) = noise.join().unwrap();
        println!("{out} bytes of useless knocks, {back} bytes back; the slowest of 10 friends got in after {slowest} ms");
        assert!(back * 5 < out && members(&h) <= 1);
    }

    /// What launchers say to each other is little. More must not keep the host's
    /// launcher busy, nor its window.
    #[test]
    fn a_chatterbox() {
        let calls = Arc::new(AtomicU64::new(0));
        let c = calls.clone();
        let h = Host::start(Settings { notify: Some(Arc::new(move || { c.fetch_add(1, Relaxed); })), ..Settings::on_this_pc(Ipv4Addr::new(127, 83, 3, 1)) }, HostSettings::default()).unwrap();
        let eve = Raw::new(&h, [127, 83, 3, 40]);
        let s = eve.knock().unwrap();
        eve.say(&s, &[ENTER]);
        soon("in", || h.peers().len() == 2);
        eve.u.set_nonblocking(true).unwrap();
        let (before, mut answers, mut b) = (calls.load(Relaxed), 0, [0; 2048]);
        let from = std::time::Instant::now();
        for k in 0..20_000u32 {
            eve.say(&s, &match k % 3 { 0 => Write::kind(STATUS).text(&k.to_string(), STATUS_LEN).0, 1 => ping(), _ => vec![ENTER] });
            while eve.u.recv_from(&mut b).is_ok() { answers += 1; }
            if k % 20 == 0 { wait(1); }
        }
        wait(200);
        let calls = calls.load(Relaxed) - before;
        let took = from.elapsed().as_secs_f32();
        println!("20000 messages in {took:.1} s: the launcher was called {calls} times, {answers} answers");
        // So many a second, however long a busy PC takes for it.
        assert!((calls as f32) < 200.0 + 80.0 * took && (answers as f32) < 300.0 + 150.0 * took);
        eve.say(&s, &[BYE, LEFT]);
        soon("a goodbye always counts", || h.peers().len() == 1);
    }
}
