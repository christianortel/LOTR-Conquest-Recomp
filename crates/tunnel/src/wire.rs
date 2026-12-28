//! What carries packets between the PCs: UDP sockets.
use crate::meeting::{Meeting, channel};
use socket2::{Domain, Protocol, Socket, Type};
use std::io::{Error, ErrorKind, Result};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// Something that carries packets.
pub trait Wire: Send + Sync {
    fn send(&self, to: SocketAddr, data: &[u8]) -> Result<()>;
    /// Waits for a packet. An error means that the wire has ended.
    fn receive(&self, into: &mut [u8]) -> Result<(usize, SocketAddr)>;
    /// `receive` ends, also in other threads.
    fn close(&self);
    fn reaches(&self, to: SocketAddr) -> bool;
    /// The own port, as far as there is one.
    fn port(&self) -> u16;
    /// What has gone wrong since the last call, for a report: each kind once, without addresses.
    fn trouble(&self) -> Vec<String> { Vec::new() }
}

const ROOM: usize = 1 << 21;

/// What failed with which of Windows' numbers, and how many of these are told already.
type Failed = (Vec<(&'static str, i32)>, usize);
pub struct Udp { socket: UdpSocket, closed: AtomicBool, failed: Mutex<Failed> }
impl Udp {
    pub fn open(at: SocketAddr, room: usize) -> Result<Self> {
        let socket = Socket::new(Domain::for_address(at), Type::DGRAM, Some(Protocol::UDP))?;
        // IPv4 has a socket of its own.
        if at.is_ipv6() { socket.set_only_v6(true)?; }
        // Players send in bursts; a full buffer would lose packets.
        socket.set_recv_buffer_size(room)?;
        socket.set_send_buffer_size(room)?;
        // Home search asks a whole network at once; Windows wants to know that.
        if at.is_ipv4() { socket.set_broadcast(true)?; }
        socket.bind(&at.into())?;
        Ok(Self { socket: socket.into(), closed: AtomicBool::new(false), failed: Mutex::default() })
    }
    fn note(&self, what: &'static str, e: &Error) {
        let (mut f, new) = (self.failed.lock().unwrap(), (what, e.raw_os_error().unwrap_or(0)));
        if f.0.len() < 10 && !f.0.contains(&new) { f.0.push(new); }
    }
    pub fn address(&self) -> SocketAddr { self.socket.local_addr().unwrap_or(SocketAddr::from(([0, 0, 0, 0], 0))) }
}
/// Windows reports by them that an earlier packet found nobody, or that this one is
/// larger than any of ours: no news about the socket itself.
fn harmless(e: &Error) -> bool {
    matches!(e.kind(), ErrorKind::ConnectionReset | ErrorKind::ConnectionRefused | ErrorKind::Interrupted | ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable) || e.raw_os_error() == Some(10040) || e.raw_os_error() == Some(10052)
}
impl Wire for Udp {
    fn send(&self, to: SocketAddr, data: &[u8]) -> Result<()> { self.socket.send_to(data, to).map(|_| ()).inspect_err(|e| self.note("sending", e)) }
    fn receive(&self, into: &mut [u8]) -> Result<(usize, SocketAddr)> {
        let mut bad = 0u64;
        loop {
            let r = self.socket.recv_from(into);
            if self.closed.load(Relaxed) { return Err(ErrorKind::ConnectionAborted.into()); }
            match r {
                Ok(r) => return Ok(r),
                Err(e) if harmless(&e) => {}
                // While the PC sleeps or changes its network this may go on for a while.
                // Giving up would end the game without a word; just do not hurry.
                Err(e) => { self.note("receiving", &e); bad += 1; std::thread::sleep(std::time::Duration::from_millis((bad * 5).min(250))); }
            }
        }
    }
    fn close(&self) {
        self.closed.store(true, Relaxed);
        // An empty packet from this PC to itself wakes `receive`. The port may be
        // the game's on 127.0.0.1, so it goes to an address that nobody has.
        let mut me = self.address();
        let (from, free): (IpAddr, IpAddr) = if me.is_ipv4() { (Ipv4Addr::LOCALHOST.into(), Ipv4Addr::new(127, 86, 86, 86).into()) } else { (Ipv6Addr::LOCALHOST.into(), Ipv6Addr::LOCALHOST.into()) };
        // A socket on one of this PC's outer addresses hears only from there.
        let from = if me.ip().is_unspecified() { me.set_ip(free); from } else { me.ip() };
        if let Ok(s) = UdpSocket::bind((from, 0)) { let _ = s.send_to(&[], me); }
    }
    fn reaches(&self, to: SocketAddr) -> bool { self.address().is_ipv4() == to.is_ipv4() }
    fn port(&self) -> u16 { self.address().port() }
    fn trouble(&self) -> Vec<String> {
        let mut f = self.failed.lock().unwrap();
        let from = f.1;
        f.1 = f.0.len();
        f.0[from..].iter().map(|(what, n)| format!("{what} fails: Windows error {n}")).collect()
    }
}

/// All wires of this PC together.
#[derive(Clone)]
pub struct Wires(pub Vec<Arc<dyn Wire>>, /** Another way: by the meeting server. */ pub Option<Arc<Meeting>>);
impl Wires {
    /// A failed packet is a lost packet: whoever sends it sends again or notices the silence.
    pub fn send(&self, to: SocketAddr, data: &[u8]) -> bool {
        if let Some(c) = channel(to) { return self.1.as_ref().is_some_and(|m| m.relay(&self.0, c, data)); }
        self.0.iter().filter(|w| w.reaches(to)).any(|w| w.send(to, data).is_ok())
    }
    pub fn trouble(&self) -> Vec<String> { self.0.iter().flat_map(|w| w.trouble()).collect() }
    pub fn close(&self) { for w in &self.0 { w.close(); } if let Some(m) = &self.1 { m.close(); } }
    pub fn port(&self) -> u16 { self.0.first().map_or(0, |w| w.port()) }

    pub fn open(outside: &crate::Outside, port: u16, tries: u16) -> std::result::Result<Self, crate::Problem> {
        use crate::Outside::*;
        let first: IpAddr = match outside {
            Through(wires) => return Ok(Self(wires.clone(), None)),
            Only(ip) => *ip,
            Everywhere => Ipv4Addr::UNSPECIFIED.into(),
        };
        let mut last = None;
        for port in port..=port.saturating_add(tries) {
            match Udp::open(SocketAddr::new(first, port), ROOM) {
                Ok(v4) => {
                    let port = v4.port();
                    let mut all: Vec<Arc<dyn Wire>> = vec![Arc::new(v4)];
                    // A PC without IPv6 has only the other one.
                    if matches!(outside, Everywhere) && let Ok(v6) = Udp::open(SocketAddr::new(Ipv6Addr::UNSPECIFIED.into(), port), ROOM) { all.push(Arc::new(v6)); }
                    return Ok(Self(all, None));
                }
                Err(e) => last = Some(e),
            }
        }
        let e = last.unwrap();
        // 10013: another program has the port for itself.
        Err(if e.kind() == ErrorKind::AddrInUse || e.raw_os_error() == Some(10013) { crate::Problem::PortInUse(port) } else { crate::Problem::Other(format!("Windows gives no connection: {e}")) })
    }
}

#[test]
fn trouble_is_told_once() {
    let u = Udp::open(([127, 81, 0, 240], 0).into(), 1 << 16).unwrap();
    assert!(u.trouble().is_empty());
    // Larger than any packet can be: Windows refuses it.
    let huge = || u.send(u.address(), &[0; 70_000]).is_err();
    for _ in 0..5 { assert!(huge()); }
    let t = u.trouble();
    assert!(t.len() == 1 && t[0] == "sending fails: Windows error 10040", "{t:?}");
    assert!(huge() && u.trouble().is_empty());
}
