//! What launchers and the server say to each other inside the sealed messages.
//!
//! Every message is complete in itself and may get lost, come twice or late. A
//! launcher repeats every few seconds what it is and wants; the server's answer
//! says how things are.
use crate::seal::hmac;
use std::net::{IpAddr, SocketAddr};

/// Stands for an invite's secret, which the server does not get to know.
pub type Tag = [u8; 16];
pub fn tag(secret: &[u8; 16]) -> Tag { hmac(secret, b"meeting")[..16].try_into().unwrap() }

/// More invites than this are not kept: the newest ones, and those of guests who are in.
pub const MOST_TAGS: usize = 34;

/// A game in the public list. The words are the launchers'; at most 32 bytes each.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Listed {
    pub name: String,
    pub map: String,
    pub mode: String,
    pub version: String,
    pub players: u8,
    pub places: u8,
    /// Public key of the host and the secret for the public list: whoever has both can
    /// join. No address.
    pub host: [u8; 32],
    pub secret: [u8; 16],
}

/// From a launcher.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Say {
    /// I have a game. Who knows one of the tags may ask for it.
    Host { tags: Vec<Tag>, public: Option<Listed> },
    /// I look for this game.
    Guest { host: [u8; 32], tag: Tag },
    /// The public list, from this place on.
    List { from: u16 },
    /// Tell this guest and me where the other one is.
    Punch { channel: u32 },
    /// I have nothing more to do with this guest.
    Drop { channel: u32 },
    Bye,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum How {
    Fine = 0,
    /// There is no such game (yet), or the invite was changed.
    NotHere = 1,
    /// Too many at once: in this game, from this address, or altogether.
    Full = 2,
    /// The game can be reached, but there is no more room for it in the public list.
    Unlisted = 3,
}
impl How {
    /// The server knows it and leads others here.
    pub fn good(self) -> bool { matches!(self, Self::Fine | Self::Unlisted) }
}
/// From the server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Hear {
    /// Answer to Host and Guest.
    Now(How),
    /// Another player's address on the internet. For a guest the channel is 0.
    Peer { channel: u32, at: SocketAddr },
    /// A part of the list, and how many games there are.
    Games { from: u16, all: u16, games: Vec<Listed> },
    /// Answer to List: too many read it just now. The server is well; ask again in a while.
    Later,
}

struct Out(Vec<u8>);
impl Out {
    fn text(&mut self, t: &str) { let mut n = t.len().min(32); while !t.is_char_boundary(n) { n -= 1; } self.0.push(n as u8); self.0.extend(&t.as_bytes()[..n]); }
    fn game(&mut self, l: &Listed) { for t in [&l.name, &l.map, &l.mode, &l.version] { self.text(t); } self.0.extend([l.players, l.places]); self.0.extend(l.host); self.0.extend(l.secret); }
}
struct In<'a>(&'a [u8]);
impl In<'_> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> { let (a, b) = self.0.split_first_chunk::<N>()?; self.0 = b; Some(*a) }
    fn u8(&mut self) -> Option<u8> { self.bytes::<1>().map(|b| b[0]) }
    fn text(&mut self) -> Option<String> {
        let (a, b) = { let n = usize::from(self.u8()?); self.0.split_at_checked(n).filter(|_| n <= 32)? };
        self.0 = b;
        std::str::from_utf8(a).ok().map(Into::into)
    }
    fn game(&mut self) -> Option<Listed> { Some(Listed { name: self.text()?, map: self.text()?, mode: self.text()?, version: self.text()?, players: self.u8()?, places: self.u8()?, host: self.bytes()?, secret: self.bytes()? }) }
}

impl Say {
    /// `n` comes back in the answer.
    pub fn write(&self, n: u32) -> Vec<u8> {
        let mut o = Out(vec![0]);
        o.0.extend(n.to_le_bytes());
        o.0[0] = match self {
            Self::Host { tags, public } => {
                o.0.push(tags.len().min(MOST_TAGS) as u8);
                for t in tags.iter().take(MOST_TAGS) { o.0.extend(t); }
                o.0.push(public.is_some().into());
                if let Some(l) = public { o.game(l); }
                1
            }
            Self::Guest { host, tag } => { o.0.extend(host); o.0.extend(tag); 2 }
            // As long as a small answer: asking costs something too.
            Self::List { from } => { o.0.extend(from.to_le_bytes()); o.0.resize(200, 0); 3 }
            Self::Punch { channel } => { o.0.extend(channel.to_le_bytes()); 4 }
            Self::Drop { channel } => { o.0.extend(channel.to_le_bytes()); 5 }
            Self::Bye => 6,
        };
        o.0
    }
    pub fn read(b: &[u8]) -> Option<(u32, Self)> {
        let mut r = In(b);
        let (kind, n) = (r.u8()?, u32::from_le_bytes(r.bytes()?));
        Some((n, match kind {
            1 => {
                let count = usize::from(r.u8()?);
                if count > MOST_TAGS { return None; }
                let tags = (0..count).map(|_| r.bytes()).collect::<Option<_>>()?;
                Self::Host { tags, public: if r.u8()? != 0 { Some(r.game()?) } else { None } }
            }
            2 => Self::Guest { host: r.bytes()?, tag: r.bytes()? },
            3 => Self::List { from: u16::from_le_bytes(r.bytes()?) },
            4 => Self::Punch { channel: u32::from_le_bytes(r.bytes()?) },
            5 => Self::Drop { channel: u32::from_le_bytes(r.bytes()?) },
            6 => Self::Bye,
            _ => return None,
        }))
    }
}
/// As many games as fit into one packet.
pub const PAGE: usize = 6;
impl Hear {
    pub fn write(&self, n: u32) -> Vec<u8> {
        let mut o = Out(vec![0]);
        o.0.extend(n.to_le_bytes());
        o.0[0] = match self {
            Self::Now(how) => { o.0.push(*how as u8); 1 }
            Self::Peer { channel, at } => {
                o.0.extend(channel.to_le_bytes());
                match at.ip() { IpAddr::V4(i) => { o.0.push(4); o.0.extend(i.octets()); } IpAddr::V6(i) => { o.0.push(6); o.0.extend(i.octets()); } }
                o.0.extend(at.port().to_le_bytes());
                2
            }
            Self::Games { from, all, games } => { o.0.extend(from.to_le_bytes()); o.0.extend(all.to_le_bytes()); o.0.push(games.len() as u8); for g in games { o.game(g); } 3 }
            Self::Later => 4,
        };
        o.0
    }
    pub fn read(b: &[u8]) -> Option<(u32, Self)> {
        let mut r = In(b);
        let (kind, n) = (r.u8()?, u32::from_le_bytes(r.bytes()?));
        Some((n, match kind {
            1 => Self::Now(match r.u8()? { 0 => How::Fine, 1 => How::NotHere, 3 => How::Unlisted, _ => How::Full }),
            2 => {
                let channel = u32::from_le_bytes(r.bytes()?);
                let ip: IpAddr = match r.u8()? { 4 => r.bytes::<4>()?.into(), 6 => r.bytes::<16>()?.into(), _ => return None };
                Self::Peer { channel, at: (ip, u16::from_le_bytes(r.bytes()?)).into() }
            }
            3 => {
                let (from, all, count) = (u16::from_le_bytes(r.bytes()?), u16::from_le_bytes(r.bytes()?), r.u8()?);
                Self::Games { from, all, games: (0..count).map(|_| r.game()).collect::<Option<_>>()? }
            }
            4 => Self::Later,
            _ => return None,
        }))
    }
}

#[test]
fn there_and_back() {
    let l = Listed { name: "\u{e4}".repeat(16), map: "x".repeat(32), mode: "y".repeat(32), version: "z".repeat(32), players: 3, places: 16, host: [7; 32], secret: [8; 16] };
    let says = [Say::Host { tags: vec![[3; 16]; MOST_TAGS], public: Some(l.clone()) }, Say::Host { tags: vec![], public: None }, Say::Guest { host: [1; 32], tag: [2; 16] }, Say::List { from: 700 }, Say::Punch { channel: 9 }, Say::Drop { channel: 1 }, Say::Bye];
    for s in says { let b = s.write(5); assert!(b.len() <= crate::seal::MOST_TALK); assert_eq!(Say::read(&b), Some((5, s))); for n in 0..b.len() { let _ = Say::read(&b[..n]); } }
    let hears = [Hear::Now(How::Full), Hear::Now(How::Unlisted), Hear::Later, Hear::Peer { channel: 4, at: "[2001:db8::1]:9".parse().unwrap() }, Hear::Peer { channel: 0, at: "1.2.3.4:5".parse().unwrap() }, Hear::Games { from: 5, all: 9, games: vec![l.clone(); PAGE] }];
    for h in hears { let b = h.write(6); assert!(b.len() <= crate::seal::MOST_TALK, "{}", b.len()); assert_eq!(Hear::read(&b), Some((6, h))); for n in 0..b.len() { let _ = Hear::read(&b[..n]); } }
    for _ in 0..50_000 { let b: [u8; 60] = crate::seal::random(); let _ = (Say::read(&b), Hear::read(&b)); }
    // Too long a name is cut between two letters.
    let mut o = Out(vec![]); o.text(&"\u{9f8d}".repeat(20)); assert_eq!(In(&o.0).text().unwrap().len(), 30);
}
