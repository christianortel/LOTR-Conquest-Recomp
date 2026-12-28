//! Attacks on the server, first written by the person who checked it. Each one worked
//! on the first version.
use meet::client::{Client, Role, Status};
use meet::seal::{self, random, public_key, Opening, Seal};
use meet::rules::Rules;
use meet::server::Server;
use meet::words::*;
use std::net::SocketAddr;
use std::time::Instant;

type Out = Vec<(SocketAddr, Vec<u8>)>;
fn give(s: &mut Server, now: u64, from: SocketAddr, p: &[u8]) -> Out { let mut o = vec![]; s.packet(now, from, p, &mut |t, p| o.push((t, p.to_vec()))); o }
fn open(s: &mut Server, now: u64, at: SocketAddr, private: &[u8; 32]) -> Option<Seal> {
    let n = random();
    let c = give(s, now, at, &seal::hello(&n)).pop()?.1;
    let o = Opening::new(private, &n, &c)?;
    let a = give(s, now, at, &o.packet).pop()?.1;
    o.opened(&a).ok()
}
fn say(s: &mut Server, now: u64, at: SocketAddr, k: &mut Seal, w: &Say) -> Vec<Hear> {
    let p = k.seal(&w.write(1));
    give(s, now, at, &p).into_iter().filter(|x| x.0 == at).filter_map(|x| k.open(&x.1).and_then(|b| Hear::read(&b)).map(|h| h.1)).collect()
}
fn relay(k: &Seal, channel: u32, data: &[u8]) -> Vec<u8> { let mut p = vec![seal::RELAY]; p.extend(k.ticket.to_le_bytes()); p.extend(channel.to_le_bytes()); p.extend(data); p }
/// The number under which the host is told of this guest.
fn channel(s: &mut Server, now: u64, at: SocketAddr, k: &Seal) -> u32 {
    let mut p = [0u8; meet::KNOCK_LEN]; p[0] = 1;
    u32::from_le_bytes(give(s, now, at, &relay(k, 0, &p)).pop().expect("the host hears of him").1[1..5].try_into().unwrap())
}
fn game(n: usize) -> Listed { Listed { name: format!("Fake {n} {}", "x".repeat(20)), map: "Minas Tirith, a long name".into(), mode: "Conquest".into(), version: "1.0".into(), players: 255, places: 3, host: [0; 32], secret: random() } }
fn v6(net: u32) -> SocketAddr { format!("[2001:db8:7:{net:x}::1]:4000").parse().unwrap() }

/// Milliseconds until a launcher at this address has its answer; None after 15 s.
fn gets_in(s: &mut Server, now: &mut u64, at: &str, role: Role, mut meanwhile: impl FnMut(&mut Server, u64)) -> Option<u64> {
    let (at, start): (SocketAddr, u64) = (at.parse().unwrap(), *now);
    let mut c = Client::new(random(), role);
    while *now < start + 15_000 {
        *now += 10;
        meanwhile(s, *now);
        if *now % 50 == 0 { c.tick(*now); }
        for p in c.take() { for (_, a) in give(s, *now, at, &p) { c.heard(*now, &a); } }
        if matches!(c.status(), Status::Ready(h) if h.good()) { return Some(*now - start); }
    }
    None
}

/// One owner of a /48 (what a cheap rented server or many homes have) takes every place.
#[test]
fn one_block_takes_all() {
    let mut s = Server::default();
    let (mut now, mut all) = (1_000_000, vec![]);
    for net in 0..2000u32 { let at = v6(net); for _ in 0..10 { if let Some(k) = open(&mut s, now, at, &random()) { all.push((at, k)); } } now += 50; if now % 1000 == 0 { s.tick(now); } }
    println!("20000 wanted by one /48: {} got in", s.counts().talkers);
    assert!(s.counts().talkers <= 512);
    assert!(gets_in(&mut s, &mut now, "203.0.113.5:2350", Role::Reader, |_, _| ()).is_some_and(|t| t < 500));
    assert!(gets_in(&mut s, &mut now, "[2001:db8:8::1]:2350", Role::Reader, |_, _| ()).is_some_and(|t| t < 500), "the neighbour, too");
    // Packets without a seal keep nobody here.
    for _ in 0..30 { now += 1000; for (at, k) in &all { give(&mut s, now, *at, &relay(k, 0, &[0])); } s.tick(now); }
    assert_eq!(s.counts().talkers, 0);
    // A whole provider, with a new /48 each time: a quarter at most.
    for n in 0..12_000u32 { let at: SocketAddr = format!("[2001:db8:{:x}:{:x}::1]:4000", n / 100, n % 100).parse().unwrap(); open(&mut s, now, at, &random()); now += 4; }
    println!("12000 wanted by one /32: {} got in", s.counts().talkers);
    assert!(s.counts().talkers <= 5000);
}

/// The same block of addresses fills the public list; how long does reading it take?
#[test]
fn fills_the_list() {
    let mut s = Server::default();
    let mut now = 1_000_000;
    let host = |s: &mut Server, now, at: SocketAddr, g| { let mut k = open(s, now, at, &random()).unwrap(); say(s, now, at, &mut k, &Say::Host { tags: vec![[1; 16]], public: Some(g) }) };
    for n in 0..400 { host(&mut s, now, v6(n as u32 / 4), game(n)); now += 10; }
    println!("one /48 wanted 400 entries: {}", s.counts().listed);
    assert_eq!(s.counts().listed, 8);
    // Many different ones fill it as far as one kind of neighbourhood can.
    for n in 0..900usize { host(&mut s, now, format!("198.{}.{}.7:1", n % 4, n / 4).parse().unwrap(), Listed { players: 9, places: 10, ..game(n) }); now += 10; }
    println!("{:?}", s.counts());
    assert_eq!(host(&mut s, now, "203.0.113.5:2350".parse().unwrap(), Listed { name: "Ben's game".into(), players: 1, places: 8, ..game(1) }), [Hear::Now(How::Fine)]);
    // A reader exactly like tunnel::Public: a tick every 100 ms, 40 ms there and back.
    s.tick(now);
    let at: SocketAddr = "203.0.113.6:2350".parse().unwrap();
    let mut c = Client::new(random(), Role::Reader);
    let start = now; let mut way: Vec<(u64, Vec<u8>)> = vec![]; let (mut got, mut first, mut most) = (0, None, 0);
    while now < start + 60_000 {
        now += 10;
        if (now - start) % 100 == 0 { c.tick(now); }
        if now % 1000 == 0 { s.tick(now); }
        for p in c.take() { for (_, a) in give(&mut s, now, at, &p) { got += a.len(); way.push((now + 40, a)); } }
        while way.first().is_some_and(|w| w.0 <= now) { let a = way.remove(0).1; c.heard(now, &a); }
        if first.is_none() && !c.games().is_empty() { first = Some(now - start); }
        most = most.max(c.games().len());
    }
    println!("the first games after {first:?} ms, then {most} games; {} KB in the first minute", got / 1024);
    assert!(first.unwrap() < 1000 && most == meet::MOST_READ && got < 600_000);
    // One that has filled the neighbourhood with many entries does not hide the others.
    let mut s = Server::default();
    let one = |n: usize| Listed { players: 7, places: 8, ..game(n) };
    for n in 0..32 { host(&mut s, now, format!("198.51.100.{}:9", n / 16).parse().unwrap(), one(n)); now += 100; }
    for k in 0..20 { host(&mut s, now, format!("203.0.{k}.5:9").parse().unwrap(), Listed { name: "honest".into(), players: 1, places: 8, ..game(1) }); }
    s.tick(now);
    let mut k = open(&mut s, now, at, &random()).unwrap();
    let mut names = vec![];
    for from in [0, 6, 12, 18] { for h in say(&mut s, now, at, &mut k, &Say::List { from }) { if let Hear::Games { games, .. } = h { names.extend(games.into_iter().map(|g| g.name)); } } }
    assert_eq!(names[..21].iter().filter(|n| *n == "honest").count(), 20, "{names:?}");
}

/// The person who runs the server takes something out.
#[test]
fn what_is_blocked() {
    let mut s = Server::default(); let mut now = 1_000_000;
    let (a, b, c): (SocketAddr, SocketAddr, SocketAddr) = ("198.51.100.9:1".parse().unwrap(), "[2001:db8:7:3::1]:1".parse().unwrap(), "203.0.113.5:1".parse().unwrap());
    let l = |n: &str| Say::Host { tags: vec![[5; 16]], public: Some(Listed { name: n.into(), ..game(1) }) };
    let key = random();
    let mut ka = open(&mut s, now, a, &key).unwrap(); say(&mut s, now, a, &mut ka, &l("Buy G0LD here"));
    let mut kb = open(&mut s, now, b, &random()).unwrap(); say(&mut s, now, b, &mut kb, &l("fine"));
    let mut kc = open(&mut s, now, c, &random()).unwrap(); say(&mut s, now, c, &mut kc, &l("Ben's game"));
    assert_eq!(s.new_games().into_iter().map(|g| g.0).collect::<Vec<_>>(), ["Buy G0LD here", "fine", "Ben's game"]);
    s.set_rules(now, Rules::read("word gold\naddress 2001:db8:7::/48").0);
    assert_eq!((s.counts().listed, s.counts().games), (1, 2));
    assert_eq!(say(&mut s, now, a, &mut ka, &l("Buy gold again")), [Hear::Now(How::Unlisted)], "friends still reach it");
    assert_eq!(say(&mut s, now, a, &mut ka, &l("Ann's game")), [Hear::Now(How::Fine)]);
    assert_eq!(say(&mut s, now, a, &mut ka, &l("gold!")), [Hear::Now(How::Unlisted)]);
    assert_eq!(s.counts().listed, 1);
    assert!(open(&mut s, now, b, &random()).is_none() && open(&mut s, now, "[2001:db8:7:99::1]:1".parse().unwrap(), &random()).is_none());
    s.set_rules(now, Rules::default());
    assert!(gets_in(&mut s, &mut now, "[2001:db8:7:3::1]:1", Role::Reader, |_, _| ()).is_some());
}

/// A provider that lets many homes share one address.
#[test]
fn many_behind_one_address() {
    let mut s = Server::default(); let mut now = 1_000_000;
    let mut slowest = 0;
    for n in 0..400 { slowest = slowest.max(gets_in(&mut s, &mut now, &format!("100.64.9.9:{}", 2000 + n), Role::Reader, |_, _| ()).expect("gets in")); }
    println!("400 launchers behind one address, one after the other: the slowest needed {slowest} ms");
    // All at once, as after a restart of the server.
    let mut s = Server::default();
    let mut all: Vec<_> = (0..400u16).map(|n| (SocketAddr::from(([100, 64, 9, 9], 2000 + n)), Client::new(random(), Role::Reader))).collect();
    let start = now;
    while now < start + 60_000 && all.iter().any(|c| !matches!(c.1.status(), Status::Ready(_))) { now += 50; for (at, c) in &mut all { c.tick(now); for p in c.take() { for (_, a) in give(&mut s, now, *at, &p) { c.heard(now, &a); } } } if now % 1000 == 0 { s.tick(now); } }
    println!("all 400 at the same moment: in after {} ms", now - start);
    assert!(s.counts().talkers == 400 && now - start < 15_000);
}

/// Bytes out for bytes in, for every message; short questions included.
#[test]
fn amplification() {
    let mut s = Server::default();
    let now = 1_000_000;
    for n in 0..10 { let at = v6(n); let mut k = open(&mut s, now, at, &random()).unwrap(); say(&mut s, now, at, &mut k, &Say::Host { tags: vec![], public: Some(game(n as usize)) }); }
    let at: SocketAddr = "203.0.113.5:2350".parse().unwrap();
    let n = random();
    let h = seal::hello(&n); let c = give(&mut s, now, at, &h).pop().unwrap().1;
    println!("hello {} -> {}", h.len(), c.len());
    for l in [2, 9, 10, 57, 58, 127] { println!("hello cut to {l}: {} answers", give(&mut s, now, at, &h[..l]).len()); }
    let o = Opening::new(&random(), &n, &c).unwrap();
    let a = give(&mut s, now, at, &o.packet).pop().unwrap().1;
    println!("open {} -> {}", o.packet.len(), a.len());
    let mut k = o.opened(&a).ok().unwrap();
    let short = Say::List { from: 0 }.write(1)[..7].to_vec();
    let p = k.seal(&short);
    let a = give(&mut s, now, at, &p);
    println!("short list question {} -> {} bytes", p.len(), a.iter().map(|x| x.1.len()).sum::<usize>());
    for l in [1, 8, 9, 13, 14] { let mut u = vec![36u8; l]; u[0] = 36; println!("unknown talk {l} -> {:?}", give(&mut s, now, at, &u).iter().map(|x| x.1.len()).collect::<Vec<_>>()); }
    // What one address can pull with it in 10 seconds, and does it count as traffic?
    let mut ks: Vec<Seal> = vec![]; let mut t = now;
    while ks.len() < 63 { if let Some(k) = open(&mut s, t, at, &random()) { ks.push(k); } else { t += 1000; } }
    let (mut i, mut o2) = (0, 0); let begin = t; let mut before = 0;
    while t < begin + 10_000 { t += 50; for k in &mut ks { let p = k.seal(&short); i += p.len(); let a = give(&mut s, t, at, &p); before += a.len(); o2 += a.iter().map(|x| x.1.len()).sum::<usize>(); } }
    println!("one address: {} KB/s in, {} KB/s out = {:.1} Mbit/s; {} answers", i / 10_240, o2 / 10_240, o2 as f32 * 8.0 / 1e7, before);
    // It has proven its address, and all of it counts as traffic.
    assert!(o2 < 2_000_000, "{o2}");
}

/// 9-byte packets in the name of a player keep this player away from the server.
#[test]
fn spoofed_lockout() {
    for rate in [0u64, 20, 40, 100] {
        let mut s = Server::default();
        let mut now = 1_000_000;
        let me: SocketAddr = "203.0.113.5:2350".parse().unwrap();
        let mut junk = [36u8; 9]; junk[1..].copy_from_slice(&random::<8>());
        let mut ok = 0; 
        for _ in 0..30_000 / 10 { now += 10; if rate > 0 && now % (1000 / rate).max(1) < 10 { for _ in 0..(rate / 100).max(1) { give(&mut s, now, SocketAddr::new(me.ip(), 9), &junk); } } }
        for _ in 0..20 {
            let mut c = Client::new(random(), Role::Reader); let end = now + 15_000;
            while now < end && !matches!(c.status(), Status::Ready(_)) { now += 10; if rate > 0 && now % (1000 / rate).max(1) < 10 { for _ in 0..(rate / 100).max(1) { give(&mut s, now, SocketAddr::new(me.ip(), 9), &junk); } } if now % 50 == 0 { c.tick(now); } for p in c.take() { for (_, a) in give(&mut s, now, me, &p) { c.heard(now, &a); } } }
            if matches!(c.status(), Status::Ready(_)) { ok += 1; }
        }
        println!("{rate} packets of 9 bytes a second from the victim's address (forged): connected in 15 s: {ok} of 20");
        assert_eq!(ok, 20);
    }
    // The same with first words, 200 a second from ever other ports.
    let mut s = Server::default(); let mut now = 1_000_000; let mut port = 0u16;
    for k in 0..20 { let t = gets_in(&mut s, &mut now, &format!("203.0.113.5:{}", 2350 + k), Role::Reader, |s, now| for _ in 0..2 { port = port.wrapping_add(1); if port / 100 != 23 { give(s, now, SocketAddr::from(([203, 0, 113, 5], port)), &seal::hello(&random())); } }); assert!(t.is_some_and(|t| t < 1000), "{t:?}"); }
}

/// New openings for everybody are used up by one block of addresses with rubbish.
#[test]
fn openings_used_up() {
    let mut s = Server::default();
    let mut now = 1_000_000;
    let me: SocketAddr = "203.0.113.5:2350".parse().unwrap();
    let mut bytes = 0; let t = Instant::now();
    let mut c = Client::new(random(), Role::Reader); let mut first = None;
    let cookies: Vec<_> = (0..200).map(|k| { let n: [u8; 8] = random(); let c = give(&mut s, now, v6(k), &seal::hello(&n)).pop().unwrap().1; let mut p = vec![0u8; seal::OPEN_LEN]; p[0] = 34; p[1] = 1; p[2..26].copy_from_slice(&c[2..26]); p }).collect();
    for _ in 0..20_000 / 10 { now += 10; for k in 0..20 { let k = (now as usize / 10 * 20 + k) % 200; bytes += 122; give(&mut s, now, v6(k as u32), &cookies[k]); }
        if now > 1_005_000 { if now % 50 == 0 { c.tick(now); } for p in c.take() { for (_, a) in give(&mut s, now, me, &p) { c.heard(now, &a); } } if first.is_none() && matches!(c.status(), Status::Ready(_)) { first = Some(now - 1_005_000); } } }
    println!("{} KB/s of rubbish openings from 200 /64 nets: an honest launcher got in after {first:?} ms (15 s tried); real processor time {:.1} s for 20 s", bytes / 20 / 1024, t.elapsed().as_secs_f32());
    assert!(first.is_some_and(|f| f < 1000));
}

/// Attackers with a game of their own use up what the server passes along.
#[test]
fn traffic_used_up() {
    let mut s = Server::default();
    let mut now = 1_000_000;
    // Who has a game and a guest of his own, or is one.
    struct Pair { h: SocketAddr, hk: Seal, g: SocketAddr, gk: Seal, c: u32 }
    let pair = |s: &mut Server, now, h: SocketAddr, g: SocketAddr| {
        let key = random();
        let mut hk = open(s, now, h, &key).unwrap(); say(s, now, h, &mut hk, &Say::Host { tags: vec![[5; 16]], public: None });
        let mut gk = open(s, now, g, &random()).unwrap(); assert_eq!(say(s, now, g, &mut gk, &Say::Guest { host: public_key(&key), tag: [5; 16] }), [Hear::Now(How::Fine)]);
        let c = channel(s, now, g, &gk);
        assert_eq!(give(s, now, h, &relay(&hk, c, &[2; 100])).len(), 1);
        Pair { h, hk, g, gk, c }
    };
    let honest = pair(&mut s, now, "203.0.113.5:1".parse().unwrap(), "203.0.113.6:1".parse().unwrap());
    // All from one address.
    let bad: Vec<_> = (0..60).map(|n| { now += 20; pair(&mut s, now, format!("198.51.100.9:{}", 1000 + n).parse().unwrap(), format!("198.51.100.9:{}", 2000 + n).parse().unwrap()) }).collect();
    let (mut sent, mut came, mut b0) = (0, 0, 0usize); let load = [4u8; 1150]; let before = s.counts().bytes;
    for ms in 0..10_000u64 {
        now += 1;
        if ms % 11 == 0 { for b in &bad { b0 += 2 * 1163; give(&mut s, now, b.g, &relay(&b.gk, 0, &load)); give(&mut s, now, b.h, &relay(&b.hk, b.c, &load)); } }
        if ms > 3000 && ms % 16 == 0 { sent += 1; give(&mut s, now, honest.h, &relay(&honest.hk, honest.c, &[4; 300])); came += give(&mut s, now, honest.g, &relay(&honest.gk, 0, &[4; 120])).len(); }
    }
    println!("one address with 60 pairs of its own: {} Mbit/s in, {} Mbit/s passed along of 100", b0 / 10 * 8 / 1_000_000, (s.counts().bytes - before) / 10 * 8 / 1_000_000);
    println!("honest guest meanwhile: {came} of {sent} packets passed");
    assert!(came == sent && (s.counts().bytes - before) / 10 * 8 < 35_000_000);
}

/// A launcher of another version hears nothing at all.
#[test]
fn other_version() {
    let mut s = Server::default();
    let mut p = seal::hello(&random()); p[1] = 2;
    let at: SocketAddr = "203.0.113.5:1".parse().unwrap();
    let o = give(&mut s, 1_000_000, at, &p);
    assert_eq!((o.len(), o[0].1[..2].to_vec(), &o[0].1[2..]), (1, vec![seal::OTHER, seal::VERSION], &p[2..10]));
    assert!(give(&mut s, 1_000_000, at, &p[..100]).is_empty());
    let mut c = Client::new(random(), Role::Reader); let mut now = 1_000_000; c.tick(now);
    let h = c.take().pop().unwrap(); let mut a = vec![seal::OTHER, 2]; a.extend(&h[2..10]);
    let mut foreign = a.clone(); foreign[5] ^= 1; c.heard(now, &foreign); assert_eq!(c.status(), Status::Asking);
    for _ in 0..100 { c.heard(now, &a); now += 100; c.tick(now); }
    assert_eq!(c.status(), Status::Other);
    assert!(c.take().len() <= 2, "asks only now and then");
    // The server is exchanged for one that fits.
    for _ in 0..500 { now += 100; c.tick(now); for p in c.take() { for (_, a) in give(&mut s, now, at, &p) { c.heard(now, &a); } } }
    assert_eq!(c.status(), Status::Ready(How::Fine));
}

/// A public game's 40 places at the server, taken for good by three addresses.
#[test]
fn channels_of_a_public_game() {
    let mut s = Server::default();
    let mut now = 1_000_000; let h: SocketAddr = "203.0.113.5:1".parse().unwrap(); let key = random();
    let mut hk = open(&mut s, now, h, &key).unwrap(); let l = game(1); let public = tag(&l.secret);
    say(&mut s, now, h, &mut hk, &Say::Host { tags: vec![public, [6; 16]], public: Some(l) });
    let mut bad = vec![];
    for a in 0..3 { for n in 0..14 { let at: SocketAddr = format!("198.51.100.{}:{}", 10 + a, 1000 + n).parse().unwrap(); let Some(mut k) = open(&mut s, now, at, &random()) else { continue }; let r = say(&mut s, now, at, &mut k, &Say::Guest { host: public_key(&key), tag: public }); if r == [Hear::Now(How::Fine)] { let c = channel(&mut s, now, at, &k); give(&mut s, now, h, &relay(&hk, c, &[2; 100])); bad.push(c); } } }
    let friend = |s: &mut Server, now| { let at: SocketAddr = "203.0.113.77:1".parse().unwrap(); let mut k = open(s, now, at, &random()).unwrap(); say(s, now, at, &mut k, &Say::Guest { host: public_key(&key), tag: [6; 16] }) };
    println!("{} answered strangers", bad.len());
    assert_eq!((bad.len(), friend(&mut s, now)), (24, vec![Hear::Now(How::Fine)]));
    // The host sends somebody away: that place is free again.
    say(&mut s, now, h, &mut hk, &Say::Drop { channel: bad[0] });
    now += 1000;
    let at: SocketAddr = "192.0.2.7:1".parse().unwrap(); let mut k = open(&mut s, now, at, &random()).unwrap();
    assert_eq!(say(&mut s, now, at, &mut k, &Say::Guest { host: public_key(&key), tag: public }), [Hear::Now(How::Fine)]);
}

/// The tests above say what can be taken; this says what cannot.
#[test]
fn stealing() {
    let mut s = Server::default(); let now = 1_000_000;
    let (h, e): (SocketAddr, SocketAddr) = ("203.0.113.5:1".parse().unwrap(), "198.51.100.9:1".parse().unwrap());
    let key = random(); let mut hk = open(&mut s, now, h, &key).unwrap(); let l = game(1);
    say(&mut s, now, h, &mut hk, &Say::Host { tags: vec![[5; 16]], public: Some(l.clone()) });
    let mut ek = open(&mut s, now, e, &random()).unwrap();
    // Lists the victim's key and claims his tag.
    say(&mut s, now, e, &mut ek, &Say::Host { tags: vec![[5; 16]], public: Some(Listed { host: public_key(&key), ..l.clone() }) });
    let mut rk = open(&mut s, now, e, &random()).unwrap();
    let Hear::Games { games, .. } = say(&mut s, now, e, &mut rk, &Say::List { from: 0 }).remove(0) else { panic!() };
    assert_eq!(games.iter().filter(|g| g.host == public_key(&key)).count(), 1, "listed only by its owner");
    let mut gk = open(&mut s, now, "203.0.113.6:1".parse().unwrap(), &random()).unwrap();
    assert_eq!(say(&mut s, now, "203.0.113.6:1".parse().unwrap(), &mut gk, &Say::Guest { host: public_key(&key), tag: [5; 16] }), [Hear::Now(How::Fine)]);
    let o = give(&mut s, now, "203.0.113.6:1".parse().unwrap(), &relay(&gk, 0, &{ let mut p = [0u8; 262]; p[0] = 1; p }));
    assert_eq!(o[0].0, h, "the guest reaches the real host");
    // Punch and Drop with somebody else's channel, and the ticket from another address.
    let c = u32::from_le_bytes(o[0].1[1..5].try_into().unwrap());
    assert!(say(&mut s, now, e, &mut ek, &Say::Punch { channel: c }).is_empty()); say(&mut s, now, e, &mut ek, &Say::Drop { channel: c });
    assert_eq!(give(&mut s, now, "203.0.113.6:1".parse().unwrap(), &relay(&gk, 0, &{ let mut p = [0u8; 262]; p[0] = 1; p })).len(), 1);
    let bye = hk.seal(&Say::Bye.write(9));
    assert_eq!(give(&mut s, now, e, &bye)[0].1[0], seal::UNKNOWN); assert_eq!(s.counts().games, 2, "a stolen goodbye from another address does nothing");
    println!("taking over, listing in another's name, removing, dropping others: none worked");
}

/// Host and guest who hear each other: addresses, seals and the channel.
fn pair(s: &mut Server, now: u64, h: SocketAddr, g: SocketAddr) -> (SocketAddr, Seal, SocketAddr, Seal, u32) {
    let key = random();
    let mut hk = open(s, now, h, &key).unwrap();
    say(s, now, h, &mut hk, &Say::Host { tags: vec![[5; 16]], public: None });
    let mut gk = open(s, now, g, &random()).unwrap();
    assert_eq!(say(s, now, g, &mut gk, &Say::Guest { host: public_key(&key), tag: [5; 16] }), [Hear::Now(How::Fine)]);
    let c = channel(s, now, g, &gk);
    give(s, now, h, &relay(&hk, c, &[2; 100]));
    (h, hk, g, gk, c)
}

/// What the owner sets with --speed is what leaves on the line, heads included, also with
/// tiny packets. Before, only the content counted: 153 for 100 with the game's size.
#[test]
fn speed_is_what_leaves() {
    for load in [1usize, 14, 120, 1150] {
        let mut s = Server::default();
        let mut now = 1_000_000;
        let all: Vec<_> = (0..200u32).map(|n| { now += 50; pair(&mut s, now, format!("198.{}.{n}.9:1", n % 40).parse().unwrap(), format!("203.{}.{n}.9:2", n % 40).parse().unwrap()) }).collect();
        let (data, mut out, mut came) = (vec![4u8; load], 0u64, 0u64);
        let each = (50_000 / (load + 41)).min(2000) as u64;
        // What one second leaves over may be used in the next: that is gone after some seconds.
        for ms in 0..8000u64 {
            now += 1;
            // One of the junk senders, too, whose first words are answered.
            for k in 0..20u32 { for (_, o) in give(&mut s, now, format!("192.0.{}.{k}:9", ms % 200).parse().unwrap(), &seal::hello(&random())) { if ms >= 5000 { out += o.len() as u64 + 28; } } }
            for (k, b) in all.iter().enumerate() { for _ in 0..((ms + 1) * each + k as u64 * 7) / 1000 - (ms * each + k as u64 * 7) / 1000 { for (at, p) in [(b.2, relay(&b.3, 0, &data)), (b.0, relay(&b.1, b.4, &data))] {
                for (_, o) in give(&mut s, now, at, &p) { if ms >= 5000 { out += o.len() as u64 + 28; came += 1; } }
            } } }
        }
        let real = out as f64 * 8.0 / 3e6;
        println!("game packets of {load:4} bytes: {real:.0} Mbit/s leave of 100 allowed, {came} packets");
        assert!(real < 101.0 && came > 0, "{real}");
    }
}

/// First words in the name of a host whose port is known: 2350 is the usual one.
#[test]
fn keeping_one_host_away() {
    for (any, exact) in [(100u64, 5u64), (200, 5), (300, 100), (500, 500)] {
        let mut slowest = 0;
        for _ in 0..10 {
            let (mut s, mut now, mut port) = (Server::default(), 1_000_000, 1u16);
            let mut noise = |s: &mut Server, now: u64| {
                for _ in 0..(now * any / 1000) - ((now - 10) * any / 1000) { port = port.wrapping_add(7).max(3); give(s, now, SocketAddr::from(([203, 0, 113, 5], port)), &seal::hello(&random())); }
                for _ in 0..(now * exact / 1000) - ((now - 10) * exact / 1000) { give(s, now, "203.0.113.5:2350".parse().unwrap(), &seal::hello(&random())); }
            };
            for _ in 0..3000 { now += 10; noise(&mut s, now); }
            slowest = slowest.max(gets_in(&mut s, &mut now, "203.0.113.5:2350", Role::Host { tags: vec![[1; 16]], public: None }, &mut noise).expect("gets in"));
        }
        println!("{any} a second with any port and {exact} with the host's own: 10 of 10 in, the slowest after {slowest} ms");
        assert!(slowest < 1000);
    }
}

/// Honest readers of a long list who share an address or a neighbourhood: nobody is told
/// that the server is silent, and all get the whole list in the end.
#[test]
fn many_readers() {
    for (games, readers, spread) in [(60usize, 40usize, 1usize), (240, 20, 1), (240, 40, 1), (240, 200, 200)] {
        let mut s = Server::default(); let mut now = 1_000_000;
        let mut hosts: Vec<_> = (0..games).map(|n| { let at: SocketAddr = format!("198.{}.{}.7:1", n % 4, n / 4).parse().unwrap(); let mut k = open(&mut s, now, at, &random()).unwrap(); say(&mut s, now, at, &mut k, &Say::Host { tags: vec![], public: Some(Listed { players: 1, places: 8, ..game(n) }) }); now += 10; (at, k) }).collect();
        let mut all: Vec<_> = (0..readers).map(|r| (SocketAddr::from(([203, 0, if spread > 1 { (r % spread) as u8 } else { 0 }, 5], 1000 + r as u16)), Client::new(random(), Role::Reader), false, None)).collect();
        let (mut opens, start) = (0, now);
        let mut way: std::collections::VecDeque<(u64, usize, Vec<u8>)> = Default::default();
        while now < start + 60_000 {
            now += 10;
            if now % 1000 == 0 { s.tick(now); }
            if now % 5000 == 0 { for (at, k) in &mut hosts { say(&mut s, now, *at, k, &Say::Punch { channel: 0 }); } }
            while way.front().is_some_and(|q| q.0 <= now) { let (_, r, p) = way.pop_front().unwrap(); all[r].1.heard(now, &p); }
            for r in 0..all.len() {
                let (at, c, silent, whole) = &mut all[r];
                if (now as usize / 10 + r) % 10 == 0 && now > start + r as u64 * 100 { c.tick(now); }
                for p in c.take() { if p[0] == seal::OPEN { opens += 1; } for (_, o) in give(&mut s, now, *at, &p) { way.push_back((now + 40, r, o)); } }
                *silent |= c.status() == Status::Silent;
                if whole.is_none() && c.games().len() == games { *whole = Some(now - start - r as u64 * 100); }
            }
        }
        let slowest = all.iter().map(|x| x.3).max().unwrap();
        println!("{games} games, {readers} readers from {spread} address(es): {} saw \"does not answer\", {} never got the whole list, the slowest after {slowest:?} ms, {opens} openings", all.iter().filter(|x| x.2).count(), all.iter().filter(|x| x.3.is_none()).count());
        assert!(all.iter().all(|x| !x.2 && x.3.is_some()) && opens == readers);
    }
}

/// A rule takes a public game off the list, and the invite is changed: who has the list's
/// secret, the new or the old one, still counts as a stranger.
#[test]
fn a_stranger_is_no_friend() {
    let mut s = Server::default(); let now = 1_000_000; let key = random(); let h: SocketAddr = "203.0.113.5:1".parse().unwrap();
    let mut hk = open(&mut s, now, h, &key).unwrap(); let (l, l2) = (game(1), game(2)); let (old, new, friend) = (tag(&l.secret), tag(&l2.secret), [6; 16]);
    say(&mut s, now, h, &mut hk, &Say::Host { tags: vec![old, friend], public: Some(l) });
    say(&mut s, now, h, &mut hk, &Say::Host { tags: vec![old, new, friend], public: Some(l2) });
    s.set_rules(now, Rules::read("word fake").0);
    assert_eq!(s.counts().listed, 0);
    let mut n = 0;
    for a in 0..4u8 { for p in 0..16u16 { let at = SocketAddr::from(([198, 51, 100, 10 + a], 1 + p)); let mut k = open(&mut s, now, at, &random()).unwrap(); if say(&mut s, now, at, &mut k, &Say::Guest { host: public_key(&key), tag: [old, new][usize::from(p % 2)] }) == [Hear::Now(How::Fine)] { n += 1; let c = channel(&mut s, now, at, &k); give(&mut s, now, h, &relay(&hk, c, &[2; 100])); } } }
    let at: SocketAddr = "192.0.2.1:1".parse().unwrap(); let mut k = open(&mut s, now, at, &random()).unwrap();
    assert_eq!((n, say(&mut s, now, at, &mut k, &Say::Guest { host: public_key(&key), tag: friend })), (24, vec![Hear::Now(How::Fine)]));
}

/// The host can tell who comes from the same home, but another host is told something else.
#[test]
fn numbers_of_homes() {
    let mut s = Server::default(); let now = 1_000_000;
    let mut of = |h: &str| {
        let key = random(); let h: SocketAddr = h.parse().unwrap(); let mut hk = open(&mut s, now, h, &key).unwrap();
        say(&mut s, now, h, &mut hk, &Say::Host { tags: vec![[5; 16]], public: None });
        ["198.51.100.9:1", "198.51.100.9:2", "198.51.100.10:1", "[2001:db8:7:1::1]:1", "[2001:db8:7:2::1]:1", "[2001:db8:8:1::1]:1"].map(|g| { let g = g.parse().unwrap(); let mut k = open(&mut s, now, g, &random()).unwrap(); say(&mut s, now, g, &mut k, &Say::Guest { host: public_key(&key), tag: [5; 16] }); channel(&mut s, now, g, &k) })
    };
    let (a, b) = (of("203.0.113.5:1"), of("203.0.113.6:1"));
    for x in [a, b] {
        let home = x.map(|c| c >> 16);
        assert!(home[0] == home[1] && home[0] != home[2] && home[3] == home[4] && home[3] != home[5], "{home:?}");
        assert!((0..6).all(|i| (0..i).all(|j| x[i] != x[j])) && x.iter().all(|c| c & 0xFFFF != 0));
    }
    assert_ne!(a.map(|c| c >> 16), b.map(|c| c >> 16));
    // After a restart of the server, and from another port, both numbers are the same.
    let (hk, gk) = (random(), random()); let h: SocketAddr = "203.0.113.5:1".parse().unwrap();
    let mut told = vec![];
    for restart in 0..2 {
        let mut s = Server::default(); let mut k = open(&mut s, now, h, &hk).unwrap();
        say(&mut s, now, h, &mut k, &Say::Host { tags: vec![[5; 16]], public: None });
        for port in 1..3 { let g = SocketAddr::from(([198, 51, 100, 9], port + restart)); let mut k = open(&mut s, now, g, &gk).unwrap(); say(&mut s, now, g, &mut k, &Say::Guest { host: public_key(&hk), tag: [5; 16] }); told.push(channel(&mut s, now, g, &k)); }
    }
    assert!(told.iter().all(|c| *c == told[0]), "{told:?}");
}

/// Many do anything at any time: no panic, and at the end nothing is left over.
#[test]
fn random_life() {
    let mut s = Server::new(meet::server::Limits { guests_per_game: 6, kept_for_friends: 2, ..Default::default() });
    let mut now = 1_000_000; let mut r = u64::from_le_bytes(random()) | 1; println!("seed {r}");
    let mut rnd = move |n: u64| { r ^= r << 13; r ^= r >> 7; r ^= r << 17; r % n };
    let keys: Vec<[u8; 32]> = (0..6).map(|_| random()).collect();
    let mut all: Vec<(SocketAddr, Seal, Listed, u32)> = vec![];
    for step in 0..300_000u32 {
        now += rnd(20);
        if step % 100 == 0 { s.tick(now); }
        if step % 5000 == 0 { s.set_rules(now, Rules::read(if step % 10_000 == 0 { "word fake 1\naddress 198.51.100.3" } else { "" }).0); }
        if all.len() < 40 || rnd(50) == 0 { let at = SocketAddr::from(([198, 51, 100, rnd(8) as u8], 1 + rnd(3) as u16)); if let Some(k) = open(&mut s, now, at, &keys[rnd(6) as usize]) { all.push((at, k, Listed { secret: [rnd(2) as u8; 16], ..game(rnd(3) as usize) }, 0)); if all.len() > 60 { all.remove(0); } } continue; }
        let i = rnd(all.len() as u64) as usize; let c = if rnd(4) == 0 { rnd(9) as u32 } else { all[i].3 };
        let t = |n: u64| -> Tag { if n < 2 { tag(&[n as u8; 16]) } else { [n as u8; 16] } };
        let what = match rnd(9) {
            0 | 1 => Say::Host { tags: (0..rnd(4)).map(&t).collect(), public: (rnd(2) == 0).then(|| all[i].2.clone()) },
            2..=4 => Say::Guest { host: public_key(&keys[rnd(6) as usize]), tag: t(rnd(4)) },
            5 => Say::Punch { channel: c }, 6 => Say::Drop { channel: c },
            7 => if rnd(5) == 0 { Say::Bye } else { Say::List { from: rnd(9) as u16 } },
            _ => {
                let mut p = vec![rnd(5) as u8; if rnd(2) == 0 { meet::KNOCK_LEN } else { 1 + rnd(1150) as usize }]; p[0] = 1 + rnd(4) as u8;
                let (at, p) = (all[i].0, relay(&all[i].1, c, &p));
                // A host answers under the number it was told.
                for (to, o) in give(&mut s, now, at, &p) { if o[0] == seal::RELAY { let c = u32::from_le_bytes(o[1..5].try_into().unwrap()); for x in all.iter_mut().filter(|x| x.0 == to) { x.3 = c; } } }
                continue;
            }
        };
        let (at, k, ..) = &mut all[i];
        say(&mut s, now, *at, k, &what);
        let c = s.counts(); assert!(c.listed <= c.games && c.games + c.guests <= c.talkers, "{c:?}");
    }
    println!("{:?}", s.counts());
    assert!(s.counts().passed > 10);
    now += 60_000; s.tick(now); let c = s.counts(); assert_eq!((c.talkers, c.games, c.listed, c.guests), (0, 0, 0, 0));
    let n = (0..600u16).filter(|k| { now += 100; let at = SocketAddr::from(([198, 51, 100, 1], 10 + k)); open(&mut s, now, at, &random()).is_some_and(|mut k| say(&mut s, now, at, &mut k, &Say::Host { tags: vec![], public: Some(game(1)) }) == [Hear::Now(How::Fine)]) }).count();
    assert_eq!(n, 16, "the counters are back at nothing");
}
