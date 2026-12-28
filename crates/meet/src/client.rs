//! The launcher's side: keeps the talk with the server going, begins it again when
//! the server was restarted or this PC has a new address, and wraps packets.
use crate::LARGEST;
use crate::seal::{self, COOKIE, FROM, OPENED, OTHER, Opening, RELAY, Seal, TALK, TO, UNKNOWN, random};
use crate::words::{Hear, How, Listed, Say, Tag};
use std::net::SocketAddr;

/// A sign of life this often keeps the way through the own router open, too: some
/// forget one after ten seconds.
const AGAIN: u64 = 5000;
const REPEAT: u64 = 400;
/// Without an answer for this long the talk is begun anew.
const DEAF: u64 = 2500;

/// What the launcher is to the server.
#[derive(PartialEq)]
pub enum Role { Host { tags: Vec<Tag>, public: Option<Listed> }, Guest { host: [u8; 32], tag: Tag }, Reader }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status { Asking, Ready(How), /** No answer for more than a few seconds. */ Silent, /** The server is there, but newer or older than this launcher. */ Other }

/// What a packet from the server means.
#[derive(Debug, PartialEq)]
pub enum Heard {
    Nothing,
    /// A packet of the other side: what is behind `FROM` bytes. For a guest the channel is 0.
    Packet { channel: u32 },
    Peer { channel: u32, at: SocketAddr },
    /// Something in `status` or `games` is new.
    News,
}
enum Phase { Hello { number: seal::Number }, Opening(Box<Opening>, seal::Number), Open(Box<Seal>) }

pub struct Client {
    private: [u8; 32],
    role: Role,
    phase: Phase,
    /// When something is sent next, how often it was repeated, and since when there is no answer.
    next: u64,
    tries: u32,
    since: Option<u64>,
    /// Number of the newest message, and of the newest that was answered.
    said: u32,
    answered: u32,
    /// The first message that says what `role` is now.
    fresh: u32,
    status: Status,
    reading: Vec<Listed>,
    games: Vec<Listed>,
    /// The list has been read to its end once.
    whole: bool,
    sent: Vec<Vec<u8>>,
}

impl Client {
    pub fn new(private: [u8; 32], role: Role) -> Self {
        Self { private, role, phase: Phase::Hello { number: random() }, next: 0, tries: 0, since: None, said: 0, answered: 0, fresh: 0, status: Status::Asking, reading: Vec::new(), games: Vec::new(), whole: false, sent: Vec::new() }
    }
    pub fn status(&self) -> Status { self.status }
    pub fn games(&self) -> &[Listed] { &self.games }
    /// Packets for the server.
    pub fn take(&mut self) -> Vec<Vec<u8>> { std::mem::take(&mut self.sent) }
    /// Something is different: it is told at once.
    pub fn set(&mut self, role: Role) {
        if self.role == role { return; }
        self.role = role;
        self.fresh = self.said.wrapping_add(1);
        self.poke();
    }
    /// Asks at once whether the server still knows this PC.
    pub fn poke(&mut self) { if let Phase::Open(_) = self.phase { self.next = 0; self.tries = 0; } }
    pub fn again(&mut self) { self.phase = Phase::Hello { number: random() }; self.next = 0; self.tries = 0; }

    fn say(&mut self, what: &Say) { if let Phase::Open(s) = &mut self.phase { self.said = self.said.wrapping_add(1); let p = s.seal(&what.write(self.said)); self.sent.push(p); } }
    pub fn punch(&mut self, channel: u32) { self.say(&Say::Punch { channel }); }
    pub fn drop_guest(&mut self, channel: u32) { self.say(&Say::Drop { channel }); }
    pub fn bye(&mut self) { self.say(&Say::Bye); }
    fn what(&self) -> Say {
        match &self.role {
            Role::Host { tags, public } => Say::Host { tags: tags.clone(), public: public.clone() },
            Role::Guest { host, tag } => Say::Guest { host: *host, tag: *tag },
            Role::Reader => Say::List { from: self.reading.len() as u16 },
        }
    }
    /// Call every 50 ms or so.
    pub fn tick(&mut self, now: u64) {
        if self.since.is_some_and(|s| now > s + DEAF) && !matches!(self.status, Status::Silent | Status::Other) { self.status = Status::Silent; }
        if let (Phase::Open(_), Some(s)) = (&self.phase, self.since) && now > s + DEAF && self.tries > 3 { self.again(); }
        if now < self.next { return; }
        self.since = self.since.or(Some(now));
        self.tries += 1;
        match &self.phase {
            // At first often, then less: the server may be gone for the whole evening.
            Phase::Hello { number } => { self.sent.push(seal::hello(number)); self.next = now + match self.tries { 0..20 => 500, 20..100 => 2000, _ => 10_000 }; }
            Phase::Opening(o, _) => if self.tries > 6 { self.again() } else { self.sent.push(o.packet.clone()); self.next = now + 500; },
            Phase::Open(_) => { let w = self.what(); self.say(&w); self.next = now + REPEAT; }
        }
    }
    /// A packet from the server's address.
    pub fn heard(&mut self, now: u64, p: &[u8]) -> Heard {
        match (p.first(), &mut self.phase) {
            (Some(&RELAY), Phase::Open(_)) if p.len() > FROM => Heard::Packet { channel: u32::from_le_bytes(p[1..5].try_into().unwrap()) },
            (Some(&OTHER), Phase::Hello { number }) if p.len() == 10 && p[2..10] == *number => {
                // Asked again now and then: the server may be exchanged.
                self.next = now + 20_000;
                if std::mem::replace(&mut self.status, Status::Other) == Status::Other { Heard::Nothing } else { Heard::News }
            }
            (Some(&COOKIE), Phase::Hello { number }) => {
                if let Some(o) = Opening::new(&self.private, number, p) { self.phase = Phase::Opening(Box::new(o), *number); (self.next, self.tries) = (0, 0); self.tick(now); }
                Heard::Nothing
            }
            (Some(&OPENED), Phase::Opening(_, number)) => {
                let number = *number;
                let Phase::Opening(o, _) = std::mem::replace(&mut self.phase, Phase::Hello { number }) else { unreachable!() };
                match o.opened(p) {
                    Ok(s) => { self.phase = Phase::Open(Box::new(s)); self.reading.clear(); (self.next, self.tries, self.answered) = (0, 0, self.said); self.tick(now); }
                    Err(o) => self.phase = Phase::Opening(Box::new(o), number),
                }
                Heard::Nothing
            }
            (Some(&UNKNOWN), Phase::Open(s)) if p.len() == 9 && seal::ticket(p) == Some(s.ticket) => { self.again(); self.tick(now); Heard::Nothing }
            (Some(&TALK), Phase::Open(s)) if seal::ticket(p) == Some(s.ticket) => {
                let Some((n, hear)) = s.open(p).and_then(|b| Hear::read(&b)) else { return Heard::Nothing };
                let new = |me: &mut Self| { let new = n.wrapping_sub(me.answered) as i32 > 0 && n.wrapping_sub(me.fresh) as i32 >= 0; if new { me.answered = n; me.since = None; me.tries = 0; } new };
                match hear {
                    Hear::Peer { channel, at } => Heard::Peer { channel, at },
                    Hear::Now(how) => {
                        if !new(self) { return Heard::Nothing; }
                        // A host that is only just coming back is worth asking for again.
                        self.next = now + if how.good() { AGAIN } else { 700 };
                        let before = std::mem::replace(&mut self.status, Status::Ready(how));
                        if before == self.status { Heard::Nothing } else { Heard::News }
                    }
                    // Not all at the same moment: the others were sent away, too.
                    Hear::Later => {
                        if !new(self) { return Heard::Nothing; }
                        self.since = None;
                        self.next = now + 3000 + u64::from(u16::from_le_bytes(random())) % 3000;
                        // The server answers. What was read of the list stays as it is.
                        if self.status == Status::Silent { self.status = if self.whole { Status::Ready(How::Fine) } else { Status::Asking }; return Heard::News; }
                        Heard::Nothing
                    }
                    Hear::Games { from, all, games } => {
                        if usize::from(from) != self.reading.len() || !new(self) { return Heard::Nothing; }
                        let (before, end) = (self.status, games.is_empty());
                        self.status = Status::Ready(How::Fine);
                        // Games come and go while the pages are read; one may come twice.
                        self.reading.extend(games);
                        if !end && self.reading.len() < usize::from(all).min(crate::MOST_READ) {
                            // The next page at once; and at the first time a page is better than nothing.
                            (self.next, self.since) = (0, None);
                            self.tick(now);
                            if self.whole { return Heard::Nothing; }
                            self.games = self.reading.clone();
                            return Heard::News;
                        }
                        self.whole = true;
                        // A long list is read more seldom: it is the server's owner who pays for it.
                        self.next = now + AGAIN.max(self.reading.len() as u64 * 50);
                        let mut new = std::mem::take(&mut self.reading);
                        let mut seen = std::collections::HashSet::new();
                        new.retain(|g| seen.insert((g.host, g.secret)));
                        if new == self.games && before == self.status { return Heard::Nothing; }
                        self.games = new;
                        Heard::News
                    }
                }
            }
            _ => Heard::Nothing,
        }
    }
    /// A packet for the other side; None while there is no talk with the server.
    pub fn wrap(&self, channel: u32, data: &[u8]) -> Option<Vec<u8>> {
        let Phase::Open(s) = &self.phase else { return None };
        if data.is_empty() || data.len() > LARGEST { return None; }
        let mut p = Vec::with_capacity(TO + data.len());
        p.push(RELAY);
        p.extend(s.ticket.to_le_bytes());
        p.extend(channel.to_le_bytes());
        p.extend(data);
        Some(p)
    }
}
