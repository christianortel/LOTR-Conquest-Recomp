//! Strangers, recorded packets, rubbish, floods, and guests who behave badly.
mod world;
use std::net::UdpSocket;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};
use tunnel::*;
use world::*;

fn enter(host: &Host, s: Settings) -> (Guest, Fake) {
    let fake = Fake::new(&s);
    let g = Guest::look(&host.invite().unwrap(), s).unwrap();
    g.enter().unwrap();
    until("in", 3.0, || g.state() == State::In);
    (g, fake)
}

/// A game goes on, 300 packets per second each way, while strangers send as much
/// as this PC can to the host's port.
#[test]
fn flood() {
    let _one = alone();
    let s = Settings { port: 23502, ..here(1, "Ben") };
    let port = at("127.81.0.1:23502");
    let host_game = Fake::new(&s);
    let host = Host::start(s, game()).unwrap();
    let (g, fake) = enter(&host, here(20, "Anna"));
    let address = (host.peers()[1].address.unwrap(), 2350);
    let play = |what: &str, seconds: f32| {
        let (mut sent, mut up, mut down, mut worst, t) = (0u32, 0u32, 0u32, Duration::ZERO, Instant::now());
        while t.elapsed().as_secs_f32() < seconds {
            let start = Instant::now();
            fake.play.send_to(&[7; 300], at("127.81.0.22:2350")).unwrap();
            host_game.play.send_to(&[9; 700], address).unwrap();
            sent += 1;
            if let Some((d, _)) = Fake::maybe(&host_game.play, 15) { assert_eq!(d, [7; 300], "something else has reached the game"); up += 1; }
            if let Some((d, _)) = Fake::maybe(&fake.play, 15) { assert_eq!(d, [9; 700]); down += 1; }
            worst = worst.max(start.elapsed());
            std::thread::sleep(Duration::from_micros(3000).saturating_sub(start.elapsed()));
        }
        while let Some((d, _)) = Fake::maybe(&host_game.play, 50) { assert_eq!(d, [7; 300]); up += 1; }
        while Fake::maybe(&fake.play, 50).is_some() { down += 1; }
        println!("{what}: {sent} rounds in {seconds} s, arrived {up} up, {down} down, worst round {:.1} ms", worst.as_secs_f32() * 1000.0);
        (sent, up, down)
    };
    play("quiet", 1.5);
    let (stop, count) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
    let flooders: Vec<_> = (0..3u8).map(|k| {
        let (stop, count) = (stop.clone(), count.clone());
        std::thread::spawn(move || {
            let u = UdpSocket::bind((ip(230 + k), 0)).unwrap();
            let mut b = [0u8; 1400];
            let mut n = 0u32;
            while !stop.load(Relaxed) {
                n = n.wrapping_mul(1664525).wrapping_add(1013904223);
                for (i, x) in b.iter_mut().enumerate() { *x = (n >> (i % 24)) as u8 ^ i as u8; }
                // Packets that look a little like real ones.
                b[0] = [4, 1, 2, 6][(n >> 28) as usize % 4];
                let len = match b[0] { 1 => 262, 6 => 400, _ => 1 + (n >> 7) as usize % 1399 };
                b[1] = 1;
                if u.send_to(&b[..len], port).is_ok() { count.fetch_add(1, Relaxed); }
            }
        })
    }).collect();
    std::thread::sleep(Duration::from_millis(200));
    let t = Instant::now();
    let before = count.load(Relaxed);
    let (sent, up, down) = play("flooded", 5.0);
    let rate = (count.load(Relaxed) - before) as f32 / t.elapsed().as_secs_f32();
    stop.store(true, Relaxed);
    for f in flooders { f.join().unwrap(); }
    println!("flood: {rate:.0} packets per second");
    assert!(up as f32 > sent as f32 * 0.6 && down as f32 > sent as f32 * 0.95);
    assert_eq!((g.state(), host.peers().len()), (State::In, 2));
    let (g2, _f) = enter(&host, here(40, "Carl"));
    assert_eq!(g2.state(), State::In);
}

/// Somebody records everything and sends it again, from the same address and from another.
#[test]
fn recorded_packets() {
    let _one = alone();
    let w = World::new(Line::default());
    let pc = w.pc("203.0.113.10:2350", None);
    let s = through(&pc, 1, "Ben");
    let host_game = Fake::new(&s);
    let host = Host::start(s, HostSettings { by_hand: Some(at("203.0.113.10:2350")), ..game() }).unwrap();
    w.net.lock().unwrap().tape = Some(Vec::new());
    let gpc = w.pc("203.0.113.99:50000", None);
    let (g, fake) = enter(&host, through(&gpc, 20, "Anna"));
    for k in 0..50u8 { fake.play.send_to(&[k; 100], at("127.81.0.22:2350")).unwrap(); assert_eq!(Fake::get(&host_game.play).0, [k; 100]); }
    host_game.play.send_to(&[1; 100], (host.peers()[1].address.unwrap(), 2350)).unwrap();
    Fake::get(&fake.play);
    std::thread::sleep(Duration::from_millis(200));
    let tape = w.net.lock().unwrap().tape.take().unwrap();
    // Nobody can read what is said, and no answer is longer than its question.
    assert!(!tape.iter().any(|p| p.2.windows(5).any(|w| w == b"Moria" || w == [7; 5] || w == b"Anna\0")));
    let knock = tape.iter().find(|p| p.2[0] == 1).unwrap().2.len();
    assert!(tape.iter().filter(|p| p.2[0] == 2).all(|p| p.2.len() <= knock));
    println!("{} packets recorded, knock {knock} bytes, welcome {} bytes, game packet of 100 bytes: {} bytes", tape.len(), tape.iter().find(|p| p.2[0] == 2).unwrap().2.len(), tape.iter().map(|p| p.2.len()).filter(|&n| n > 100 && n < 140).min().unwrap());
    let thief = w.pc("198.51.100.66:4000", None);
    for from in [&thief, &gpc] {
        for (_, to, p) in &tape { from.wire.send(*to, p).unwrap(); }
        for (_, to, p) in tape.iter().rev() { from.wire.send(*to, p).unwrap(); }
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((Fake::maybe(&host_game.play, 50), Fake::maybe(&fake.play, 50)), (None, None), "nothing of it has reached a game");
    assert_eq!((g.state(), host.peers().len()), (State::In, 2));
    // The host still sends to the guest, not to the thief.
    // A full buffer of a busy PC may lose one packet, but not every time.
    let arrived = (0..3).any(|_| { host_game.play.send_to(b"still here", (host.peers()[1].address.unwrap(), 2350)).unwrap(); Fake::maybe(&fake.play, 1000).is_some_and(|p| p.0 == b"still here") });
    assert!(arrived);
    // After the end of the connection the recording is as worthless.
    g.stop();
    until("gone", 1.0, || host.peers().len() == 1);
    for (_, to, p) in &tape { thief.wire.send(*to, p).unwrap(); }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((host.peers().len(), Fake::maybe(&host_game.play, 50)), (1, None));
}

/// People with half an invite.
#[test]
fn strangers() {
    let _one = alone();
    let host = Host::start(Settings { port: 23503, ..here(1, "Ben") }, game()).unwrap();
    let good = Invite::read(&host.invite().unwrap()).unwrap();
    let wrong_secret = Invite { secret: [1; 16], ..good.clone() };
    let g = Guest::look(&wrong_secret.code(), here(20, "Eve")).unwrap();
    g.enter().unwrap();
    until("told", 1.0, || g.state() == State::Ended(Problem::OldInvite));
    // Without the host's key there is not even an answer.
    let wrong_key = Invite { host: Key::new().public, ..good };
    let g = Guest::look(&wrong_key.code(), here(40, "Eve")).unwrap();
    g.enter().unwrap();
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!((g.state(), host.peers().len()), (State::Looking, 1));
}

/// A guest with a changed game sends without end. The others go on playing.
#[test]
fn a_noisy_guest() {
    let _one = alone();
    let s = here(1, "Ben");
    let host_game = Fake::new(&s);
    let host = Host::start(s, game()).unwrap();
    let (_noisy, noise) = enter(&host, here(20, "Eve"));
    let (_anna, anna) = enter(&host, here(40, "Anna"));
    let (stop, sent) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
    let (s, n) = (stop.clone(), sent.clone());
    let noisy = std::thread::spawn(move || while !s.load(Relaxed) {
        for _ in 0..20 {
            if noise.play.send_to(&[1; 1100], at("127.81.0.22:2350")).is_ok() { n.fetch_add(1, Relaxed); }
            let _ = noise.search.send_to(&[1; 30], at("127.81.0.22:2360"));
        }
        std::thread::sleep(Duration::from_millis(1));
    });
    host_game.search.set_nonblocking(true).unwrap();
    let (mut from_eve, mut from_anna, mut lists, mut asked, t) = (0, 0, 0, 0, Instant::now());
    let mut b = [0u8; 2048];
    while t.elapsed() < Duration::from_secs(4) {
        if t.elapsed() > Duration::from_millis(20 * asked) { asked += 1; anna.play.send_to(&[2; 100], at("127.81.0.42:2350")).unwrap(); }
        if let Some((d, _)) = Fake::maybe(&host_game.play, 1) { if d[0] == 1 { from_eve += 1 } else { from_anna += 1 } }
        // The library's own question to its game comes from the address for everybody.
        while let Ok((_, from)) = host_game.search.recv_from(&mut b) { if from.ip() != ip(19) { lists += 1; } }
    }
    stop.store(true, Relaxed);
    noisy.join().unwrap();
    let sent = sent.load(Relaxed);
    println!("noisy guest: {sent} sent in 4 s, {from_eve} let through, {lists} of the server list; the other: {from_anna} of {asked}");
    // More than twice what is let through at most.
    assert!(sent > 11_000, "or this proves nothing");
    assert!(from_eve <= 5100 && lists <= 60 && from_anna + 15 >= asked);
}
