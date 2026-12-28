//! Whatever comes from outside must not end the program: with this library inside the
//! game that would end the match for everybody. So rubbish goes in at every door, also
//! well sealed, from guests who have the invite, from hosts and from servers. A panic in
//! any thread counts. It is always the same rubbish, so that what is found can be
//! found again. `SEED=7 RUBBISH=20`: other rubbish, and twenty times as much.
use crate::frames::*;
use crate::invite::Invite;
use crate::seal::{self, Key, Knock, Session, Visitor};
use crate::shown::{Shown, question};
use crate::wire::Wire;
use crate::*;
use meet::words::{Hear, How, Listed, Say};
use std::collections::VecDeque;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{Condvar, Mutex, Once};
use std::time::{Duration, Instant};

pub struct Dice(u64);
impl Dice {
    pub fn new() -> Self { Self(number("SEED", 1)) }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    }
    pub fn below(&mut self, n: usize) -> usize { (self.next() % n.max(1) as u64) as usize }
    /// Mistakes sit at the ends.
    pub fn byte(&mut self) -> u8 { match self.below(5) { 0 => 0, 1 => 0xFF, 2 => self.below(8) as u8, _ => self.next() as u8 } }
    pub fn bytes(&mut self, most: usize) -> Vec<u8> { let n = self.below(most + 1); (0..n).map(|_| self.byte()).collect() }
    pub fn array<const N: usize>(&mut self) -> [u8; N] { std::array::from_fn(|_| self.byte()) }
    pub fn text(&mut self) -> String { let b = self.bytes(40); String::from_utf8_lossy(&b).into_owned() }
    /// Something genuine with a few things wrong in it.
    pub fn spoil(&mut self, p: &[u8]) -> Vec<u8> {
        let mut p = p.to_vec();
        for _ in 0..1 + self.below(3) {
            let at = self.below(p.len());
            match self.below(6) {
                0 => p.truncate(at),
                1 => { let b = self.bytes(300); p.extend(b); }
                2 => { let b = self.bytes(5); p.splice(at..at, b); }
                3 => { let b = self.byte(); for x in p.iter_mut().skip(at).take(4) { *x = b; } }
                4 => if let Some(x) = p.get_mut(at) { *x = self.byte(); },
                _ => if let Some(x) = p.get_mut(at) { *x ^= 1 << self.below(8); },
            }
        }
        p
    }
    fn address(&mut self) -> SocketAddr {
        let ip: IpAddr = match self.below(5) { 0 => self.array::<16>().into(), 1 => [127, 0, 0, 1].into(), 2 => [192, 168, 1, self.byte()].into(), _ => self.array::<4>().into() };
        (ip, if self.below(8) == 0 { 0 } else { self.next() as u16 }).into()
    }
    fn about(&mut self) -> About {
        About { game: Game { name: self.text(), map: self.text(), mode: self.text(), files: self.array() }, players: self.byte(), most: self.byte(), entered: self.below(3) > 0, addresses: (0..self.below(12)).map(|_| self.address()).collect() }
    }
    fn roster(&mut self) -> Vec<u8> {
        let lines: Vec<Line> = (0..self.below(16)).map(|_| Line { id: self.below(5) as u32, name: self.text(), status: self.text(), delay: self.next() as u16, loss: self.byte(), silent: self.byte() }).collect();
        write_roster(&lines, self.below(5) as u32)
    }
    fn listed(&mut self) -> Vec<u8> { let s = Shown { players: self.below(18) as u32, places: self.below(18) as u32, mode_text: self.next() as u32, map: self.next() as u32, map_text: self.next() as u32, add_ons: self.next() as u32 }; [&[LISTED][..], &s.write()].concat() }
    /// What the game says: its question, something like a first packet or a goodbye, or anything.
    fn game(&mut self) -> Vec<u8> {
        let mut p = match self.below(4) { 0 => question(self.next() as u32), 1 => vec![0, 0, 0, 0, 1, 0, 0, 9], 2 => vec![0, 0, 0, 0, 0x40, 0], _ => self.bytes(LARGEST + 20) };
        if self.below(3) == 0 { p = self.spoil(&p); }
        p
    }
}
fn number(name: &str, or: u64) -> u64 { std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or) }
pub fn rounds(n: usize) -> usize { n * number("RUBBISH", 1) as usize }

static PANICS: AtomicUsize = AtomicUsize::new(0);
/// Counts the panics of all threads from now on.
pub fn watch() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| { let before = std::panic::take_hook(); std::panic::set_hook(Box::new(move |what| { PANICS.fetch_add(1, Relaxed); before(what); })); });
}
pub fn nobody_fell() { assert_eq!(PANICS.load(Relaxed), 0, "a thread has panicked"); }

/// A wire that ends in the test.
#[derive(Default)]
struct End { come: Mutex<Coming>, bell: Condvar, sent: Mutex<Vec<(SocketAddr, Vec<u8>)>> }
#[derive(Default)]
struct Coming { all: VecDeque<(SocketAddr, Vec<u8>)>, waits: bool, closed: bool }
impl Wire for End {
    fn send(&self, to: SocketAddr, data: &[u8]) -> std::io::Result<()> { let mut s = self.sent.lock().unwrap(); if s.len() > 5000 { s.drain(..2500); } s.push((to, data.to_vec())); Ok(()) }
    fn receive(&self, into: &mut [u8]) -> std::io::Result<(usize, SocketAddr)> {
        let mut c = self.come.lock().unwrap();
        loop {
            if c.closed { return Err(ErrorKind::ConnectionAborted.into()); }
            if let Some((from, d)) = c.all.pop_front() { let n = d.len().min(into.len()); into[..n].copy_from_slice(&d[..n]); return Ok((n, from)); }
            c.waits = true;
            self.bell.notify_all();
            c = self.bell.wait(c).unwrap();
            c.waits = false;
        }
    }
    fn close(&self) { self.come.lock().unwrap().closed = true; self.bell.notify_all(); }
    fn reaches(&self, _: SocketAddr) -> bool { true }
    fn port(&self) -> u16 { PORT }
}
impl End {
    fn give(&self, from: SocketAddr, p: &[u8]) { self.come.lock().unwrap().all.push_back((from, p.to_vec())); self.bell.notify_all(); }
    /// Until everything is read and dealt with.
    fn settle(&self) {
        let (end, mut c) = (Instant::now() + Duration::from_secs(20), self.come.lock().unwrap());
        while !c.closed && !(c.waits && c.all.is_empty()) {
            assert!(Instant::now() < end, "nobody listens any more");
            c = self.bell.wait_timeout(c, Duration::from_millis(20)).unwrap().0;
        }
    }
    /// What was sent there.
    fn take(&self, to: SocketAddr) -> Vec<Vec<u8>> { let mut s = self.sent.lock().unwrap(); let (a, b) = std::mem::take(&mut *s).into_iter().partition(|x| x.0 == to); *s = b; a.into_iter().map(|x: (SocketAddr, Vec<u8>)| x.1).collect() }
    fn wait_for<T>(&self, to: SocketAddr, what: impl FnMut(&[u8]) -> Option<T>) -> Option<T> { self.wait(8000, to, what) }
    fn wait<T>(&self, ms: u64, to: SocketAddr, mut what: impl FnMut(&[u8]) -> Option<T>) -> Option<T> {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end { if let Some(t) = self.take(to).iter().find_map(|p| what(p)) { return Some(t); } std::thread::sleep(Duration::from_millis(1)); }
        None
    }
}
fn sealed(s: &Session, plain: &[u8]) -> Vec<u8> { let mut b = [0; 2048]; let n = s.seal(plain, &mut b); b[..n].to_vec() }

fn settings(end: &Arc<End>, port: &Arc<GamePort>, name: &str) -> Settings {
    Settings { name: name.into(), build: Some(Build::default()), outside: Outside::Through(vec![end.clone()]), inside: Some(port.clone()), ..Settings::default() }
}
fn hello(time: u64, name: &str) -> Vec<u8> { Hello { time, run: 1, name: name.into(), version: String::new(), build: Some(Build::default()) }.write() }
/// Somebody with a program of his own, who has the invite. A wrong `hello` gets no answer.
fn come_in(end: &End, i: &Invite, key: &Key, at: SocketAddr, hello: &[u8], ms: u64) -> Option<(Session, Vec<u8>)> {
    let mut k = Knock::new(key, &i.host, &i.secret, hello);
    end.give(at, &k.packet);
    end.settle();
    end.wait(ms, at, |p| k.welcome(p, at))
}

#[test]
fn a_host_goes_on() {
    watch();
    let mut d = Dice::new();
    let (end, port) = (Arc::new(End::default()), GamePort::new());
    let s = Settings { log: Some(Arc::new(|_| {})), ..settings(&end, &port, "Ben") };
    let host = Host::start(s, HostSettings { public: true, game: Game { name: "Ben's game".into(), ..Game::default() }, ..HostSettings::default() }).unwrap();
    let mut i = Invite::read(&host.invite().unwrap()).unwrap();
    let at = |n: usize| SocketAddr::from(([203, 0, 113, n as u8], 1000 + n as u16));
    // From strangers, and from people who know the invite but not how to use it.
    let good = Knock::new(&Key::new(), &i.host, &i.secret, &hello(1, "Eve")).packet;
    for n in 0..rounds(60_000) {
        let mut p = match n % 6 {
            0 | 1 => { let mut p = d.bytes(1500); if let Some(x) = p.first_mut() { *x = d.below(12) as u8; } p }
            2 => { let q = [&[home::QUESTION, 1][..], &[7; 398]].concat(); if d.below(2) == 0 { q } else { d.spoil(&q) } }
            _ => d.spoil(&good),
        };
        // The two codes are right: they are easily made by whoever has the invite.
        if n % 6 > 3 && p.len() == good.len() {
            if n % 6 == 5 { let c = seal::proof(&i.secret, &p[..seal::SEALED]); p[seal::SEALED..seal::SEALED + 16].copy_from_slice(&c); }
            let k = p.len() - 16;
            let c = seal::check(&i.host, &p[..k]);
            p[k..].copy_from_slice(&c);
        }
        end.give(d.address(), &p);
        if n % 500 == 0 { end.settle(); }
    }
    end.settle();
    // Rightly sealed, but with rubbish inside.
    let (mut inside, mut said) = (0, 0);
    for n in 0..rounds(150) {
        let (key, from) = (Key::new(), at(n % 200));
        let h = hello(n as u64 + 5, "Eve");
        let mut h = match n % 3 { 0 => d.spoil(&h), 1 => d.bytes(128), _ => h };
        h.truncate(128);
        let Some((s, w)) = come_in(&end, &i, &key, from, &h, if n % 3 == 2 { 1000 } else { 5 }) else { continue };
        let _ = Welcome::read(&w);
        for k in 0..120 {
            let mut p = match d.below(8) {
                0 => [&[ENTER][..], &d.bytes(20)].concat(),
                1 => Write::kind(STATUS).text(&d.text(), STATUS_LEN).0,
                2 => d.about().write(),
                3 => [&[PING + d.below(2) as u8][..], &d.array::<24>()].concat(),
                4 => [&[PLAY + d.below(2) as u8][..], &d.game()].concat(),
                _ => d.bytes(LARGEST),
            };
            if d.below(4) == 0 { p = d.spoil(&p); }
            p.truncate(LARGEST);
            // The goodbye comes at the end.
            if p.is_empty() || p[0] == BYE && k < 110 { continue; }
            said += 1;
            let p = sealed(&s, &p);
            end.give(if d.below(30) == 0 { d.address() } else { from }, &if d.below(20) == 0 { d.spoil(&p) } else { p });
        }
        end.settle();
        inside += usize::from(host.peers().len() > 1);
        // What the host's own game says meanwhile, to anybody at all.
        for _ in 0..50 {
            let p = d.game();
            let to = match d.below(4) { 0 => Ipv4Addr::BROADCAST, 1 => Local::default().everybody(), 2 => Ipv4Addr::new(127, 0, 1, 1 + n as u8 % 200), _ => Ipv4Addr::from(d.array::<4>()) };
            port.send(d.below(2) == 0, to, &p);
        }
        let mut b = [0; 1200];
        for search in [false, true] { while let Some((len, from)) = port.receive(search, &mut b) { assert!(len > 0 && from.is_loopback()); } }
        // And what the window asks for.
        let _ = (host.reach(), host.invite(), host.refused().iter().map(|r| r.title() + &r.text()).collect::<Vec<_>>());
        match n % 20 { 5 => host.new_invite(), 7 => host.set_places(d.below(30)), 9 => host.remove(d.below(40) as u32), 11 => host.expect(d.address()), 13 => host.set_status(&d.text()), 15 => host.set_game(d.about().game), 17 => host.set_public(d.below(2) == 0), 19 => host.set_by_hand(Some(d.address())), _ => {} }
        // The first invite is good only until there is another.
        if n % 20 == 5 { let new = Invite::read(&host.invite().unwrap()).unwrap(); assert!(new.host == i.host && new.secret != i.secret); i = new; }
        // Those who left make no trouble for the next.
        for p in host.peers().into_iter().filter(|p| !p.you) { if d.below(3) == 0 { host.remove(p.id); } }
    }
    println!("{said} sealed packets with rubbish; {inside} times somebody was in the game");
    nobody_fell();
    assert!(said > rounds(3000) && inside > rounds(10), "the rubbish must get everywhere");
    // Afterwards it does what it is there for.
    for p in host.peers().into_iter().filter(|p| !p.you) { host.remove(p.id); }
    host.set_places(8);
    let i = Invite::read(&host.invite().unwrap()).unwrap();
    let (key, from) = (Key::new(), at(250));
    // The host does not calculate without end for those who know the invite; whoever is
    // genuine repeats his knock.
    let (s, _) = (0..20).find_map(|n| come_in(&end, &i, &key, from, &hello(9_000_000 + n, "Anna"), 200)).expect("a genuine guest");
    let mut b = [0; 2048];
    for _ in 0..3 { end.give(from, &sealed(&s, &[ENTER])); }
    end.wait_for(from, |p| s.open(p, from, &mut b).filter(|&n| b[0] == ABOUT && About::read(&b[1..n]).is_some_and(|a| a.entered))).expect("in the game");
    while port.receive(false, &mut b).is_some() {}
    end.give(from, &sealed(&s, &[&[PLAY][..], b"hello Ben"].concat()));
    end.settle();
    let (n, anna) = port.receive(false, &mut b).expect("the game hears the guest");
    assert_eq!(&b[..n], b"hello Ben");
    assert!(port.send(false, anna, b"hello Anna"));
    end.wait_for(from, |p| s.open(p, from, &mut b).filter(|&n| b[..n] == [&[PLAY][..], b"hello Anna"].concat())).expect("the guest hears the game");
    drop(host);
    nobody_fell();
}

/// People at home who have no invite and may only ask: whatever they send, nothing of it
/// reaches the game before the host has said yes.
#[test]
fn who_asks_at_home() {
    watch();
    let mut d = Dice::new();
    let (end, port) = (Arc::new(End::default()), GamePort::new());
    let host = Host::start(settings(&end, &port, "Ben"), HostSettings { ask_home: true, ..HostSettings::default() }).unwrap();
    let at = |n: usize| SocketAddr::from(([127, 9, 0, 1 + (n % 250) as u8], 1000 + n as u16));
    // What everybody at home is told: another one after `new_invite`.
    let told = || {
        end.give(at(250), &[&[home::QUESTION, seal::VERSION][..], &[7; home::LENGTH - 2]].concat());
        let code = end.wait_for(at(250), |a| a.windows(8).position(|w| w == b"CONQUEST").map(|k| String::from_utf8_lossy(&a[k..]).into_owned())).expect("everybody at home is told");
        Invite::read(&code).unwrap()
    };
    let mut i = told();
    let mut b = [0; 2048];
    let (mut asked, mut inside) = (0, 0);
    for n in 0..rounds(80) {
        let from = at(n);
        let Some((s, _)) = come_in(&end, &i, &Key::new(), from, &hello(n as u64 + 5, "Eve"), 500) else { continue };
        for k in 0..60 {
            let mut p = match d.below(8) {
                0 | 1 => vec![ENTER],
                2 => vec![LEAVE],
                3 => [&[PLAY + d.below(2) as u8][..], &d.game()].concat(),
                4 => vec![ASKED, d.byte()],
                5 => Write::kind(STATUS).text(&d.text(), STATUS_LEN).0,
                _ => d.bytes(200),
            };
            if d.below(5) == 0 { p = d.spoil(&p); }
            p.truncate(LARGEST);
            if p.is_empty() || p[0] == BYE && k < 55 { continue; }
            end.give(from, &sealed(&s, &p));
        }
        end.settle();
        asked = asked.max(host.asking().len());
        if n < rounds(40) {
            assert!(host.peers().len() == 1 && port.receive(false, &mut b).is_none(), "nobody has let him in");
            continue;
        }
        for (id, _) in host.asking() { match d.below(4) { 0 | 1 => host.let_in(id), 2 => host.decline(id), _ => {} } }
        let any = d.below(90) as u32;
        match d.below(8) { 0 => { host.new_invite(); i = told(); } 1 => host.let_in(any), 2 => host.decline(any), 3 => host.remove(any), 4 => host.set_places(d.below(20)), _ => {} }
        inside = inside.max(host.peers().len() - 1);
        while port.receive(false, &mut b).is_some() {}
    }
    println!("at most {asked} asked at once, {inside} were in");
    nobody_fell();
    assert!(asked > 3 && inside > 1, "the rubbish must get everywhere");
    // Afterwards the question still works, and a no is a no.
    host.set_places(16);
    for (id, _) in host.asking() { host.decline(id); }
    for p in host.peers().into_iter().filter(|p| !p.you) { host.remove(p.id); }
    for (name, yes) in [("Anna", true), ("Eve", false)] {
        let (key, from) = (Key::new(), SocketAddr::from(([127, 9, 1, 1 + u8::from(yes)], 5)));
        let come = |n: u64| (0..20).find_map(|k| come_in(&end, &i, &key, from, &hello(n + k, name), 200)).expect("he is heard");
        let (s, _) = come(100);
        for _ in 0..3 { end.give(from, &sealed(&s, &[ENTER])); }
        end.settle();
        let (id, who) = host.asking().pop().expect("the host sees who asks");
        assert_eq!(who, name);
        if yes {
            host.let_in(id);
            end.wait_for(from, |p| s.open(p, from, &mut b).filter(|&n| b[0] == ABOUT && About::read(&b[1..n]).is_some_and(|a| a.entered))).expect("in the game");
        } else {
            host.decline(id);
            assert_eq!(Welcome::read(&come(200).1).unwrap().verdict, Verdict::Declined);
        }
        assert_eq!((host.asking().len(), host.peers().len()), (0, 2));
    }
    drop(host);
    nobody_fell();
}

#[test]
fn a_guest_goes_on() {
    watch();
    let mut d = Dice::new();
    let (key, there) = (Key::new(), SocketAddr::from(([203, 0, 113, 5], PORT)));
    let secret = seal::random();
    let invite = Invite { host: key.public, secret, addresses: vec![there], server: None }.code();
    let (mut found, mut inside, mut ended) = (0, 0, std::collections::BTreeSet::new());
    for round in 0..rounds(60) {
        let (end, port) = (Arc::new(End::default()), GamePort::new());
        let guest = Guest::look(&invite, settings(&end, &port, "Anna")).unwrap();
        if round % 2 == 0 { guest.show().unwrap(); } else { guest.enter().unwrap(); }
        let knock = end.wait_for(there, |p| (p[0] == seal::KNOCK).then(|| p.to_vec())).expect("it knocks");
        // Before the answer: rubbish, also with the right code.
        for n in 0..150 {
            let refusal = seal::refusal(&key.public, &knock, 100 + d.byte() / 2);
            let p = match n % 3 { 0 => d.spoil(&refusal), 1 => { let mut p = d.bytes(400); if let Some(x) = p.first_mut() { *x = d.below(12) as u8; } p } _ => { let mut p = d.bytes(300); p.splice(0..0, [2, 1, knock[2], knock[3], knock[4], knock[5]]); p } };
            end.give(d.address(), &p);
        }
        let v = Visitor::new(&key, &secret, &knock).expect("a genuine knock");
        assert!(Hello::read(&v.hello).is_some());
        let right = Welcome { verdict: if round % 12 == 3 { Verdict::Declined } else { Verdict::Come }, name: d.text(), version: String::new(), build: Some(Build::default()) }.write();
        let mut say = match round % 6 { 4 => d.spoil(&right), 5 => d.bytes(100), _ => right };
        say.truncate(200);
        let Some((s, answer)) = v.welcome(&say, there) else { panic!("no answer to a genuine knock") };
        end.give(there, &answer);
        for n in 0..300 {
            let about = d.about().write();
            let roster = d.roster();
            let mut p = match d.below(8) {
                0 | 1 => about, 2 => roster, 3 => d.listed(),
                4 => [&[PLAY + d.below(2) as u8][..], &d.game()].concat(),
                5 => [&[PING + d.below(2) as u8][..], &d.array::<24>()].concat(),
                6 => match d.below(3) { 0 => vec![ASKED, d.byte()], k => vec![[TRY, TRIED][k - 1]] },
                _ => d.bytes(LARGEST),
            };
            if d.below(4) == 0 { p = d.spoil(&p); }
            p.truncate(LARGEST);
            if p.is_empty() || p[0] == BYE && n < 290 { continue; }
            let p = sealed(&s, &p);
            end.give(if d.below(30) == 0 { d.address() } else { there }, &if d.below(20) == 0 { d.spoil(&p) } else { p });
            // On a busy PC the thread that listens would come too late for all looks.
            if n % 10 == 9 { end.settle(); }
            // The game and the window go on asking meanwhile.
            let p = d.game();
            port.send(d.below(2) == 0, if d.below(4) == 0 { Ipv4Addr::BROADCAST } else { guest.host_address() }, &p);
            if let Some(f) = guest.found() { found += 1; let _ = (f.full(), f.quality(), format!("{f:?}")); }
            let _ = (guest.peers(), guest.busy(), guest.game_net());
            match n % 60 { 20 => guest.leave(), 30 => guest.enter().unwrap(), 40 => guest.set_status(&d.text()), _ => {} }
            inside += usize::from(matches!(guest.state(), State::In | State::Silent(_)));
            let mut b = [0; 100];
            for search in [false, true] { while port.receive(search, &mut b).is_some() {} }
        }
        end.settle();
        if let State::Ended(p) = guest.state() { ended.insert(p.kind()); let _ = p.to_string(); }
        drop(guest);
    }
    println!("{found} looks at a game, {inside} in it; ended: {ended:?}");
    nobody_fell();
    assert!(found > rounds(1000) && inside > rounds(100), "the rubbish must get everywhere");
}

/// A meeting server that has gone mad, for a host, a guest and the public list.
#[test]
fn a_mad_server() {
    watch();
    let mut d = Dice::new();
    let server: SocketAddr = "203.0.113.200:99".parse().unwrap();
    let key = Key::new();
    let secret = seal::random();
    let (mut ready, mut listed) = (0, 0);
    for round in 0..rounds(9) {
        let (end, port) = (Arc::new(End::default()), GamePort::new());
        let s = Settings { version: "1.0".into(), ..settings(&end, &port, "Ben") };
        enum Who { Host(Host), Guest(Guest), Public(Public) }
        let who = match round % 3 {
            0 => Who::Host(Host::start(s, HostSettings { meet: Some(Meet { server: server.to_string(), hide: round % 2 == 0 }), public: true, ..HostSettings::default() }).unwrap()),
            1 => { let g = Guest::look(&Invite { host: key.public, secret, addresses: vec![], server: Some(server.to_string()) }.code(), s).unwrap(); g.enter().unwrap(); Who::Guest(g) }
            _ => Who::Public(Public::look(s, &server.to_string()).unwrap()),
        };
        let (own, me) = (meet::seal::Own::default(), SocketAddr::from(([198, 51, 100, 1], 7)));
        let mut talk: Option<meet::seal::Seal> = None;
        let until = Instant::now() + Duration::from_millis(2500);
        while Instant::now() < until {
            let mut out: Vec<Vec<u8>> = vec![];
            for p in end.take(server) {
                match p[0] {
                    meet::seal::HELLO if d.below(6) == 0 => out.push([&[meet::seal::OTHER, d.byte()], &p[2..10]].concat()),
                    meet::seal::HELLO => out.extend(own.answer(0, me, &p)),
                    meet::seal::OPEN => if let Some((_, a, s)) = own.open(&p, 77) { talk = Some(s); out.push(a); },
                    meet::seal::TALK => if let Some(s) = &mut talk && let Some((n, say)) = s.open(&p).and_then(|b| Say::read(&b)) {
                        let hear = match say {
                            Say::List { .. } if d.below(6) == 0 => Hear::Later,
                            Say::List { from } => Hear::Games { from, all: [2, 6, 40][d.below(3)], games: (0..d.below(7)).map(|_| Listed { name: d.text(), map: d.text(), mode: d.text(), version: d.text(), players: d.byte(), places: d.byte(), host: d.array(), secret: d.array() }).collect() },
                            _ => Hear::Now(match d.below(8) { 0 => How::NotHere, 1 => How::Full, 2 => How::Unlisted, _ => How::Fine }),
                        };
                        out.push(s.seal(&hear.write(n)));
                    },
                    _ => {}
                }
            }
            if let Some(s) = &mut talk {
                for _ in 0..20 {
                    let peer = Hear::Peer { channel: d.below(4) as u32, at: d.address() }.write(0);
                    let b = if d.below(3) == 0 { d.spoil(&peer) } else { peer };
                    if !b.is_empty() && b.len() < 1000 { out.push(s.seal(&b)); }
                    let mut inner = d.bytes(300);
                    if let Some(x) = inner.first_mut() { *x = d.below(12) as u8; }
                    out.push([&[meet::seal::RELAY][..], &(d.below(4) as u32).to_le_bytes(), &inner].concat());
                }
            }
            for p in out { end.give(server, &if d.below(10) == 0 { d.spoil(&p) } else { p }); }
            end.settle();
            match &who {
                Who::Host(h) => { ready += usize::from(h.listed() == Some(true)); let _ = (h.invite(), h.reach(), h.peers()); }
                Who::Guest(g) => { let _ = (g.state(), g.found(), g.peers()); }
                Who::Public(p) => { let g = p.games(); listed += g.len(); for g in g { assert!(Invite::read(&g.invite).is_ok()); let _ = format!("{g:?}"); } ready += usize::from(p.answers() == Some(true)); }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    println!("{ready} times ready, {listed} games read");
    nobody_fell();
    assert!(ready > rounds(20) && listed > rounds(20), "the rubbish must get everywhere");
}

/// Answers from the home network, and what the game's own list makes of rubbish.
#[test]
fn a_list_goes_on() {
    watch();
    let mut d = Dice::new();
    let end = Arc::new(End::default());
    let ask = SocketAddr::from(([192, 168, 1, 255], PORT));
    let home = Home::look(settings(&end, &GamePort::new(), "Anna"), Some(vec![ask])).unwrap();
    let q = end.wait_for(ask, |p| Some(p.to_vec())).expect("it asks");
    let mut most = 0;
    for n in 0..rounds(20_000) {
        let i = Invite { host: d.array(), secret: d.array(), addresses: vec![], server: None };
        let about = d.about();
        let name = d.text();
        let Some(a) = home::answer(&q, &name, &about, &i.code()) else { continue };
        let a = match n % 4 { 0 => a, 1 => [&a[..10], &d.bytes(390)].concat(), 2 => [&a[..10], &d.spoil(&a[10..])].concat(), _ => d.spoil(&a) };
        end.give(SocketAddr::from(([192, 168, 1, d.byte()], 1 + d.next() as u16 / 2)), &a);
        if n % 500 == 0 { end.settle(); let g = home.games(); most = most.max(g.len()); let _ = format!("{g:?}"); }
    }
    assert!(most > 10, "{most} games at most");
    drop(home);

    // The list inside the game: few addresses, many offers.
    let port = GamePort::new();
    let s = Settings { outside: Outside::Only(Ipv4Addr::new(127, 81, 9, 1).into()), inside: Some(port.clone()), local: Local { places: 5, ..Local::default() }, ..Settings::default() };
    let words = Arc::new(|g: &Game| (g.map.len() % 3 != 0).then_some([g.map.len() as u32, 2, 3]));
    let games = Games::open(s, words).unwrap();
    let (mut shown, mut answers) = (0, 0);
    for n in 0..rounds(400) {
        let offers: Vec<_> = (0..d.below(12)).map(|_| { let i = Invite { host: d.array(), secret: d.array(), addresses: vec![SocketAddr::from(([127, 81, 9, 2], 9))], server: None }; let a = d.about(); (a.game, d.next() as usize, d.next() as usize, if d.below(9) == 0 { d.text() } else { i.code() }) }).collect();
        games.public(&offers);
        if n % 40 == 7 { let _ = games.invite(&offers.first().map_or(String::new(), |o| o.3.clone())); }
        // Not at once into every game: then there would be nothing left to show.
        for _ in 0..20 { let p = d.game(); if shown::is_wish(&p) && d.below(300) > 0 { continue; } port.send(d.below(3) > 0, if d.below(2) == 0 { Ipv4Addr::BROADCAST } else { Ipv4Addr::new(127, 0, 1, d.below(9) as u8) }, &p); }
        let all = games.all();
        shown = shown.max(all.len());
        // What the page of the game does with it.
        if let Some(e) = all.get(d.below(6) as usize) {
            match d.below(40) { 0 => { let _ = games.join(e.address); } 1 => games.leave(e.address), 2 => games.again(e.address), 3..=6 => games.forget(e.address), 7 => games.call(e.address, d.about().game), _ => {} }
        }
        let _ = games.with_current(|g| g.state());
        let mut b = [0; 1200];
        for search in [false, true] { while let Some((len, _)) = port.receive(search, &mut b) { assert!(len > 0); answers += usize::from(search); } }
        if n % 100 == 0 { std::thread::sleep(Duration::from_millis(1100)); }
    }
    println!("{most} games at home at most; {shown} in the game's list, {answers} answers to its questions");
    assert!(shown == 5 && answers > rounds(100), "the rubbish must get everywhere: {shown}, {answers}");
    drop(games);
    // Without any address there is no list, but also no end of the program.
    let s = Settings { outside: Outside::Only(Ipv4Addr::new(127, 81, 9, 1).into()), inside: Some(GamePort::new()), local: Local { places: 0, ..Local::default() }, ..Settings::default() };
    let games = Games::open(s, Arc::new(|_: &Game| None)).unwrap();
    assert_eq!(games.invite(&Invite { host: [3; 32], secret: [4; 16], addresses: vec![], server: None }.code()), Err(Problem::Full));
    nobody_fell();
}
