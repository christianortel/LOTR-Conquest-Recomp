//! What two launchers say to each other inside the sealed packets.
//!
//! The game's own packets go through as they are, once each: the game numbers
//! them and sends again what was lost. What the launchers say is either repeated
//! until it is answered or sent every few seconds anyway.
use crate::{Build, Game};
use std::net::{IpAddr, SocketAddr};

pub const PING: u8 = 0;
pub const PONG: u8 = 1;
/// A packet of the game, port 2350.
pub const PLAY: u8 = 2;
/// A packet of the game's server list, port 2360.
pub const SEARCH: u8 = 3;
/// Goodbye, with a reason.
pub const BYE: u8 = 4;
/// Guest: the player wants in.
pub const ENTER: u8 = 5;
/// Guest: what the player does.
pub const STATUS: u8 = 6;
/// Host: the game, and whether this guest is in it.
pub const ABOUT: u8 = 7;
/// Host: who is here.
pub const ROSTER: u8 = 8;
/// Both: does this way work? Tells nothing about where the sender wants to be reached.
pub const TRY: u8 = 9;
/// Both: the answer, on the same way.
pub const TRIED: u8 = 10;

/// Host, to those who only look: the game's own words for its server list.
pub const LISTED: u8 = 20;
/// Guest: the player has left the game, but goes on looking.
pub const LEAVE: u8 = 21;
/// Host, to somebody from the home network who wants in: the host's player has to say yes first.
pub const ASKED: u8 = 22;

pub const CLOSED: u8 = 1;
pub const REMOVED: u8 = 2;
pub const LEFT: u8 = 3;
/// The invite was changed while this guest was only looking.
pub const CHANGED: u8 = 4;
/// This guest was only looking, and others need the room.
pub const FULL: u8 = 5;
/// The host's player has said no.
pub const DECLINED: u8 = 6;
/// Enough others from the same home have come in by the public list.
pub const CROWD: u8 = 7;

/// Room for a name in the packets.
const NAME: usize = 32;
pub const STATUS_LEN: usize = 24;

/// Text from other PCs is shown on this one: no control characters, no endless text.
pub fn clean(text: &str, most: usize) -> String {
    let mut out = String::new();
    // Also none of the marks that turn the direction of writing around.
    for c in text.chars().filter(|&c| !c.is_control() && !matches!(c, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')) {
        if out.len() + c.len_utf8() > most { break; }
        out.push(c);
    }
    out.trim().to_string()
}
/// The name to show for somebody whose own shows nothing.
pub fn called(name: String) -> String { if name.is_empty() { "Player".into() } else { name } }

#[derive(Default)]
pub struct Write(pub Vec<u8>);
impl Write {
    pub fn kind(k: u8) -> Self { Self(vec![k]) }
    pub fn text(mut self, t: &str, most: usize) -> Self { let t = clean(t, most); self.0.push(t.len() as u8); self.0.extend(t.as_bytes()); self }
    pub fn name(self, t: &str) -> Self { self.text(t, NAME) }
    pub fn u8(mut self, v: u8) -> Self { self.0.push(v); self }
    pub fn u16(mut self, v: u16) -> Self { self.0.extend(v.to_le_bytes()); self }
    pub fn u32(mut self, v: u32) -> Self { self.0.extend(v.to_le_bytes()); self }
    pub fn u64(mut self, v: u64) -> Self { self.0.extend(v.to_le_bytes()); self }
    pub fn id(mut self, v: &[u8; 8]) -> Self { self.0.extend(v); self }
    /// Stands behind everything that launchers without it know; they do not look there.
    pub fn build(self, b: &Option<Build>) -> Self { match b { Some(b) => self.u8(1).id(&b.id).u32(b.made), None => self } }
    pub fn game(self, g: &Game) -> Self { self.name(&g.name).name(&g.map).name(&g.mode) }
    pub fn address(mut self, a: &SocketAddr) -> Self {
        match a.ip() { IpAddr::V4(i) => { self.0.push(4); self.0.extend(i.octets()); } IpAddr::V6(i) => { self.0.push(6); self.0.extend(i.octets()); } }
        self.u16(a.port())
    }
}

pub struct Read<'a>(pub &'a [u8]);
impl Read<'_> {
    fn bytes<const N: usize>(&mut self) -> Option<[u8; N]> { let (a, b) = self.0.split_first_chunk::<N>()?; self.0 = b; Some(*a) }
    pub fn u8(&mut self) -> Option<u8> { self.bytes::<1>().map(|b| b[0]) }
    pub fn u16(&mut self) -> Option<u16> { self.bytes().map(u16::from_le_bytes) }
    pub fn u32(&mut self) -> Option<u32> { self.bytes().map(u32::from_le_bytes) }
    pub fn u64(&mut self) -> Option<u64> { self.bytes().map(u64::from_le_bytes) }
    pub fn text(&mut self, most: usize) -> Option<String> {
        let (a, b) = { let n = usize::from(self.u8()?); self.0.split_at_checked(n)? };
        self.0 = b;
        Some(clean(&String::from_utf8_lossy(a), most))
    }
    pub fn name(&mut self) -> Option<String> { self.text(NAME) }
    pub fn id(&mut self) -> Option<[u8; 8]> { self.bytes() }
    /// None: the other launcher is from before there were builds. In a knock there are
    /// zeros in its place.
    pub fn build(&mut self) -> Option<Build> { if self.u8()? == 0 { return None; } Some(Build { id: self.id()?, made: self.u32()? }) }
    pub fn game(&mut self) -> Option<Game> { Some(Game { name: self.name()?, map: self.name()?, mode: self.name()?, files: [0; 8] }) }
    pub fn address(&mut self) -> Option<SocketAddr> {
        let ip: IpAddr = match self.u8()? { 4 => self.bytes::<4>()?.into(), 6 => self.bytes::<16>()?.into(), _ => return None };
        Some((ip, self.u16()?).into())
    }
}

/// A guest's first words, in the knock.
/// `run`: `Key::run`.
pub struct Hello { pub time: u64, pub run: u64, pub name: String, pub version: String, pub build: Option<Build> }
impl Hello {
    pub fn write(&self) -> Vec<u8> { Write::default().u64(self.time).u64(self.run).name(&self.name).name(&self.version).build(&self.build).0 }
    pub fn read(b: &[u8]) -> Option<Self> { let mut r = Read(b); Some(Self { time: r.u64()?, run: r.u64()?, name: r.name()?, version: r.name()?, build: r.build() }) }
}

/// The host's first words, in the welcome.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub enum Verdict { Come = 0, Removed = 1, Version = 2, Full = 3, Declined = 4, Crowd = 5 }
pub struct Welcome { pub verdict: Verdict, pub name: String, pub version: String, pub build: Option<Build> }
impl Welcome {
    pub fn write(&self) -> Vec<u8> { Write::kind(self.verdict as u8).name(&self.name).name(&self.version).build(&self.build).0 }
    pub fn read(b: &[u8]) -> Option<Self> {
        let mut r = Read(b);
        let verdict = match r.u8()? { 0 => Verdict::Come, 1 => Verdict::Removed, 2 => Verdict::Version, 3 => Verdict::Full, 4 => Verdict::Declined, 5 => Verdict::Crowd, _ => return None };
        Some(Self { verdict, name: r.name()?, version: r.name()?, build: r.build() })
    }
}

/// The host's description of the game. Repeated every few seconds.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct About { pub game: Game, pub players: u8, pub most: u8, pub entered: bool, pub addresses: Vec<SocketAddr> }
impl About {
    pub fn write(&self) -> Vec<u8> {
        let w = Write::kind(ABOUT).game(&self.game).u8(self.players).u8(self.most).u8(self.entered.into()).u8(self.addresses.len() as u8);
        // Behind the addresses, where launchers without it do not look.
        self.addresses.iter().fold(w, |w, a| w.address(a)).id(&self.game.files).0
    }
    pub fn read(b: &[u8]) -> Option<Self> {
        let mut r = Read(b);
        let (mut game, players, most, entered) = (r.game()?, r.u8()?, r.u8()?, r.u8()? != 0);
        let n = usize::from(r.u8()?).min(crate::invite::MOST_ADDRESSES);
        let addresses: Vec<_> = (0..n).map_while(|_| r.address()).collect();
        if addresses.len() == n { game.files = r.id().unwrap_or_default(); }
        Some(Self { game, players, most, entered, addresses })
    }
}

/// A line of the list of players. `delay` 0xFFFF: not known.
#[derive(Clone, PartialEq, Debug)]
pub struct Line { pub id: u32, pub name: String, pub status: String, pub delay: u16, pub loss: u8, pub silent: u8 }
pub fn write_roster(lines: &[Line], you: u32) -> Vec<u8> {
    let w = Write::kind(ROSTER).u32(you).u8(lines.len() as u8);
    lines.iter().fold(w, |w, l| w.u32(l.id).name(&l.name).text(&l.status, STATUS_LEN).u16(l.delay).u8(l.loss).u8(l.silent)).0
}
pub fn read_roster(b: &[u8]) -> Option<(u32, Vec<Line>)> {
    let mut r = Read(b);
    let (you, n) = (r.u32()?, r.u8()?);
    let mut one = || Some(Line { id: r.u32()?, name: r.name()?, status: r.text(STATUS_LEN)?, delay: r.u16()?, loss: r.u8()?, silent: r.u8()? });
    Some((you, (0..n).map_while(|_| one()).collect()))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn there_and_back() {
        let game = Game { name: "Ben\u{2019}s game".into(), map: "Moria".into(), mode: "Conquest".into(), files: [1, 2, 3, 4, 5, 6, 7, 8] };
        let a = About { game, players: 3, most: 8, entered: true, addresses: vec!["1.2.3.4:5".parse().unwrap(), "[2001:db8::1]:2350".parse().unwrap()] };
        assert_eq!(About::read(&a.write()[1..]), Some(a.clone()));
        let long = "\u{e4}".repeat(99);
        let l = Line { id: 9, name: long.clone(), status: long, delay: 31, loss: 2, silent: 0 };
        let all = write_roster(&vec![l; 16], 9);
        assert!(all.len() <= crate::LARGEST, "{} bytes", all.len());
        let (you, lines) = read_roster(&all[1..]).unwrap();
        assert_eq!((you, lines.len(), lines[3].name.len(), lines[3].status.len()), (9, 16, 32, 24));
        // Halves and rubbish give nothing or less, never a crash.
        let about = a.write();
        for n in 0..about.len() { let _ = About::read(&about[1.min(n)..n]); }
        for n in 0..all.len() { let _ = read_roster(&all[1.min(n)..n]); }
        for _ in 0..20_000 { let b: [u8; 40] = crate::seal::random(); let _ = (About::read(&b), read_roster(&b), Hello::read(&b), Welcome::read(&b)); }
    }
    #[test]
    fn names() {
        assert_eq!(clean(" Bj\u{f6}rn\r\n\u{202e}x\0 ", 32), "Bj\u{f6}rnx");
        assert_eq!(clean("\u{9f8d}\u{9f8d}", 4), "\u{9f8d}");
        let h = Hello { time: 7, run: 8, name: "x".repeat(50), version: "1.0".into(), build: None };
        assert!(h.write().len() <= 128);
        assert_eq!(Hello::read(&h.write()).unwrap().name.len(), 32);
    }
    /// Launchers from before there were builds read the same packets as before, and
    /// theirs are understood.
    #[test]
    fn with_and_without_a_build() {
        let build = Some(Build { id: *b"\x01abcdefg", made: 1_800_000_000 });
        let h = |build| Hello { time: 7, run: 8, name: "x".repeat(32), version: "y".repeat(32), build };
        // As it lies in a knock: filled up with zeros.
        let padded = |h: Hello| { let mut b = h.write(); assert!(b.len() <= 128); b.resize(128, 0); b };
        assert_eq!(Hello::read(&padded(h(build))).unwrap().build, build);
        assert_eq!(Hello::read(&padded(h(None))).unwrap().build, None);
        assert_eq!(padded(h(build))[..82], padded(h(None))[..82]);
        let w = |build| Welcome { verdict: Verdict::Version, name: "Ben".into(), version: "1.0".into(), build }.write();
        assert_eq!((Welcome::read(&w(build)).unwrap().build, Welcome::read(&w(None)).unwrap().build), (build, None));
        assert!(w(build).starts_with(&w(None)));
        let a = About { game: Game { files: [9; 8], ..Game::default() }, addresses: vec!["1.2.3.4:5".parse().unwrap()], ..About::default() };
        let b = a.write();
        assert_eq!(About::read(&b[1..b.len() - 8]).unwrap(), About { game: Game::default(), ..a });
    }
}
