//! Several hosts side by side in the list of one game that has the library inside.
mod world;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tunnel::*;
use world::*;

const ALL: Ipv4Addr = Ipv4Addr::BROADCAST;
const WISH: [u8; 5] = [0x0a, 0, 0, 0, 1];
const GOODBYE: [u8; 13] = [0x0a, 0, 0, 1, 0x40, 0, 0, 0, 0, 6, 0, 0, 0];
const HASHES: [u32; 3] = [0x7827e92a, 0x95555c43, 0x57554ce6];
fn question(id: u32) -> Vec<u8> { [&[0x0a, 0, 0, 0x0a, 0x23, 0xa4, 0xc1][..], &id.to_be_bytes(), &[1, 2, 3, 4], &[0x0e, 0xa1, 0xb3, 0x98, 0x0e, 0xa1, 0xb3, 0x98]].concat() }
fn answer(q: &[u8], name: &str, players: u32, h: [u32; 3]) -> Vec<u8> {
    let mut a = q[..15].to_vec();
    a[2] = 1;
    for v in [0, 2350, name.len() as u32] { a.extend(v.to_be_bytes()); }
    a.extend(name.as_bytes());
    for v in [players, 8, h[0], h[1], h[2], 0] { a.extend(v.to_be_bytes()); }
    a
}
/// A hosting game, by calls: answers searches, and lets everybody in.
struct Hosting { host: Host, port: Arc<GamePort>, asked: usize }
fn inside(first: u8, name: &str) -> (Settings, Arc<GamePort>) { let p = GamePort::new(); (Settings { inside: Some(p.clone()), ..here(first, name) }, p) }
impl Hosting {
    fn new(first: u8, name: &str) -> Self {
        let (s, port) = inside(first, name);
        let h = HostSettings { game: Game { name: format!("{name}'s game"), map: "Helm'sDeep".into(), mode: "teamdm".into(), ..Game::default() }, ..HostSettings::default() };
        Self { host: Host::start(s, h).unwrap(), port, asked: 0 }
    }
    /// One picture of the game. Returns what guests have sent.
    fn step(&mut self) -> Vec<(Vec<u8>, Ipv4Addr)> {
        let mut b = [0; 1100];
        while let Some((n, _)) = self.port.receive(true, &mut b) { self.asked += 1; self.port.send(true, ALL, &answer(&b[..n], "Windows name", 3, HASHES)); }
        std::iter::from_fn(|| { let mut b = [0; 1100]; self.port.receive(false, &mut b).map(|(n, a)| (b[..n].to_vec(), a)) }).collect()
    }
}
fn get(p: &GamePort, search: bool) -> Option<(Vec<u8>, Ipv4Addr)> { let mut b = [0; 1100]; p.receive(search, &mut b).map(|(n, a)| (b[..n].to_vec(), a)) }

#[test]
fn three_invites() {
    let _one = alone();
    let mut hosts: Vec<Hosting> = ["Ben", "Cleo", "Kim"].iter().enumerate().map(|(n, name)| Hosting::new(1 + 20 * n as u8, name)).collect();
    let (s, port) = inside(100, "Anna");
    let games = Games::open(s, Arc::new(|_| None)).unwrap();
    let t = Instant::now();
    let at: Vec<_> = hosts.iter().map(|h| games.invite(&h.host.invite().unwrap()).unwrap()).collect();
    println!("three invites taken in {:.1} ms", t.elapsed().as_secs_f32() * 1000.0);
    until("all found", 3.0, || { for h in &mut hosts { h.step(); } games.all().iter().all(|e| e.state == Some(State::Found) && e.game.map == "Helm'sDeep") });
    // Everybody answers with the game's own words, from an address of his own.
    let q = question(77);
    let mut seen = Vec::new();
    until("three answers", 5.0, || {
        for h in &mut hosts { h.step(); }
        port.send(true, ALL, &q);
        while let Some(mut a) = get(&port, true) { a.0[11..15].copy_from_slice(&q[11..15]); if !seen.contains(&a) { seen.push(a); } }
        std::thread::sleep(Duration::from_millis(20));
        seen.len() == 3
    });
    for (n, name) in ["Ben", "Cleo", "Kim"].iter().enumerate() { assert!(seen.contains(&(answer(&q, &format!("{name}'s game"), 3, HASHES), at[n]))); }
    // Searching wildly does not reach any host.
    let before: usize = hosts.iter().map(|h| h.asked).sum();
    let t = Instant::now();
    for _ in 0..10_000 { port.send(true, ALL, &q); }
    println!("10000 searches answered three times each in {:.1} ms", t.elapsed().as_secs_f32() * 1000.0);
    while get(&port, true).is_some() {}
    for h in &mut hosts { h.step(); assert_eq!(h.host.peers().len(), 1); }
    assert!(hosts.iter().map(|h| h.asked).sum::<usize>() <= before + 3);
    // The first real packet goes in by itself, once, and only to the one chosen.
    let mut got = Vec::new();
    let t = Instant::now();
    port.send(false, at[1], &WISH);
    until("the wish at Cleo's game", 1.0, || { got.extend(hosts[1].step()); !got.is_empty() });
    println!("the first packet was {:.0} ms under way, joining included", t.elapsed().as_secs_f32() * 1000.0);
    assert_eq!((got.len(), &got[0].0[..]), (1, &WISH[..]));
    assert_eq!(hosts.iter().map(|h| h.host.peers().len()).collect::<Vec<_>>(), [1, 2, 1]);
    hosts[1].port.send(false, got[0].1, b"0123456789");
    until("back", 1.0, || get(&port, false) == Some((b"0123456789".to_vec(), at[1])));
    until("both in the list of players", 1.0, || games.with_current(|g| g.peers().len()) == Some(2));
    // Goodbye: out of the game at once, but still in the list; then into another one.
    port.send(false, at[1], &GOODBYE);
    until("the goodbye", 1.0, || hosts[1].step().iter().any(|p| p.0 == GOODBYE));
    until("the place is free", 1.0, || hosts[1].host.peers().len() == 1);
    assert!(games.with_current(|_| ()).is_none());
    port.send(false, at[2], &WISH);
    until("in the next game", 1.0, || !hosts[2].step().is_empty());
    // A second time into the first one.
    port.send(false, at[2], &GOODBYE);
    port.send(false, at[1], &WISH);
    until("in the first game again", 1.0, || !hosts[1].step().is_empty());
    // The game ends without a word, or its wish was never repeated: the place is not kept for ever.
    until("the place is free again", 65.0, || { hosts[1].step(); hosts[1].host.peers().len() == 1 });
    // Cleo ends her game: it leaves the list.
    drop(hosts.remove(1));
    until("ended", 1.0, || games.all().iter().any(|e| matches!(e.state, Some(State::Ended(_)))));
    until("gone", 15.0, || games.all().len() == 2);
}

#[test]
fn home_and_public() {
    let _one = alone();
    let mut hosts = [Hosting::new(1, "Ben"), Hosting::new(21, "Cleo")];
    let (s, port) = inside(100, "Anna");
    let games = Games::open(s, Arc::new(|g: &Game| (g.map == "Helm'sDeep").then_some(HASHES))).unwrap();
    // Ben is found at home, Cleo comes from a list. Nobody has a connection.
    games.search_home(true, Some(vec![(ip(1), hosts[0].host.port()).into()])).unwrap();
    let far = Game { name: "Far away".into(), map: "Helm'sDeep".into(), mode: "teamdm".into(), ..Game::default() };
    let list = [(far, 5, 8, hosts[1].host.invite().unwrap())];
    games.public(&list);
    until("both", 4.0, || games.all().len() == 2);
    std::thread::sleep(Duration::from_millis(300));
    assert!(games.all().iter().all(|e| e.state.is_none()));
    let q = question(5);
    port.send(true, ALL, &q);
    let mut a: Vec<_> = std::iter::from_fn(|| get(&port, true)).collect();
    println!("{} answers", a.len());
    a.sort_by_key(|a| a.0.len());
    // The first search wakes the list, which may answer it a second time in this moment.
    a.dedup_by_key(|a| a.1);
    // From the home network comes the delay, too: that much earlier is the clock in the
    // answer. Of the other game it may be known already.
    let clock = |a: &[u8]| u32::from_be_bytes(a[11..15].try_into().unwrap());
    assert!((1..60).contains(&clock(&q).wrapping_sub(clock(&a[1].0))) && clock(&q).wrapping_sub(clock(&a[0].0)) < 60);
    for a in &mut a { a.0[11..15].copy_from_slice(&q[11..15]); }
    assert_eq!((a.len(), &a[0].0, &a[1].0), (2, &answer(&q, "Far away", 5, HASHES), &answer(&q, "Ben's game", 1, HASHES)));
    // Without being asked again the list hears what is new.
    until("news", 3.0, || get(&port, true).is_some());
    // The first packet makes the connection, the way in included.
    for (n, a) in [(1, a[0].1), (0, a[1].1)] {
        let t = Instant::now();
        port.send(false, a, &WISH);
        let call = t.elapsed();
        let mut from = None;
        until("in", 2.0, || { from = from.or(hosts[n].step().first().map(|p| p.1)); from.is_some() });
        println!("in after {:.0} ms; the game itself waited {:.2} ms", t.elapsed().as_secs_f32() * 1000.0, call.as_secs_f32() * 1000.0);
        hosts[n].port.send(false, from.unwrap(), b"0123456789");
        until("back", 1.0, || get(&port, false).is_some());
        port.send(false, a, &GOODBYE);
        until("out", 1.0, || hosts[n].host.peers().len() == 1);
    }
    let t = Instant::now();
    drop(games);
    println!("the list closed in {:.1} ms", t.elapsed().as_secs_f32() * 1000.0);
    assert!(!port.send(true, ALL, &q));
}

/// Sixteen in one game, all without sockets towards the games.
#[test]
fn a_full_game() {
    let _one = alone();
    let (s, port) = inside(1, "Ben");
    let host = Host::start(s, HostSettings { players: 16, ..game() }).unwrap();
    let all: Vec<_> = (0..15u8).map(|n| { let (s, p) = inside(20 + 2 * n, "Guest"); let to = s.local.others; let g = Guest::look(&host.invite().unwrap(), s).unwrap(); g.enter().unwrap(); (g, p, to) }).collect();
    until("everybody in", 5.0, || all.iter().all(|g| g.0.state() == State::In));
    let (mut slowest, mut sum) = (Duration::ZERO, Duration::ZERO);
    for round in 0..200u32 {
        for (n, g) in all.iter().enumerate() { let mut b = vec![n as u8; 400]; b[..5].copy_from_slice(&[0x0a, 0, 0, 0, 4]); b[5..9].copy_from_slice(&round.to_le_bytes()); let t = Instant::now(); g.1.send(false, g.2, &b); sum += t.elapsed(); slowest = slowest.max(t.elapsed()); }
        let mut n = 0;
        until("fifteen packets", 1.0, || { while get(&port, false).is_some() { n += 1; } n == 15 });
    }
    println!("one call to send: {:.1} us on average, {:.1} us at most", sum.as_secs_f32() * 1e6 / 3000.0, slowest.as_secs_f32() * 1e6);
}

/// Between two games of the same host: strangers at home do not find it, but who was
/// in it stays, and the invite is still good.
#[test]
fn a_resting_host() {
    let _one = alone();
    let ben = Hosting::new(1, "Ben");
    let invite = ben.host.invite().unwrap();
    let open = |first| Games::open(inside(first, "Anna").0, Arc::new(|_: &Game| Some(HASHES))).unwrap();
    let games = open(100);
    let door = vec![(ip(1), ben.host.port()).into()];
    games.search_home(true, Some(door.clone())).unwrap();
    until("found at home", 4.0, || games.all().len() == 1);
    let guest = Guest::look(&invite, inside(40, "Cleo").0).unwrap();
    guest.enter().unwrap();
    until("in", 3.0, || guest.state() == State::In);
    ben.host.set_status("waiting");
    ben.host.set_at_home(false);
    until("no longer found at home", 20.0, || games.all().is_empty());
    assert_eq!(guest.state(), State::In);
    assert_eq!(ben.host.invite().unwrap(), invite);
    let other = Guest::look(&invite, inside(60, "Kim").0).unwrap();
    until("the same invite is good", 3.0, || other.state() == State::Found);
    ben.host.set_at_home(true);
    until("found again", 5.0, || games.all().len() == 1);
}

/// The meeting server on this PC, as the program does it.
struct Server { at: SocketAddr, core: Arc<Mutex<meet::server::Server>>, stop: Arc<AtomicBool> }
impl Server {
    fn new() -> Self {
        let me = Self { at: (ip(200), 2370).into(), core: Arc::default(), stop: Arc::default() };
        let (u, core, stop) = (UdpSocket::bind(me.at).unwrap(), me.core.clone(), me.stop.clone());
        u.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        std::thread::spawn(move || {
            let (start, mut b, mut next) = (Instant::now(), [0u8; 2048], 0);
            while !stop.load(Relaxed) {
                let r = u.recv_from(&mut b);
                let (now, mut s) = (1_000_000 + start.elapsed().as_millis() as u64, core.lock().unwrap());
                if let Ok((n, from)) = r { s.packet(now, from, &b[..n], &mut |to, p| { let _ = u.send_to(p, to); }); }
                if now > next { next = now + 1000; s.tick(now); }
            }
        });
        me
    }
}
impl Drop for Server { fn drop(&mut self) { self.stop.store(true, Relaxed); } }

/// From one game into the list of the others, by the meeting server alone: nobody has copied
/// an invite, and nobody is in the same home.
#[test]
fn a_public_game() {
    let _one = alone();
    let server = Server::new();
    let name = server.at.to_string();
    let (s, port) = inside(1, "Ben");
    let game = Game { name: "Ben's game".into(), map: "Helm'sDeep".into(), mode: "teamdm".into(), ..Game::default() };
    let host = Host::start(s, HostSettings { game, players: 8, at_home: false, meet: Some(Meet { server: name.clone(), hide: false }), public: true, ..HostSettings::default() }).unwrap();
    let mut ben = Hosting { host, port, asked: 0 };
    // Three other games, each with the list open; all three have the same address outside, as in one home.
    let mut others: Vec<_> = [("Anna", 100u8), ("Cleo", 140), ("Kim", 180)].into_iter().map(|(name_, first)| {
        let (mut s, port) = inside(first, name_);
        s.outside = Outside::Only(ip(100).into());
        let list = Public::look(Settings { inside: None, ..s.clone() }, &name).unwrap();
        (Games::open(s, Arc::new(|g: &Game| (g.map == "Helm'sDeep").then_some(HASHES))).unwrap(), port, list)
    }).collect();
    let look = |o: &(Games, Arc<GamePort>, Public)| o.0.public(&o.2.games().into_iter().map(|g| (g.game, g.players, g.places, g.invite)).collect::<Vec<_>>());
    println!("in everybody's list after {:.1} s", until("in the lists", 9.0, || { ben.step(); others.iter().all(|o| { look(o); o.0.all().len() == 1 }) }));
    assert_eq!(ben.host.listed(), Some(true));
    // The delay is known by a short look, of which the host reads nothing, and nobody learns an address by it.
    println!("the delay after {:.1} s", until("the delay", 6.0, || { ben.step(); others.iter().all(|o| { look(o); o.0.all()[0].delay.is_some() }) }));
    assert_eq!((ben.host.peers().len(), ben.host.refused().len(), server.core.lock().unwrap().counts().punches), (1, 0, 0));
    // Two of one home get in, the third reads why he does not; for him the game stays in the list.
    for (n, o) in others.iter_mut().enumerate() {
        let to = o.0.all()[0].address;
        o.0.join(to).unwrap();
        let end = |o: &(Games, Arc<GamePort>, Public)| o.0.all()[0].state.clone();
        if n < 2 {
            until("in", 4.0, || { ben.step(); end(o) == Some(State::In) && o.0.all()[0].open == Some(true) });
            o.1.send(false, to, &WISH);
            until("the wish", 2.0, || ben.step().iter().any(|p| p.0 == WISH));
        } else {
            until("refused", 4.0, || { ben.step(); matches!(end(o), Some(State::Ended(Problem::Crowd))) });
            o.0.leave(to);
            assert_eq!((o.0.all().len(), end(o)), (1, None));
        }
    }
    assert_eq!(ben.host.peers().len(), 3);
    // With an invite he comes in after all.
    let invite = ben.host.invite().unwrap();
    let to = others[2].0.invite(&invite).unwrap();
    others[2].0.join(to).unwrap();
    until("in with the invite", 4.0, || { ben.step(); others[2].0.all()[0].state == Some(State::In) });
    // Out of the list: nobody new finds the game, and who is in it stays.
    ben.host.set_public(false);
    until("out of the list", 4.0, || { ben.step(); others.iter().all(|o| o.2.games().is_empty()) });
    assert_eq!((ben.host.listed(), ben.host.peers().len()), (None, 4));
}
