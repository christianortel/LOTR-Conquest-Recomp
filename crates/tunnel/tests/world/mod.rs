//! A pretended internet on this PC: homes with routers of different kinds, lines
//! with delay, loss, doubled and overtaking packets. Everything runs over
//! 127.81.0.x; the addresses the launchers see (203.0.113.x, 192.168.x.x) are only
//! labels in front of the packets.
#![allow(dead_code)]
use std::collections::HashMap;
use std::io::{Read, Result, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tunnel::*;

/// The tests share addresses, and some measure time: one after the other.
pub fn alone() -> MutexGuard<'static, ()> { static ONE: Mutex<()> = Mutex::new(()); ONE.lock().unwrap_or_else(|e| e.into_inner()) }
pub fn ip(n: u8) -> Ipv4Addr { Ipv4Addr::new(127, 81, 0, n) }
pub fn at(text: &str) -> SocketAddr { text.parse().unwrap() }
pub fn random() -> u32 { static N: AtomicU32 = AtomicU32::new(12345); let mut x = N.load(Relaxed); x ^= x << 13; x ^= x >> 17; x ^= x << 5; N.store(x, Relaxed); x }
fn chance(percent: f32) -> bool { (random() % 10_000) as f32 <= percent * 100.0 - 1.0 }

/// Waits until it is so; says how long it took.
#[track_caller]
pub fn until(what: &str, most: f32, mut so: impl FnMut() -> bool) -> f32 {
    let t = Instant::now();
    while !so() {
        assert!(t.elapsed().as_secs_f32() < most, "not within {most} s: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
    t.elapsed().as_secs_f32()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// One outer port per inner one, open to everybody.
    Open,
    /// One outer port per inner one; answers only from where something was sent to. The usual one.
    Usual,
    /// Another outer port for each partner. Mobile networks, some companies.
    Strict,
}
struct Path { inside: SocketAddr, outside: u16, to: Option<SocketAddr>, partners: HashMap<SocketAddr, Instant> }
pub struct Router { kind: Kind, ip: IpAddr, paths: Vec<Path>, pub opened: HashMap<u16, u16>, next: u16, pub forgets: Duration, /** Another router in front of it: a provider that shares its addresses. */ behind: Option<usize>, /** Lets its own customers reach each other by their outer addresses. */ pub turns: bool }
struct Node { real: SocketAddr, label: SocketAddr, router: Option<usize>, v6: Option<SocketAddr>, up: Option<Upload> }
/// A home's line to the internet: bits per second, and until when it is busy.
struct Upload { bits: f32, busy: Instant, worst: f32, lost: u32 }

#[derive(Clone, Copy, Default)]
pub struct Line { pub delay: f32, pub swing: f32, pub loss: f32, pub double: f32 }

#[derive(Default)]
pub struct Net { nodes: Vec<Node>, pub routers: Vec<Router>, pub line: Line, /** From this router to that one more gets lost, in percent. */ pub worse: Vec<(IpAddr, IpAddr, f32)>, pub cut: bool, pub carried: u64, pub dropped_by_router: u64, /// Bytes on the line, IP and UDP included, per PC, and the largest packet.
    pub sent: HashMap<usize, u64>, pub got: HashMap<usize, u64>, pub largest: usize, /// The line loses anything larger.
    pub most: Option<usize>, pub tape: Option<Vec<(SocketAddr, SocketAddr, Vec<u8>)>>, under_way: Vec<(Instant, usize, Vec<u8>)> }
pub struct World { pub net: Arc<Mutex<Net>>, socket: Arc<UdpSocket>, stop: Arc<AtomicBool> }

fn put(label: SocketAddr, data: &[u8]) -> Vec<u8> {
    let mut v = match label.ip() { IpAddr::V4(i) => { let mut v = vec![4]; v.extend(i.octets()); v } IpAddr::V6(i) => { let mut v = vec![6]; v.extend(i.octets()); v } };
    v.extend(label.port().to_be_bytes());
    v.extend(data);
    v
}
fn take(b: &[u8]) -> (SocketAddr, &[u8]) {
    let n = if b[0] == 4 { 4 } else { 16 };
    let ip: IpAddr = if n == 4 { <[u8; 4]>::try_from(&b[1..5]).unwrap().into() } else { <[u8; 16]>::try_from(&b[1..17]).unwrap().into() };
    (SocketAddr::new(ip, u16::from_be_bytes([b[n + 1], b[n + 2]])), &b[n + 3..])
}

impl World {
    pub fn new(line: Line) -> Self {
        let socket = Arc::new(UdpSocket::bind((ip(200), 0)).unwrap());
        socket2::SockRef::from(&*socket).set_recv_buffer_size(4 << 20).unwrap();
        // Without a time limit: Windows loses a packet that comes just when such a wait ends.
        let w = Self { net: Arc::new(Mutex::new(Net { line, ..Net::default() })), socket, stop: Arc::default() };
        let (net, s, stop) = (w.net.clone(), w.socket.clone(), w.stop.clone());
        std::thread::spawn(move || {
            let mut b = [0u8; 4096];
            while !stop.load(Relaxed) {
                let Ok((n, from)) = s.recv_from(&mut b) else { continue };
                let mut net = net.lock().unwrap();
                let Some(node) = net.nodes.iter().position(|x| x.real == from) else { continue };
                let (to, data) = take(&b[..n]);
                net.carry(node, to, data);
            }
        });
        let (net, s, stop) = (w.net.clone(), w.socket.clone(), w.stop.clone());
        std::thread::spawn(move || while !stop.load(Relaxed) {
            let mut net = net.lock().unwrap();
            let t = Instant::now();
            let mut i = 0;
            while i < net.under_way.len() {
                if net.under_way[i].0 <= t { let (_, n, d) = net.under_way.swap_remove(i); let _ = s.send_to(&d, net.nodes[n].real); } else { i += 1; }
            }
            drop(net);
            std::thread::sleep(Duration::from_micros(300));
        });
        w
    }
    pub fn router(&self, kind: Kind, ip: &str) -> usize { self.router_behind(kind, ip, None) }
    pub fn router_behind(&self, kind: Kind, ip: &str, behind: Option<usize>) -> usize {
        let mut n = self.net.lock().unwrap();
        n.routers.push(Router { kind, ip: ip.parse().unwrap(), paths: Vec::new(), opened: HashMap::new(), next: 40_000 + (random() % 20_000) as u16, forgets: Duration::from_secs(3), behind, turns: true });
        n.routers.len() - 1
    }
    /// A PC at `label`, behind a router or directly on the internet.
    pub fn pc(&self, label: &str, router: Option<usize>) -> Pc { self.pc6(label, router, None) }
    pub fn pc6(&self, label: &str, router: Option<usize>, v6: Option<&str>) -> Pc {
        let socket = UdpSocket::bind((ip(201), 0)).unwrap();
        socket2::SockRef::from(&socket).set_recv_buffer_size(4 << 20).unwrap();
        let mut n = self.net.lock().unwrap();
        n.nodes.push(Node { real: socket.local_addr().unwrap(), label: at(label), router, v6: v6.map(at), up: None });
        let wire = Arc::new(PcWire { socket, world: self.socket.local_addr().unwrap(), closed: AtomicBool::new(false), port: at(label).port(), v6: v6.is_some() });
        Pc { node: n.nodes.len() - 1, wire }
    }
    /// The PC is suddenly somewhere else: another Wi-Fi, a mobile connection.
    pub fn moves(&self, pc: usize, label: &str, router: Option<usize>) { let mut n = self.net.lock().unwrap(); (n.nodes[pc].label, n.nodes[pc].router) = (at(label), router); }
    /// The router is switched off and on, or gets a new address from the provider.
    pub fn restart(&self, router: usize, ip: Option<&str>) { let mut n = self.net.lock().unwrap(); let r = &mut n.routers[router]; r.paths.clear(); r.next = r.next.wrapping_add(777).max(1024); if let Some(ip) = ip { r.ip = ip.parse().unwrap(); } }
    pub fn line(&self, line: Line) { self.net.lock().unwrap().line = line; }
    pub fn worse(&self, from: &str, to: &str, loss: f32) { let mut n = self.net.lock().unwrap(); let (a, b) = (from.parse().unwrap(), to.parse().unwrap()); n.worse.retain(|w| (w.0, w.1) != (a, b)); if loss > 0.0 { n.worse.push((a, b, loss)); } }
    pub fn cut(&self, cut: bool) { self.net.lock().unwrap().cut = cut; }
    /// This PC's line sends only so many million bits per second; more waits, 0.5 s at most.
    pub fn upload(&self, pc: usize, mbit: f32) { self.net.lock().unwrap().nodes[pc].up = Some(Upload { bits: mbit * 1e6, busy: Instant::now(), worst: 0.0, lost: 0 }); }
    /// The longest wait at that line in ms, and how many packets found no room.
    pub fn waited(&self, pc: usize) -> (f32, u32) { let n = self.net.lock().unwrap(); n.nodes[pc].up.as_ref().map_or((0.0, 0), |u| (u.worst * 1000.0, u.lost)) }
}
impl Drop for World { fn drop(&mut self) { self.stop.store(true, Relaxed); let _ = self.socket.send_to(&[], self.socket.local_addr().unwrap()); } }

impl Router {
    fn outwards(&mut self, from: SocketAddr, to: SocketAddr, t: Instant) -> SocketAddr {
        let own = self.opened.iter().find(|o| *o.1 == from.port()).map(|o| *o.0);
        let strict = self.kind == Kind::Strict && own.is_none();
        let forgets = self.forgets;
        self.paths.retain_mut(|p| { p.partners.retain(|_, l| l.elapsed() < forgets); !p.partners.is_empty() });
        let i = self.paths.iter().position(|p| p.inside == from && (!strict || p.to == Some(to))).unwrap_or_else(|| {
            self.next = self.next.wrapping_add(1).max(1024);
            self.paths.push(Path { inside: from, outside: own.unwrap_or(self.next), to: strict.then_some(to), partners: HashMap::new() });
            self.paths.len() - 1
        });
        self.paths[i].partners.insert(to, t);
        SocketAddr::new(self.ip, self.paths[i].outside)
    }
}
impl Net {
    /// From the outside of router `r` to a PC behind it, perhaps through a second router.
    fn inwards(&mut self, mut r: usize, from: SocketAddr, mut to: SocketAddr) -> Option<usize> {
        loop {
            let x = &self.routers[r];
            let inside = x.paths.iter().find(|p| p.outside == to.port() && (x.kind == Kind::Open || p.partners.get(&from).is_some_and(|l| l.elapsed() < x.forgets))).map(|p| p.inside);
            let hit = match (inside, x.opened.get(&to.port())) {
                (Some(i), _) => self.nodes.iter().position(|n| n.label == i && n.router == Some(r)),
                (None, Some(&port)) => self.nodes.iter().position(|n| n.label.port() == port && n.router == Some(r)),
                _ => None,
            };
            if hit.is_some() { return hit; }
            let next = inside.and_then(|i| self.routers.iter().position(|y| y.ip == i.ip() && y.behind == Some(r)).map(|n| (n, i)));
            let Some((n, i)) = next else { self.dropped_by_router += 1; return None };
            (r, to) = (n, i);
        }
    }
    fn carry(&mut self, node: usize, to: SocketAddr, data: &[u8]) {
        if self.cut { return; }
        let t = Instant::now();
        let (mut from, router) = (self.nodes[node].label, self.nodes[node].router);
        let mut far = true;
        let target = if to.is_ipv6() {
            let Some(v6) = self.nodes[node].v6 else { return };
            from = v6;
            self.nodes.iter().position(|n| n.v6 == Some(to))
        } else {
            // From the PC outwards, router by router, until the target is in sight.
            let mut level = router;
            loop {
                if let Some(n) = self.nodes.iter().position(|n| n.label == to && n.router == level) { far = level.is_none() || level != router; break Some(n); }
                if let Some(r) = self.routers.iter().position(|r| r.ip == to.ip() && r.behind == level) { break self.inwards(r, from, to); }
                let Some(r) = level else { break None };
                from = self.routers[r].outwards(from, to, t);
                level = self.routers[r].behind;
                if self.routers[r].ip == to.ip() && !self.routers[r].turns { break None; }
            }
        };
        let Some(target) = target else { return };
        let size = data.len() + if to.is_ipv6() { 48 } else { 28 };
        self.largest = self.largest.max(size);
        if far && self.most.is_some_and(|m| size > m) { return; }
        *self.sent.entry(node).or_default() += size as u64;
        *self.got.entry(target).or_default() += size as u64;
        let mut wait = 0.0;
        if far && let Some(u) = &mut self.nodes[node].up {
            u.busy = u.busy.max(t);
            wait = (u.busy - t).as_secs_f32();
            if wait > 0.5 { u.lost += 1; return; }
            let own = size as f32 * 8.0 / u.bits;
            u.busy += Duration::from_secs_f32(own);
            wait += own;
            u.worst = u.worst.max(wait);
        }
        if let Some(tape) = &mut self.tape { tape.push((from, to, data.to_vec())); }
        let l = if far { self.line } else { Line::default() };
        for _ in 0..1 + u32::from(chance(l.double)) {
            let worse = self.worse.iter().find(|w| w.0 == from.ip() && w.1 == to.ip()).map_or(0.0, |w| w.2);
            if chance(l.loss.max(worse)) { continue; }
            self.carried += 1;
            let ms = l.delay + l.swing * (random() % 1000) as f32 / 1000.0;
            self.under_way.push((t + Duration::from_secs_f32(ms / 1000.0 + wait), target, put(from, data)));
        }
    }
}

pub struct Pc { pub node: usize, pub wire: Arc<PcWire> }
pub struct PcWire { socket: UdpSocket, world: SocketAddr, closed: AtomicBool, port: u16, v6: bool }
impl Wire for PcWire {
    fn send(&self, to: SocketAddr, data: &[u8]) -> Result<()> { self.socket.send_to(&put(to, data), self.world).map(|_| ()) }
    fn receive(&self, into: &mut [u8]) -> Result<(usize, SocketAddr)> {
        let mut b = [0u8; 4096];
        loop {
            let r = self.socket.recv_from(&mut b);
            if self.closed.load(Relaxed) { return Err(std::io::ErrorKind::ConnectionAborted.into()); }
            if let Ok((n, _)) = r { let (from, d) = take(&b[..n]); into[..d.len()].copy_from_slice(d); return Ok((d.len(), from)); }
        }
    }
    fn close(&self) { self.closed.store(true, Relaxed); let _ = self.socket.send_to(&[], self.socket.local_addr().unwrap()); }
    fn reaches(&self, to: SocketAddr) -> bool { self.v6 || to.is_ipv4() }
    fn port(&self) -> u16 { self.port }
}
/// The meeting server on a PC of the world. `restart` forgets everything, as a real one does.
pub struct Meeting { pub server: Arc<Mutex<meet::server::Server>>, pub deaf: Arc<AtomicBool>, wire: Arc<PcWire> }
pub const MEET: &str = "203.0.113.200";
impl Meeting {
    pub fn new(w: &World) -> Self {
        let pc = w.pc(&format!("{MEET}:2370"), None);
        let m = Self { server: Arc::default(), deaf: Arc::default(), wire: pc.wire };
        let (server, deaf, wire) = (m.server.clone(), m.deaf.clone(), m.wire.clone());
        std::thread::spawn(move || {
            let (start, mut b, mut next) = (Instant::now(), [0u8; 2048], 0);
            while let Ok((n, from)) = wire.receive(&mut b) {
                if deaf.load(Relaxed) { continue; }
                let now = 1_000_000 + start.elapsed().as_millis() as u64;
                let mut s = server.lock().unwrap();
                s.packet(now, from, &b[..n], &mut |to, p| { let _ = wire.send(to, p); });
                if now > next { next = now + 1000; s.tick(now); }
            }
        });
        m
    }
    pub fn restart(&self) { *self.server.lock().unwrap() = Default::default(); }
    pub fn counts(&self) -> meet::server::Counts { self.server.lock().unwrap().counts() }
}
impl Drop for Meeting { fn drop(&mut self) { self.wire.close(); } }
/// A game that uses it.
pub fn met(hide: bool) -> HostSettings { HostSettings { meet: Some(Meet { server: MEET.into(), hide }), ..game() } }

/// Settings of a launcher at a PC of the world. `first`: as in `Settings::on_this_pc`.
pub fn through(pc: &Pc, first: u8, name: &str) -> Settings { Settings { outside: Outside::Through(vec![pc.wire.clone()]), ..here(first, name) } }
/// A launcher that uses the loopback directly.
/// A build of the game program; a higher one is newer.
pub fn build(n: u8) -> Build { Build { id: [n; 8], made: 1_800_000_000 + u32::from(n) } }
pub fn here(first: u8, name: &str) -> Settings { Settings { name: name.into(), version: "1.0".into(), build: Some(build(1)), ..Settings::on_this_pc(ip(first)) } }
pub fn game() -> HostSettings { HostSettings { game: Game { name: "Ben's game".into(), map: "Moria".into(), mode: "Conquest".into(), ..Game::default() }, ..HostSettings::default() } }

/// The next search that is not the library's own (it asks its own game every 2 seconds
/// what it says; that question comes from the address for everybody).
#[track_caller]
pub fn search(s: &UdpSocket, everybody: Ipv4Addr) -> (Vec<u8>, SocketAddr) { loop { let p = Fake::get(s); if p.1.ip() != everybody { return p; } } }
/// Stands in for the game: its two sockets.
pub struct Fake { pub play: UdpSocket, pub search: UdpSocket }
impl Fake {
    pub fn new(s: &Settings) -> Self {
        let open = |p| { let u = UdpSocket::bind((s.local.game, p)).unwrap(); socket2::SockRef::from(&u).set_recv_buffer_size(4 << 20).unwrap(); u.set_read_timeout(Some(Duration::from_millis(1500))).unwrap(); u };
        Self { play: open(s.local.game_port), search: open(s.local.search_port) }
    }
    #[track_caller]
    pub fn get(s: &UdpSocket) -> (Vec<u8>, SocketAddr) { Self::maybe(s, 1500).expect("no packet came") }
    /// It asks again and again: at the end of a wait with a time limit Windows may lose a packet.
    pub fn maybe(s: &UdpSocket, ms: u64) -> Option<(Vec<u8>, SocketAddr)> {
        s.set_nonblocking(true).unwrap();
        let mut b = [0u8; 4096];
        let end = Instant::now() + Duration::from_millis(ms);
        let got = loop {
            match s.recv_from(&mut b) { Ok((n, from)) => break Some((b[..n].to_vec(), from)), Err(_) if Instant::now() < end => std::thread::sleep(Duration::from_micros(200)), Err(_) => break None }
        };
        s.set_nonblocking(false).unwrap();
        got
    }
}

// ------------------------------------------------------------ a pretended router that opens ports

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Speaks { Upnp, Pmp, Pcp }
/// How the router behaves.
#[derive(Clone, Default)]
pub struct Moods {
    pub outside: String,
    /// Errors for the first AddPortMapping calls.
    pub errors: Vec<u32>,
    pub chunked: bool,
    /// Offers to let IPv6 packets in.
    pub v6: bool,
    pub refuses: bool,
    /// So long each answer about the port takes.
    pub slow: Duration,
}
pub struct Butler { pub log: Arc<Mutex<Vec<String>>>, pub place: RouterPlace, pub port: u16, pub deaf: Arc<AtomicBool>, stop: Arc<AtomicBool> }
impl Butler {
    /// `opened(outer port, inner port or 0)` is called when it opens or closes a port.
    pub fn new(speaks: Speaks, moods: Moods, opened: impl Fn(u16, u16) + Send + Sync + 'static) -> Self {
        let me = ip(210);
        let (udp, tcp) = (UdpSocket::bind((me, 0)).unwrap(), TcpListener::bind((me, 0)).unwrap());
        let (up, tp) = (udp.local_addr().unwrap().port(), tcp.local_addr().unwrap());
        let nothing = { let u = UdpSocket::bind((me, 0)).unwrap(); u.local_addr().unwrap().port() };
        let place = if speaks == Speaks::Upnp { RouterPlace::pretend(me, up, nothing, ip(211)) } else { RouterPlace::pretend(me, nothing, up, ip(211)) };
        let b = Self { log: Arc::default(), place, port: up, deaf: Arc::default(), stop: Arc::default() };
        let opened = Arc::new(opened);
        let (log, stop, open, m, deaf) = (b.log.clone(), b.stop.clone(), opened.clone(), moods.clone(), b.deaf.clone());
        std::thread::spawn(move || {
            let mut b = [0u8; 2048];
            // Who asks again keeps his port, as the standard wants it.
            let mut given = HashMap::new();
            while !stop.load(Relaxed) {
                let Ok((n, from)) = udp.recv_from(&mut b) else { continue };
                if n == 0 || deaf.load(Relaxed) { continue; }
                let q = &b[..n];
                let ip4: Ipv4Addr = m.outside.parse().unwrap_or(Ipv4Addr::UNSPECIFIED);
                match speaks {
                    Speaks::Upnp => {
                        let t = String::from_utf8_lossy(q);
                        if !t.starts_with("M-SEARCH") || !t.contains("InternetGatewayDevice:1") { continue; }
                        // Somebody else in the network tells lies first; then the router itself, twice.
                        let liar = UdpSocket::bind((super::world::ip(212), 0)).unwrap();
                        let _ = liar.send_to(format!("HTTP/1.1 200 OK\r\nLOCATION: http://{}:80/evil.xml\r\n\r\n", super::world::ip(212)).as_bytes(), from);
                        for _ in 0..2 { let _ = udp.send_to(format!("HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=120\r\nLocation: http://{tp}/root.xml\r\nST: x\r\n\r\n").as_bytes(), from); }
                        log.lock().unwrap().push("found".into());
                    }
                    Speaks::Pmp => {
                        // Knows only version 0.
                        if q[0] != 0 { let _ = udp.send_to(&[0, 128 + q[1], 0, 1, 0, 0, 0, 1], from); continue; }
                        let mut a = vec![0, 128 + q[1], 0, 0, 0, 0, 0, 1];
                        if q[1] == 0 { a.extend(ip4.octets()); } else {
                            let (inside, mut outside, time) = (u16::from_be_bytes([q[4], q[5]]), u16::from_be_bytes([q[6], q[7]]), u32::from_be_bytes([q[8], q[9], q[10], q[11]]));
                            if m.refuses { a[3] = 2; } else {
                                if time == 0 { given.remove(&inside); outside = 0; } else { outside = *given.entry(inside).or_insert(outside + 5); }
                                open(outside, if time == 0 { 0 } else { inside });
                                log.lock().unwrap().push(format!("map {inside} {}", if time == 0 { "off" } else { "on" }));
                            }
                            a.extend([q[4], q[5]]); a.extend(outside.to_be_bytes()); a.extend(time.to_be_bytes());
                        }
                        let _ = udp.send_to(&a, from);
                    }
                    Speaks::Pcp => {
                        if q[0] != 2 { let _ = udp.send_to(&[2, 128 + q[1], 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0], from); continue; }
                        let mut a = q.to_vec();
                        a[1] |= 128;
                        a[3] = 0;
                        for x in &mut a[8..24] { *x = 0; }
                        if q[1] == 1 {
                            let (inside, time) = (u16::from_be_bytes([q[40], q[41]]), u32::from_be_bytes(q[4..8].try_into().unwrap()));
                            if m.refuses { a[3] = 2; } else {
                                a[44..60].copy_from_slice(&ip4.to_ipv6_mapped().octets());
                                open(u16::from_be_bytes([q[42], q[43]]), if time == 0 { 0 } else { inside });
                                log.lock().unwrap().push(format!("map {inside} {}", if time == 0 { "off" } else { "on" }));
                            }
                        }
                        let _ = udp.send_to(&a, from);
                    }
                }
            }
        });
        let (log, stop) = (b.log.clone(), b.stop.clone());
        tcp.set_nonblocking(true).unwrap();
        std::thread::spawn(move || {
            let mut errors = moods.errors.clone();
            while !stop.load(Relaxed) {
                let Ok((mut s, _)) = tcp.accept() else { std::thread::sleep(Duration::from_millis(2)); continue };
                s.set_nonblocking(false).unwrap();
                let _ = s.set_read_timeout(Some(Duration::from_millis(300)));
                let (mut all, mut b) = (Vec::new(), [0u8; 4096]);
                let text = loop {
                    match s.read(&mut b) { Ok(n) if n > 0 => all.extend(&b[..n]), _ => break String::from_utf8_lossy(&all).into_owned() }
                    let t = String::from_utf8_lossy(&all).into_owned();
                    let Some((head, body)) = t.split_once("\r\n\r\n") else { continue };
                    let len = head.lines().find_map(|l| l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap())).unwrap_or(0);
                    if body.len() >= len { break t; }
                };
                let value = |k: &str| text.split_once(&format!("<{k}>")).and_then(|(_, r)| r.split_once('<')).map(|(v, _)| v.to_string()).unwrap_or_default();
                let (mut code, mut page) = (200, String::new());
                if text.starts_with("GET /root.xml ") {
                    page = "<?xml version=\"1.0\"?><root xmlns=\"urn:schemas-upnp-org:device-1-0\"><device><serviceList><service><serviceType>urn:schemas-upnp-org:service:WANCommonInterfaceConfig:1</serviceType><controlURL>/common</controlURL></service></serviceList>\
                        <deviceList><device><serviceList><service><serviceType>urn:schemas-upnp-org:service:WANIPConnection:1</serviceType><SCPDURL>/ip.xml</SCPDURL><controlURL>/ip</controlURL></service>".into();
                    if moods.v6 { page += "<service><serviceType>urn:schemas-upnp-org:service:WANIPv6FirewallControl:1</serviceType><controlURL>/six</controlURL></service>"; }
                    page += "</serviceList></device></deviceList></device></root>";
                } else if text.contains("WANIPConnection:1#GetExternalIPAddress") {
                    page = format!("<s:Envelope><s:Body><u:GetExternalIPAddressResponse><NewExternalIPAddress>{}</NewExternalIPAddress></u:GetExternalIPAddressResponse></s:Body></s:Envelope>", moods.outside);
                } else if text.contains("#AddPortMapping") {
                    assert_eq!(value("NewInternalClient"), ip(211).to_string());
                    let (outside, inside) = (value("NewExternalPort"), value("NewInternalPort"));
                    if errors.is_empty() { opened(outside.parse().unwrap(), inside.parse().unwrap()); log.lock().unwrap().push(format!("open {outside} lease {}", value("NewLeaseDuration"))); page = "<ok/>".into(); }
                    else { let e = errors.remove(0); log.lock().unwrap().push(format!("error {e} for {outside}")); (code, page) = (500, format!("<s:Fault><detail><UPnPError><errorCode>{e}</errorCode></UPnPError></detail></s:Fault>")); }
                } else if text.contains("#DeletePortMapping") { opened(value("NewExternalPort").parse().unwrap(), 0); log.lock().unwrap().push(format!("close {}", value("NewExternalPort"))); page = "<ok/>".into(); }
                else { code = 404; }
                let body = if moods.chunked { let (a, b) = page.split_at(page.len() / 2); format!("{:x}\r\n{a}\r\n{:x}\r\n{b}\r\n0\r\n\r\n", a.len(), b.len()) } else { page.clone() };
                let head = if moods.chunked { "Transfer-Encoding: chunked".into() } else { format!("Content-Length: {}", page.len()) };
                std::thread::sleep(moods.slow);
                let _ = s.write_all(format!("HTTP/1.1 {code} X\r\n{head}\r\nContent-Type: text/xml\r\n\r\n{body}").as_bytes());
            }
        });
        b
    }
    pub fn log(&self) -> Vec<String> { self.log.lock().unwrap().clone() }
}
impl Drop for Butler { fn drop(&mut self) { self.stop.store(true, Relaxed); let _ = UdpSocket::bind((ip(210), 0)).and_then(|s| s.send_to(&[], (ip(210), self.port))); } }
