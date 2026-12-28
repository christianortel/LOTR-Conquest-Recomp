//! The game's own LAN mode: plain UDP, port 2350 for the game and 2360 for the
//! search. Only this layer asks for a socket with the protocol number 17; the
//! EA library passes 0 or 1 and gets none, so nothing of it reaches a network.
//!
//! `CONQUEST_NET=127.0.0.1` opens these sockets on that address. The game only
//! ever talks to this PC: the launcher carries its packets to the others, and
//! gives each of them a loopback address of its own. Any other address is
//! refused, for opening as for sending. Further addresses in the list get what
//! the game calls out to the whole network when it searches.
//! Without the variable the connection to the other players can be in this program
//! itself (`connect_inside`): then packets go there by calls and no socket is opened
//! here. Without either the sockets are stand-ins that never receive anything.

use crate::{game, log, win::SetLastError};
use std::io::{ErrorKind, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

const FAILED: u32 = !0;
/// The numbers of sockets as the game sees them; the real ones are behind.
const FIRST: u32 = 0x5a50;
/// A socket of the game: the real one once it has an address, and who is at the
/// other end of its connections.
struct Socket { real: Option<Arc<UdpSocket>>, players: Vec<Player>, search: Option<bool> }
static OPEN: Mutex<[Option<Socket>; 8]> = Mutex::new([const { None }; 8]);

/// The connection in this program. Set before the game opens its first socket.
static INSIDE: OnceLock<Arc<tunnel::GamePort>> = OnceLock::new();
/// Lets the game talk to the connection library in this program, unless the switches
/// are against it (`online::mode`). Opens nothing by itself.
pub fn connect_inside() -> Option<Arc<tunnel::GamePort>> {
    if crate::online::mode() == crate::online::Mode::Off { return None; }
    Some(INSIDE.get_or_init(tunnel::GamePort::new).clone())
}
struct Net { own: Ipv4Addr, others: Vec<Ipv4Addr> }
fn net() -> Option<&'static Net> {
    static NET: OnceLock<Option<Net>> = OnceLock::new();
    NET.get_or_init(|| {
        let (net, refused) = parse(&std::env::var("CONQUEST_NET").ok()?);
        if !refused.is_empty() { log(format!("CONQUEST_NET: only addresses of this PC (127.x.x.x), not {refused}")); }
        match &net {
            Some(net) => log(format!("LAN mode on {}, search goes to {:?}", net.own, net.others)),
            None => log("CONQUEST_NET: the first address is not one of this PC, so there is no LAN mode"),
        }
        net
    }).as_ref()
}
fn parse(list: &str) -> (Option<Net>, String) {
    let (good, bad): (Vec<&str>, Vec<&str>) = list.split([',', ' ']).filter(|a| !a.is_empty()).partition(|a| a.parse::<Ipv4Addr>().is_ok_and(|a| a.is_loopback()));
    // The first one is the game's own: without it there is no network at all.
    let first = list.split([',', ' ']).find(|a| !a.is_empty());
    let own = first.filter(|a| good.first() == Some(a)).and_then(|a| a.parse().ok());
    (own.map(|own| Net { own, others: good[1..].iter().filter_map(|a| a.parse().ok()).collect() }), bad.join(", "))
}
/// Whether the game may open its LAN mode at all.
pub fn on_air() -> bool { INSIDE.get().is_some() || net().is_some() }
/// The game's port and the one of its search.
const PORTS: [u16; 2] = [2350, 2360];
/// Whether the game could open its sockets now; a guest needs only the first. It
/// does not look at an error of `bind` and would play on with nobody: so this has
/// to be asked before it opens them.
pub fn ports_free(host: bool) -> bool {
    net().is_none_or(|net| free(net.own, host))
}
fn free(own: Ipv4Addr, host: bool) -> bool {
    PORTS[..if host { 2 } else { 1 }].iter().all(|&p| UdpSocket::bind((own, p)).is_ok())
}

// ---- a player whose port changes ----

/// A search has this mark where the packets of a connection have its numbers
/// and flags: version (2 bytes), sender's number, receiver's number, flags.
const SEARCH: [u8; 4] = [0x0a, 0x23, 0xa4, 0xc1];
fn numbered(b: &[u8]) -> bool { b.len() >= 5 && !b[3..].starts_with(&SEARCH) }
/// By this side's number of a connection: the address the game has for the other
/// side, and where that player is now. The game goes by its own address for ever
/// and takes packets from another port for a stranger's, which they then are to
/// `mods::guard` too. So a player who comes from another port of the same address
/// (a router or relay gave him a new one) is followed there, and the game sees
/// the address it knows.
struct Player { number: u8, known: SocketAddrV4, now: SocketAddrV4 }
/// Where a packet of the game for `to` has to go.
fn route(players: &mut Vec<Player>, b: &[u8], to: SocketAddrV4) -> SocketAddrV4 {
    if !numbered(b) { return to; }
    match players.iter_mut().find(|p| p.number == b[2]) {
        Some(p) if p.known == to => p.now,
        // The game has given this number to somebody else.
        Some(p) => { (p.known, p.now) = (to, to); to }
        None => { players.push(Player { number: b[2], known: to, now: to }); to }
    }
}
/// Whom the game is told a packet is from.
fn origin(players: &mut [Player], b: &[u8], from: SocketAddrV4) -> SocketAddrV4 {
    if !numbered(b) { return from; }
    // Asking to be let in, bit 0, is for a number that is nobody's yet. If the game
    // was started again it asks from its old port: then the answer belongs there too.
    if b[4] & 1 != 0 {
        for p in players.iter_mut().filter(|p| p.known == from) { p.now = from; }
        return from;
    }
    let Some(p) = players.iter_mut().find(|p| p.number == b[3] && p.now.ip() == from.ip()) else { return from };
    if p.now != from {
        static TOLD: AtomicU32 = AtomicU32::new(0);
        if TOLD.fetch_add(1, Relaxed) < 20 { log(format!("LAN: the player at {} now sends from port {}", p.known, from.port())); }
        p.now = from;
    }
    p.known
}

// ---- what the game calls ----

fn slot(s: u32) -> Option<usize> { (FIRST..FIRST + 8).contains(&s).then(|| (s - FIRST) as usize) }
fn real(s: u32) -> Option<Arc<UdpSocket>> { OPEN.lock().unwrap()[slot(s)?].as_ref()?.real.clone() }
/// 0 if the game has this socket.
fn on(s: u32) -> u32 { if slot(s).is_some_and(|n| OPEN.lock().unwrap()[n].is_some()) { 0 } else { FAILED } }
/// Looks at the players of a socket.
fn players<T>(s: u32, f: impl FnOnce(&mut Vec<Player>) -> T) -> Option<T> { Some(f(&mut OPEN.lock().unwrap()[slot(s)?].as_mut()?.players)) }

/// An address as Windows writes it: family, port, address.
unsafe fn read(a: *const u8) -> SocketAddrV4 {
    let b = unsafe { core::slice::from_raw_parts(a, 8) };
    SocketAddrV4::new(Ipv4Addr::new(b[4], b[5], b[6], b[7]), u16::from_be_bytes([b[2], b[3]]))
}

unsafe fn write(a: *mut u8, l: *mut u32, from: SocketAddrV4) {
    let mut out = [0u8; 16];
    out[0] = 2;
    out[2..4].copy_from_slice(&from.port().to_be_bytes());
    out[4..8].copy_from_slice(&from.ip().octets());
    unsafe { core::ptr::copy_nonoverlapping(out.as_ptr(), a, 16); if !l.is_null() { *l = 16; } }
}

pub unsafe extern "system" fn socket(family: u32, kind: u32, protocol: u32) -> u32 {
    if (family, kind, protocol) != (2, 2, 17) { return FAILED; }
    let mut open = OPEN.lock().unwrap();
    let Some(n) = open.iter().position(Option::is_none) else { return FAILED };
    open[n] = Some(Socket { real: None, players: Vec::new(), search: None });
    FIRST + n as u32
}
/// WSACleanup of the EA library. Its WSAStartup was refused, so for Windows this would
/// be the end of the sockets here, which the port has opened itself.
pub unsafe extern "system" fn cleanup() -> u32 {
    unsafe { SetLastError(10093) }; // As without a WSAStartup.
    FAILED
}
pub unsafe extern "system" fn close(s: u32) -> u32 {
    let r = on(s);
    if let Some(n) = slot(s) { OPEN.lock().unwrap()[n] = None; }
    if r == 0 { note(format!("close {s:x}")); }
    r
}
pub unsafe extern "system" fn bind(s: u32, a: *const u8, _n: u32) -> u32 {
    if on(s) != 0 { return FAILED; }
    if let (Some(inside), Some(n)) = (INSIDE.get(), slot(s)) {
        let search = unsafe { read(a) }.port() == PORTS[1];
        inside.clear(search);
        if let Some(socket) = &mut OPEN.lock().unwrap()[n] { socket.search = Some(search); }
        return 0;
    }
    let (Some(net), Some(n)) = (net(), slot(s)) else { return 0 };
    // The game asks for every address the PC has. It gets only its own.
    let at = SocketAddrV4::new(net.own, unsafe { read(a) }.port());
    match UdpSocket::bind(at).and_then(|u| u.set_nonblocking(true).map(|_| u)) {
        Ok(u) => {
            log(format!("LAN socket on {at}"));
            if let Some(socket) = &mut OPEN.lock().unwrap()[n] { socket.real = Some(Arc::new(u)); }
            0
        }
        Err(e) => {
            log(format!("LAN socket on {at}: {e}"));
            unsafe { SetLastError(e.raw_os_error().unwrap_or(10048) as u32) };
            FAILED
        }
    }
}
/// Blocking and buffer sizes: Windows' defaults are what the game wants.
pub unsafe extern "system" fn control(s: u32, _c: u32, _v: u32) -> u32 { on(s) }
pub unsafe extern "system" fn option(s: u32, _l: u32, _o: u32, _v: u32, _n: u32) -> u32 { on(s) }
pub unsafe extern "system" fn send_to(s: u32, b: *const u8, n: u32, _f: u32, a: *const u8, _l: u32) -> u32 {
    if let Some(inside) = INSIDE.get() {
        if on(s) != 0 { return FAILED; }
        let (data, to) = unsafe { (core::slice::from_raw_parts(b, n as usize), read(a)) };
        let there = inside.send(to.port() == PORTS[1], *to.ip(), data);
        packet(s, if there { "->" } else { "-x" }, to.ip(), to.port(), data, None);
        return n;
    }
    let (Some(net), Some(u)) = (net(), real(s)) else { return if on(s) == 0 { n } else { FAILED } };
    let (data, to) = unsafe { (core::slice::from_raw_parts(b, n as usize), read(a)) };
    let all = to.ip().is_broadcast();
    let one = [*to.ip()];
    for ip in if all { &net.others[..] } else { &one } {
        if !ip.is_loopback() { outside(ip); continue; }
        let at = if all { SocketAddrV4::new(*ip, to.port()) } else { players(s, |p| route(p, data, to)).unwrap_or(to) };
        let r = u.send_to(data, at);
        packet(s, if all { "=>" } else { "->" }, at.ip(), at.port(), data, r.err());
    }
    // To the game a packet that was not sent is one that got lost.
    n
}
/// The game was given an address elsewhere, by a player or by another game's answer.
fn outside(ip: &Ipv4Addr) {
    static TOLD: AtomicU32 = AtomicU32::new(0);
    if TOLD.fetch_add(1, Relaxed) < 5 { log(format!("LAN: nothing is sent to {ip}: the game talks only to this PC (127.x.x.x)")); }
    note(format!("not sent to {ip}"));
}
pub unsafe extern "system" fn receive_from(s: u32, b: *mut u8, n: u32, _f: u32, a: *mut u8, l: *mut u32) -> u32 {
    let search = slot(s).and_then(|n| OPEN.lock().unwrap()[n].as_ref()?.search);
    if let (Some(inside), Some(search)) = (INSIDE.get(), search) {
        let data = unsafe { core::slice::from_raw_parts_mut(b, n as usize) };
        if let Some((got, from)) = inside.receive(search, data) {
            let port = PORTS[search as usize];
            unsafe { write(a, l, SocketAddrV4::new(from, port)); }
            packet(s, "<-", &from, port, &data[..got], None);
            return got as u32;
        }
    }
    if let Some(u) = real(s) {
        let data = unsafe { core::slice::from_raw_parts_mut(b, n as usize) };
        loop {
            match u.recv_from(data) {
                // The game stops reading for this frame at an empty packet.
                Ok((got, SocketAddr::V4(from))) if got > 0 => {
                    let from = players(s, |p| origin(p, &data[..got], from)).unwrap_or(from);
                    unsafe { write(a, l, from); }
                    packet(s, "<-", from.ip(), from.port(), &data[..got], None);
                    return got as u32;
                }
                Ok(_) => {}
                // An earlier packet found nobody at its address; that is no news about this one.
                Err(e) if e.kind() == ErrorKind::ConnectionReset => {}
                // Longer than any of the game's: Windows has thrown it away.
                Err(e) if e.raw_os_error() == Some(10040) => {}
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => { note(format!("receive: {e}")); break; }
            }
        }
    }
    unsafe { SetLastError(10035) }; // Nothing there yet.
    FAILED
}

/// With `CONQUEST_NET_LOG=<bytes>` every packet goes into user/net.txt.
fn packet(s: u32, way: &str, ip: &Ipv4Addr, port: u16, data: &[u8], error: Option<std::io::Error>) {
    static SHOW: OnceLock<Option<usize>> = OnceLock::new();
    let Some(show) = *SHOW.get_or_init(|| std::env::var("CONQUEST_NET_LOG").ok()?.parse().ok()) else { return };
    let hex: String = data.iter().take(show).map(|b| format!("{b:02x}")).collect();
    note(format!("{s:x} {way} {ip}:{port} {:4} {hex}{}", data.len(), error.map_or(String::new(), |e| format!(" FAILED {e}"))));
}
fn note(text: String) {
    static FILE: OnceLock<Option<Mutex<(Instant, std::fs::File)>>> = OnceLock::new();
    let file = FILE.get_or_init(|| {
        std::env::var_os("CONQUEST_NET_LOG")?;
        Some(Mutex::new((Instant::now(), std::fs::File::create(game().user.join("net.txt")).ok()?)))
    });
    let Some(file) = file else { return };
    let mut f = file.lock().unwrap();
    let t = f.0.elapsed().as_secs_f64();
    let _ = f.1.write_all(format!("{t:9.3} {text}\n").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The game with a host in the same program: its calls reach the library, which asks
    /// for the server list from the address that stands for all guests.
    #[test]
    fn the_connection_inside() {
        // Another test sets CONQUEST_QUIET for all of them; with an address it is on in any case.
        unsafe { std::env::set_var("CONQUEST_ONLINE", "127.114.18.1") };
        let inside = connect_inside().unwrap();
        assert!(on_air() && ports_free(true));
        let s = unsafe { socket(2, 2, 17) };
        let address = |port: u16, ip: [u8; 4]| { let mut a = [0u8; 16]; a[0] = 2; a[2..4].copy_from_slice(&port.to_be_bytes()); a[4..8].copy_from_slice(&ip); a };
        let (mut b, mut from, mut len) = ([0u8; 1100], [0u8; 16], 16);
        assert_eq!(unsafe { bind(s, address(2360, [0; 4]).as_ptr(), 16) }, 0);
        assert_eq!(unsafe { receive_from(s, b.as_mut_ptr(), 1100, 0, from.as_mut_ptr(), &mut len) }, FAILED);
        let set = tunnel::Settings { inside: Some(inside.clone()), ..tunnel::Settings::on_this_pc(Ipv4Addr::new(127, 114, 18, 1)) };
        let host = tunnel::Host::start(set, tunnel::HostSettings::default()).unwrap();
        let mut n = FAILED;
        for _ in 0..200 { n = unsafe { receive_from(s, b.as_mut_ptr(), 1100, 0, from.as_mut_ptr(), &mut len) }; if n != FAILED { break; } std::thread::sleep(std::time::Duration::from_millis(10)); }
        assert_eq!((n, &b[..7]), (23, &[0x0a, 0, 0, 0x0a, 0x23, 0xa4, 0xc1][..]));
        assert_eq!((from, len), (address(2360, [127, 114, 18, 19]), 16));
        // To everybody and to nobody: never an error for the game.
        assert_eq!(unsafe { send_to(s, ASKED.as_ptr(), 23, 0, address(2360, [255; 4]).as_ptr(), 16) }, 23);
        assert_eq!(unsafe { send_to(s, ASKED.as_ptr(), 23, 0, address(2360, [8, 8, 8, 8]).as_ptr(), 16) }, 23);
        host.stop();
        assert_eq!(unsafe { close(s) }, 0);
    }
    #[test]
    fn only_this_pc() {
        let own = |s: &str| parse(s).0.map(|n| (n.own.to_string(), n.others.len()));
        assert_eq!(own("127.0.0.1"), Some(("127.0.0.1".into(), 0)));
        assert_eq!(own("127.0.0.1, 127.0.0.2"), Some(("127.0.0.1".into(), 1)));
        assert_eq!(own("127.0.0.1,127.0.1.251"), Some(("127.0.0.1".into(), 1)));
        assert_eq!(own("127.0.0.1,192.168.1.4"), Some(("127.0.0.1".into(), 0)));
        for bad in ["", "0.0.0.0", "192.168.1.4,127.0.0.1", "255.255.255.255", "1", "on"] { assert_eq!(own(bad), None, "{bad}"); }
        assert_eq!(parse("10.0.0.1,127.0.0.1 8.8.8.8").1, "10.0.0.1, 8.8.8.8");
    }
    #[test]
    fn another_copy_holds_the_ports() {
        let own = Ipv4Addr::new(127, 108, 0, 9);
        assert!(free(own, true) && free(own, true), "asking must not keep them");
        let search = UdpSocket::bind((own, PORTS[1])).unwrap();
        assert!(free(own, false) && !free(own, true));
        drop(search);
        let game = UdpSocket::bind((own, PORTS[0])).unwrap();
        assert!(!free(own, false) && !free(own, true));
        // The launcher's own sockets are at other addresses of this PC.
        assert!(free(Ipv4Addr::new(127, 108, 0, 10), true));
        drop(game);
        assert!(free(own, true));
    }
    /// Packets of two copies of the game, as captured: a guest asks, the host lets
    /// him in as its number 1, the guest's first packet, a search, a goodbye.
    const WISH: [u8; 5] = [0x0a, 0, 0, 0, 0x01];
    const LET_IN: [u8; 10] = [0x0a, 0, 1, 0, 0x82, 0, 0xd0, 0x33, 0x74, 0x01];
    const FIRST: [u8; 13] = [0x0a, 0, 0, 1, 0x84, 0xef, 0x33, 0x74, 0x01, 0xd0, 0x33, 0x74, 0x01];
    const ASKED: [u8; 23] = [0x0a, 0, 0, 0x0a, 0x23, 0xa4, 0xc1, 0x30, 0x8e, 0x73, 0x39, 0x02, 0xe8, 0x46, 0x1e, 0x0e, 0xa1, 0xb3, 0x98, 0x0e, 0xa1, 0xb3, 0x98];
    const GOODBYE: [u8; 13] = [0x0a, 0, 0, 1, 0x40, 0, 0, 0, 0, 6, 0, 0, 0];
    fn at(a: &str) -> SocketAddrV4 { a.parse().unwrap() }
    #[test]
    fn a_player_with_another_port_stays() {
        let (guest, moved, other) = (at("127.0.1.1:2350"), at("127.0.1.1:40000"), at("127.0.1.2:2350"));
        let mut host = Vec::new();
        // Nobody is known before the game has sent him something.
        assert_eq!(origin(&mut host, &FIRST, moved), moved);
        assert_eq!(route(&mut host, &LET_IN, guest), guest);
        assert_eq!(origin(&mut host, &FIRST, guest), guest);
        // From another port he is the same player to the game, and gets his answers there.
        assert_eq!(origin(&mut host, &FIRST, moved), guest);
        assert_eq!(route(&mut host, &LET_IN, guest), moved);
        // Another address is not him: the game hears who it really is, and refuses.
        assert_eq!(origin(&mut host, &GOODBYE, other), other);
        assert_eq!(route(&mut host, &LET_IN, guest), moved);
        // A wish and a search are from whoever sent them.
        for b in [&WISH[..], &ASKED, &[0x0a, 0]] { assert_eq!(origin(&mut host, b, moved), moved); }
        assert_eq!(route(&mut host, &ASKED, other), other);
        assert_eq!(host.len(), 1);
        // He starts again on his first port, and gets the same number.
        assert_eq!(origin(&mut host, &WISH, guest), guest);
        assert_eq!(route(&mut host, &LET_IN, guest), guest);
        // Later the number belongs to another player.
        assert_eq!(route(&mut host, &LET_IN, other), other);
        assert_eq!(origin(&mut host, &FIRST, moved), moved);
        assert_eq!(origin(&mut host, &FIRST, other), other);
    }
}
