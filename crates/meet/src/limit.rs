//! How much of something is allowed in a time.
use std::collections::HashMap;
use std::hash::Hash;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

/// Fills with `rate` per second up to `most`; every use takes one out.
pub struct Bucket { rate: f32, most: f32, level: f32, at: u64 }
impl Bucket {
    pub fn new(rate: f32, most: f32) -> Self { Self { rate, most, level: most, at: 0 } }
    pub fn take(&mut self, now: u64) -> bool { self.take_many(1.0, now) }
    /// All of it or nothing.
    pub fn take_many(&mut self, n: f32, now: u64) -> bool {
        self.level = (self.level + now.saturating_sub(self.at) as f32 * self.rate / 1000.0).min(self.most);
        self.at = now;
        if self.level < n { return false; }
        self.level -= n;
        true
    }
    /// As long as so much is left for others.
    pub fn take_above(&mut self, keep: f32, n: f32, now: u64) -> bool { if self.take_many(keep + n, now) { self.level += keep; true } else { false } }
    /// Whether so much is there; takes nothing.
    pub fn has(&mut self, n: f32, now: u64) -> bool { self.take_many(n, now) && { self.level += n; true } }
    /// What has to be sent in any case: less is left for the rest.
    pub fn use_up(&mut self, n: f32, now: u64) { if !self.take_many(n, now) { self.level = 0.0; } }
    fn full(&self, now: u64) -> bool { self.level + now.saturating_sub(self.at) as f32 * self.rate / 1000.0 >= self.most }
}

/// A bucket for each sender. The table cannot grow without end: with too many
/// senders at once nobody new gets in for a moment.
pub struct Buckets<K> { rate: f32, most: f32, room: usize, all: HashMap<K, Bucket> }
impl<K: Hash + Eq> Buckets<K> {
    pub fn new(rate: f32, most: f32, room: usize) -> Self { Self { rate, most, room, all: HashMap::new() } }
    pub fn take(&mut self, key: K, now: u64) -> bool {
        if !self.all.contains_key(&key) && self.all.len() >= self.room {
            self.all.retain(|_, b| !b.full(now));
            if self.all.len() >= self.room { return false; }
        }
        self.all.entry(key).or_insert_with(|| Bucket::new(self.rate, self.most)).take(now)
    }
}

/// The same for any number of senders, with a fixed room and without ever looking through
/// it: some share a bucket, and nobody can choose with whom.
pub struct Slots { all: Vec<Bucket>, seed: std::hash::RandomState }
impl Slots {
    pub fn new(rate: f32, most: f32) -> Self { Self::sized(1 << 16, rate, most) }
    pub fn sized(room: usize, rate: f32, most: f32) -> Self { Self { all: (0..room).map(|_| Bucket::new(rate, most)).collect(), seed: Default::default() } }
    pub fn take(&mut self, key: impl Hash, now: u64) -> bool { self.take_many(key, 1.0, now) }
    pub fn take_many(&mut self, key: impl Hash, n: f32, now: u64) -> bool { use std::hash::BuildHasher; let k = self.seed.hash_one(key) as usize % self.all.len(); self.all[k].take_many(n, now) }
}

/// A part of the internet that may belong to one owner, and its size: 0 the smallest, 2 the largest.
pub type Circle = (IpAddr, usize);
/// Of an older address: itself, its 256 and its 65536 neighbours. Of a newer one: a
/// home's network (/64), what one customer can get (/48), and a whole provider (/32).
/// Who has many addresses has them close together: a limit for single ones would not hold him.
pub fn circles(ip: IpAddr) -> [Circle; 3] {
    let of = |n: usize| match ip {
        IpAddr::V4(i) => Ipv4Addr::from(u32::from(i) >> [0, 8, 16][n] << [0, 8, 16][n]).into(),
        IpAddr::V6(i) => Ipv6Addr::from(u128::from(i) >> [64, 80, 96][n] << [64, 80, 96][n]).into(),
    };
    [(of(0), 0), (of(1), 1), (of(2), 2)]
}
/// A bucket for each circle around the sender; for the smallest one a different one for
/// both kinds of address, as many homes can share an older one.
pub struct Fair { old: Slots, new: Slots, wide: Slots, wider: Slots }
impl Fair {
    /// Each: per second, and at once.
    pub fn new(old: (f32, f32), new: (f32, f32), wide: (f32, f32), wider: (f32, f32)) -> Self { Self { old: Slots::new(old.0, old.1), new: Slots::new(new.0, new.1), wide: Slots::sized(1 << 14, wide.0, wide.1), wider: Slots::sized(1 << 12, wider.0, wider.1) } }
    pub fn take(&mut self, ip: IpAddr, n: f32, now: u64) -> bool {
        let [a, b, c] = circles(ip);
        (if ip.is_ipv4() { &mut self.old } else { &mut self.new }).take_many(a, n, now) && self.wide.take_many(b, n, now) && self.wider.take_many(c, n, now)
    }
}

#[test]
fn buckets() {
    let mut b = Bucket::new(10.0, 5.0);
    assert_eq!((0..20).filter(|_| b.take(1000)).count(), 5);
    assert!(!b.take(1050));
    assert!(b.take(1101));
    assert_eq!((0..20).filter(|_| b.take(9000)).count(), 5);
    let mut all = Buckets::new(1.0, 2.0, 100);
    assert_eq!((0..1000).filter(|k| all.take(*k, 1000)).count(), 100);
    assert_eq!((0..1000).filter(|k| all.take(*k, 9000)).count(), 100, "old ones make room");
    assert_eq!((0..5).filter(|_| all.take(5000, 20000)).count(), 2);
}

#[test]
fn circles_and_fair() {
    let c = |a: &str| circles(a.parse().unwrap()).map(|c| c.0.to_string());
    assert_eq!(c("203.0.113.7"), ["203.0.113.7", "203.0.113.0", "203.0.0.0"]);
    assert_eq!(c("2001:db8:7:8:9::1"), ["2001:db8:7:8::", "2001:db8:7::", "2001:db8::"]);
    let mut f = Fair::new((1.0, 9.0), (1.0, 3.0), (1.0, 20.0), (1.0, 50.0));
    let mut got = |all: Vec<String>| all.iter().filter(|a| f.take(a.parse().unwrap(), 1.0, 0)).count();
    assert_eq!(got((0..30).map(|_| "203.0.113.7".into()).collect()), 9);
    assert_eq!(got((0..30).map(|n| format!("2001:db8:7:1::{n:x}")).collect()), 3);
    assert_eq!(got((0..99).map(|n| format!("2001:db8:7:{:x}::1", 16 + n)).collect()), 17, "one customer with many networks");
    let mut b = Bucket::new(1.0, 10.0);
    assert_eq!(((0..20).filter(|_| b.take_above(5.0, 1.0, 0)).count(), (0..20).filter(|_| b.take(0)).count()), (5, 5));
    let mut b = Bucket::new(1.0, 10.0);
    assert!(b.has(10.0, 0) && b.has(10.0, 0));
    b.use_up(4.0, 0);
    assert!(!b.has(7.0, 0) && b.has(6.0, 0));
    b.use_up(9.0, 0);
    assert!(!b.has(0.5, 0) && b.has(1.0, 1000));
}
