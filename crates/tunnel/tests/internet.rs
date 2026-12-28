//! Home internet lines as they are: packet sizes, silence, slow uploads, delay,
//! and players behind the same router.
mod world;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use tunnel::*;
use world::*;

const HOST: &str = "203.0.113.10:2350";
/// Measured in matches of the real game: 25 packets a second each way, the
/// host's never above 499 bytes (its own limit is 500), a guest's 107.
const RATE: u32 = 25;
const FROM_HOST: usize = 499;
const FROM_GUEST: usize = 107;

struct All { w: World, host: Host, game: Fake, pc: usize, guests: Vec<(Guest, Fake, SocketAddr)> }
fn all(line: Line, n: u8, name: &str) -> All {
    let w = World::new(line);
    let pc = w.pc(HOST, None);
    let s = through(&pc, 1, name);
    let game_ = Fake::new(&s);
    let host = Host::start(s, HostSettings { players: usize::from(n) + 1, by_hand: Some(at(HOST)), ..game() }).unwrap();
    host.set_status(&"s".repeat(24));
    let mut guests = Vec::new();
    for k in 0..n {
        let g = w.pc(&format!("203.0.113.{}:50000", 50 + k), None);
        let base = through(&g, 20 + 3 * k, name);
        let s = Settings { local: Local { game: ip(21 + 3 * k), others: ip(22 + 3 * k), places: 1, ..Local::default() }, ..base };
        let f = Fake::new(&s);
        let g = Guest::look(&host.invite().unwrap(), s).unwrap();
        g.enter().unwrap();
        g.set_status(&"t".repeat(24));
        guests.push((g, f, SocketAddr::from((ip(22 + 3 * k), 2350))));
    }
    until("all in", 10.0, || guests.iter().all(|g| g.0.state() == State::In) && host.peers().len() == usize::from(n) + 1);
    All { w, host, game: game_, pc: pc.node, guests }
}
fn drain(f: &Fake) { while Fake::maybe(&f.play, 1).is_some() {} }

#[test]
fn sizes() {
    let _one = alone();
    let a = all(Line::default(), 15, &"n".repeat(32));
    let to = a.host.peers()[1].address.unwrap();
    let me = &a.guests.iter().find(|g| { a.game.play.send_to(b"who", (to, 2350)).unwrap(); Fake::maybe(&g.1.play, 100).is_some() }).unwrap();
    std::thread::sleep(Duration::from_millis(2500));
    // The search above may have asked him several times, and on a busy PC the last one comes late.
    drain(&me.1);
    println!("launchers' own packets with 16 full names: at most {} bytes on an IPv4 line", a.w.net.lock().unwrap().largest);
    a.game.play.send_to(&[1; 1100], (to, 2350)).unwrap();
    assert_eq!(Fake::get(&me.1.play).0.len(), 1100);
    let l = a.w.net.lock().unwrap().largest;
    println!("the game's largest possible packet: {l} bytes with IPv4, {} with IPv6", l + 20);
    assert!(l + 20 <= 1280);
    drain(&me.1);
    // Larger ones cannot come from the game. They vanish, and what follows arrives.
    for n in [1101, 1472, 2000] { a.game.play.send_to(&vec![2; n], (to, 2350)).unwrap(); }
    a.game.play.send_to(b"next", (to, 2350)).unwrap();
    assert_eq!(Fake::get(&me.1.play).0, b"next");
    // A line that loses everything above the 576 bytes that IPv4 promises.
    a.w.net.lock().unwrap().most = Some(576);
    a.game.play.send_to(&[3; FROM_HOST], (to, 2350)).unwrap();
    assert_eq!(Fake::get(&me.1.play).0.len(), FROM_HOST, "a match's largest packet passes even there");
    a.game.play.send_to(&[3; 600], (to, 2350)).unwrap();
    assert!(Fake::maybe(&me.1.play, 300).is_none());
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(me.0.state(), State::In);
}

/// Nothing from the game for 20 seconds, and routers that forget a way after 1.5.
#[test]
fn a_long_loading_screen() {
    let _one = alone();
    let w = World::new(Line { delay: 20.0, ..Line::default() });
    let pc = w.pc(HOST, None);
    let s = through(&pc, 1, "Ben");
    let hg = Fake::new(&s);
    let host = Host::start(s, HostSettings { by_hand: Some(at(HOST)), ..game() }).unwrap();
    let r = w.router(Kind::Strict, "203.0.113.99");
    w.net.lock().unwrap().routers[r].forgets = Duration::from_millis(1500);
    let g = w.pc("192.168.1.7:50000", Some(r));
    let s = through(&g, 20, "Anna");
    let f = Fake::new(&s);
    let guest = Guest::look(&host.invite().unwrap(), s).unwrap();
    guest.enter().unwrap();
    until("in", 3.0, || guest.state() == State::In);
    let before = w.net.lock().unwrap().sent.clone();
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(20) { assert_eq!((guest.state(), host.peers()[1].silent), (State::In, 0)); std::thread::sleep(Duration::from_millis(100)); }
    let n = w.net.lock().unwrap();
    println!("20 s without the game: host sent {:.0} B/s, guest {:.0} B/s, {} packets stopped by the router", (n.sent[&pc.node] - before[&pc.node]) as f32 / 20.0, (n.sent[&g.node] - before[&g.node]) as f32 / 20.0, n.dropped_by_router);
    drop(n);
    hg.play.send_to(b"level", (host.peers()[1].address.unwrap(), 2350)).unwrap();
    assert_eq!(Fake::maybe(&f.play, 200).unwrap().0, b"level");
}

/// A whole match's traffic. Returns: host's upload and download in bytes per second,
/// what came, and the time from game to game in ms (median, 99 %).
fn match_(line: Line, n: u8, mbit: Option<f32>, seconds: u32) -> (f32, f32, f32, f32, f32, (f32, u32)) {
    let a = all(line, n, "Somebody");
    if let Some(m) = mbit { a.w.upload(a.pc, m); }
    let to: Vec<_> = a.host.peers().iter().filter_map(|p| p.address).collect();
    let start = Instant::now();
    let stop = Arc::new(AtomicBool::new(false));
    let hear: Vec<_> = a.guests.iter().map(|g| { let u = g.1.play.try_clone().unwrap(); let stop = stop.clone(); std::thread::spawn(move || {
        u.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let (mut b, mut all) = ([0u8; 2048], Vec::new());
        while !stop.load(Relaxed) { if u.recv_from(&mut b).is_ok() { all.push((start.elapsed().as_micros() as u64 - u64::from_le_bytes(b[..8].try_into().unwrap())) as f32 / 1000.0); } }
        all
    }) }).collect();
    let count = |a: &All| { let n = a.w.net.lock().unwrap(); (n.sent[&a.pc], n.got[&a.pc]) };
    let before = count(&a);
    for k in 0..RATE * seconds {
        std::thread::sleep((start + Duration::from_micros(u64::from(k) * 1_000_000 / u64::from(RATE))).saturating_duration_since(Instant::now()));
        let mut d = vec![7; FROM_HOST];
        d[..8].copy_from_slice(&(start.elapsed().as_micros() as u64).to_le_bytes());
        for t in &to { a.game.play.send_to(&d, (*t, 2350)).unwrap(); }
        for g in &a.guests { g.1.play.send_to(&d[..FROM_GUEST], g.2).unwrap(); }
    }
    let after = count(&a);
    let took = start.elapsed().as_secs_f32();
    std::thread::sleep(Duration::from_millis(900));
    stop.store(true, Relaxed);
    let mut t: Vec<f32> = hear.into_iter().flat_map(|h| h.join().unwrap()).collect();
    t.sort_by(f32::total_cmp);
    let q = |x: f32| t[((t.len() - 1) as f32 * x) as usize];
    ((after.0 - before.0) as f32 / took, (after.1 - before.1) as f32 / took, 100.0 * t.len() as f32 / (RATE * seconds * u32::from(n)) as f32, q(0.5), q(0.99), a.w.waited(a.pc))
}

/// For numbers, not a check: `cargo test --release --test internet -- --ignored --nocapture`.
#[test]
#[ignore]
fn the_hosts_line() {
    let _one = alone();
    for n in [1, 7, 15] {
        let (up, down, came, ..) = match_(Line::default(), n, None, 8);
        println!("{} players: host sends {:.1} KB/s = {:.2} Mbit/s, receives {:.1} KB/s = {:.2} Mbit/s; {came:.1} % came", n + 1, up / 1000.0, up * 8e-6, down / 1000.0, down * 8e-6);
    }
    for (n, m) in [(1, 1.0), (7, 1.0), (7, 2.0), (15, 1.5), (15, 2.0), (15, 3.0), (15, 5.0), (15, 10.0)] {
        let (.., came, half, most, (worst, lost)) = match_(Line::default(), n, Some(m), 8);
        println!("{} players, upload {m} Mbit/s: {came:.1} % came, added delay half under {half:.1} ms, 99 % under {most:.1} ms; longest wait at the line {worst:.0} ms, {lost} lost there", n + 1);
    }
}

#[test]
fn delay() {
    let _one = alone();
    for (there_and_back, swing, loss) in [(30.0, 3.0, 0.0), (80.0, 5.0, 0.5), (150.0, 10.0, 1.0)] {
        let (.., came, half, most, _) = match_(Line { delay: there_and_back / 2.0, swing, loss, double: 0.0 }, 3, None, 8);
        println!("{there_and_back} ms there and back, up to {swing} ms uneven, {loss} % loss: from game to game half under {half:.1} ms, 99 % under {most:.1} ms (the line alone: {:.1} and {:.1}); {came:.1} % came", there_and_back / 2.0 + swing / 2.0, there_and_back / 2.0 + swing);
    }
}

/// Host and a guest in one home whose router does not lead its own outer address back
/// inside, one friend outside, and two friends in another home.
#[test]
fn same_router() {
    let _one = alone();
    let w = World::new(Line { delay: 15.0, ..Line::default() });
    let r = w.router(Kind::Usual, "203.0.113.10");
    w.net.lock().unwrap().routers[r].turns = false;
    w.net.lock().unwrap().routers[r].opened.insert(2350, 2350);
    let pc = w.pc("192.168.1.5:2350", Some(r));
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { by_hand: Some(at(HOST)), ..game() }).unwrap();
    let mut i = Invite::read(&host.invite().unwrap()).unwrap();
    // As the real launcher does: the address on the internet, then the one at home.
    i.addresses.push(at("192.168.1.5:2350"));
    let other = w.router(Kind::Strict, "203.0.113.99");
    let mut in_ = Vec::new();
    for (k, (label, r)) in [("192.168.1.6:50000", r), ("192.168.1.5:50000", other), ("192.168.1.6:50000", other)].into_iter().enumerate() {
        let g = w.pc(label, Some(r));
        let t = Instant::now();
        let g = Guest::look(&i.code(), through(&g, 20 + 20 * k as u8, "Anna")).unwrap();
        g.enter().unwrap();
        until("in", 3.0, || g.state() == State::In);
        std::thread::sleep(Duration::from_millis(1500));
        println!("{label} behind router {r}: in after {:.2} s, delay {:?} ms", t.elapsed().as_secs_f32() - 1.5, g.found().unwrap().delay);
        in_.push(g);
    }
    assert_eq!(host.peers().len(), 4);
}

/// The router's outer address says why nobody gets in.
#[test]
fn second_router() {
    let _one = alone();
    for (outside, reach) in [("192.168.0.4", Reach::Second), ("10.0.0.7", Reach::Second), ("100.72.3.4", Reach::Shared), ("192.0.0.2", Reach::Shared), ("203.0.113.10", Reach::Internet)] {
        for speaks in [Speaks::Upnp, Speaks::Pmp] {
            let b = Butler::new(speaks, Moods { outside: outside.into(), ..Moods::default() }, |_, _| {});
            let w = World::new(Line::default());
            let pc = w.pc("192.168.1.5:2350", None);
            let host = Host::start(through(&pc, 1, "Ben"), HostSettings { router: b.place.clone(), ..game() }).unwrap();
            until("known", 9.0, || host.reach() != Reach::Checking);
            println!("{speaks:?} {outside}: {:?}", host.reach());
            assert_eq!(host.reach(), reach);
        }
    }
    for s in Reach::Second.steps(None) { println!("  - {s}"); }
}
