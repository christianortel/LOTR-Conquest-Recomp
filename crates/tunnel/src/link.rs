//! An open connection with what both sides know about its quality.
use crate::frames::{BYE, PING, PONG, PLAY, Read, SEARCH, TRIED, TRY, Write};
use meet::limit::Bucket;
use crate::seal::{EXTRA, Session};
use crate::wire::Wires;
use crate::{LARGEST, now};
use std::collections::VecDeque;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Keeps the routers' paths open (some forget one after ten seconds) and shows
/// within seconds that somebody is gone.
const PING_EVERY: u64 = 1000;
/// Loss is measured over this time.
const SPAN: u64 = 10_000;
/// After a change of way: packets still on the slower one are late, not lost.
const SETTLE: u64 = 1000;

/// What had arrived when: here, and at the other side as it says itself.
#[derive(Clone, Copy, Default)]
struct Counts { at: u64, here: (u64, u64), there: (u64, u64) }
#[derive(Default)]
struct Meter { delay: Option<f32>, past: VecDeque<Counts>, /** The way that is measured, and since when. */ way: Option<(SocketAddr, u64)> }
impl Meter {
    /// In percent, the worse direction. So many may be late just now, and not lost.
    fn loss(&self, late: f32) -> f32 {
        let lost = |a: (u64, u64), b: (u64, u64)| {
            let (got, sent) = (b.0.saturating_sub(a.0) as f32, b.1.saturating_sub(a.1) as f32);
            if sent < 5.0 { 0.0 } else { (100.0 * (1.0 - (got + late) / sent)).clamp(0.0, 100.0) }
        };
        match (self.past.front(), self.past.back()) { (Some(a), Some(b)) => lost(a.here, b.here).max(lost(a.there, b.there)), _ => 0.0 }
    }
}

pub struct Link {
    pub session: Session,
    meter: Mutex<Meter>,
    next_ping: AtomicU64,
    /// The other side has shown that it has this connection too.
    pub settled: AtomicU64,
    /// When the other side last answered: only that shows that it hears this one.
    answered: AtomicU64,
    /// Tries for another way: many of them get lost, which says nothing about the way in use.
    /// So they are not counted. Those that came:
    tries: AtomicU64,
    /// Other packets sent, and how many the other side says it has sent.
    plain: AtomicU64,
    told: AtomicU64,
    /// Packets that came, and how many were sent by then, without the tries. Taken when
    /// the other side has said its number: by a faster way a later one may have come first.
    sum: Mutex<(u64, u64)>,
    /// One more than the number of the newest description of the host.
    described: AtomicU64,
    play: Mutex<Bucket>,
    search: Mutex<Bucket>,
    talk: Mutex<Bucket>,
}
impl Link {
    /// Whether packet `n` is newer than every description before it. One that was overtaken
    /// on the way says what is no longer so: a guest would fall out of the game he has just entered.
    pub fn describes(&self, n: u64) -> bool { self.described.fetch_max(n + 1, Relaxed) <= n }
    pub fn new(session: Session) -> Self {
        // The game sends about one packet per picture and player. More than this
        // is no game, and would only slow down the game that gets it.
        Self { session, meter: Mutex::default(), next_ping: AtomicU64::new(0), settled: AtomicU64::new(0), answered: AtomicU64::new(now()), tries: AtomicU64::new(0), plain: AtomicU64::new(0), told: AtomicU64::new(0), described: AtomicU64::new(0), sum: Mutex::default(), play: Mutex::new(Bucket::new(1000.0, 1000.0)), search: Mutex::new(Bucket::new(10.0, 20.0)), talk: Mutex::new(Bucket::new(100.0, 200.0)) }
    }
    pub fn send(&self, wires: &Wires, plain: &[u8]) { self.send_to(wires, self.session.to(), plain); }
    /// By another way than the present one.
    pub fn send_to(&self, wires: &Wires, to: SocketAddr, plain: &[u8]) {
        let mut out = [0u8; LARGEST + 100 + EXTRA];
        if plain.len() + EXTRA > out.len() { return; }
        if !plain.first().is_some_and(|k| [TRY, TRIED].contains(k)) { self.plain.fetch_add(1, Relaxed); }
        let n = self.session.seal(plain, &mut out);
        wires.send(to, &out[..n]);
    }
    /// Whether one more packet of this kind counts. The launchers themselves say
    /// little to each other; a goodbye is always heard.
    pub fn allows(&self, kind: u8) -> bool {
        let bucket = match kind { BYE => return true, PLAY => &self.play, SEARCH => &self.search, _ => &self.talk };
        bucket.lock().unwrap().take(now())
    }

    /// A try has come.
    pub fn tried(&self) { self.tries.fetch_add(1, Relaxed); }
    /// With the number of this packet itself.
    fn counts(&self, w: Write) -> Vec<u8> { let (got, sent) = *self.sum.lock().unwrap(); w.u64(got).u64(sent).u64(self.plain.load(Relaxed) + 1).0 }
    /// Call often; sends when it is time.
    pub fn tick(&self, wires: &Wires) {
        let t = now();
        if t < self.next_ping.load(Relaxed) { return; }
        // Until the other side has answered it does not count on us yet.
        self.next_ping.store(t + if self.settled.load(Relaxed) == 0 { PING_EVERY / 5 } else { PING_EVERY }, Relaxed);
        self.send(wires, &self.counts(Write::kind(PING).u64(t)));
        self.note(None);
    }
    /// For PING and PONG.
    pub fn heard(&self, wires: &Wires, kind: u8, body: &[u8]) {
        let mut r = Read(body);
        let (Some(time), Some(got), Some(sent)) = (r.u64(), r.u64(), r.u64()) else { return };
        let (came, all) = self.session.counts();
        // A launcher from before the meeting server says no number, and makes no tries.
        let told = r.u64().unwrap_or(all);
        let told = self.told.fetch_max(told, Relaxed).max(told);
        *self.sum.lock().unwrap() = (came.saturating_sub(self.tries.load(Relaxed)), told);
        if kind == PING { self.send(wires, &self.counts(Write::kind(PONG).u64(time))); }
        else if let Some(d) = now().checked_sub(time).filter(|&d| d < 60_000) {
            self.answered.store(now(), Relaxed);
            let mut m = self.meter.lock().unwrap();
            // Quickly there, then calm.
            m.delay = Some(m.delay.map_or(d as f32, |old| old * 0.75 + d as f32 * 0.25));
        }
        self.note(Some((got, sent)));
    }
    fn note(&self, there: Option<(u64, u64)>) {
        let mut m = self.meter.lock().unwrap();
        let last = m.past.back().copied().unwrap_or_default();
        let new = Counts { at: now(), here: *self.sum.lock().unwrap(), there: there.unwrap_or(last.there) };
        let to = self.session.to();
        if m.way.is_none_or(|w| w.0 != to) { m.way = Some((to, if m.way.is_none() { 0 } else { new.at })); }
        if m.way.is_some_and(|w| new.at < w.1 + SETTLE) { m.past.clear(); }
        m.past.push_back(new);
        while m.past.len() > 2 && m.past[1].at + SPAN < new.at { m.past.pop_front(); }
        // Pings and answers come more often than needed.
        if m.past.len() > 200 { m.past.pop_front(); }
    }
    /// Delay there and back in milliseconds, and loss in percent (the worse direction).
    pub fn health(&self) -> (Option<u32>, f32) {
        let m = self.meter.lock().unwrap();
        // One of them for the player: of the first twenty it would be five percent.
        (m.delay.map(|d| d.round() as u32), m.loss(1.0))
    }
    /// The way in use has been losing this much, in percent, for as long as loss is measured.
    pub fn worn(&self) -> f32 {
        let m = self.meter.lock().unwrap();
        if m.past.front().is_some_and(|p| p.at + SPAN * 6 / 10 < now()) { m.loss(0.0) } else { 0.0 }
    }
    /// Milliseconds without an answer to a ping.
    pub fn unheard(&self) -> u64 { now().saturating_sub(self.answered.load(Relaxed)) }
    /// Another way is used from now on: what was measured on the old one does not count
    /// against it, and it is asked at once.
    pub fn fresh_way(&self) {
        self.answered.store(now(), Relaxed);
        self.next_ping.store(0, Relaxed);
        let mut m = self.meter.lock().unwrap();
        m.past.clear();
        m.way = Some((self.session.to(), now()));
    }
    /// Milliseconds without a genuine packet.
    pub fn silence(&self) -> u64 { now().saturating_sub(self.session.heard.load(Relaxed)) }
}

/// While they are counted one packet is always on its way. The player does not read of it;
/// the choice of the way needs the whole truth, and gives up only at a fifth.
#[test]
fn one_may_be_under_way() {
    let loss = |here, there, late| { let m = Meter { past: [Counts { at: 0, here: (100, 100), there: (7, 7) }, Counts { at: 5000, here, there }].into(), ..Meter::default() }; m.loss(late).round() };
    assert_eq!((loss((119, 120), (27, 27), 1.0), loss((119, 120), (27, 27), 0.0)), (0.0, 5.0));
    assert_eq!((loss((120, 120), (25, 27), 1.0), loss((120, 120), (25, 27), 0.0)), (5.0, 10.0));
    // The worse direction, all of them, and too few to say anything.
    assert_eq!((loss((110, 120), (22, 27), 0.0), loss((100, 120), (27, 27), 0.0), loss((100, 104), (7, 11), 0.0)), (50.0, 100.0, 0.0));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frames::ABOUT;
    use crate::seal::{Key, Knock, Visitor};

    /// "You are in" comes by the fast way, "you are not in yet", sent before it, by the slow one.
    #[test]
    fn an_overtaken_description() {
        let (h, s, at) = (Key::new(), [7; 16], ([127, 81, 0, 1], 1).into());
        let mut k = Knock::new(&Key::new(), &h.public, &s, b"hello");
        let (host, answer) = Visitor::new(&h, &s, &k.packet).unwrap().welcome(b"come in", at).unwrap();
        let guest = Link::new(k.welcome(&answer, at).unwrap().0);
        let packets: Vec<Vec<u8>> = (0..4u8).map(|n| { let mut p = vec![0; 100]; let l = host.seal(&[ABOUT, n], &mut p); p.truncate(l); p }).collect();
        let mut take = |n: usize| { let mut out = [0; 100]; assert!(guest.session.open(&packets[n], at, &mut out).is_some()); assert_eq!(out[1], n as u8); guest.describes(Session::count(&packets[n])) };
        assert_eq!([0, 2, 1, 3].map(&mut take), [true, true, false, true]);
    }
}
