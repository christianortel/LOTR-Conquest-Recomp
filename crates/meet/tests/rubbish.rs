//! Whatever anybody sends must not end the program: the server's end would throw out
//! everybody, and the client's, inside the game, the whole match. So both get rubbish,
//! also well sealed. It is always the same rubbish, so that what is found can be found
//! again. `SEED=7 RUBBISH=20`: other rubbish, and twenty times as much.
use meet::client::{Client, Heard, Role, Status};
use meet::rules::Rules;
use meet::seal::{self, Opening, Own, Seal};
use meet::server::{Limits, Server};
use meet::words::{Hear, How, Listed, Say, tag};
use std::net::SocketAddr;

struct Dice(u64);
impl Dice {
    fn new() -> Self { Self(number("SEED", 1)) }
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ z >> 31
    }
    fn below(&mut self, n: usize) -> usize { (self.next() % n.max(1) as u64) as usize }
    /// Mistakes sit at the ends.
    fn byte(&mut self) -> u8 { match self.below(5) { 0 => 0, 1 => 0xFF, 2 => self.below(8) as u8, _ => self.next() as u8 } }
    fn bytes(&mut self, most: usize) -> Vec<u8> { let n = self.below(most + 1); (0..n).map(|_| self.byte()).collect() }
    /// Something genuine with a few things wrong in it.
    fn spoil(&mut self, p: &[u8]) -> Vec<u8> {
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
    fn array<const N: usize>(&mut self) -> [u8; N] { std::array::from_fn(|_| self.byte()) }
    fn listed(&mut self) -> Listed {
        let mut t = || { let b = self.bytes(40); String::from_utf8_lossy(&b).into_owned() };
        let (name, map, mode, version) = (t(), t(), t(), t());
        Listed { name, map, mode, version, players: self.byte(), places: self.byte(), host: self.array(), secret: self.array() }
    }
}
fn number(name: &str, or: u64) -> u64 { std::env::var(name).ok().and_then(|v| v.parse().ok()).unwrap_or(or) }
fn rounds(n: usize) -> usize { n * number("RUBBISH", 1) as usize }

/// Somebody with a program of his own who has opened a talk with the server.
/// `passed`: who got something from him by the server, and in which channel.
struct Raw { at: SocketAddr, private: [u8; 32], seal: Option<Seal>, passed: Vec<(SocketAddr, u32)> }
impl Raw {
    fn give(&mut self, s: &mut Server, now: u64, p: &[u8]) -> Vec<Vec<u8>> {
        let (mut got, mut passed) = (vec![], vec![]);
        s.packet(now, self.at, p, &mut |to, p| { if p[0] == seal::RELAY { passed.push((to, u32::from_le_bytes(p[1..5].try_into().unwrap()))); } if to == self.at { got.push(p.to_vec()); } });
        self.passed.extend(passed);
        got
    }
    fn open(&mut self, s: &mut Server, now: u64) {
        let number = seal::random();
        let Some(cookie) = self.give(s, now, &seal::hello(&number)).pop() else { return };
        let Some(o) = Opening::new(&self.private, &number, &cookie) else { return };
        let Some(answer) = self.give(s, now, &o.packet).pop() else { return };
        self.seal = o.opened(&answer).ok();
    }
}

#[test]
fn the_server_goes_on() {
    let mut d = Dice::new();
    let mut s = Server::new(Limits { talkers: 40, talkers_per_address: 9, games_per_address: 3, listed_per_address: 2, guests_per_game: 4, guests_per_game_and_address: 3, ..Limits::default() });
    let mut now = 1_000_000;
    // From several networks: the limits for neighbours would leave only few of them in.
    let nets = ["203.0.113", "198.51.100", "192.0.2", "198.18.0", "198.19.0"];
    let mut all: Vec<Raw> = (0..48).map(|n| Raw { at: if n % 6 == 0 { format!("[2001:db8:{}::{n}]:77", n % 4) } else { format!("{}.{}:{}", nets[n % 5], n % 2, 1000 + n) }.parse().unwrap(), private: seal::random(), seal: None, passed: vec![] }).collect();
    let keys: Vec<[u8; 32]> = all.iter().map(|r| seal::public_key(&r.private)).collect();
    // Few tags, so that hosts take them from each other; and one key twice.
    let tags: Vec<_> = (0..6).map(|n| tag(&[n; 16])).collect();
    all[1].private = all[2].private;
    let (mut most, mut said) = (meet::server::Counts::default(), 0);
    // The channels in which each has heard something, the newest last.
    let mut heard: Vec<Vec<u32>> = vec![vec![1]; all.len()];
    for n in 0..rounds(60_000) {
        now += [0, 0, 1, 40, 700][d.below(5)];
        let k = d.below(all.len());
        if all[k].seal.is_none() { all[k].open(&mut s, now); }
        let channel = if d.below(4) > 0 { heard[k][heard[k].len() - 1] } else { d.below(30) as u32 };
        let r = &mut all[k];
        match (d.below(9), &mut r.seal) {
            (0..=5, Some(seal)) => {
                let what = match d.below(12) {
                    0..=3 => Say::Host { tags: (0..d.below(40)).map(|_| tags[d.below(tags.len())]).collect(), public: (d.below(3) > 0).then(|| d.listed()) },
                    4..=6 => Say::Guest { host: keys[d.below(keys.len())], tag: tags[d.below(tags.len())] },
                    7 => Say::List { from: d.next() as u16 % 40 },
                    8 => Say::Punch { channel: if d.below(6) > 0 { channel } else { d.next() as u32 } },
                    9 => Say::Drop { channel },
                    10 => Say::Bye,
                    // Somebody who hosts and has a guest is rare here: once more, and only to channels that he knows.
                    _ => Say::Punch { channel: heard[k][heard[k].len() - 1] },
                }.write(d.next() as u32);
                let what = if d.below(4) == 0 { d.spoil(&what) } else { what };
                if what.is_empty() { continue; }
                let p = seal.seal(&what);
                let p = if d.below(20) == 0 { d.spoil(&p) } else { p };
                let answers = r.give(&mut s, now, &p);
                said += answers.len();
                if what[0] == 6 || answers.iter().any(|a| a[0] == seal::UNKNOWN) { r.seal = None; }
                for a in answers { if let Some(seal) = &mut r.seal { let _ = seal.open(&a).and_then(|b| Hear::read(&b)); } }
            }
            (6 | 7, Some(seal)) => {
                let mut p = [&[seal::RELAY][..], &seal.ticket.to_le_bytes(), &channel.to_le_bytes()].concat();
                p.extend(match d.below(4) { 0 => { let mut k = vec![7; meet::KNOCK_LEN]; k[0] = 1; k } 1 => vec![2; 60], 2 => vec![d.byte(); 1150], _ => d.bytes(1300) });
                let p = if d.below(10) == 0 { d.spoil(&p) } else { p };
                r.give(&mut s, now, &p);
            }
            _ => { let mut p = d.bytes(300); if let Some(x) = p.first_mut() { *x = 30 + d.below(10) as u8; } r.give(&mut s, now, &p); }
        }
        for (to, c) in std::mem::take(&mut all[k].passed) { if let Some(i) = all.iter().position(|r| r.at == to) { heard[i].push(c); } }
        if n % 50 == 0 { s.tick(now); let _ = s.new_games(); }
        // The file with what is not wanted is changed, and soon put right again.
        if n % 500 == 0 {
            let lines: Vec<String> = (0..d.below(6)).map(|_| match d.below(5) { 0 => "word \u{fffd}".into(), 1 => format!("address {}.1", nets[d.below(5)]), 2 => format!("address 2001:db8:{}::/{}", d.below(4), d.byte()), 3 => String::from_utf8_lossy(&d.bytes(40)).into_owned(), _ => format!("address 198.18.0.0/{}", 1 + d.below(32)) }).collect();
            s.set_rules(now, Rules::read(&lines.join("\n")).0);
        }
        if n % 500 == 60 { s.set_rules(now, Rules::default()); }
        let c = s.counts();
        assert!(c.talkers <= 40 && c.games <= c.talkers && c.listed <= c.games && c.guests <= c.talkers);
        most = meet::server::Counts { talkers: most.talkers.max(c.talkers), games: most.games.max(c.games), listed: most.listed.max(c.listed), guests: most.guests.max(c.guests), ..c };
    }
    println!("{said} answers; most at once and sums: {most:?}");
    assert!(most.talkers > 20 && most.games > 5 && most.listed > 3 && most.guests > 3 && most.passed > 100 && most.punches > 0, "the rubbish must get everywhere: {most:?}");
    // Everybody goes, and nothing is left of them.
    s.tick(now + 60_000);
    let c = s.counts();
    assert_eq!((c.talkers, c.games, c.listed, c.guests), (0, 0, 0, 0));
    // Afterwards it does what it is there for.
    let mut fresh = Raw { at: "203.0.113.99:5".parse().unwrap(), private: seal::random(), seal: None, passed: vec![] };
    fresh.open(&mut s, now + 61_000);
    let p = fresh.seal.as_mut().unwrap().seal(&Say::Host { tags: vec![tags[0]], public: None }.write(1));
    let a = fresh.give(&mut s, now + 61_000, &p);
    assert_eq!(Hear::read(&fresh.seal.as_mut().unwrap().open(&a[0]).unwrap()), Some((1, Hear::Now(How::Fine))));
}

#[test]
fn the_client_goes_on() {
    let mut d = Dice::new();
    let at: SocketAddr = "203.0.113.7:2350".parse().unwrap();
    let (mut ready, mut lists, mut packets, mut peers, mut others) = (0, 0, 0, 0, 0);
    for round in 0..rounds(500) {
        let own = Own::default();
        let role = match round % 3 { 0 => Role::Host { tags: vec![d.array(); d.below(50)], public: Some(d.listed()) }, 1 => Role::Guest { host: d.array(), tag: d.array() }, _ => Role::Reader };
        let mut c = Client::new(seal::random(), role);
        let mut talk: Option<Seal> = None;
        let mut now = 5_000;
        for step in 0..120 {
            now += [0, 50, 50, 400, 3000][d.below(5)];
            c.tick(now);
            let mut answers = vec![];
            for p in c.take() {
                match p[0] {
                    seal::HELLO if d.below(9) == 0 => { others += 1; answers.push([&[seal::OTHER, d.byte()], &p[2..10]].concat()); }
                    seal::HELLO => answers.extend(own.answer(now, at, &p)),
                    seal::OPEN => if let Some((_, a, s)) = own.open(&p, d.next()) { talk = Some(s); answers.push(a); },
                    seal::TALK => if let Some(s) = &mut talk && let Some((n, say)) = s.open(&p).and_then(|b| Say::read(&b)) {
                        let hear = match say {
                            Say::List { .. } if d.below(9) == 0 => Hear::Later,
                            Say::List { from } => Hear::Games { from: if d.below(5) == 0 { d.next() as u16 } else { from }, all: [0, 1, 5, 40, 0xFFFF][d.below(5)], games: (0..d.below(7)).map(|_| d.listed()).collect() },
                            _ => Hear::Now([How::Fine, How::Fine, How::NotHere, How::Full, How::Unlisted][d.below(5)]),
                        };
                        let b = hear.write(if d.below(6) == 0 { d.next() as u32 } else { n });
                        if !b.is_empty() { answers.push(s.seal(&b)); }
                    },
                    _ => {}
                }
            }
            if let Some(s) = &mut talk {
                let peer = Hear::Peer { channel: d.next() as u32, at: SocketAddr::from((d.array::<4>(), d.next() as u16)) }.write(0);
                let b = match d.below(4) { 0 => peer, 1 => d.spoil(&peer), 2 => { let l = Hear::Games { from: 0, all: 3, games: vec![d.listed(); 2] }.write(d.below(60) as u32); d.spoil(&l) } _ => d.bytes(200) };
                if !b.is_empty() && b.len() < 1150 { answers.push(s.seal(&b)); }
                if step % 40 == 39 { answers.push([&[seal::UNKNOWN][..], &s.ticket.to_le_bytes()].concat()); }
            }
            answers.push([&[seal::RELAY][..], &d.bytes(60)].concat());
            for a in answers {
                let a = if d.below(8) == 0 { d.spoil(&a) } else { a };
                match c.heard(now, &a) { Heard::Packet { .. } => { packets += 1; assert!(a.len() > seal::FROM); } Heard::Peer { .. } => peers += 1, Heard::News => lists += usize::from(!c.games().is_empty()), Heard::Nothing => {} }
            }
            ready += usize::from(matches!(c.status(), Status::Ready(_)));
            match d.below(12) { 0 => c.punch(d.next() as u32), 1 => c.drop_guest(d.next() as u32), 2 => c.poke(), 3 => { let b = d.bytes(1300); let _ = c.wrap(d.next() as u32, &b); } 4 if step % 30 == 0 => c.again(), 5 if step % 30 == 0 => c.set(Role::Reader), _ => {} }
        }
        c.bye();
    }
    println!("{ready} times ready, {lists} times a new list, {packets} packets, {peers} addresses, {others} times another version");
    assert!(ready > 1000 && lists > 100 && packets > 1000 && peers > 1000 && others > 50, "the rubbish must get everywhere");
}
