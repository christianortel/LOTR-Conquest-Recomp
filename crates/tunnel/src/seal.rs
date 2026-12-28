//! Everything secret. The Noise protocol (crate `snow`), pattern IKpsk1: the guest
//! knows the host's public key from the invite, both prove that they know the
//! invite's secret, and each connection gets fresh keys. WireGuard works the same
//! way; from it are also the check codes that cost strangers' packets next to
//! nothing, the time stamp against repeated first packets, and the numbers with a
//! window against repeated later ones. No packet with a wrong seal has any effect.
//!
//! Packets (first byte):
//! 1 knock    [1, version, guest's number(4), noise 1 (32 + 48 + 144), proof(16), check(16)]
//! 2 welcome  [2, version, guest's number(4), noise 2 (32 + host's number(4) + n + 16)]
//! 3 refusal  [3, version, guest's number(4), reason, check(16)]
//! 4 data     [4, receiver's number(4), count(8), sealed(n + 16)]
//! 5 greeting [5]: opens the way through the own router, otherwise ignored
//! 6, 7       question and answer in the home network (home.rs)
//! 32 to 38   to and from the meeting server (crate `meet`)
use meet::seal::{hmac, public_key};
use snow::params::NoiseParams;
use crate::frames::{TRIED, TRY};
use snow::{Builder, HandshakeState, StatelessTransportState};
use std::net::SocketAddr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};

/// Raised when the packets change their meaning.
pub const VERSION: u8 = 1;
pub const KNOCK: u8 = 1;
pub const WELCOME: u8 = 2;
pub const REFUSAL: u8 = 3;
pub const DATA: u8 = 4;
pub const GREETING: u8 = 5;

const HELLO: usize = 128;
/// The part that Noise makes ends here; then come the two codes.
pub(crate) const SEALED: usize = 6 + 32 + 48 + HELLO + 16;
const KNOCK_LEN: usize = SEALED + 16 + 16;
// By its length the meeting server knows it.
const _: () = assert!(KNOCK_LEN == meet::KNOCK_LEN);
/// Head and seal of a data packet.
pub const EXTRA: usize = 13 + 16;
pub type Secret = [u8; 16];

fn params() -> NoiseParams { "Noise_IKpsk1_25519_ChaChaPoly_BLAKE2s".parse().unwrap() }
const PROLOGUE: &[u8] = b"Conquest Rust tunnel 1";

/// Shows that the sender knows the host's public key.
pub(crate) fn check(host: &[u8; 32], data: &[u8]) -> [u8; 16] { hmac(&hmac(host, b"check"), data)[..16].try_into().unwrap() }
/// Shows that the sender knows the invite's secret, before any slow arithmetic.
/// Noise proves the same again, together with everything else.
pub(crate) fn proof(secret: &Secret, data: &[u8]) -> [u8; 16] { hmac(&hmac(secret, b"proof"), data)[..16].try_into().unwrap() }
/// Without telling by the time taken how much of it was right.
fn equal(a: &[u8; 16], b: &[u8]) -> bool { b.len() == 16 && a.iter().zip(b).fold(0, |d, (a, b)| d | (a ^ b)) == 0 }
/// The invite's secret as long as Noise wants it.
fn long(secret: &Secret) -> [u8; 32] { hmac(secret, b"invite") }

pub use meet::seal::random;
/// Never 0.
pub fn number() -> u32 { u32::from_le_bytes(random()).max(1) }

/// A launcher's key pair. The public half says who it is.
#[derive(Clone)]
pub struct Key {
    private: [u8; 32],
    pub public: [u8; 32],
    /// Another number each time the key is read. People give each other the whole
    /// folder of the game; then several launchers have the same key.
    pub(crate) run: u64,
}
impl PartialEq for Key { fn eq(&self, o: &Self) -> bool { self.private == o.private } }
impl Eq for Key {}
impl Key {
    #[allow(clippy::new_without_default)]
    pub fn new() -> Self { Self::from(random()) }
    fn from(private: [u8; 32]) -> Self {
        Self { private, public: public_key(&private), run: u64::from_le_bytes(random()) }
    }
    pub(crate) fn private(&self) -> [u8; 32] { self.private }
    /// For a game whose host wants to stay unknown: another key, and nobody but the owner of
    /// this one can see that they belong together. The same secret gives the same key again.
    pub(crate) fn hidden(&self, secret: &Secret) -> Self { Self::from(hmac(&hmac(&self.private, b"hidden"), secret)) }
    /// For the launcher's settings. Nobody else may see it.
    pub fn to_text(&self) -> String { self.private.iter().map(|b| format!("{b:02x}")).collect() }
    pub fn from_text(text: &str) -> Option<Self> {
        let b: Vec<u8> = (0..32).map_while(|i| u8::from_str_radix(text.get(2 * i..2 * i + 2)?, 16).ok()).collect();
        (text.len() == 64).then(|| b.try_into().ok()).flatten().map(Self::from)
    }
}
impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { f.write_str("Key(hidden)") }
}

/// The guest's side of the beginning.
pub struct Knock { noise: HandshakeState, pub here: u32, pub packet: Vec<u8> }
impl Knock {
    /// `hello` has at most 128 bytes.
    pub fn new(me: &Key, host: &[u8; 32], secret: &Secret, hello: &[u8]) -> Self {
        let long = long(secret);
        let mut noise = Builder::new(params()).prologue(PROLOGUE).and_then(|b| b.local_private_key(&me.private)).and_then(|b| b.remote_public_key(host))
            .and_then(|b| b.psk(1, &long)).and_then(Builder::build_initiator).unwrap();
        let here = number();
        let mut full = [0; HELLO];
        full[..hello.len()].copy_from_slice(hello);
        let mut packet = vec![0; KNOCK_LEN];
        packet[..2].copy_from_slice(&[KNOCK, VERSION]);
        packet[2..6].copy_from_slice(&here.to_le_bytes());
        let n = noise.write_message(&full, &mut packet[6..]).unwrap();
        debug_assert_eq!(6 + n, SEALED);
        let c = proof(secret, &packet[..SEALED]);
        packet[SEALED..SEALED + 16].copy_from_slice(&c);
        let c = check(host, &packet[..KNOCK_LEN - 16]);
        packet[KNOCK_LEN - 16..].copy_from_slice(&c);
        Self { noise, here, packet }
    }
    /// The host's answer: the connection and what the host says.
    pub fn welcome(&mut self, packet: &[u8], from: SocketAddr) -> Option<(Session, Vec<u8>)> {
        if packet.len() < 6 + 48 + 4 || packet[..2] != [WELCOME, VERSION] || packet[2..6] != self.here.to_le_bytes() { return None; }
        let mut said = vec![0; packet.len()];
        let n = self.noise.read_message(&packet[6..], &mut said).ok()?;
        said.truncate(n);
        // The host's number stands inside the seal: changed on the way, it would make
        // a connection that leads nowhere.
        let there = u32::from_le_bytes(said.drain(..4).collect::<Vec<_>>().try_into().unwrap());
        // A used-up state in its place; nothing can be done with it.
        let noise = std::mem::replace(&mut self.noise, Builder::new("Noise_NN_25519_ChaChaPoly_BLAKE2s".parse().unwrap()).build_initiator().ok()?);
        Some((Session::new(noise.into_stateless_transport_mode().ok()?, self.here, there, from, true), said))
    }
    /// A refusal is sent when the secret does not fit, so it can prove only that
    /// it comes from somebody who knows the invite's key and has seen this knock.
    /// The host's version may be another one: just then it must be understood. This
    /// packet and the knock's length and last 16 bytes must therefore stay the same in
    /// all versions.
    pub fn refusal(&self, packet: &[u8], host: &[u8; 32]) -> Option<u8> {
        (packet.len() == 23 && packet[0] == REFUSAL && packet[2..6] == self.here.to_le_bytes() && packet == refusal_of(packet[1], host, &self.packet, packet[6])).then(|| packet[6])
    }
}
pub fn refusal(host: &[u8; 32], knock: &[u8], reason: u8) -> Vec<u8> { refusal_of(VERSION, host, knock, reason) }
fn refusal_of(version: u8, host: &[u8; 32], knock: &[u8], reason: u8) -> Vec<u8> {
    let mut p = vec![REFUSAL, version];
    p.extend(&knock[2..6]);
    p.push(reason);
    let mut all = p.clone();
    all.extend(&knock[knock.len() - 16..]);
    p.extend(check(host, &all));
    p
}
pub const OLD_INVITE: u8 = 1;
pub const OTHER_LAUNCHER: u8 = 2;

/// Is this a knock from somebody who knows the host's key? Costs a microsecond.
pub fn is_knock(host: &[u8; 32], packet: &[u8]) -> bool {
    packet.len() == KNOCK_LEN && packet[0] == KNOCK && equal(&check(host, &packet[..KNOCK_LEN - 16]), &packet[KNOCK_LEN - 16..])
}
/// Does whoever sent this knock know this secret? As cheap. Only for `is_knock`.
pub fn knows(secret: &Secret, packet: &[u8]) -> bool { equal(&proof(secret, &packet[..SEALED]), &packet[SEALED..SEALED + 16]) }
/// The host's side: who knocks, and what the guest says.
pub struct Visitor { noise: HandshakeState, there: u32, pub key: [u8; 32], pub hello: Vec<u8> }
impl Visitor {
    pub fn new(me: &Key, secret: &Secret, packet: &[u8]) -> Option<Self> {
        let long = long(secret);
        let mut noise = Builder::new(params()).prologue(PROLOGUE).and_then(|b| b.local_private_key(&me.private)).and_then(|b| b.psk(1, &long))
            .and_then(Builder::build_responder).unwrap();
        let mut hello = vec![0; packet.len()];
        let n = noise.read_message(&packet[6..SEALED], &mut hello).ok()?;
        hello.truncate(n);
        let key = noise.get_remote_static()?.try_into().ok()?;
        Some(Self { noise, there: u32::from_le_bytes(packet[2..6].try_into().unwrap()), key, hello })
    }
    /// The answer. It is never longer than the knock, so that nobody can use the
    /// host to send much to somebody else.
    pub fn welcome(mut self, say: &[u8], from: SocketAddr) -> Option<(Session, Vec<u8>)> {
        let here = number();
        let mut packet = vec![0; 6 + 48 + 4 + say.len()];
        packet[..2].copy_from_slice(&[WELCOME, VERSION]);
        packet[2..6].copy_from_slice(&self.there.to_le_bytes());
        let n = self.noise.write_message(&[&here.to_le_bytes(), say].concat(), &mut packet[6..]).ok()?;
        packet.truncate(6 + n);
        debug_assert!(packet.len() <= KNOCK_LEN);
        Some((Session::new(self.noise.into_stateless_transport_mode().ok()?, here, self.there, from, false), packet))
    }
}

/// Which numbers have arrived: the last 2048 below the highest.
struct Window { next: u64, bits: [u64; 32], got: u64 }
const SPAN: u64 = 2048;
/// A way that has been silent for this long is given up.
pub const DEAD: u64 = 2000;
impl Window {
    fn is_new(&self, n: u64) -> bool { n >= self.next || self.next - n <= SPAN && self.bits[(n / 64 % 32) as usize] >> (n % 64) & 1 == 0 }
    fn mark(&mut self, n: u64) {
        if n >= self.next {
            if n - self.next >= SPAN { self.bits = [0; 32]; } else { for k in self.next..n { self.bits[(k / 64 % 32) as usize] &= !(1 << (k % 64)); } }
            self.next = n + 1;
        }
        self.bits[(n / 64 % 32) as usize] |= 1 << (n % 64);
        self.got += 1;
    }
}

/// An open connection.
pub struct Session {
    noise: StatelessTransportState,
    pub here: u32,
    there: u32,
    sent: AtomicU64,
    window: Mutex<Window>,
    to: Mutex<SocketAddr>,
    /// When something came from there; 0 = never.
    there_heard: AtomicU64,
    /// The guest chooses the way; the host answers where his newest packet came from.
    chooses: bool,
    /// Until then a guest does not follow the host to another way.
    holds: AtomicU64,
    born: u64,
    /// When the last genuine packet came.
    pub heard: AtomicU64,
}
impl Session {
    fn new(noise: StatelessTransportState, here: u32, there: u32, to: SocketAddr, chooses: bool) -> Self {
        Self { chooses, holds: AtomicU64::new(0), born: crate::now(), there_heard: AtomicU64::new(0), noise, here, there, sent: AtomicU64::new(0), window: Mutex::new(Window { next: 0, bits: [0; 32], got: 0 }), to: Mutex::new(to), heard: AtomicU64::new(crate::now()) }
    }
    pub fn to(&self) -> SocketAddr { *self.to.lock().unwrap() }
    /// From now on this way.
    pub fn choose(&self, way: SocketAddr) { *self.to.lock().unwrap() = way; self.there_heard.store(crate::now(), Relaxed); }
    /// Stays with it until then, unless nothing comes by it.
    pub fn hold(&self, until: u64) { self.holds.store(until, Relaxed); }
    /// Milliseconds without a packet from where the own ones go.
    pub fn quiet(&self) -> u64 { crate::now().saturating_sub(self.there_heard.load(Relaxed).max(self.born)) }
    /// Packets that came, and how many the other side had sent by then.
    pub fn counts(&self) -> (u64, u64) { let w = self.window.lock().unwrap(); (w.got, w.next) }

    /// Seals `plain` (first byte: kind) into `out`; returns the length.
    pub fn seal(&self, plain: &[u8], out: &mut [u8]) -> usize {
        let n = self.sent.fetch_add(1, Relaxed);
        out[0] = DATA;
        out[1..5].copy_from_slice(&self.there.to_le_bytes());
        out[5..13].copy_from_slice(&n.to_le_bytes());
        let (head, body) = out.split_at_mut(13);
        13 + self.noise.write_message_with_additional_data(n, head, plain, body).expect("the buffer is large enough")
    }
    /// How many packets the other side had sent before this one. Only for one that `open` has taken.
    pub fn count(packet: &[u8]) -> u64 { u64::from_le_bytes(packet[5..13].try_into().unwrap()) }
    pub fn number(packet: &[u8]) -> Option<u32> { (packet.len() > EXTRA).then(|| u32::from_le_bytes(packet[1..5].try_into().unwrap())) }
    /// The content, if the packet is genuine and new. The other side is where its
    /// newest packet came from, so a changed address is followed at once. A guest who
    /// has just chosen a better way does not go back for packets that were on their
    /// way before; and a mere test of a way changes nothing.
    pub fn open(&self, packet: &[u8], from: SocketAddr, out: &mut [u8]) -> Option<usize> {
        let n = Self::count(packet);
        // Nobody sends that many; the arithmetic of the window may rely on it.
        if n > 1 << 60 || !self.window.lock().unwrap().is_new(n) { return None; }
        let len = self.noise.read_message_with_additional_data(n, &packet[..13], &packet[13..], out).ok()?;
        let mut w = self.window.lock().unwrap();
        // Two threads may have opened the same packet.
        if !w.is_new(n) { return None; }
        let newest = n >= w.next;
        w.mark(n);
        drop(w);
        self.heard.store(crate::now(), Relaxed);
        let mut to = self.to.lock().unwrap();
        if *to == from { self.there_heard.store(crate::now(), Relaxed); }
        else if newest && len > 0 && ![TRY, TRIED].contains(&out[0]) && !(self.chooses && crate::now() < self.there_heard.load(Relaxed) + if crate::now() < self.holds.load(Relaxed) { DEAD } else { 500 }) { *to = from; self.there_heard.store(crate::now(), Relaxed); }
        drop(to);
        (len > 0).then_some(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(n: u16) -> SocketAddr { ([127, 81, 0, 1], n).into() }
    fn pair() -> (Session, Session) {
        let (h, g, s) = (Key::new(), Key::new(), random());
        let mut k = Knock::new(&g, &h.public, &s, b"hello");
        assert!(is_knock(&h.public, &k.packet) && knows(&s, &k.packet));
        // A damaged answer, or one that somebody else has made up, does no harm: the
        // right one is still understood afterwards.
        let v = Visitor::new(&h, &s, &k.packet).unwrap();
        let (_, answer) = v.welcome(b"come in", at(1)).unwrap();
        for i in 0..answer.len() { let mut bad = answer.clone(); bad[i] ^= 1; assert!(k.welcome(&bad, at(2)).is_none(), "byte {i}"); }
        for n in 0..answer.len() { assert!(k.welcome(&answer[..n], at(2)).is_none()); }
        let v = Visitor::new(&h, &s, &k.packet).unwrap();
        assert_eq!((v.key, &v.hello[..6]), (g.public, &b"hello\0"[..]));
        let (host, answer) = v.welcome(b"come in", at(1)).unwrap();
        assert!(answer.len() <= k.packet.len());
        let (guest, said) = k.welcome(&answer, at(2)).unwrap();
        assert_eq!(said, b"come in");
        assert!(k.welcome(&answer, at(2)).is_none(), "only once");
        (host, guest)
    }

    #[test]
    fn both_ways() {
        let (h, g) = pair();
        let (mut p, mut out) = ([0; 200], [0; 200]);
        for (a, b) in [(&h, &g), (&g, &h)] {
            let n = a.seal(b"\x02abc", &mut p);
            assert_eq!(n, 4 + EXTRA);
            assert_eq!(b.open(&p[..n], at(9), &mut out).map(|n| out[..n].to_vec()), Some(b"\x02abc".to_vec()));
            assert_eq!(b.to(), at(9), "follows the newest packet");
            assert_eq!(b.open(&p[..n], at(8), &mut out), None, "a repeated packet");
            assert_eq!(b.to(), at(9));
            assert_eq!(a.open(&p[..n], at(8), &mut out), None, "thrown back at its sender");
            for i in 0..n { let mut q = p; q[i] ^= 1; assert_eq!(b.open(&q[..n], at(8), &mut out), None, "byte {i}"); }
        }
    }

    #[test]
    fn only_with_the_invite() {
        let (h, g, s) = (Key::new(), Key::new(), random());
        let k = Knock::new(&g, &h.public, &s, b"");
        assert!(Visitor::new(&h, &random(), &k.packet).is_none() && !knows(&random(), &k.packet), "wrong secret");
        assert!(!is_knock(&Key::new().public, &k.packet), "wrong key");
        for i in 0..k.packet.len() {
            let mut p = k.packet.clone();
            p[i] ^= 0x40;
            assert!(!is_knock(&h.public, &p), "byte {i}");
            if (6..SEALED).contains(&i) { assert!(Visitor::new(&h, &s, &p).is_none(), "byte {i}"); }
            if i < SEALED + 16 { assert!(!knows(&s, &p), "byte {i}"); }
        }
        // Somebody else who knows the invite cannot answer for the host.
        let other = Key::new();
        assert!(Visitor::new(&other, &s, &k.packet).is_none());
        let r = refusal(&h.public, &k.packet, OLD_INVITE);
        assert_eq!(k.refusal(&r, &h.public), Some(OLD_INVITE));
        assert_eq!(Knock::new(&g, &h.public, &s, b"").refusal(&r, &h.public), None, "meant for another knock");
        // A host with a later version says so, and an older launcher understands it.
        let later = refusal_of(VERSION + 1, &h.public, &k.packet, OTHER_LAUNCHER);
        assert_eq!(k.refusal(&later, &h.public), Some(OTHER_LAUNCHER));
        for i in 0..later.len() { let mut bad = later.clone(); bad[i] ^= 1; assert_eq!(k.refusal(&bad, &h.public), None, "byte {i}"); }
    }

    /// Keys that no honest launcher has, from somebody who knows the invite.
    #[test]
    fn odd_keys() {
        let (h, s) = (Key::new(), random());
        for bad in [[0u8; 32], { let mut one = [0; 32]; one[0] = 1; one }, [0xff; 32], random()] {
            let mut p = Knock::new(&Key::new(), &h.public, &s, b"").packet;
            p[6..38].copy_from_slice(&bad);
            let c = check(&h.public, &p[..KNOCK_LEN - 16]);
            p[KNOCK_LEN - 16..].copy_from_slice(&c);
            assert!(is_knock(&h.public, &p));
            if let Some(v) = Visitor::new(&h, &s, &p) { let _ = v.welcome(b"x", at(1)); }
        }
        for _ in 0..300 {
            let mut p: Vec<u8> = (0..KNOCK_LEN).map(|_| random::<1>()[0]).collect();
            (p[0], p[1]) = (KNOCK, VERSION);
            assert!(!is_knock(&h.public, &p) && Visitor::new(&h, &s, &p).is_none());
        }
    }

    #[test]
    fn order_and_gaps() {
        let mut w = Window { next: 0, bits: [0; 32], got: 0 };
        for n in [0, 1, 5, 3, 2047, 2048, 2, 4000, 1999, 3999, 100_000] {
            let old = w.next > n && w.next - n > SPAN;
            assert_eq!(w.is_new(n), !old, "{n}");
            if !old { w.mark(n); assert!(!w.is_new(n), "{n}"); }
        }
        // Against a plain list, with random jumps.
        let mut w = Window { next: 0, bits: [0; 32], got: 0 };
        let mut seen = std::collections::HashSet::new();
        let mut top = 0u64;
        for _ in 0..200_000 {
            let r = u32::from_le_bytes(random());
            let n = (top + u64::from(r % 50)).saturating_sub(u64::from(r >> 8) % if r % 97 == 0 { 5000 } else { 60 });
            let want = !seen.contains(&n) && (n >= top || top - n <= SPAN);
            assert_eq!(w.is_new(n), want, "{n} of {top}");
            if want { w.mark(n); seen.insert(n); top = top.max(n + 1); }
        }
    }

    #[test]
    fn keys_as_text() {
        let k = Key::new();
        assert_eq!(Key::from_text(&k.to_text()), Some(k.clone()));
        assert_ne!(Key::from_text(&k.to_text()).unwrap().run, k.run);
        assert_eq!(format!("{k:?}"), "Key(hidden)");
        for bad in ["", "zz", &"0".repeat(63), &"g".repeat(64), &"\u{e4}".repeat(32)] { assert_eq!(Key::from_text(bad), None); }
    }
}
