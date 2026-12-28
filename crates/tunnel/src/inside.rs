//! The side towards this PC's own game: another player appears to it as an
//! address of its own with the game's two ports.
use crate::wire::{Udp, Wire};
use crate::{LARGEST, Local, Settings, frames::{PLAY, SEARCH}};
use std::collections::{HashMap, VecDeque};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, RwLock};

type Out = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// The game in the same program as this library: its packets go by calls instead of
/// sockets. The addresses are only names here; nothing is opened for them, and no
/// other program on this PC can send anything into the game.
#[derive(Default)]
pub struct GamePort { play: Queue, search: Queue, others: RwLock<HashMap<Ipv4Addr, Out>> }
type Queue = Mutex<VecDeque<(Ipv4Addr, Vec<u8>)>>;
/// So many packets wait for the game at most, for example while it loads a level.
const WAITING: usize = 2048;
impl GamePort {
    pub fn new() -> Arc<Self> { Arc::default() }
    /// The game sends a packet, from its port 2350 or, `search`, 2360. To everybody
    /// (255.255.255.255) as to one. Never waits for the network. False: nobody is there.
    pub fn send(&self, search: bool, to: Ipv4Addr, data: &[u8]) -> bool {
        if data.is_empty() || data.len() > LARGEST { return false; }
        // Without the lock: a first packet may open further addresses.
        let who: Vec<Out> = { let o = self.others.read().unwrap(); if to.is_broadcast() { o.values().cloned().collect() } else { o.get(&to).cloned().into_iter().collect() } };
        let mut b = [0u8; LARGEST + 1];
        b[0] = if search { SEARCH } else { PLAY };
        b[1..=data.len()].copy_from_slice(data);
        for out in &who { out(&b[..=data.len()]); }
        !who.is_empty()
    }
    /// The next packet for this port of the game: its length and from whom. Longer
    /// ones than `into` are cut off.
    pub fn receive(&self, search: bool, into: &mut [u8]) -> Option<(usize, Ipv4Addr)> {
        let (from, data) = self.queue(search).lock().unwrap().pop_front()?;
        let n = data.len().min(into.len());
        into[..n].copy_from_slice(&data[..n]);
        Some((n, from))
    }
    /// The game closes this port or opens it: what was waiting is old.
    pub fn clear(&self, search: bool) { self.queue(search).lock().unwrap().clear(); }
    fn queue(&self, search: bool) -> &Queue { if search { &self.search } else { &self.play } }
    pub(crate) fn put(&self, search: bool, from: Ipv4Addr, data: &[u8]) {
        let mut q = self.queue(search).lock().unwrap();
        if q.len() < WAITING { q.push_back((from, data.to_vec())); }
    }
}

enum Way { Sockets { play: Udp, search: Udp }, Direct(Arc<GamePort>) }
pub struct Inside { pub address: Ipv4Addr, way: Way, local: Local }
impl Inside {
    pub fn open(s: &Settings, address: Ipv4Addr) -> std::io::Result<Arc<Self>> {
        let local = s.local;
        // Only this PC can reach or see these sockets.
        if !address.is_loopback() || !local.game.is_loopback() { return Err(std::io::ErrorKind::InvalidInput.into()); }
        let way = if let Some(g) = &s.inside {
            if g.others.read().unwrap().contains_key(&address) { return Err(std::io::ErrorKind::AddrInUse.into()); }
            Way::Direct(g.clone())
        } else {
            let open = |port| Udp::open(SocketAddr::from((address, port)), 1 << 18);
            Way::Sockets { play: open(local.game_port)?, search: open(local.search_port)? }
        };
        Ok(Arc::new(Self { address, way, local }))
    }
    /// Hands the game a packet of this player. The game would stop reading at an
    /// empty one until its next frame, and cannot take larger ones than its own.
    pub fn give(&self, kind: u8, data: &[u8]) {
        if data.is_empty() || data.len() > LARGEST { return; }
        match &self.way {
            Way::Direct(g) => g.put(kind != PLAY, self.address, data),
            // The game may not run yet.
            Way::Sockets { play, .. } if kind == PLAY => { let _ = play.send((self.local.game, self.local.game_port).into(), data); }
            Way::Sockets { search, .. } => { let _ = search.send((self.local.game, self.local.search_port).into(), data); }
        }
    }
    /// Passes on what the game sends to this player, until `close`. `out` gets the
    /// kind and the packet behind it.
    pub fn carry(self: &Arc<Self>, out: impl Fn(&[u8]) + Send + Sync + 'static) -> Result<(), crate::Problem> {
        let out: Out = Arc::new(out);
        if let Way::Direct(g) = &self.way { g.others.write().unwrap().insert(self.address, out); return Ok(()); }
        for kind in [PLAY, SEARCH] {
            let (me, out) = (self.clone(), out.clone());
            crate::thread("tunnel inside", move || {
                crate::hurry();
                let Way::Sockets { play, search } = &me.way else { return };
                let socket = if kind == PLAY { play } else { search };
                let mut b = [0u8; 2048];
                b[0] = kind;
                while let Ok((n, from)) = socket.receive(&mut b[1..]) {
                    if from.ip() == me.local.game && (1..=LARGEST).contains(&n) { out(&b[..=n]); }
                }
            }).inspect_err(|_| self.close())?;
        }
        Ok(())
    }
    pub fn close(&self) {
        match &self.way { Way::Direct(g) => { g.others.write().unwrap().remove(&self.address); } Way::Sockets { play, search } => { play.close(); search.close(); } }
    }
}

/// Both places of a host or a guest. Whoever has just left may still hold them for a moment.
pub fn take_places(s: &Settings, address: Ipv4Addr) -> Result<(Arc<Inside>, Alone), crate::Problem> {
    let until = crate::now() + 1000;
    loop {
        let both = Alone::get(s).and_then(|alone| Inside::open(s, address).map(|i| (i, alone)).map_err(|_| crate::Problem::SecondCopy));
        if both.is_ok() || s.inside.is_some() || crate::now() >= until { return both; }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}
/// Held as long as somebody hosts or plays: two launchers would share one game.
/// A game that has the connection inside needs no such place.
pub struct Alone(#[allow(dead_code)] Option<std::net::UdpSocket>);
impl Alone {
    pub fn get(s: &Settings) -> Result<Self, crate::Problem> {
        if s.inside.is_some() { return Ok(Self(None)); }
        std::net::UdpSocket::bind((s.local.game, s.local.search_port + 1)).map(|u| Self(Some(u))).map_err(|_| crate::Problem::SecondCopy)
    }
}
