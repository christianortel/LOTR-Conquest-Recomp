//! The server with launchers that talk to it, without a network: packets go from
//! hand to hand, and the time is what the test says.
use meet::client::{Client, Heard, Role, Status};
use meet::seal::{self, random};
use meet::server::{Limits, Server};
use meet::words::{Hear, How, Listed, Say, tag};
use std::net::SocketAddr;

/// Somebody at an address of his own, with what the server has sent him.
struct Pc { at: SocketAddr, c: Client, got: Vec<Heard>, raw: Vec<Vec<u8>> }
struct Net { server: Server, now: u64, pcs: Vec<Pc>, sent: Vec<(SocketAddr, usize)> }
impl Net {
    fn new(l: Limits) -> Self { Self { server: Server::new(l), now: 1_000_000, pcs: vec![], sent: vec![] } }
    fn pc(&mut self, at: &str, private: [u8; 32], role: Role) -> usize { self.pcs.push(Pc { at: at.parse().unwrap(), c: Client::new(private, role), got: vec![], raw: vec![] }); self.pcs.len() - 1 }
    fn give(&mut self, from: SocketAddr, p: &[u8]) {
        let mut out = vec![];
        self.server.packet(self.now, from, p, &mut |to, p| out.push((to, p.to_vec())));
        for (to, p) in out {
            self.sent.push((to, p.len()));
            if let Some(pc) = self.pcs.iter_mut().find(|x| x.at == to) { let h = pc.c.heard(self.now, &p); if !matches!(h, Heard::Nothing) { pc.got.push(h); } pc.raw.push(p); }
        }
    }
    fn go(&mut self, ms: u64) {
        let end = self.now + ms;
        while self.now < end {
            self.now += 50;
            if self.now % 1000 == 0 { self.server.tick(self.now); }
            for _ in 0..4 { for i in 0..self.pcs.len() { self.pcs[i].c.tick(self.now); let at = self.pcs[i].at; for p in self.pcs[i].c.take() { self.give(at, &p); } } }
        }
    }
    fn pass(&mut self, who: usize, channel: u32, data: &[u8]) { let p = self.pcs[who].c.wrap(channel, data).unwrap(); let at = self.pcs[who].at; self.give(at, &p); }
    fn got(&mut self, who: usize) -> Vec<Heard> { std::mem::take(&mut self.pcs[who].got) }
}
/// The guest knocks, and the host is told his number.
fn channel(n: &mut Net, g: usize, h: usize) -> u32 { n.got(h); n.pass(g, 0, &knock()); match n.got(h)[..] { [Heard::Packet { channel }] => channel, ref x => panic!("{x:?}") } }
fn host(secret: u8) -> Role { Role::Host { tags: vec![tag(&[secret; 16])], public: None } }
fn asks(host: &[u8; 32], secret: u8) -> Role { Role::Guest { host: seal::public_key(host), tag: tag(&[secret; 16]) } }
fn knock() -> Vec<u8> { let mut k = vec![7; meet::KNOCK_LEN]; k[0] = 1; k }
fn listed(name: &str) -> Listed { Listed { name: name.into(), map: "Moria".into(), mode: "con".into(), version: "1.0".into(), players: 1, places: 8, ..Listed::default() } }

#[test]
fn host_and_guest() {
    let mut n = Net::new(Limits::default());
    let key = random();
    let h = n.pc("127.100.0.10:2350", key, host(1));
    let g = n.pc("127.100.0.11:5000", random(), asks(&key, 1));
    n.go(1500);
    assert_eq!((n.pcs[h].c.status(), n.pcs[g].c.status()), (Status::Ready(How::Fine), Status::Ready(How::Fine)));
    n.got(h);
    n.got(g);
    // Before the host has answered: only the tunnel's first packet, and few of them.
    n.pass(g, 0, &[4; 300]);
    n.pass(g, 0, &[1; 263]);
    assert_eq!(n.got(h), []);
    let c = channel(&mut n, g, h);
    for _ in 0..50 { n.pass(g, 0, &knock()); }
    assert_eq!(n.got(h).len(), 9);
    // Nor does a guest learn where the host is.
    n.pcs[h].c.punch(c);
    n.go(100);
    assert_eq!(n.got(g), []);
    // A refusal opens nothing; a welcome does.
    n.pass(h, c, &[3; 23]);
    n.pass(g, 0, &[4; 300]);
    assert_eq!((n.got(h), n.got(g).len()), (vec![], 1));
    n.pass(h, c, &[2; 100]);
    for _ in 0..50 { n.pass(g, 0, &[4; 300]); }
    assert_eq!(n.got(h).len(), 50);
    let last = n.pcs[h].raw.last().unwrap();
    assert_eq!((&last[seal::FROM..], last.len()), (&[4; 300][..], 305), "unchanged");
    n.pcs[h].c.punch(c);
    n.go(100);
    let (a, b) = (n.pcs[h].at, n.pcs[g].at);
    assert_eq!((n.got(h), n.got(g).pop()), (vec![Heard::Peer { channel: c, at: b }], Some(Heard::Peer { channel: 0, at: a })));
    // Direct for a while; then the guest needs the server again.
    n.go(30_000);
    n.pass(g, 0, &[4; 99]);
    assert_eq!(n.got(h).len(), 1);
    // The host has enough of him.
    n.pcs[h].c.drop_guest(c);
    n.go(50);
    n.pass(g, 0, &[4; 99]);
    assert_eq!(n.got(h).len(), 0);
}

#[test]
fn restart_and_new_addresses() {
    let mut n = Net::new(Limits::default());
    let key = random();
    let h = n.pc("127.100.0.10:2350", key, host(1));
    let g = n.pc("127.100.0.11:5000", random(), asks(&key, 1));
    n.go(1500);
    n.server = Server::default();
    // Whoever sends something learns at once that he is unknown.
    n.pass(h, 1, &[4; 50]);
    n.pass(g, 0, &[4; 50]);
    n.go(1500);
    assert_eq!((n.pcs[h].c.status(), n.pcs[g].c.status()), (Status::Ready(How::Fine), Status::Ready(How::Fine)));
    let c = n.server.counts();
    assert_eq!((c.talkers, c.games, c.guests), (2, 1, 1));
    // The host's provider gives it another address.
    n.pcs[h].at = "127.100.0.77:4444".parse().unwrap();
    n.go(8000);
    n.got(h);
    n.pass(g, 0, &knock());
    n.go(3000);
    n.pass(g, 0, &knock());
    assert!(!n.got(h).is_empty(), "found again at the new address");
    assert_eq!(n.server.counts().games, 1);
    // The server is gone for a minute: both say so, and come back.
    for pc in &mut n.pcs { pc.at.set_ip("127.100.0.250".parse().unwrap()); }
    let away = std::mem::take(&mut n.pcs);
    n.go(60_000);
    assert_eq!(n.server.counts(), meet::server::Counts { passed: n.server.counts().passed, bytes: n.server.counts().bytes, refused: n.server.counts().refused, ..Default::default() }, "forgotten");
    n.pcs = away;
    n.go(3000);
    assert_eq!(n.pcs[g].c.status(), Status::Ready(How::Fine));
}

#[test]
fn forged_registrations() {
    let mut n = Net::new(Limits::default());
    let key = random();
    let h = n.pc("127.100.0.10:2350", key, host(1));
    // Knows the invite and calls the same game his own: he has another key.
    let e = n.pc("127.100.0.66:2350", random(), host(1));
    let g = n.pc("127.100.0.11:5000", random(), asks(&key, 1));
    let wrong = n.pc("127.100.0.12:5000", random(), asks(&key, 2));
    n.go(1500);
    assert_eq!(n.pcs[wrong].c.status(), Status::Ready(How::NotHere), "an old invite leads nowhere");
    n.got(e);
    n.pass(g, 0, &knock());
    assert_eq!((n.got(h).len() > 0, n.got(e).len()), (true, 0));
    // A list entry gets the key that was proven, whatever it says.
    n.pcs[e].c.set(Role::Host { tags: vec![], public: Some(Listed { host: seal::public_key(&key), ..listed("Ben's game") }) });
    let r = n.pc("127.100.0.13:5000", random(), Role::Reader);
    n.go(1500);
    assert_ne!(n.pcs[r].c.games()[0].host, seal::public_key(&key));

    // Recorded packets, from the same and from other addresses.
    let number = random();
    let (at, other): (SocketAddr, SocketAddr) = ("127.100.0.20:1".parse().unwrap(), "127.100.0.21:1".parse().unwrap());
    n.pc("127.100.0.20:1", random(), Role::Reader);
    let me = n.pcs.len() - 1;
    n.give(at, &seal::hello(&number));
    let o = seal::Opening::new(&random(), &number, n.pcs[me].raw.last().unwrap()).unwrap();
    let before = n.server.counts().talkers;
    n.give(at, &o.packet);
    let answer = n.pcs[me].raw.last().unwrap().clone();
    let len = n.sent.len();
    n.give(other, &o.packet);
    assert_eq!((n.sent.len(), n.server.counts().talkers), (len, before + 1), "not from another address");
    n.give(at, &o.packet);
    assert_eq!((n.pcs[me].raw.last().unwrap(), n.server.counts().talkers), (&answer, before + 1), "the same answer again, nothing new");
    let mut s = o.opened(&answer).ok().unwrap();
    let say = s.seal(&Say::Host { tags: vec![[5; 16]], public: None }.write(1));
    n.give(at, &say);
    let bye = s.seal(&Say::Bye.write(2));
    let len = n.sent.len();
    n.give(at, &say);
    assert_eq!(n.sent.len(), len, "a repeated message has no effect");
    n.give(other, &bye);
    assert_eq!(n.server.counts().talkers, before + 1, "nobody else can say goodbye for him");
    let mut bad = bye.clone();
    bad[20] ^= 1;
    n.give(at, &bad);
    assert_eq!(n.server.counts().talkers, before + 1);
    n.give(at, &bye);
    assert_eq!(n.server.counts().talkers, before);
    assert_eq!(Hear::read(&[]), None);
}

/// Nobody can make the server send more than he sends himself to somebody who has
/// not proven his address, or anything to somebody who has not asked.
#[test]
fn no_amplifier_and_no_open_relay() {
    let mut n = Net::new(Limits::default());
    let victim: SocketAddr = "127.100.0.99:53".parse().unwrap();
    let mut worst = 0f32;
    let ask = |n: &mut Net, p: &[u8], worst: &mut f32| { n.sent.clear(); n.give(victim, p); let back: usize = n.sent.iter().map(|s| s.1).sum(); *worst = worst.max(back as f32 / p.len().max(1) as f32); assert!(back <= p.len(), "{} bytes for {}: kind {:?}", back, p.len(), p.first()); };
    for kind in 0..=255u8 { for len in [1, 2, 9, 10, 13, 14, 50, 122, 128, 300, 1163, 1400] { for version in [0, 1] { let mut p = vec![0; len]; p[0] = kind; if len > 1 { p[1] = version; } ask(&mut n, &p, &mut worst); n.now += 60; } } }
    println!("at most {worst:.2} times as much comes back to an unproven address");
    for _ in 0..200_000 { let r: [u8; 32] = random(); let mut p = r.repeat(1 + usize::from(r[0]) % 40); p[0] = 32 + r[1] % 7; ask(&mut n, &p, &mut worst); n.now += 1; }
    // Even that stops when it is too much.
    n.now += 10_000;
    n.sent.clear();
    for _ in 0..10_000 { n.give(victim, &seal::hello(&random())); }
    println!("10000 hellos at once in the name of one address: {} answers", n.sent.len());
    // Each less than half as long as the question.
    assert!(n.sent.len() <= 2000);

    // Two of an attacker cannot reach somebody who has asked for nobody.
    let key = random();
    let h = n.pc("127.100.0.10:2350", key, host(1));
    let s = n.pc("127.100.0.30:2350", random(), host(9));
    n.go(1500);
    n.got(h);
    n.got(s);
    for c in 0..50 { n.pass(h, c, &knock()); n.pass(h, c << 16 | 1, &knock()); }
    assert_eq!(n.got(s), []);
}

#[test]
fn limits() {
    let mut n = Net::new(Limits { guests_per_game: 6, guests_per_game_and_address: 4, talkers_per_address: 20, games_per_address: 3, listed_per_address: 2, ..Limits::default() });
    let key = random();
    let h = n.pc("127.100.0.10:2350", key, host(1));
    // Somebody fills the game's places without knowing its secret: he only has the tag.
    for k in 0..30 { n.pc(&format!("127.100.0.66:{}", 1000 + k), random(), asks(&key, 1)); }
    n.go(4000);
    let c = n.server.counts();
    println!("30 asked from one address: {c:?}");
    assert_eq!((c.talkers, c.guests), (21, 4));
    let mut good = vec![];
    for k in 0..5 { good.push(n.pc(&format!("127.100.0.{}:9", 70 + k), random(), asks(&key, 1))); n.go(300); }
    // Those who were never answered make room for others.
    channel(&mut n, *good.last().unwrap(), h);

    // List spam from one address.
    for k in 0..10 { n.pc(&format!("127.100.0.67:{}", 1000 + k), random(), Role::Host { tags: vec![[k as u8; 16]], public: Some(listed("BUY GOLD")) }); }
    n.go(3000);
    let counts = n.server.counts();
    println!("10 list entries wanted by one address: {counts:?}");
    assert_eq!((counts.games, counts.listed), (4, 2));
    let told = |h: How| n.pcs.iter().rev().take(10).filter(|p| p.c.status() == Status::Ready(h)).count();
    assert_eq!((told(How::Fine), told(How::Unlisted), told(How::Full)), (2, 1, 7), "each is told how it stands");

    // One guest sends far too much: it is cut to the limit, and the host's own way stays free.
    // More want in than there are places: whoever has one just now.
    let (g, c) = good.iter().find_map(|&g| { n.got(h); n.pass(g, 0, &knock()); match n.got(h)[..] { [Heard::Packet { channel }] => Some((g, channel)), _ => None } }).unwrap();
    n.pass(h, c, &[2; 60]);
    let before = n.server.counts();
    for _ in 0..1000 { for _ in 0..10 { n.pass(g, 0, &[4; 1000]); } n.now += 10; }
    let after = n.server.counts();
    println!("1000 KB/s for 10 s: {} KB/s got through", (after.bytes - before.bytes) / 10_000);
    assert!((400_000..650_000).contains(&(after.bytes - before.bytes)));
}

#[test]
fn the_list() {
    let mut n = Net::new(Limits::default());
    let r = n.pc("127.100.0.13:5000", random(), Role::Reader);
    n.go(1000);
    assert_eq!((n.pcs[r].c.status(), n.pcs[r].c.games().len()), (Status::Ready(How::Fine), 0));
    for k in 0..40u8 { n.pc(&format!("127.100.{}.{k}:2350", 1 + k / 10), random(), Role::Host { tags: vec![[k; 16]], public: Some(listed(&format!("game {k}"))) }); }
    n.go(7000);
    let mut names: Vec<_> = n.pcs[r].c.games().iter().map(|g| g.name.clone()).collect();
    names.sort();
    assert_eq!(names.len(), 40);
    // Nothing in it says where somebody is.
    let seen = n.pcs[r].raw.iter().filter(|p| p.windows(4).any(|w| w[..2] == [127, 100] && (1..=4).contains(&w[2]))).count();
    assert_eq!(seen, 0);
    // One hides, one leaves without a word, one changes its battle.
    n.pcs[1].c.set(Role::Host { tags: vec![[0; 16]], public: None });
    n.pcs[3].c.set(Role::Host { tags: vec![[2; 16]], public: Some(listed("changed")) });
    n.pcs.remove(2);
    n.go(27_000);
    let g = n.pcs[r].c.games();
    assert_eq!((g.len(), g.iter().any(|g| g.name == "changed"), g.iter().any(|g| g.name == "game 0" || g.name == "game 1" || g.name == "game 2")), (38, true, false));
}
