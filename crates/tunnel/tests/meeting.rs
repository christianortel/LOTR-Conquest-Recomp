//! With the meeting server: every kind of router, hidden addresses, breaks, the public list.
mod world;
use std::time::{Duration, Instant};
use tunnel::*;
use world::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum At { Open, Usual, Strict, Shared }
const ALL: [At; 4] = [At::Open, At::Usual, At::Strict, At::Shared];
/// A home with a PC in it. `Shared`: the provider has a router of its own in front.
fn home(w: &World, at: At, n: u8, port: u16) -> Pc {
    let kind = match at { At::Open => Kind::Open, At::Strict => Kind::Strict, _ => Kind::Usual };
    let outer = format!("198.51.100.{n}");
    let r = if at == At::Shared { let p = w.router(Kind::Usual, &outer); w.router_behind(kind, &format!("100.64.0.{n}"), Some(p)) } else { w.router(kind, &outer) };
    // Real routers remember a path for half a minute and more, some only ten seconds.
    for r in &mut w.net.lock().unwrap().routers { r.forgets = Duration::from_secs(10); }
    w.pc(&format!("192.168.{n}.5:{port}"), Some(r))
}
fn say(s: Settings, who: &'static str) -> Settings { Settings { log: Some(std::sync::Arc::new(move |l: &str| println!("  {who} | {l}"))), ..s } }
fn invite(h: &Host) -> String { until("the invite", 3.0, || h.invite().is_some()); h.invite().unwrap() }
#[track_caller]
fn both_ways(host: &Host, host_game: &Fake, guest: &Fake, first: u8) {
    let a = host.peers()[1].address.unwrap();
    guest.play.send_to(b"there", (ip(first + 2), 2350)).unwrap();
    assert_eq!(Fake::get(&host_game.play), (b"there".to_vec(), (a, 2350).into()));
    host_game.play.send_to(b"back", (a, 2350)).unwrap();
    assert_eq!(Fake::get(&guest.play).0, b"back");
}

/// Every host with every guest, without any router opened and without an address in the invite.
#[test]
fn every_pair() {
    let _one = alone();
    let mut table = Vec::new();
    for h in ALL { for g in ALL {
        let w = World::new(Line { delay: 20.0, ..Line::default() });
        let m = Meeting::new(&w);
        let (pc, gpc) = (home(&w, h, 10, 2350), home(&w, g, 20, 50000));
        println!("host {h:?}, guest {g:?}");
        let s = say(through(&pc, 1, "Ben"), "host");
        let host_game = Fake::new(&s);
        let host = Host::start(s, met(false)).unwrap();
        let code = invite(&host);
        assert_eq!((Invite::read(&code).unwrap().addresses, host.reach()), (vec![], Reach::Server));
        let s = say(through(&gpc, 20, "Anna"), "guest");
        let fake = Fake::new(&s);
        let t = Instant::now();
        let guest = Guest::look(&code, s).unwrap();
        guest.enter().unwrap();
        until("in", 3.0, || guest.state() == State::In);
        let joined = t.elapsed().as_secs_f32();
        both_ways(&host, &host_game, &fake, 20);
        let direct = loop {
            if guest.found().unwrap().road != Some(Road::Relayed) { break Some(t.elapsed().as_secs_f32()); }
            if t.elapsed() > Duration::from_secs(5) { break None; }
            std::thread::sleep(Duration::from_millis(5));
        };
        std::thread::sleep(Duration::from_millis(1200));
        both_ways(&host, &host_game, &fake, 20);
        let (delay, road) = (guest.found().unwrap().delay.unwrap(), guest.found().unwrap().road.unwrap());
        assert_eq!(host.peers()[1].road.unwrap() == Road::Relayed, road == Road::Relayed, "both know the way");
        table.push((h, g, joined, direct, delay, road));
        assert!(m.counts().games == 1);
        // Nothing gets lost here, and tries for a direct way are not counted as if.
        let loss = guest.found().unwrap().loss.max(host.peers()[1].loss);
        assert!(loss < 5.0, "{loss} %");
    } }
    println!("host    guest   in the game  direct after  delay  way (20 ms per direction between any two)");
    for (h, g, j, d, ms, road) in &table { println!("{:7} {:7} {j:6.2} s     {:9}     {ms:3} ms {}", format!("{h:?}"), format!("{g:?}"), d.map_or("-".into(), |d| format!("{d:.2} s")), road.text()); }
    for (h, g, _, d, ..) in table {
        // Strict routers give every partner another port: only an open one gets on with that.
        let should = match (h, g) { (At::Open, _) | (_, At::Open) => true, (At::Strict, _) | (_, At::Strict) => false, _ => true };
        assert_eq!(d.is_some(), should, "{h:?} {g:?}");
    }
}

/// Two customers of the same provider behind the same outer address, and two in one home.
#[test]
fn neighbours() {
    let _one = alone();
    for turns in [true, false] {
        let w = World::new(Line { delay: 10.0, ..Line::default() });
        let _m = Meeting::new(&w);
        let p = w.router(Kind::Usual, "198.51.100.1");
        w.net.lock().unwrap().routers[p].turns = turns;
        let (a, b) = (w.router_behind(Kind::Usual, "100.64.0.10", Some(p)), w.router_behind(Kind::Usual, "100.64.0.20", Some(p)));
        for r in &mut w.net.lock().unwrap().routers { r.forgets = Duration::from_secs(10); }
        let (pc, gpc) = (w.pc("192.168.1.5:2350", Some(a)), w.pc("192.168.1.7:50000", Some(b)));
        let host = Host::start(through(&pc, 1, "Ben"), met(false)).unwrap();
        let g = Guest::look(&invite(&host), through(&gpc, 20, "Anna")).unwrap();
        g.enter().unwrap();
        until("in", 3.0, || g.state() == State::In);
        std::thread::sleep(Duration::from_secs(3));
        println!("same provider address, provider {}: {:?}", if turns { "leads them to each other" } else { "does not" }, g.found().unwrap().road.unwrap());
        assert_eq!(g.found().unwrap().road == Some(Road::Punched), turns);
    }
    // At home the server is only needed for the first moment, although the router
    // leads nobody back in.
    let w = World::new(Line { delay: 10.0, ..Line::default() });
    let _m = Meeting::new(&w);
    let r = w.router(Kind::Usual, "198.51.100.1");
    w.net.lock().unwrap().routers[r].turns = false;
    let (pc, gpc) = (w.pc("192.168.1.5:2350", Some(r)), w.pc("192.168.1.7:50000", Some(r)));
    // In a pretended network the launcher does not know its own address: it is typed in.
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { by_hand: Some(at("192.168.1.5:2350")), ..met(false) }).unwrap();
    let g = Guest::look(&invite(&host), through(&gpc, 20, "Anna")).unwrap();
    g.enter().unwrap();
    until("in", 3.0, || g.state() == State::In);
    let took = until("at home", 3.0, || g.found().unwrap().road == Some(Road::Home));
    println!("in one home: direct {took:.2} s after joining");
}

/// Relay only: neither the invite nor any packet that reaches the guest says where the host is.
#[test]
fn hidden() {
    let _one = alone();
    let w = World::new(Line { delay: 10.0, ..Line::default() });
    let m = Meeting::new(&w);
    let pc = w.pc("198.51.100.77:2350", None);
    let gpc = w.pc("198.51.100.20:50000", None);
    let s = through(&pc, 1, "Ben");
    let host_game = Fake::new(&s);
    let host = Host::start(s, HostSettings { by_hand: Some(at("198.51.100.77:2350")), ..met(true) }).unwrap();
    let code = invite(&host);
    assert_eq!((host.reach(), Invite::read(&code).unwrap().addresses), (Reach::Hidden, vec![]));
    w.net.lock().unwrap().tape = Some(vec![]);
    let s = through(&gpc, 20, "Anna");
    let fake = Fake::new(&s);
    let g = Guest::look(&code, s).unwrap();
    g.enter().unwrap();
    until("in", 3.0, || g.state() == State::In);
    for _ in 0..40 { both_ways(&host, &host_game, &fake, 20); std::thread::sleep(Duration::from_millis(100)); }
    assert_eq!((g.found().unwrap().road, host.peers()[1].road, m.counts().punches), (Some(Road::Relayed), Some(Road::Relayed), 0));
    let tape = w.net.lock().unwrap().tape.take().unwrap();
    let (host_at, guest_at, server) = (at("198.51.100.77:2350"), at("198.51.100.20:50000"), at("203.0.113.200:2370"));
    assert!(tape.iter().all(|t| t.0 == server || t.1 == server), "nothing goes past the server");
    let to_guest: Vec<_> = tape.iter().filter(|t| t.1 == guest_at).collect();
    let bytes = [198, 51, 100, 77];
    assert!(to_guest.len() > 40 && to_guest.iter().all(|t| !t.2.windows(4).any(|x| x == bytes)));
    println!("{} packets, all through the server; none to the guest contains the host's address", tape.len());
    let _ = host_at;
}

/// The packets seen on the server's PC, looked at with everything the server knows.
#[test]
fn the_server_reads_nothing() {
    let _one = alone();
    let w = World::new(Line { delay: 5.0, ..Line::default() });
    let _m = Meeting::new(&w);
    let (pc, gpc) = (home(&w, At::Strict, 10, 2350), home(&w, At::Strict, 20, 50000));
    let s = through(&pc, 1, "Ben");
    let host_game = Fake::new(&s);
    let host = Host::start(s, met(false)).unwrap();
    let code = invite(&host);
    w.net.lock().unwrap().tape = Some(vec![]);
    let s = through(&gpc, 20, "Anna Karenina");
    let fake = Fake::new(&s);
    let g = Guest::look(&code, s).unwrap();
    g.enter().unwrap();
    until("in", 3.0, || g.state() == State::In);
    let word = b"the ring is in the shire";
    let a = host.peers()[1].address.unwrap();
    for _ in 0..50 { host_game.play.send_to(word, (a, 2350)).unwrap(); assert_eq!(Fake::get(&fake.play).0, word); fake.play.send_to(word, (ip(22), 2350)).unwrap(); assert_eq!(Fake::get(&host_game.play).0, word); }
    let tape = w.net.lock().unwrap().tape.take().unwrap();
    let has = |x: &[u8]| tape.iter().filter(|t| t.2.windows(x.len()).any(|y| y == x)).count();
    let i = Invite::read(&code).unwrap();
    println!("{} packets on the line; with the game's words {}, a player's name {}, the invite's secret {}", tape.len(), has(word), has(b"Anna"), has(&i.secret));
    assert_eq!((has(word), has(b"Anna"), has(b"Moria"), has(&i.secret)), (0, 0, 0, 0));
}

/// The server is started again in the middle of a match, with one guest who plays
/// through it and one who is direct.
#[test]
fn the_server_restarts() {
    let _one = alone();
    let w = World::new(Line { delay: 20.0, ..Line::default() });
    let m = Meeting::new(&w);
    let pc = home(&w, At::Usual, 10, 2350);
    let s = say(through(&pc, 1, "Ben"), "host");
    let host_game = Fake::new(&s);
    let host = Host::start(s, met(false)).unwrap();
    let mut guests = vec![];
    for (n, kind) in [(20, At::Strict), (40, At::Usual)] {
        let p = home(&w, kind, n, 50000);
        let s = say(through(&p, n, "Guest"), if n == 20 { "strict" } else { "usual" });
        let fake = Fake::new(&s);
        let g = Guest::look(&invite(&host), s).unwrap();
        g.enter().unwrap();
        until("in", 3.0, || g.state() == State::In);
        guests.push((g, fake));
    }
    until("direct", 3.0, || guests[1].0.found().unwrap().road == Some(Road::Punched));
    assert_eq!(guests[0].0.found().unwrap().road, Some(Road::Relayed));
    // The longest time without a packet, 50 per second from the host to each.
    let gap = |ms: u64| {
        let (t, mut last, mut worst) = (Instant::now(), [Instant::now(); 2], [0.0f32; 2]);
        let all: Vec<_> = host.peers()[1..].iter().map(|p| p.address.unwrap()).collect();
        while t.elapsed() < Duration::from_millis(ms) {
            for a in &all { host_game.play.send_to(b"tick", (*a, 2350)).unwrap(); }
            for (k, g) in guests.iter().enumerate() { while Fake::maybe(&g.1.play, 1).is_some() { worst[k] = worst[k].max(last[k].elapsed().as_secs_f32()); last[k] = Instant::now(); } worst[k] = worst[k].max(last[k].elapsed().as_secs_f32()); }
            std::thread::sleep(Duration::from_millis(18));
        }
        worst
    };
    println!("before: longest gap {:.2?} s (through the server, direct)", gap(2000));
    m.restart();
    let g = gap(4000);
    println!("the server forgets everything: longest gap {g:.2?} s");
    assert!(g[0] < 2.0 && g[1] < 0.5);
    m.deaf.store(true, std::sync::atomic::Ordering::Relaxed);
    let (server, deaf) = (m.server.clone(), m.deaf.clone());
    std::thread::spawn(move || { std::thread::sleep(Duration::from_secs(5)); *server.lock().unwrap() = Default::default(); deaf.store(false, std::sync::atomic::Ordering::Relaxed); });
    let g = gap(9000);
    println!("the server is away for 5 s: longest gap {g:.2?} s");
    assert!(g[0] < 8.0 && g[1] < 0.5, "the game gives up after 15.5 s");
    assert!(guests.iter().all(|g| g.0.state() == State::In) && host.peers().len() == 3);
    // A third player still finds the way with the same invite.
    let p = home(&w, At::Shared, 60, 50000);
    let g = Guest::look(&invite(&host), through(&p, 60, "Late")).unwrap();
    println!("a new guest afterwards: found after {:.2} s", until("found", 3.0, || g.state() == State::Found));
}

/// The direct way breaks in the middle of the game, and the host's address changes:
/// without the server both were the end of the match.
#[test]
fn the_way_breaks() {
    let _one = alone();
    let w = World::new(Line { delay: 20.0, ..Line::default() });
    let _m = Meeting::new(&w);
    let (pc, gpc) = (home(&w, At::Usual, 10, 2350), home(&w, At::Usual, 20, 50000));
    let s = say(through(&pc, 1, "Ben"), "host");
    let host_game = Fake::new(&s);
    let host = Host::start(s, met(false)).unwrap();
    let s = say(through(&gpc, 20, "Anna"), "guest");
    let fake = Fake::new(&s);
    let g = Guest::look(&invite(&host), s).unwrap();
    g.enter().unwrap();
    until("direct", 4.0, || g.found().is_some_and(|f| f.road == Some(Road::Punched)));
    let a = host.peers()[1].address.unwrap();
    let gap = |what: &str| {
        std::thread::sleep(Duration::from_millis(100));
        while Fake::maybe(&fake.play, 1).is_some() {}
        let t = Instant::now();
        loop { host_game.play.send_to(b"x", (a, 2350)).unwrap(); if Fake::maybe(&fake.play, 20).is_some() { break; } assert!(t.elapsed().as_secs_f32() < 10.0, "{what}"); }
        println!("{what}: the host's packets arrive again after {:.1} s", t.elapsed().as_secs_f32());
        println!("  direct again after {:.1} s", until("direct again", 45.0, || g.found().unwrap().road == Some(Road::Punched)));
        assert_eq!((g.state(), host.peers().len()), (State::In, 2));
        std::thread::sleep(Duration::from_millis(300));
        while Fake::maybe(&fake.play, 1).is_some() {}
        both_ways(&host, &host_game, &fake, 20);
    };
    w.restart(1, Some("198.51.100.99"));
    gap("the guest's home gets a new address");
    w.restart(0, Some("198.51.100.88"));
    gap("the host's home gets a new address");
    w.restart(0, None);
    gap("the host's router is restarted");
    let r = w.router(Kind::Strict, "198.51.100.120");
    w.moves(gpc.node, "10.0.0.9:50000", Some(r));
    let t = Instant::now();
    loop { host_game.play.send_to(b"x", (a, 2350)).unwrap(); if Fake::maybe(&fake.play, 20).is_some() { break; } assert!(t.elapsed().as_secs_f32() < 10.0); }
    println!("the guest moves to a mobile network: again after {:.1} s, {:?}", t.elapsed().as_secs_f32(), g.found().unwrap().road.unwrap());
}

/// The host was away and comes back with a new address, but the server does not hear him
/// yet: the guest follows him and stays, instead of asking at the server again and again.
#[test]
fn the_host_comes_back_elsewhere() {
    let _one = alone();
    let w = World::new(Line { delay: 40.0, ..Line::default() });
    let _m = Meeting::new(&w);
    let (pc, gpc) = (home(&w, At::Usual, 10, 2350), home(&w, At::Open, 20, 50000));
    let s = say(through(&pc, 1, "Ben"), "host");
    let host_game = Fake::new(&s);
    let host = Host::start(s, met(false)).unwrap();
    let s = say(through(&gpc, 20, "Anna"), "guest");
    let fake = Fake::new(&s);
    let g = Guest::look(&invite(&host), s).unwrap();
    g.enter().unwrap();
    until("direct", 4.0, || g.found().is_some_and(|f| f.road.is_some_and(|r| r != Road::Relayed)));
    std::thread::sleep(Duration::from_secs(3));
    w.cut(true);
    std::thread::sleep(Duration::from_secs(8));
    w.restart(0, Some("198.51.100.88"));
    for (a, b) in [("198.51.100.88", MEET), (MEET, "198.51.100.88")] { w.worse(a, b, 100.0); }
    w.cut(false);
    std::thread::sleep(Duration::from_secs(4));
    while Fake::maybe(&host_game.play, 1).is_some() {}
    let mut came = 0;
    for _ in 0..200 { fake.play.send_to(b"x", (ip(22), 2350)).unwrap(); if Fake::maybe(&host_game.play, 40).is_some() { came += 1; } }
    std::thread::sleep(Duration::from_millis(200));
    while Fake::maybe(&host_game.play, 1).is_some() { came += 1; }
    println!("4 s after the host is back: {came} of 200 of the guest's packets arrive, {:?}", g.found().unwrap().road.unwrap());
    assert!(came > 190 && g.state() == State::In);
}

/// No server, or one that does not answer: as before there was one.
#[test]
fn without_a_server() {
    let _one = alone();
    let w = World::new(Line { delay: 5.0, ..Line::default() });
    let pc = w.pc("203.0.113.10:2350", None);
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { by_hand: Some(at("203.0.113.10:2350")), ..met(false) }).unwrap();
    let took = until("the invite", 9.0, || host.invite().is_some());
    println!("the server is silent: invite after {took:.1} s, {:?}", host.reach());
    assert_eq!((host.reach(), Invite::read(&host.invite().unwrap()).unwrap().addresses.len()), (Reach::ByHand, 1));
    let gpc = w.pc("203.0.113.99:50000", None);
    let g = Guest::look(&host.invite().unwrap(), through(&gpc, 20, "Anna")).unwrap();
    until("found", 1.0, || g.state() == State::Found);
    drop((g, host));
    // Only the server would know the way.
    let i = Invite { host: [9; 32], secret: [9; 16], addresses: vec![], server: Some(MEET.into()) }.code();
    let g = Guest::look(&i, through(&gpc, 20, "Anna")).unwrap();
    until("no server", 13.0, || g.state() == State::Ended(Problem::NoServer));
    println!("{}", Problem::NoServer);
    let _m = Meeting::new(&w);
    let g = Guest::look(&i, through(&w.pc("203.0.113.98:50000", None), 20, "Anna")).unwrap();
    until("nobody there", 13.0, || g.state() == State::Ended(Problem::NoAnswer));
    let hidden = Host::start(through(&w.pc("203.0.113.11:2350", None), 1, "Ben"), HostSettings { meet: Some(Meet { server: "203.0.113.201".into(), hide: true }), ..game() }).unwrap();
    until("says so", 9.0, || hidden.reach() == Reach::ServerSilent);
    assert_eq!(Invite::read(&hidden.invite().unwrap()).unwrap().addresses, []);
}

#[test]
fn the_public_list() {
    let _one = alone();
    let w = World::new(Line { delay: 10.0, ..Line::default() });
    let m = Meeting::new(&w);
    let pc = home(&w, At::Usual, 10, 2350);
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { public: true, ..met(false) }).unwrap();
    let code = invite(&host);
    let reader = home(&w, At::Usual, 30, 50000);
    let list = Public::look(through(&reader, 180, "Anna"), MEET).unwrap();
    assert_eq!(list.answers(), None);
    println!("in the list after {:.2} s", until("listed", 3.0, || list.games().len() == 1));
    let g = list.games().remove(0);
    assert_eq!((g.game.name.as_str(), g.game.map.as_str(), g.players, g.places, g.version.as_str(), host.listed()), ("Ben's game", "Moria", 1, 8, "1.0", Some(true)));
    let i = Invite::read(&g.invite).unwrap();
    assert!(i.addresses.is_empty() && i.secret != Invite::read(&code).unwrap().secret, "not the friends' invite");
    let gpc = home(&w, At::Usual, 20, 50000);
    let anna = Guest::look(&g.invite, through(&gpc, 20, "Anna")).unwrap();
    anna.enter().unwrap();
    until("in", 3.0, || anna.state() == State::In);
    host.set_game(Game { name: "Ben's game".into(), map: "Shire".into(), mode: "Hero".into(), ..Game::default() });
    until("up to date", 7.0, || list.games().first().is_some_and(|g| g.players == 2 && g.game.map == "Shire"));
    // Out of the list: nobody new comes by it, friends do, and Anna stays.
    host.set_public(false);
    until("gone", 7.0, || list.games().is_empty());
    let late = Guest::look(&g.invite, through(&home(&w, At::Usual, 40, 50000), 40, "Late")).unwrap();
    until("too late", 3.0, || late.state() == State::Ended(Problem::OldInvite));
    let friend = Guest::look(&code, through(&home(&w, At::Usual, 50, 50000), 60, "Carl")).unwrap();
    until("a friend", 3.0, || friend.state() == State::Found);
    assert_eq!(anna.state(), State::In);
    host.stop();
    until("nobody there", 5.0, || m.counts().games == 0);
}

/// The same two homes, once direct and once through the server: how long the
/// game's own packets take there and back.
#[test]
fn direct_against_relayed() {
    let _one = alone();
    for (line, what) in [(0.0, "no distance (only what the programs cost)"), (20.0, "20 ms between any two")] {
        for hide in [false, true] {
            let w = World::new(Line { delay: line, ..Line::default() });
            let _m = Meeting::new(&w);
            let (pc, gpc) = (home(&w, At::Usual, 10, 2350), home(&w, At::Usual, 20, 50000));
            let s = through(&pc, 1, "Ben");
            let host_game = Fake::new(&s);
            let host = Host::start(s, met(hide)).unwrap();
            let s = through(&gpc, 20, "Anna");
            let fake = Fake::new(&s);
            let g = Guest::look(&invite(&host), s).unwrap();
            g.enter().unwrap();
            until("in", 3.0, || g.state() == State::In);
            std::thread::sleep(Duration::from_millis(1500));
            let a = host.peers()[1].address.unwrap();
            let mut all: Vec<f32> = (0..60).map(|_| {
                let t = Instant::now();
                fake.play.send_to(b"ping", (ip(22), 2350)).unwrap();
                Fake::get(&host_game.play);
                host_game.play.send_to(b"pong", (a, 2350)).unwrap();
                Fake::get(&fake.play);
                t.elapsed().as_secs_f32() * 1000.0
            }).collect();
            all.sort_by(f32::total_cmp);
            println!("{what}: {:?}: there and back {:.1} ms in the middle, {:.1} ms at worst", g.found().unwrap().road.unwrap(), all[30], all[59]);
            assert_eq!(g.found().unwrap().road == Some(Road::Relayed), hide);
        }
    }
}

/// A full game whose fifteen guests all come through the server, at the rate of a match.
#[test]
fn a_full_game_through_the_server() {
    let _one = alone();
    let w = World::new(Line { delay: 20.0, ..Line::default() });
    let m = Meeting::new(&w);
    let pc = home(&w, At::Usual, 200, 2350);
    let s = through(&pc, 1, "Ben");
    let host_game = Fake::new(&s);
    let host = Host::start(s, HostSettings { players: 16, ..met(true) }).unwrap();
    let code = invite(&host);
    let t = Instant::now();
    let all: Vec<_> = (0..15u8).map(|n| {
        let p = home(&w, ALL[n as usize % 4], 10 + n, 50000);
        let s = through(&p, 20 + n * 12, &format!("Guest {n}"));
        let fake = Fake::new(&s);
        let g = Guest::look(&code, s).unwrap();
        g.enter().unwrap();
        (g, fake)
    }).collect();
    until("all in", 15.0, || all.iter().all(|g| g.0.state() == State::In));
    println!("15 guests are in after {:.1} s", t.elapsed().as_secs_f32());
    assert!(all.iter().all(|g| g.0.found().unwrap().road == Some(Road::Relayed)));
    let to: Vec<_> = host.peers()[1..].iter().map(|p| p.address.unwrap()).collect();
    let next = |s: &std::net::UdpSocket| { s.set_nonblocking(true).unwrap(); s.recv_from(&mut [0; 2048]).is_ok() };
    let (t, mut sent, mut got, mut back) = (Instant::now(), 0, 0, 0);
    while t.elapsed() < Duration::from_secs(8) {
        for a in &to { host_game.play.send_to(&[5; 320], (*a, 2350)).unwrap(); sent += 1; }
        for (n, g) in all.iter().enumerate() {
            g.1.play.send_to(&[6; 150], (ip(22 + n as u8 * 12), 2350)).unwrap();
            while next(&g.1.play) { got += 1; }
        }
        while next(&host_game.play) { back += 1; }
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(300));
    for g in &all { while next(&g.1.play) { got += 1; } }
    while next(&host_game.play) { back += 1; }
    println!("{sent} packets to the guests, {got} arrived ({:.1} per second and guest); {sent} back, {back} arrived; server: {:?}", got as f32 / 15.0 / 8.0, m.counts());
    assert!(got as f32 > sent as f32 * 0.99 && back as f32 > sent as f32 * 0.99);
    assert!(all.iter().all(|g| g.0.state() == State::In));
}

/// The direct way fails in one direction only, or loses much: the server's way is better.
#[test]
fn a_bad_direct_way() {
    let _one = alone();
    let w = World::new(Line { delay: 20.0, ..Line::default() });
    let _m = Meeting::new(&w);
    let (pc, gpc) = (home(&w, At::Usual, 10, 2350), home(&w, At::Usual, 20, 50000));
    let host = Host::start(say(through(&pc, 1, "Ben"), "host"), met(false)).unwrap();
    let g = Guest::look(&invite(&host), say(through(&gpc, 20, "Anna"), "guest")).unwrap();
    g.enter().unwrap();
    let road = || g.found().unwrap().road.unwrap();
    until("direct", 4.0, || g.state() == State::In && road() == Road::Punched);
    let id = host.peers()[1].id;
    for (what, a, b) in [("guest to host", "198.51.100.20", "198.51.100.10"), ("host to guest", "198.51.100.10", "198.51.100.20")] {
        w.worse(a, b, 100.0);
        println!("nothing gets through from {what}: by the server after {:.1} s", until("by the server", 7.0, || road() == Road::Relayed));
        std::thread::sleep(Duration::from_millis(1500));
        assert_eq!((host.peers().len(), host.peers()[1].id, g.state(), road()), (2, id, State::In, Road::Relayed), "the same player, still in");
        w.worse(a, b, 0.0);
        println!("  direct again after {:.1} s", until("direct again", 45.0, || road() == Road::Punched));
    }
    std::thread::sleep(Duration::from_secs(2));
    for (a, b) in [("198.51.100.20", "198.51.100.10"), ("198.51.100.10", "198.51.100.20")] { w.worse(a, b, 45.0); }
    println!("nearly half gets lost: by the server after {:.1} s", until("by the server", 25.0, || road() == Road::Relayed));
    // And it stays there, though single packets still get through.
    for _ in 0..40 { std::thread::sleep(Duration::from_millis(100)); assert_eq!(road(), Road::Relayed); }
    let loss = g.found().map(|_| host.peers()[1].loss);
    println!("loss shown then: {loss:?}");
    assert!(loss.unwrap() < 5.0 && host.peers()[1].id == id);
}

/// A router that opens nothing, but says its address outside.
struct Shut;
impl Way for Shut {
    fn name(&self) -> &'static str { "a closed router" }
    fn look(&mut self, _: &(dyn Fn() -> bool + Sync)) -> bool { true }
    fn open(&mut self, _: u16) -> Result<Opened, Closed> { Err(Closed { outside: Some("203.0.113.10".parse().unwrap()) }) }
    fn close(&mut self) {}
}
/// The server is gone for good while a game is open: the invite was without an address,
/// because none is known to be open, and gets all there are.
#[test]
fn the_server_is_gone_for_good() {
    let _one = alone();
    let w = World::new(Line { delay: 5.0, ..Line::default() });
    let m = Meeting::new(&w);
    let pc = w.pc("203.0.113.10:2350", None);
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { ways: vec![Box::new(Shut)], ..met(false) }).unwrap();
    let addresses = || Invite::read(&host.invite().unwrap()).unwrap().addresses.len();
    until("the server knows it", 3.0, || host.invite().is_some() && host.reach() == Reach::Server);
    assert_eq!(addresses(), 0);
    m.deaf.store(true, std::sync::atomic::Ordering::Relaxed);
    // What the page says and what the invite can do change at the same moment.
    let t = Instant::now();
    loop {
        let (r, n) = (host.reach(), addresses());
        if n > 0 { break; }
        assert!(r == Reach::Server || !r.good(), "says that friends can join, with an invite that leads nowhere");
        assert!(t.elapsed() < Duration::from_secs(40));
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("the invite has an address after {:.1} s", t.elapsed().as_secs_f32());
    assert_eq!(host.reach(), Reach::ServerSilent);
    let g = Guest::look(&host.invite().unwrap(), through(&w.pc("203.0.113.99:50000", None), 20, "Anna")).unwrap();
    until("a friend gets in", 2.0, || g.state() == State::Found);
    // It is back: the invite does not change once more.
    let code = host.invite();
    m.deaf.store(false, std::sync::atomic::Ordering::Relaxed);
    until("the server again", 15.0, || host.reach() == Reach::Server);
    assert_eq!(host.invite(), code);
}

/// A server of another version: everybody is told what to do.
#[test]
fn another_version_of_the_server() {
    let _one = alone();
    let w = World::new(Line { delay: 5.0, ..Line::default() });
    let pc = w.pc(&format!("{MEET}:2370"), None);
    let wire = pc.wire.clone();
    std::thread::spawn(move || { let mut b = [0u8; 2048]; while let Ok((n, from)) = wire.receive(&mut b) { if n >= 128 && b[0] == 32 { let _ = wire.send(from, &[&[39, 9], &b[2..10]].concat()); } } });
    let host = Host::start(through(&w.pc("203.0.113.11:2350", None), 1, "Ben"), met(true)).unwrap();
    until("the host", 3.0, || host.reach() == Reach::ServerVersion);
    let list = Public::look(through(&w.pc("203.0.113.12:2350", None), 180, "Carl"), MEET).unwrap();
    until("the list", 3.0, || list.answers() == Some(false) && list.other_version());
    let i = Invite { host: [9; 32], secret: [9; 16], addresses: vec![], server: Some(MEET.into()) }.code();
    let g = Guest::look(&i, through(&w.pc("203.0.113.13:50000", None), 20, "Anna")).unwrap();
    until("the guest", 13.0, || g.state() == State::Ended(Problem::ServerVersion));
    println!("{}\n{}. {}", Problem::ServerVersion, Reach::ServerVersion.title(), Reach::ServerVersion.text());
    pc.wire.close();
}

/// The invite was sent while the server was there. Then the server goes away; the host's
/// own port is open, so the same invite still leads there.
#[test]
fn the_invite_outlives_the_server() {
    let _one = alone();
    /// The router answers only after a moment.
    struct Slow(u64);
    impl Way for Slow {
        fn name(&self) -> &'static str { "a slow router" }
        fn look(&mut self, _: &(dyn Fn() -> bool + Sync)) -> bool { std::thread::sleep(Duration::from_millis(self.0)); true }
        fn open(&mut self, _: u16) -> Result<Opened, Closed> { Ok(Opened { addresses: vec![at("203.0.113.10:2350")], seconds: 3600 }) }
        fn close(&mut self) {}
    }
    for (wait, hide) in [(0, false), (1500, false), (6000, false), (0, true)] {
        let w = World::new(Line { delay: 5.0, ..Line::default() });
        let m = Meeting::new(&w);
        let pc = w.pc("203.0.113.10:2350", None);
        let host = Host::start(through(&pc, 1, "Ben"), HostSettings { ways: vec![Box::new(Slow(wait))], ..met(hide) }).unwrap();
        let took = until("the invite", 4.0, || host.invite().is_some());
        let code = host.invite().unwrap();
        let n = Invite::read(&code).unwrap().addresses.len();
        println!("the router answers after {wait} ms, hidden {hide}: the invite after {took:.1} s with {n} address(es), {:?}", host.reach());
        // Nobody waits longer than three seconds for it.
        assert_eq!((n, host.reach()), (usize::from(wait < 3000 && !hide), if hide { Reach::Hidden } else { Reach::Server }));
        if n == 0 { continue; }
        // With the server: one player, not two.
        let g = Guest::look(&code, through(&w.pc("203.0.113.98:50000", None), 20, "Carl")).unwrap();
        g.enter().unwrap();
        until("in", 3.0, || g.state() == State::In);
        std::thread::sleep(Duration::from_millis(500));
        assert_eq!(host.peers().len(), 2);
        m.deaf.store(true, std::sync::atomic::Ordering::Relaxed);
        std::thread::sleep(Duration::from_secs(1));
        let g = Guest::look(&code, through(&w.pc("203.0.113.99:50000", None), 40, "Anna")).unwrap();
        g.enter().unwrap();
        println!("  the server is gone: in with the same invite after {:.2} s", until("in without the server", 2.0, || g.state() == State::In));
        until("and says so", 10.0, || host.reach() == Reach::Proven);
        assert_eq!(host.invite(), Some(code));
    }
}

/// Somebody has the list's or even the friends' invite and tries addresses until a hidden
/// host answers.
#[test]
fn hidden_from_strangers() {
    let _one = alone();
    for router in [false, true] {
        let w = World::new(Line { delay: 5.0, ..Line::default() });
        let _m = Meeting::new(&w);
        w.net.lock().unwrap().tape = Some(vec![]);
        let pc = if router { let r = w.router(Kind::Open, "203.0.113.10"); w.pc("192.168.10.5:2350", Some(r)) } else { w.pc("203.0.113.10:2350", None) };
        let host = Host::start(through(&pc, 1, "Ben"), HostSettings { public: true, ..met(true) }).unwrap();
        let friends = invite(&host);
        let list = Public::look(through(&w.pc("203.0.113.30:50000", None), 180, "Eve"), MEET).unwrap();
        until("listed", 5.0, || list.games().len() == 1);
        // The worst case: he even guesses the right port.
        let there = w.net.lock().unwrap().tape.replace(vec![]).unwrap().iter().find(|t| t.0.ip() == at("203.0.113.10:1").ip()).unwrap().0;
        for (n, code) in [&list.games()[0].invite, &friends].into_iter().enumerate() {
            let i = Invite { server: None, addresses: vec![at("203.0.113.9:2350"), there], ..Invite::read(code).unwrap() };
            let eve = Guest::look(&i.code(), through(&w.pc(&format!("203.0.113.3{}:50000", 1 + n), None), 20, "Eve")).unwrap();
            std::thread::sleep(Duration::from_secs(2));
            assert_eq!(eve.state(), State::Looking);
        }
        // Nothing at all comes back, not even a refusal.
        let tape = w.net.lock().unwrap().tape.take().unwrap();
        let (to, back) = (tape.iter().filter(|t| t.1 == there && t.0.ip() != at(&format!("{MEET}:1")).ip()).count(), tape.iter().filter(|t| t.0 == there && [31, 32].map(|n| at(&format!("203.0.113.{n}:1")).ip()).contains(&t.1.ip())).count());
        println!("behind a router {router}: {to} packets tried the host's address, {back} came back");
        assert!(to > 5 && back == 0);
        let g = Guest::look(&friends, through(&w.pc("203.0.113.40:50000", None), 40, "Anna")).unwrap();
        until("a friend by the server", 3.0, || g.state() == State::Found);
    }
}

/// Whoever fills a public game from one home gets two places; the host sends them away
/// for good, and friends still come in.
#[test]
fn one_home_and_a_public_game() {
    let _one = alone();
    for hide in [true, false] {
        let w = World::new(Line { delay: 10.0, ..Line::default() });
        let _m = Meeting::new(&w);
        let r = w.router(Kind::Usual, "198.51.100.10");
        let host = Host::start(through(&w.pc("192.168.10.5:2350", Some(r)), 1, "Ben"), HostSettings { public: true, players: 8, ..met(hide) }).unwrap();
        let code = invite(&host);
        let list = Public::look(through(&w.pc("203.0.113.30:50000", None), 240, "Eve"), MEET).unwrap();
        until("listed", 5.0, || list.games().len() == 1);
        let home = w.router(Kind::Usual, "198.51.100.66");
        let come = |n: u8, round: u16, code: &str| { let g = Guest::look(code, through(&w.pc(&format!("192.168.66.{}:{}", 10 + n, 50000 + round), Some(home)), 20 + n * 12, &format!("Eve {n}"))).unwrap(); g.enter().unwrap(); g };
        let all: Vec<_> = (0..7u8).map(|n| come(n, 0, &list.games()[0].invite)).collect();
        std::thread::sleep(Duration::from_secs(5)); println!("{:?}", all.iter().map(|g| g.state()).collect::<Vec<_>>());
        until("everybody knows", 8.0, || all.iter().all(|g| matches!(g.state(), State::In | State::Ended(_))));
        // Who came at the very same moment may only hear that there is no room.
        let ended = all.iter().filter(|g| matches!(g.state(), State::Ended(Problem::Crowd | Problem::Full))).count();
        assert_eq!((host.peers().len(), ended), (3, 5));
        // Somebody else from the list, and a friend from the same home.
        let other = Guest::look(&list.games()[0].invite, through(&w.pc("203.0.113.41:50000", None), 120, "Olaf")).unwrap(); other.enter().unwrap();
        let friend = come(9, 0, &code);
        until("both in", 3.0, || other.state() == State::In && friend.state() == State::In);
        for name in ["Eve"; 2] { let p = host.peers().into_iter().find(|p| p.name.starts_with(name) && p.name != "Eve 9").unwrap(); host.remove(p.id); }
        std::thread::sleep(Duration::from_millis(300));
        drop(all);
        for round in 1..3 {
            let g = come(0, round, &list.games()[0].invite);
            until("not again", 3.0, || matches!(g.state(), State::Ended(Problem::Removed { .. })));
            // Nor with the list's new secret.
            if round == 1 { let old = list.games()[0].invite.clone(); host.new_invite(); until("the new secret", 9.0, || list.games().first().is_some_and(|g| g.invite != old)); }
        }
        assert_eq!((host.peers().len(), other.state(), friend.state()), (3, State::In, State::In));
        println!("hidden {hide}: 2 of 7 from one home got in; removed, none came back; the friend from there and the other stranger play");
    }
}

/// Only to look at a game tells nobody an address, and a host who hides cannot be known again.
#[test]
fn only_looking() {
    let _one = alone();
    let w = World::new(Line { delay: 5.0, ..Line::default() });
    let m = Meeting::new(&w);
    let key = Key::new();
    let mut seen = vec![];
    for (n, hide) in [true, true, false, false].into_iter().enumerate() {
        let s = Settings { key: key.clone(), ..through(&w.pc(&format!("203.0.113.1{n}:2350"), None), 1, "Ben") };
        let host = Host::start(s, HostSettings { public: true, ..met(hide) }).unwrap();
        invite(&host);
        let list = Public::look(through(&w.pc(&format!("203.0.113.4{n}:50000"), None), 180, "Eve"), MEET).unwrap();
        until("listed", 9.0, || list.games().len() == 1);
        let code = list.games()[0].invite.clone();
        seen.push(Invite::read(&code).unwrap().host);
        let before = m.counts().punches;
        let eve = Guest::look(&code, through(&w.pc(&format!("203.0.113.5{n}:50000"), None), 20, "Eve")).unwrap();
        until("found", 3.0, || eve.state() == State::Found);
        std::thread::sleep(Duration::from_secs(3));
        assert_eq!((eve.found().unwrap().road, m.counts().punches), (Some(Road::Relayed), before), "nobody has learnt an address");
        eve.enter().unwrap();
        if !hide { println!("direct {:.2} s after joining", until("direct", 3.0, || eve.found().unwrap().road == Some(Road::Punched))); }
        drop((eve, list, host));
        until("gone", 3.0, || m.counts().games == 0);
    }
    assert!(seen[0] != seen[1] && !seen[..2].contains(&key.public) && seen[2] == key.public && seen[3] == key.public);
}

/// Each game of a host who hides has a key of its own: nobody can tell that two are the same
/// person's. Only an invite that he keeps, as for a campaign, leads to him again.
#[test]
fn a_kept_invite_of_a_hidden_host() {
    let _one = alone();
    let w = World::new(Line { delay: 10.0, ..Line::default() });
    let _m = Meeting::new(&w);
    // A pretended PC has only one wire, which the end of a game closes: a new one each time.
    let n = std::cell::Cell::new(70);
    let pc = || { n.set(n.get() + 1); w.pc(&format!("198.51.100.{}:2350", n.get()), None) };
    let key = Key::new();
    let open = |secret| { let h = Host::start(Settings { key: key.clone(), ..through(&pc(), 1, "Ben") }, HostSettings { secret, ..met(true) }).unwrap(); let code = invite(&h); assert_eq!(h.reach(), Reach::Hidden); (h, code) };
    let read = |code: &str| Invite::read(code).unwrap();
    let (h, first) = open(None);
    assert_ne!(read(&first).host, key.public);
    // From a match to a campaign and back: the key stays that of this evening.
    h.change_invite(None);
    assert_eq!(read(&invite(&h)).host, read(&first).host);
    drop(h);
    let (h, other) = open(None);
    assert!(read(&other).host != read(&first).host && read(&other).host != key.public, "another game, another key");
    drop(h);
    let (h, again) = open(Some(read(&first).secret));
    assert_eq!(again, first);
    let g = Guest::look(&first, through(&pc(), 20, "Anna")).unwrap();
    g.enter().unwrap();
    until("in", 3.0, || g.state() == State::In);
    assert_eq!((h.reach(), h.peers().len()), (Reach::Hidden, 2));
    drop((g, h));
    // First a match, and from there to that campaign without closing the game: the server knows
    // this game by the match's key. So the invite is a new one, and the host can see that.
    let (h, _) = open(None);
    h.change_invite(Some(read(&first).secret));
    let new = invite(&h);
    assert!(new != first && read(&new).secret == read(&first).secret);
    let g = Guest::look(&new, through(&pc(), 20, "Anna")).unwrap();
    g.enter().unwrap();
    until("in by the new one", 3.0, || g.state() == State::In);
    // Who has only the old one is told to ask, and does not wait for ever.
    let late = Guest::look(&first, through(&pc(), 40, "Carl")).unwrap();
    until("told", 20.0, || late.state() == State::Ended(Problem::NoAnswer));
    assert_eq!((g.state(), h.peers().len()), (State::In, 2));
}

/// One home gets half of the places, never less than four, also if all of it comes through
/// the server, and however its ways change meanwhile. Somebody from elsewhere still gets in.
#[test]
fn places_of_one_home() {
    let _one = alone();
    for hide in [true, false] {
        let w = World::new(Line { delay: 10.0, ..Line::default() });
        let _m = Meeting::new(&w);
        let pc = home(&w, At::Usual, 10, 2350);
        let host = Host::start(through(&pc, 1, "Ben"), met(hide)).unwrap();
        let code = invite(&host);
        let one = w.router(Kind::Usual, "198.51.100.20");
        let come = |n: u8, router, name: &str| {
            let pc = w.pc(&format!("192.168.20.{}:{}", 5 + n, 50000 + u16::from(n)), Some(router));
            let g = Guest::look(&code, through(&pc, 20 + 20 * n, name)).unwrap();
            g.enter().unwrap();
            (pc, g)
        };
        let mut all: Vec<_> = (0..6).map(|n| { let g = come(n, one, "Eve"); until("in, or found", 3.0, || matches!(g.1.state(), State::In | State::Entering)); std::thread::sleep(Duration::from_millis(700)); g }).collect();
        std::thread::sleep(Duration::from_secs(2));
        let inside = |all: &[(Pc, Guest)]| all.iter().filter(|g| g.1.state() == State::In).count();
        println!("hidden: {hide}; of six of one home {} are in, {} of them directly", inside(&all), all.iter().filter(|g| g.1.found().is_some_and(|f| f.road != Some(Road::Relayed))).count());
        assert_eq!((inside(&all), host.peers().len()), (4, 5));
        let anna = come(6, w.router(Kind::Usual, "198.51.100.30"), "Anna");
        until("somebody from elsewhere", 3.0, || anna.1.state() == State::In);
        // One of them goes: the next one comes in by himself.
        let n = all.iter().position(|g| g.1.state() == State::In).unwrap();
        drop(all.remove(n));
        until("the next one", 4.0, || inside(&all) == 4);
        assert_eq!(host.peers().len(), 6);
    }
}
