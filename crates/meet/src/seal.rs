//! How a launcher and the server begin to talk, and their sealed messages.
//!
//! 1. The launcher says hello; the server answers with a cookie that it can check
//!    without having kept anything. Only who really gets packets at his address can
//!    go on, so nobody can speak in the name of another address.
//! 2. The launcher opens with the Noise protocol, pattern IK: that proves that it
//!    owns its key, which for a host is the one in the invites. Cookie and number
//!    are part of it, so a recorded opening is worth nothing elsewhere.
//!
//! The launcher takes the server's key from the first answer. Who sits on the line
//! and pretends to be the server learns what the server learns; the game's packets
//! have a seal of their own that does not depend on this one.
//!
//! Packets (first byte; the tunnel's own are 1 to 7):
//! 32 hello   [32, version, number(8), zeros up to 128]
//! 33 cookie  [33, version, number(8), cookie(16), server's key(32)]
//! 34 open    [34, version, number(8), cookie(16), noise 1 (32 + 48 + 16)]
//! 35 opened  [35, version, number(8), noise 2 (32 + ticket(8) + 16)]
//! 36 talk    [36, ticket(8), count(8), sealed(n + 16)]
//! 37 relay   to the server [37, ticket(8), channel(4), packet], from it [37, channel(4), packet]
//! 39 other   [39, version, number(8)]: the answer to a hello of another version
//! 38 unknown [38, ticket(8)]: the server does not know it (any more), or not from this address
use snow::params::{DHChoice, HashChoice, NoiseParams};
use snow::resolvers::{CryptoResolver, DefaultResolver};
use snow::{Builder, HandshakeState, StatelessTransportState};
use std::net::{IpAddr, SocketAddr};

pub const VERSION: u8 = 1;
pub const HELLO: u8 = 32;
pub const COOKIE: u8 = 33;
pub const OPEN: u8 = 34;
pub const OPENED: u8 = 35;
pub const TALK: u8 = 36;
pub const RELAY: u8 = 37;
pub const UNKNOWN: u8 = 38;
pub const OTHER: u8 = 39;

pub const HELLO_LEN: usize = 128;
const COOKIE_LEN: usize = 10 + 16 + 32;
pub const OPEN_LEN: usize = 10 + 16 + 32 + 48 + 16;
const OPENED_LEN: usize = 10 + 32 + 8 + 16;
/// Head of a packet that is passed along: on the way to the server, and from it.
pub const TO: usize = 13;
pub const FROM: usize = 5;
/// The largest message.
pub const MOST_TALK: usize = 1150;

pub type Number = [u8; 8];
pub type Ticket = u64;

pub fn hmac(key: &[u8], data: &[u8]) -> [u8; 32] {
    let mut out = [0; 64];
    DefaultResolver.resolve_hash(&HashChoice::Blake2s).unwrap().hmac(key, data, &mut out);
    out[..32].try_into().unwrap()
}
pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0; N];
    // Without random numbers nothing here would be safe.
    DefaultResolver.resolve_rng().unwrap().try_fill_bytes(&mut b).expect("the system gives no random numbers");
    b
}
pub fn public_key(private: &[u8; 32]) -> [u8; 32] {
    let mut dh = DefaultResolver.resolve_dh(&DHChoice::Curve25519).unwrap();
    dh.set(private);
    dh.pubkey()[..32].try_into().unwrap()
}
/// Without telling by the time taken how much of it was right.
fn equal(a: &[u8], b: &[u8]) -> bool { a.len() == b.len() && a.iter().zip(b).fold(0, |d, (a, b)| d | (a ^ b)) == 0 }

fn params() -> NoiseParams { "Noise_IK_25519_ChaChaPoly_BLAKE2s".parse().unwrap() }
/// Number and cookie belong to it.
fn prologue(open: &[u8]) -> Vec<u8> { [b"Conquest meeting 1", &open[2..26]].concat() }

/// The server's own secrets: new at every start, on no disk.
pub struct Own { private: [u8; 32], public: [u8; 32], cookies: [u8; 32] }
impl Default for Own { fn default() -> Self { let private = random(); Self { private, public: public_key(&private), cookies: random() } } }
impl Own {
    /// Good for this address and number, for half a minute to a minute.
    fn cookie(&self, slot: u64, from: SocketAddr, number: &[u8]) -> [u8; 16] {
        let mut d = slot.to_le_bytes().to_vec();
        match from.ip() { IpAddr::V4(i) => d.extend(i.octets()), IpAddr::V6(i) => d.extend(i.octets()) }
        d.extend(from.port().to_le_bytes());
        d.extend(number);
        hmac(&self.cookies, &d)[..16].try_into().unwrap()
    }
    /// The answer to a hello. Shorter than the question: the address is not proven yet.
    pub fn answer(&self, now: u64, from: SocketAddr, p: &[u8]) -> Option<Vec<u8>> {
        // This much of a hello stays the same in every version, and so does the answer:
        // else a launcher of another time could only say that the server is silent.
        if p.len() < HELLO_LEN { return None; }
        if p[1] != VERSION { return Some([&[OTHER, VERSION], &p[2..10]].concat()); }
        if p.len() != HELLO_LEN { return None; }
        Some([&[COOKIE, VERSION], &p[2..10], &self.cookie(now / 30_000, from, &p[2..10]), &self.public].concat())
    }
    /// Costs little; `open` costs a lot.
    pub fn cookie_fits(&self, now: u64, from: SocketAddr, p: &[u8]) -> bool {
        let slot = now / 30_000;
        p.len() == OPEN_LEN && p[1] == VERSION && [slot, slot.saturating_sub(1)].iter().any(|&s| equal(&self.cookie(s, from, &p[2..10]), &p[10..26]))
    }
    /// Who opens, the answer, and the seal for what follows.
    pub fn open(&self, p: &[u8], ticket: Ticket) -> Option<([u8; 32], Vec<u8>, Seal)> {
        let mut noise = Builder::new(params()).prologue(&prologue(p)).and_then(|b| b.local_private_key(&self.private)).and_then(Builder::build_responder).ok()?;
        noise.read_message(&p[26..], &mut [0; 64]).ok()?;
        let who = noise.get_remote_static()?.try_into().ok()?;
        let mut a = vec![0; OPENED_LEN];
        a[..2].copy_from_slice(&[OPENED, VERSION]);
        a[2..10].copy_from_slice(&p[2..10]);
        noise.write_message(&ticket.to_le_bytes(), &mut a[10..]).ok()?;
        Some((who, a, Seal::new(noise, ticket)?))
    }
}

/// The launcher's side of the beginning.
pub struct Opening { noise: HandshakeState, pub packet: Vec<u8> }
pub fn hello(number: &Number) -> Vec<u8> {
    let mut p = [&[HELLO, VERSION], &number[..]].concat();
    p.resize(HELLO_LEN, 0);
    p
}
impl Opening {
    pub fn new(private: &[u8; 32], number: &Number, cookie: &[u8]) -> Option<Self> {
        if cookie.len() != COOKIE_LEN || cookie[..2] != [COOKIE, VERSION] || cookie[2..10] != *number { return None; }
        let mut packet = vec![0; OPEN_LEN];
        packet[..2].copy_from_slice(&[OPEN, VERSION]);
        packet[2..26].copy_from_slice(&cookie[2..26]);
        let mut noise = Builder::new(params()).prologue(&prologue(&packet)).and_then(|b| b.local_private_key(private)).and_then(|b| b.remote_public_key(&cookie[26..])).and_then(Builder::build_initiator).ok()?;
        noise.write_message(&[], &mut packet[26..]).ok()?;
        Some(Self { noise, packet })
    }
    pub fn opened(mut self, p: &[u8]) -> Result<Seal, Self> {
        let mut said = [0; 64];
        if p.len() != OPENED_LEN || p[..2] != [OPENED, VERSION] || p[2..10] != self.packet[2..10] || self.noise.read_message(&p[10..], &mut said) != Ok(8) { return Err(self); }
        let ticket = u64::from_le_bytes(said[..8].try_into().unwrap());
        Ok(Seal::new(self.noise, ticket).expect("the last message was read"))
    }
}

/// The open talk between a launcher and the server.
pub struct Seal { noise: StatelessTransportState, pub ticket: Ticket, sent: u64, next: u64, seen: u64 }
impl Seal {
    fn new(noise: HandshakeState, ticket: Ticket) -> Option<Self> { Some(Self { noise: noise.into_stateless_transport_mode().ok()?, ticket, sent: 0, next: 0, seen: 0 }) }
    pub fn seal(&mut self, plain: &[u8]) -> Vec<u8> {
        let mut p = vec![0; 17 + plain.len() + 16];
        p[0] = TALK;
        p[1..9].copy_from_slice(&self.ticket.to_le_bytes());
        p[9..17].copy_from_slice(&self.sent.to_le_bytes());
        let (head, body) = p.split_at_mut(17);
        self.noise.write_message_with_additional_data(self.sent, head, plain, body).expect("the room is large enough");
        self.sent += 1;
        p
    }
    /// The content, if the message is genuine and new: the last 64 numbers are remembered.
    pub fn open(&mut self, p: &[u8]) -> Option<Vec<u8>> {
        if p.len() < 17 + 16 + 1 || p.len() > 17 + 16 + MOST_TALK { return None; }
        let n = u64::from_le_bytes(p[9..17].try_into().unwrap());
        if n > 1 << 60 || n + 64 < self.next || n < self.next && self.seen >> (self.next - 1 - n) & 1 == 1 { return None; }
        let mut out = vec![0; p.len()];
        let len = self.noise.read_message_with_additional_data(n, &p[..17], &p[17..], &mut out).ok()?;
        out.truncate(len);
        if n >= self.next { self.seen = self.seen.checked_shl((n + 1 - self.next).min(64) as u32).unwrap_or(0) | 1; self.next = n + 1; } else { self.seen |= 1 << (self.next - 1 - n); }
        Some(out)
    }
}
pub fn ticket(p: &[u8]) -> Option<Ticket> { p.get(1..9).map(|b| u64::from_le_bytes(b.try_into().unwrap())) }

#[test]
fn beginning_and_talk() {
    let (own, me) = (Own::default(), random());
    let at: SocketAddr = "127.100.0.9:5".parse().unwrap();
    let number = random();
    let cookie = own.answer(100_000, at, &hello(&number)).unwrap();
    assert!(cookie.len() < HELLO_LEN && OPENED_LEN < OPEN_LEN);
    assert!(Opening::new(&me, &random(), &cookie).is_none(), "an answer to somebody else's hello");
    let o = Opening::new(&me, &number, &cookie).unwrap();
    assert!(own.cookie_fits(100_000, at, &o.packet) && own.cookie_fits(130_000, at, &o.packet));
    assert!(!own.cookie_fits(100_000, "127.100.0.9:6".parse().unwrap(), &o.packet), "another address");
    assert!(!own.cookie_fits(200_000, at, &o.packet), "too old");
    assert!(!Own::default().cookie_fits(100_000, at, &o.packet), "another server");
    for i in 2..OPEN_LEN { let mut p = o.packet.clone(); p[i] ^= 1; assert!(!own.cookie_fits(100_000, at, &p) || own.open(&p, 1).is_none(), "byte {i}"); }
    let (who, answer, mut server) = own.open(&o.packet, 77).unwrap();
    assert_eq!(who, public_key(&me));
    let mut bad = answer.clone();
    bad[50] ^= 1;
    let mut client = o.opened(&bad).err().unwrap().opened(&answer).ok().unwrap();
    assert_eq!(client.ticket, 77);
    let all: Vec<_> = (0..200u8).map(|n| client.seal(&[n; 9])).collect();
    assert_eq!(server.open(&all[3]), Some(vec![3; 9]));
    for (n, new) in [(2, true), (3, false), (1, true), (5, true), (4, true), (5, false), (67, true), (3, false), (4, false), (6, true), (70, true), (69, true), (70, false), (199, true), (134, false), (136, true), (136, false), (198, true)] { assert_eq!(server.open(&all[n]).is_some(), new, "{n}"); }
    let p = server.seal(b"hi");
    assert_eq!(client.open(&p), Some(b"hi".to_vec()));
    for i in 0..p.len() { let mut q = p.clone(); q[i] ^= 1; assert_eq!(client.open(&q), None); }
}
