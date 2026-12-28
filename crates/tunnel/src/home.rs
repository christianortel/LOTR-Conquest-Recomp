//! Finds games in the own home network without an invite. The one who looks asks
//! everybody in the network; launchers that host and want to be found answer.
//!
//! Question [6, version, number(8), zeros up to 400 bytes]; answer [7, version,
//! number(8), host's name, game, invite without addresses]. The answer is shorter
//! than the question, so nobody can use a host to flood somebody else.
use crate::addresses::{broadcast, mine};
use crate::frames::{About, Read, Write};
use crate::invite::Invite;
use crate::seal::{VERSION, random};
use crate::wire::Wires;
use crate::{Game, PORT, Settings, Stop, now};
use meet::limit::Slots;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

pub const QUESTION: u8 = 6;
const ANSWER: u8 = 7;
pub const LENGTH: usize = 400;

pub fn answer(question: &[u8], name: &str, about: &About, code: &str) -> Option<Vec<u8>> {
    if question.len() != LENGTH || question[1] != VERSION { return None; }
    let mut w = Write::default().u8(ANSWER).u8(VERSION);
    w.0.extend(&question[2..10]);
    let a = w.name(name).game(&about.game).u8(about.players).u8(about.most).text(code, 200).0;
    (a.len() <= LENGTH).then_some(a)
}

/// A game in the home network.
#[derive(Clone, PartialEq, Eq)]
pub struct HomeGame {
    pub host: String,
    pub game: Game,
    pub players: usize,
    pub places: usize,
    /// There and back, in milliseconds.
    pub delay: Option<u32>,
    /// For `Guest::look`. Works only in this network.
    pub invite: String,
}

/// Without the invite, which must not get into a log by accident.
impl std::fmt::Debug for HomeGame {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "HomeGame({:?} by {:?}, {} of {})", self.game, self.host, self.players, self.places) }
}

/// Looks for games in the home network as long as it lives.
pub struct Home { inner: Arc<Inner> }
struct Inner { s: Settings, wires: Wires, number: [u8; 8], asked: AtomicU64, found: Mutex<Vec<(SocketAddr, u64, HomeGame)>>, senders: Mutex<Slots>, stop: Stop }
/// So many games of one PC: it is asked at so many ports. Else one could fill the list with games that do not exist.
const OF_ONE_PC: usize = 4;

impl Home {
    /// `ask`: for tests, whom to ask instead of the whole network.
    pub fn look(s: Settings, ask: Option<Vec<SocketAddr>>) -> Result<Self, crate::Problem> {
        let wires = Wires::open(&s.outside, 0, 0)?;
        let new = Self { inner: Arc::new(Inner { s, wires, number: random(), asked: AtomicU64::new(0), found: Mutex::default(), senders: Mutex::new(Slots::new(20.0, 40.0)), stop: Stop::default() }) };
        for w in new.inner.wires.0.clone() {
            let me = new.inner.clone();
            crate::thread("tunnel home", move || {
                let mut b = [0u8; 2048];
                while let Ok((n, from)) = w.receive(&mut b) { if me.stop.is() { break; } me.heard(&b[..n], from); }
            })?;
        }
        let me = new.inner.clone();
        crate::thread("tunnel home", move || {
            let mut q = vec![QUESTION, VERSION];
            q.extend(me.number);
            q.resize(LENGTH, 0);
            loop {
                let all = ask.clone().unwrap_or_else(|| mine().iter().filter_map(broadcast).flat_map(|ip| (PORT..PORT + 4).map(move |p| SocketAddr::from((ip, p)))).collect());
                me.asked.store(now(), Relaxed);
                for a in all { me.wires.send(a, &q); }
                if me.stop.wait(1500) { break; }
                let mut f = me.found.lock().unwrap();
                let before = f.len();
                f.retain(|g| g.1 + 6000 > now());
                let fewer = f.len() < before;
                drop(f);
                if fewer { me.s.changed(); }
            }
        })?;
        Ok(new)
    }
    pub fn games(&self) -> Vec<HomeGame> { self.inner.found.lock().unwrap().iter().map(|g| g.2.clone()).collect() }
}
impl Drop for Home { fn drop(&mut self) { self.inner.stop.now(); self.inner.wires.close(); } }

impl Inner {
    fn heard(&self, p: &[u8], from: SocketAddr) {
        if p.len() < 10 || p[..2] != [ANSWER, VERSION] || p[2..10] != self.number { return; }
        // An honest one says no more than four things in 1.5 seconds.
        if !self.senders.lock().unwrap().take(from.ip(), now()) { return; }
        let mut r = Read(&p[10..]);
        let mut read = || Some((r.name()?, r.game()?, r.u8()?, r.u8()?, r.text(200)?));
        let Some((host, game, players, places, code)) = read() else { return };
        let Ok(mut i) = Invite::read(&code) else { return };
        // Never leads anywhere but to the one who has answered.
        (i.addresses, i.server) = (vec![from], None);
        // The next question may go out at this very moment.
        let delay = now().saturating_sub(self.asked.load(Relaxed)).min(9999) as u32;
        let new = HomeGame { host, game, players: players.into(), places: places.into(), delay: Some(delay), invite: i.code() };
        let mut f = self.found.lock().unwrap();
        let old = f.iter().position(|g| Invite::read(&g.2.invite).is_ok_and(|o| o.host == i.host));
        let changed = match old {
            // A host with cable and Wi-Fi answers twice; the first way stays.
            Some(n) if f[n].0 != from && f[n].1 + 4000 > now() => false,
            // The delay is never quite the same: that alone is no news.
            Some(n) => { let c = f[n].2 != HomeGame { delay: f[n].2.delay, ..new.clone() }; f[n] = (from, now(), new); c }
            None if f.len() < 50 && f.iter().filter(|g| g.0.ip() == from.ip()).count() < OF_ONE_PC => { f.push((from, now(), new)); f.sort_by_key(|g| g.2.host.to_lowercase()); true }
            None => false,
        };
        drop(f);
        if changed { self.s.changed(); }
    }
}

/// Hundreds of PCs that all say something, all the time: an honest host is still heard.
#[test]
fn many_pcs_cannot_hide_a_game() {
    let s = Settings::on_this_pc([127, 81, 0, 153].into());
    let wires = Wires::open(&s.outside, 0, 0).unwrap();
    let me = Inner { s, wires, number: random(), asked: AtomicU64::new(0), found: Mutex::default(), senders: Mutex::new(Slots::new(20.0, 40.0)), stop: Stop::default() };
    let mut question = vec![QUESTION, VERSION];
    question.extend(me.number);
    question.resize(LENGTH, 0);
    let say = |from: [u8; 4], host: u16| {
        let mut key = [0; 32];
        key[..2].copy_from_slice(&host.to_be_bytes());
        let code = Invite { host: key, secret: [1; 16], addresses: Vec::new(), server: None }.code();
        me.heard(&answer(&question, "Somebody", &About { game: Game::default(), players: 1, most: 16, entered: false, addresses: Vec::new() }, &code).unwrap(), (from, PORT).into());
    };
    let honest = [192, 168, 1, 7];
    say(honest, 9999);
    let heard = || me.found.lock().unwrap().iter().find(|g| g.0.ip() == std::net::Ipv4Addr::from(honest)).map(|g| g.1).unwrap();
    for round in 0..10 {
        for n in 0..2000u16 { say([10, 0, (n >> 8) as u8, n as u8], n); }
        std::thread::sleep(std::time::Duration::from_millis(5));
        let before = now();
        say(honest, 9999);
        assert!(heard() >= before, "round {round}");
    }
}
