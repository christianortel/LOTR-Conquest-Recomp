//! Opening the port at a pretended router, from the question to the guest's packet.
mod world;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tunnel::*;
use world::*;

struct Case { w: World, host: Host, butler: Butler }
fn case(speaks: Speaks, moods: Moods) -> Case {
    let w = World::new(Line { delay: 5.0, ..Line::default() });
    let r = w.router(Kind::Usual, "203.0.113.10");
    let pc = w.pc("192.168.1.5:2350", Some(r));
    let net = w.net.clone();
    let butler = Butler::new(speaks, moods, move |outside, inside| {
        let opened = &mut net.lock().unwrap().routers[r].opened;
        if inside == 0 { if outside == 0 { opened.clear(); } else { opened.remove(&outside); } } else { opened.insert(outside, inside); }
    });
    let said = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = said.clone();
    let s = Settings { log: Some(Arc::new(move |l: &str| { println!("  | {l}"); log.lock().unwrap().push(l.into()); })), ..through(&pc, 1, "Ben") };
    let host = Host::start(s, HostSettings { router: butler.place.clone(), ..game() }).unwrap();
    assert_eq!((host.invite(), host.reach()), (None, Reach::Checking));
    Case { w, host, butler }
}
fn try_it(c: &Case, name: &str) {
    let took = until("the invite", 9.0, || c.host.invite().is_some());
    println!("{name}: {:?} after {took:.1} s, {:?}", c.host.reach(), c.butler.log());
    let gpc = c.w.pc("203.0.113.99:50000", None);
    let g = Guest::look(&c.host.invite().unwrap(), through(&gpc, 20, "Anna")).unwrap();
    until("found", 2.0, || g.state() == State::Found);
    until("proven", 1.0, || c.host.reach() == Reach::Proven);
}

#[test]
fn upnp() {
    let _one = alone();
    for (name, moods, log) in [
        ("simple", Moods { outside: "203.0.113.10".into(), ..Moods::default() }, "open 2350 lease 1200"),
        ("in pieces, and only without an end", Moods { outside: "203.0.113.10".into(), chunked: true, errors: vec![725], ..Moods::default() }, "open 2350 lease 0"),
        ("the port is taken", Moods { outside: "203.0.113.10".into(), errors: vec![718, 718], ..Moods::default() }, "lease 1200"),
    ] {
        let c = case(Speaks::Upnp, moods);
        try_it(&c, name);
        assert!(c.butler.log().last().unwrap().contains(log));
        let Case { w, host, butler } = c;
        host.stop();
        assert!(butler.log().last().unwrap().starts_with("close "), "closed again");
        assert!(w.net.lock().unwrap().routers[0].opened.is_empty());
    }
}

#[test]
fn the_simpler_two() {
    let _one = alone();
    for speaks in [Speaks::Pmp, Speaks::Pcp] {
        let c = case(speaks, Moods { outside: "203.0.113.10".into(), ..Moods::default() });
        try_it(&c, &format!("{speaks:?}"));
        let Case { w, host, butler } = c;
        host.stop();
        assert_eq!(butler.log().last().unwrap(), "map 2350 off");
        assert!(w.net.lock().unwrap().routers[0].opened.is_empty());
    }
}

/// A slow router: rather a later invite than one that is good at home only.
#[test]
fn a_slow_router() {
    let _one = alone();
    let c = case(Speaks::Upnp, Moods { outside: "203.0.113.10".into(), slow: Duration::from_millis(2800), ..Moods::default() });
    let took = until("the invite", 20.0, || c.host.invite().is_some());
    println!("after {took:.1} s: {:?}, {:?}", c.host.reach(), c.butler.log());
    assert!(took > 8.0 && c.host.reach() == Reach::Internet);
    let invite = c.host.invite().unwrap();
    assert_eq!(Invite::read(&invite).unwrap().addresses[0].to_string(), "203.0.113.10:2350");
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(c.host.invite().unwrap(), invite, "it does not change any more");
    // Slowly closed, too: the player opens the next game before that is done, and must not
    // read that Conquest Rust is already open.
    let Case { w, host, butler } = c;
    host.stop();
    let next = Host::start(through(&w.pc("203.0.113.50:2350", None), 1, "Ben"), game());
    println!("the next game, while the router still closes the last one: {:?}", next.as_ref().map(|h| h.invite().is_some()));
    assert!(next.is_ok());
    until("closed again", 5.0, || butler.log().last().unwrap().starts_with("close "));
}

/// The invite that friends have must go on working for the whole evening, whatever
/// the router does when it is asked again.
#[test]
fn asked_again() {
    let _one = alone();
    let good = || Moods { outside: "203.0.113.10".into(), ..Moods::default() };
    // A router that knows two ways. Which one is faster differs from time to time.
    let (a, b) = (Butler::new(Speaks::Upnp, good(), |_, _| {}), Butler::new(Speaks::Pmp, good(), |_, _| {}));
    let place = RouterPlace::pretend(ip(210), a.port, b.port, ip(211));
    let w = World::new(Line::default());
    let pc = w.pc("192.168.1.5:2350", None);
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { router: place, ..game() }).unwrap();
    until("the invite", 9.0, || host.invite().is_some());
    let invite = host.invite().unwrap();
    let opened = |b: &Butler| b.log().iter().filter(|l| l.starts_with("open") || l.ends_with("on")).count();
    let first = (opened(&a), opened(&b));
    for _ in 0..8 {
        host.check_again();
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!((host.reach(), host.invite().as_ref()), (Reach::Internet, Some(&invite)));
    }
    println!("opened by UPnP {} times, by NAT-PMP {} times", opened(&a), opened(&b));
    assert!(opened(&a) + opened(&b) >= 5 && (first.0 == 0) == (opened(&a) == 0) && (first.1 == 0) == (opened(&b) == 0), "always the same way");
    // The way that has opened the port misses a question. The other one would answer, but
    // with another port.
    let same = if first.0 > 0 { &a } else { &b };
    same.deaf.store(true, Relaxed);
    host.check_again();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(4) {
        assert_eq!((host.reach(), host.invite().as_ref()), (Reach::Internet, Some(&invite)));
        std::thread::sleep(Duration::from_millis(50));
    }
    same.deaf.store(false, Relaxed);
    // Neither answers for a while: the port is open all the same.
    for x in [&a, &b] { x.deaf.store(true, Relaxed); }
    host.check_again();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(6) {
        assert_eq!((host.reach(), host.invite().as_ref()), (Reach::Internet, Some(&invite)));
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// One of the router's two ways falls silent for a moment. The other one would open
/// another port, and the invite that friends have already would be worth nothing in an hour.
#[test]
fn one_way_is_silent() {
    let _one = alone();
    let good = || Moods { outside: "203.0.113.10".into(), ..Moods::default() };
    let (a, b) = (Butler::new(Speaks::Upnp, good(), |_, _| {}), Butler::new(Speaks::Pmp, good(), |_, _| {}));
    a.deaf.store(true, Relaxed);
    let place = RouterPlace::pretend(ip(210), a.port, b.port, ip(211));
    let w = World::new(Line::default());
    let pc = w.pc("192.168.1.5:2350", None);
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { router: place, ..game() }).unwrap();
    until("the invite", 9.0, || host.invite().is_some() && host.reach() == Reach::Internet);
    let invite = host.invite().unwrap();
    assert_eq!(Invite::read(&invite).unwrap().addresses[0], at("203.0.113.10:2355"));
    // Now only the other one answers.
    (a.deaf.store(false, Relaxed), b.deaf.store(true, Relaxed));
    let opens = || a.log().iter().any(|l| l.starts_with("open"));
    for n in 1..3 {
        host.check_again();
        std::thread::sleep(Duration::from_secs(5));
        assert!((host.reach(), host.invite()) == (Reach::Internet, Some(invite.clone())) && !opens(), "silent {n} times");
    }
    // It stays silent: then the other way is better than none.
    host.check_again();
    until("the other way", 9.0, || opens() && Invite::read(&host.invite().unwrap()).unwrap().addresses[0] == at("203.0.113.10:2350"));
}

#[test]
fn when_it_cannot_work() {
    let _one = alone();
    // The provider shares the address: an open port would lead nowhere.
    for speaks in [Speaks::Upnp, Speaks::Pmp, Speaks::Pcp] {
        let c = case(speaks, Moods { outside: "100.72.3.4".into(), ..Moods::default() });
        until("known", 9.0, || c.host.reach() != Reach::Checking);
        println!("{speaks:?}, shared: {:?}, {}. {}", c.host.reach(), c.host.reach().title(), c.host.reach().text());
        assert_eq!(c.host.reach(), Reach::Shared);
        assert!(!c.host.invite().unwrap().is_empty() && c.w.net.lock().unwrap().routers[0].opened.is_empty());
    }
    // The router says no but tells its address: with a port open by hand the invite works.
    let c = case(Speaks::Upnp, Moods { outside: "203.0.113.10".into(), errors: vec![606; 9], ..Moods::default() });
    until("known", 9.0, || c.host.reach() != Reach::Checking);
    assert_eq!(c.host.reach(), Reach::HomeOnly);
    for s in c.host.reach().steps(c.host.by_hand()) { println!("  - {s}"); }
    c.w.net.lock().unwrap().routers[0].opened.insert(2350, 2350);
    try_it(&c, "refused, opened by hand");
    drop(c);
    // Nobody answers at all.
    let nobody = Butler::new(Speaks::Upnp, Moods::default(), |_, _| {});
    drop(nobody);
    std::thread::sleep(Duration::from_millis(100));
    let w = World::new(Line::default());
    let pc = w.pc("192.168.1.5:2350", None);
    let t = Instant::now();
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { router: RouterPlace::pretend(ip(210), 9, 9, ip(211)), ..game() }).unwrap();
    until("known", 9.0, || host.reach() != Reach::Checking);
    println!("no router: {:?} after {:.1} s", host.reach(), t.elapsed().as_secs_f32());
    assert_eq!(host.reach(), Reach::HomeOnly);
    host.check_again();
    assert_eq!(host.reach(), Reach::Checking);
    assert!(host.invite().is_some(), "the invite stays meanwhile");
    let t = Instant::now();
    host.stop();
    assert!(t.elapsed().as_secs_f32() < 2.5);
}
