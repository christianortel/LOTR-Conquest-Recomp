//! Bad lines, routers of every kind, and changes on the way.
mod world;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::{Duration, Instant};
use tunnel::*;
use world::*;

const HOST: &str = "203.0.113.10:2350";

fn hosted(w: &World) -> (Host, Fake) {
    let pc = w.pc(HOST, None);
    let s = through(&pc, 1, "Ben");
    let fake = Fake::new(&s);
    (Host::start(s, HostSettings { by_hand: Some(at(HOST)), ..game() }).unwrap(), fake)
}
/// Packets with a number in them, 100 per second; returns how many of them came.
fn count(from: &std::net::UdpSocket, to: &std::net::UdpSocket, by: &str, n: u32) -> (u32, u32, u32) {
    let (mut seen, mut twice, mut late, mut top) = (HashSet::new(), 0, 0, 0);
    let mut got = |ms| while let Some((d, _)) = Fake::maybe(to, ms) {
        let k = u32::from_le_bytes(d[..4].try_into().unwrap());
        assert!(d[4..].iter().all(|&b| b == k as u8), "damaged");
        if !seen.insert(k) { twice += 1; }
        if k < top { late += 1; }
        top = top.max(k);
    };
    for k in 0..n {
        let mut d = k.to_le_bytes().to_vec();
        d.resize(4 + (k as usize * 37) % 1096, k as u8);
        from.send_to(&d, at(by)).unwrap();
        got(9);
    }
    got(300);
    (seen.len() as u32, twice, late)
}

#[test]
fn a_bad_line() {
    let _one = alone();
    let w = World::new(Line { delay: 20.0, swing: 40.0, loss: 10.0, double: 5.0 });
    let (host, host_game) = hosted(&w);
    let mut s = Vec::new();
    // Three at once, over the same bad line.
    for k in 0..3u8 {
        let pc = w.pc(&format!("203.0.113.{}:50000", 50 + k), None);
        let s1 = through(&pc, 20 + 20 * k, ["Anna", "Carl", "Dora"][k as usize]);
        let g = Guest::look(&host.invite().unwrap(), s1.clone()).unwrap();
        g.enter().unwrap();
        s.push((g, Fake::new(&s1)));
    }
    let took = until("all in", 6.0, || s.iter().all(|g| g.0.state() == State::In));
    let (g, fake) = &s[0];
    let (came, twice, late) = count(&fake.play, &host_game.play, "127.81.0.22:2350", 500);
    let anna = || host.peers().into_iter().find(|p| p.name == "Anna").unwrap();
    let addr = anna().address.unwrap();
    let (back, twice2, late2) = count(&host_game.play, &fake.play, &format!("{addr}:2350"), 500);
    println!("in after {took:.1} s; {came} and {back} of 500 came, {twice}+{twice2} twice, {late}+{late2} overtaken");
    assert!((420..=480).contains(&came) && (420..=480).contains(&back), "about 10 % is lost, not more than on the line");
    assert_eq!(twice + twice2, 0, "the game never sees doubled packets");
    assert!(late > 20 && late2 > 20, "the test line does mix them up");
    let (p, f) = (anna(), g.found().unwrap());
    println!("host says {:?} ms, {:.0} % lost; guest says {:?} ms, {:.0} %: {}", p.delay, p.loss, f.delay, f.loss, f.quality());
    for l in [p.loss, f.loss] { assert!((5.0..=18.0).contains(&l), "true: 10 %"); }
    // A busy PC lets single answers wait, and then the line is slower than it should be:
    // the shown delay may take a few more questions to settle.
    let near = |d: Option<u32>| d.is_some_and(|d| (60..=110).contains(&d));
    until("both near the true 80 ms", 15.0, || near(anna().delay) && near(g.found().unwrap().delay));
}

/// Which routers get through to which, without anybody's help and with.
#[test]
fn routers() {
    let _one = alone();
    let mut table = Vec::new();
    for host_kind in [None, Some((Kind::Usual, true)), Some((Kind::Strict, true)), Some((Kind::Open, false)), Some((Kind::Usual, false))] {
        for guest_kind in [None, Some(Kind::Open), Some(Kind::Usual), Some(Kind::Strict)] {
            let w = World::new(Line { delay: 5.0, ..Line::default() });
            let pc = match host_kind {
                None => w.pc(HOST, None),
                Some((k, opened)) => {
                    let r = w.router(k, "203.0.113.10");
                    if opened { w.net.lock().unwrap().routers[r].opened.insert(2350, 2350); }
                    w.pc("192.168.1.5:2350", Some(r))
                }
            };
            let s = through(&pc, 1, "Ben");
            let host_game = Fake::new(&s);
            let host = Host::start(s, HostSettings { by_hand: Some(at(HOST)), ..game() }).unwrap();
            let r = guest_kind.map(|k| w.router(k, "203.0.113.99"));
            let gpc = w.pc(if r.is_some() { "192.168.1.7:50000" } else { "203.0.113.99:50000" }, r);
            let s = through(&gpc, 20, "Anna");
            let fake = Fake::new(&s);
            let g = Guest::look(&host.invite().unwrap(), s).unwrap();
            g.enter().unwrap();
            let t = Instant::now();
            while t.elapsed() < Duration::from_millis(1500) && g.state() != State::In { std::thread::sleep(Duration::from_millis(5)); }
            let through = g.state() == State::In;
            if through {
                fake.play.send_to(b"there", at("127.81.0.22:2350")).unwrap();
                let (d, from) = Fake::get(&host_game.play);
                assert_eq!(d, b"there");
                host_game.play.send_to(b"back", from).unwrap();
                assert_eq!(Fake::get(&fake.play).0, b"back");
                assert_eq!(host.reach(), Reach::Proven);
            }
            table.push((host_kind, guest_kind, through));
        }
    }
    for (h, g, t) in &table { println!("host {:22} guest {:12} {}", h.map_or("no router".into(), |(k, o)| format!("{k:?}{}", if o { ", port opened" } else { "" })), g.map_or("no router".into(), |k| format!("{k:?}")), if *t { "works" } else { "no" }); }
    for (h, _, t) in table { assert_eq!(t, h.is_none_or(|h| h.1)); }
}

/// What a meeting server could add one day: both sides know each other's outer
/// address and send at the same time.
#[test]
fn both_at_once() {
    let _one = alone();
    for (kind, works) in [(Kind::Usual, true), (Kind::Strict, false)] {
        let w = World::new(Line { delay: 20.0, ..Line::default() });
        let r = w.router(Kind::Usual, "203.0.113.10");
        let pc = w.pc("192.168.1.5:2350", Some(r));
        let q = w.router(kind, "203.0.113.99");
        let gpc = w.pc("192.168.1.7:50000", Some(q));
        // The meeting server, which sees where both come from.
        let m = w.pc("203.0.113.200:9000", None);
        let meet = |pc: &Pc| { pc.wire.send(at("203.0.113.200:9000"), &[5]).unwrap(); let mut b = [0; 100]; m.wire.receive(&mut b).unwrap().1 };
        let (h, g) = (meet(&pc), meet(&gpc));
        let host = Host::start(through(&pc, 1, "Ben"), HostSettings { by_hand: Some(h), ..game() }).unwrap();
        host.expect(g);
        let guest = Guest::look(&host.invite().unwrap(), through(&gpc, 20, "Anna")).unwrap();
        let t = Instant::now();
        while t.elapsed() < Duration::from_secs(3) && guest.state() != State::Found { std::thread::sleep(Duration::from_millis(5)); }
        println!("host behind a usual router, guest behind {kind:?}: {} after {:.1} s", if guest.state() == State::Found { "through" } else { "not through" }, t.elapsed().as_secs_f32());
        assert_eq!(guest.state() == State::Found, works);
    }
}

#[test]
fn changes_on_the_way() {
    let _one = alone();
    let w = World::new(Line { delay: 15.0, ..Line::default() });
    let (host, host_game) = hosted(&w);
    let r = w.router(Kind::Usual, "203.0.113.99");
    let gpc = w.pc("192.168.1.7:50000", Some(r));
    let changes = Arc::new(AtomicU32::new(0));
    let c = changes.clone();
    let s = Settings { notify: Some(Arc::new(move || { c.fetch_add(1, Relaxed); })), ..through(&gpc, 20, "Anna") };
    let fake = Fake::new(&s);
    let g = Guest::look(&host.invite().unwrap(), s).unwrap();
    g.enter().unwrap();
    until("in", 2.0, || g.state() == State::In);
    let address = host.peers()[1].address.unwrap();
    // How long the host's packets do not arrive after something has changed.
    let gap = |what: &str, most: f32| {
        while Fake::maybe(&fake.play, 1).is_some() {}
        let t = Instant::now();
        loop {
            host_game.play.send_to(b"x", (address, 2350)).unwrap();
            if Fake::maybe(&fake.play, 20).is_some() { break; }
            assert!(t.elapsed().as_secs_f32() < most, "{what}: nothing after {most} s");
        }
        println!("{what}: the host reaches the guest again after {:.1} s", t.elapsed().as_secs_f32());
        assert_eq!((g.state(), host.peers().len(), host.peers()[1].address), (State::In, 2, Some(address)));
    };
    // The router forgets an unused path after three seconds here; nobody plays meanwhile.
    std::thread::sleep(Duration::from_secs(5));
    // A lost path would come back only with the next sign of life, up to a second later.
    gap("five seconds of silence", 0.5);
    w.restart(r, None);
    gap("the router was restarted", 1.5);
    w.restart(r, Some("203.0.113.77"));
    gap("the guest's router got a new address", 1.5);
    let r2 = w.router(Kind::Strict, "198.51.100.3");
    w.moves(gpc.node, "10.0.0.8:50000", Some(r2));
    gap("the guest moved to a mobile network", 1.5);

    // A break: noticed within seconds, and healed when it ends.
    w.cut(true);
    let took = until("the host notices", 5.0, || host.peers()[1].silent > 0);
    let took2 = until("the guest notices", 5.0, || matches!(g.state(), State::Silent(_)));
    println!("break noticed after {took:.1} s (host) and {:.1} s (guest)", took + took2);
    std::thread::sleep(Duration::from_secs(4));
    w.cut(false);
    until("connected again", 3.0, || g.state() == State::In && host.peers()[1].silent == 0);
    gap("after a break of eight seconds", 0.5);
    assert!(changes.load(Relaxed) > 5);

    // The host's PC is gone for good.
    w.cut(true);
    let t = Instant::now();
    until("lost", 25.0, || g.state() == State::Ended(Problem::Lost { host: "Ben".into() }));
    until("the host has given up too", 3.0, || host.peers().len() == 1);
    println!("given up after {:.0} s", t.elapsed().as_secs_f32());
}

/// The host's provider changes its address in the middle of the game.
#[test]
fn the_host_moves() {
    let _one = alone();
    let w = World::new(Line { delay: 15.0, ..Line::default() });
    let r = w.router(Kind::Usual, "203.0.113.10");
    w.net.lock().unwrap().routers[r].opened.insert(2350, 2350);
    let pc = w.pc6("192.168.1.5:2350", Some(r), Some("[2001:db8::5]:2350"));
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { by_hand: Some(at(HOST)), ..game() }).unwrap();
    // One guest is directly on the internet, one behind a router that lets in only answers.
    let open = w.pc("203.0.113.98:50000", None);
    let q = w.router(Kind::Usual, "203.0.113.99");
    let usual = w.pc("192.168.1.7:50000", Some(q));
    let a = Guest::look(&host.invite().unwrap(), through(&open, 20, "Anna")).unwrap();
    let c = Guest::look(&host.invite().unwrap(), through(&usual, 40, "Carl")).unwrap();
    a.enter().unwrap();
    c.enter().unwrap();
    until("in", 2.0, || a.state() == State::In && c.state() == State::In);
    w.restart(r, Some("203.0.113.55"));
    w.net.lock().unwrap().routers[r].opened.insert(2350, 2350);
    std::thread::sleep(Duration::from_secs(5));
    println!("after the host's address has changed: guest without router {:?}, guest behind a usual router {:?}", a.state(), c.state());
    assert_eq!(a.state(), State::In);
    assert!(matches!(c.state(), State::Silent(_)), "known limit: nobody can tell him the new address");
}

/// IPv6, with the router's guard in between.
#[test]
fn the_newer_addresses() {
    let _one = alone();
    let w = World::new(Line { delay: 5.0, ..Line::default() });
    let r = w.router(Kind::Usual, "100.64.0.9");
    let pc = w.pc6("192.168.1.5:2350", Some(r), Some("[2001:db8::5]:2350"));
    let gpc = w.pc6("203.0.113.99:50000", None, Some("[2001:db8:1::7]:50000"));
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { by_hand: Some(at("[2001:db8::5]:2350")), ..game() }).unwrap();
    let g = Guest::look(&host.invite().unwrap(), through(&gpc, 20, "Anna")).unwrap();
    until("found", 2.0, || g.state() == State::Found);
}
