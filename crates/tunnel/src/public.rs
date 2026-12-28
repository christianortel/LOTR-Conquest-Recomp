//! The list of games that are open to everybody, from the meeting server.
use crate::frames::clean;
use crate::invite::Invite;
use crate::meeting::{Meeting, server_name};
use crate::seal::Key;
use crate::wire::Wires;
use crate::{Game, Problem, Settings, Stop};
use meet::client::{Role, Status};
use std::sync::Arc;

#[derive(Clone, PartialEq, Eq)]
pub struct PublicGame {
    pub game: Game,
    pub players: usize,
    pub places: usize,
    /// Of the host's game: only the same one fits.
    pub version: String,
    /// For `Guest::look`.
    pub invite: String,
}
/// Without the invite, as for a game at home.
impl std::fmt::Debug for PublicGame {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "PublicGame({:?}, {} of {}, {:?})", self.game, self.players, self.places, self.version) }
}

/// Reads the list again and again as long as it lives.
pub struct Public { inner: Arc<Inner> }
struct Inner { s: Settings, wires: Wires, stop: Stop }

impl Public {
    pub fn look(s: Settings, server: &str) -> Result<Self, Problem> {
        let name = server_name(server).ok_or(Problem::NoServer)?;
        let mut wires = Wires::open(&s.outside, 0, 0)?;
        let may = s.clone();
        // With a key of its own each time: the server need not know who reads.
        wires.1 = Some(Meeting::new(name, Key::new().private(), Role::Reader, move |ip| crate::guest::allowed(&may, ip)));
        let new = Self { inner: Arc::new(Inner { s, wires, stop: Stop::default() }) };
        for w in new.inner.wires.0.clone() {
            let me = new.inner.clone();
            crate::thread("tunnel list", move || {
                let mut b = [0u8; 2048];
                while let Ok((n, from)) = w.receive(&mut b) {
                    if me.stop.is() { break; }
                    let m = me.meeting();
                    if m.is(from) && m.heard(&me.wires, &b[..n]) == meet::client::Heard::News { me.s.changed(); }
                }
            })?;
        }
        let me = new.inner.clone();
        crate::thread("tunnel list", move || while !me.stop.wait(100) { if me.meeting().tick(&me.wires) { me.s.changed(); } })?;
        Ok(new)
    }
    /// None: not known yet. False: the server does not answer.
    pub fn answers(&self) -> Option<bool> { match self.inner.meeting().status() { Status::Asking => None, Status::Ready(_) => Some(true), Status::Silent | Status::Other => Some(false) } }
    /// It answers, but does not fit this launcher.
    pub fn other_version(&self) -> bool { self.inner.meeting().status() == Status::Other }
    /// Those with free places first, and of these the fullest: nobody wants to wait alone.
    pub fn games(&self) -> Vec<PublicGame> {
        let m = self.inner.meeting();
        let mut all: Vec<_> = m.with(&self.inner.wires, |c| c.games().to_vec()).into_iter().map(|l| PublicGame {
            game: Game { name: clean(&l.name, 32), map: clean(&l.map, 32), mode: clean(&l.mode, 32), files: [0; 8] }, players: l.players.into(), places: l.places.into(), version: clean(&l.version, 32),
            invite: Invite { host: l.host, secret: l.secret, addresses: Vec::new(), server: Some(m.name.clone()) }.code(),
        }).collect();
        all.sort_by_key(|g| (g.version != self.inner.s.version, g.players >= g.places, std::cmp::Reverse(g.players), g.game.name.to_lowercase()));
        all
    }
}
impl Inner { fn meeting(&self) -> &Arc<Meeting> { self.wires.1.as_ref().expect("made with it") } }
impl Drop for Public {
    fn drop(&mut self) {
        self.inner.stop.now();
        self.inner.meeting().with(&self.inner.wires, |c| c.bye());
        self.inner.wires.close();
    }
}
