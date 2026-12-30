//! `"Conquest Launcher.exe" --connection-test <file>`: tries, without a window and
//! without the game, the ways a friend would take to this PC, and writes what it
//! found into the file. The router is asked to open the port and is closed again
//! at the end, exactly as when hosting. Addresses are shortened in the file.

use crate::lock::{self, Mode};
use std::fmt::Write as _;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tunnel::{Game, Guest, Host, HostSettings, Invite, Local, Settings, State};

/// Enough of an address to tell the kinds apart, not enough to find the PC.
fn short(a: &SocketAddr) -> String {
    match a.ip() {
        IpAddr::V4(v) => format!("{}.{}.x.x port {}", v.octets()[0], v.octets()[1], a.port()),
        IpAddr::V6(v) => format!("{:x}:{:x}:… port {}", v.segments()[0], v.segments()[1], a.port()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind { ThisPc, Home, Shared, Internet, Internet6 }

pub fn kind(ip: IpAddr) -> Kind {
    match ip {
        IpAddr::V4(v) if v.is_loopback() => Kind::ThisPc,
        IpAddr::V4(v) if v.is_private() || v.is_link_local() => Kind::Home,
        // 100.64.0.0/10: one address of the provider for many customers.
        IpAddr::V4(v) if v.octets()[0] == 100 && v.octets()[1] & 0xc0 == 64 => Kind::Shared,
        IpAddr::V4(_) => Kind::Internet,
        IpAddr::V6(v) if v.is_loopback() => Kind::ThisPc,
        IpAddr::V6(v) if v.segments()[0] & 0xffc0 == 0xfe80 || v.segments()[0] & 0xfe00 == 0xfc00 => Kind::Home,
        IpAddr::V6(_) => Kind::Internet6,
    }
}

fn words(k: Kind) -> &'static str {
    match k {
        Kind::ThisPc => "this PC",
        Kind::Home => "home network",
        Kind::Shared => "shared by the provider",
        Kind::Internet => "internet",
        Kind::Internet6 => "internet, newer kind of address (IPv6)",
    }
}

/// The game's side stays on addresses that no game uses: only the way between
/// the PCs is tried here.
fn local(n: u8) -> Local {
    Local { game: Ipv4Addr::new(127, 109, n, 1), others: Ipv4Addr::new(127, 109, 100 + n, 1), places: 16, ..Local::default() }
}

/// One guest on this PC that knows only `addresses` of the host. In a test on this PC
/// (`lock.rs`) it takes the addresses behind those of the host; there is one at a time.
fn guest(invite: &Invite, addresses: Vec<SocketAddr>, n: u8, lock: Mode) -> String {
    let code = Invite { addresses, server: None, ..invite.clone() }.code();
    let base = if let Mode::Test(first) = lock { Settings::on_this_pc((u32::from(first) + 20 + u32::from(n % 2) * 20).into()) } else { Settings { local: local(n), ..Settings::default() } };
    let settings = Settings { name: format!("Test guest {n}"), version: crate::VERSION.into(), ..base };
    let start = Instant::now();
    let guest = match Guest::look(&code, settings) {
        Ok(g) => g,
        Err(p) => return format!("could not start: {p}"),
    };
    let mut entered = false;
    let result = loop {
        match guest.state() {
            State::Found if !entered => {
                entered = true;
                if let Err(p) = guest.enter() { break format!("the host answered, but entering failed: {p}"); }
            }
            State::In => {
                let delay = guest.found().and_then(|f| f.delay).map_or("not measured".to_string(), |d| format!("{d} ms"));
                break format!("WORKS: in after {} ms, there and back {delay}", start.elapsed().as_millis());
            }
            State::Ended(p) => break format!("ended: {p}"),
            _ => {}
        }
        if start.elapsed() > Duration::from_secs(12) { break format!("NO ANSWER within 12 seconds (last state: {:?})", guest.state()); }
        std::thread::sleep(Duration::from_millis(50));
    };
    guest.stop();
    result
}

/// A question to a public address-check server (STUN, RFC 5389), sent from the
/// port that friends would come in by: 20 bytes, no name, nothing of the game.
fn question(id: &[u8; 12]) -> [u8; 20] {
    let mut q = [0u8; 20];
    q[..2].copy_from_slice(&0x0001u16.to_be_bytes());
    q[4..8].copy_from_slice(&0x2112_A442u32.to_be_bytes());
    q[8..].copy_from_slice(id);
    q
}

/// The address the server saw, from its answer.
pub fn seen(answer: &[u8], id: &[u8; 12]) -> Option<SocketAddr> {
    if answer.len() < 20 || answer[..2] != 0x0101u16.to_be_bytes() || answer[8..20] != id[..] { return None; }
    let mut rest = &answer[20..];
    let mut plain = None;
    while rest.len() >= 4 {
        let (kind, len) = (u16::from_be_bytes([rest[0], rest[1]]), u16::from_be_bytes([rest[2], rest[3]]) as usize);
        let value = rest.get(4..4 + len)?;
        if (kind == 0x0020 || kind == 0x0001) && len >= 8 && value[1] == 1 {
            let (mut port, mut ip) = (u16::from_be_bytes([value[2], value[3]]), u32::from_be_bytes([value[4], value[5], value[6], value[7]]));
            if kind == 0x0020 { port ^= 0x2112; ip ^= 0x2112_A442; }
            let a = SocketAddr::new(Ipv4Addr::from(ip).into(), port);
            if kind == 0x0020 { return Some(a); }
            plain = Some(a);
        }
        rest = rest.get(4 + (len + 3) / 4 * 4..).unwrap_or(&[]);
    }
    plain
}

/// Opens the port at the router as hosting does, asks the server from that port
/// which address and port it sees, and closes the port again.
fn outside(server: &str) -> String {
    use std::net::{ToSocketAddrs, UdpSocket};
    let mut out = String::new();
    let Some(to) = server.to_socket_addrs().ok().and_then(|mut a| a.find(|a| a.is_ipv4())) else { return format!("address check: the server {server} was not found"); };
    let socket = match UdpSocket::bind((Ipv4Addr::UNSPECIFIED, tunnel::PORT)).or_else(|_| UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))) {
        Ok(s) => s,
        Err(e) => return format!("address check: no port could be opened on this PC: {e}"),
    };
    let port = socket.local_addr().map(|a| a.port()).unwrap_or(0);
    let until = Instant::now() + Duration::from_secs(4);
    let over = move || Instant::now() > until;
    let mut open = None;
    for mut way in tunnel::RouterPlace::default().ways() {
        if !way.look(&over) { continue; }
        match way.open(port) {
            Ok(o) => { let _ = write!(out, "address check: {} opened port {port}; the router says friends reach this PC at: {}\r\n", way.name(), o.addresses.iter().map(short).collect::<Vec<_>>().join(", ")); open = Some((way, o)); break; }
            Err(c) => { let _ = write!(out, "address check: {} did not open the port (router's own address: {})\r\n", way.name(), c.outside.map_or("not told".to_string(), |a| short(&SocketAddr::new(a.into(), 0)))); }
        }
    }
    let id: [u8; 12] = { let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos()); let mut i = [0u8; 12]; i.copy_from_slice(&(t ^ (std::process::id() as u128) << 64).to_le_bytes()[..12]); i };
    let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
    let mut answer = None;
    for _ in 0..3 {
        if socket.send_to(&question(&id), to).is_err() { break; }
        let mut b = [0u8; 512];
        // Only an answer of the server itself counts.
        match socket.recv_from(&mut b) { Ok((n, from)) if from == to => { answer = seen(&b[..n], &id); if answer.is_some() { break; } } _ => {} }
    }
    match answer {
        None => { let _ = write!(out, "address check: the server did not answer\r\n"); }
        Some(a) => {
            let told: Vec<SocketAddr> = open.as_ref().map(|(_, o)| o.addresses.clone()).unwrap_or_default();
            let same_address = told.iter().any(|t| t.ip() == a.ip());
            let same_port = told.iter().any(|t| t.ip() == a.ip() && t.port() == a.port());
            let _ = write!(out, "address check: the internet sees this PC as {} ({})\r\n", short(&a), words(kind(a.ip())));
            let _ = write!(out, "address check: {}\r\n", if told.is_empty() { "the router opened nothing, so there is nothing to compare" }
                else if same_port { "SAME address and SAME port as the router says: the way from outside leads to this PC" }
                else if same_address { "SAME address as the router says, but another port for outgoing packets: the address is this line's own; whether the opened port lets strangers in is not shown by this" }
                else { "DIFFERENT address than the router says: there is a second router or a shared line in between, and the opened port does not help" });
        }
    }
    if let Some((mut way, _)) = open { way.close(); let _ = write!(out, "address check: the port is closed again\r\n"); }
    out.trim_end().to_string()
}

/// Tries the meeting server as three players would: one opens a public game and hides his address,
/// one reads the list, one joins the game from the list. So everything has to go through the server.
/// The game is in the list for a few seconds, with a version that nobody has.
fn meeting(server: &str, lock: Mode) -> String {
    let start = Instant::now();
    let side = |n: u8, name: &str| {
        let base = if let Mode::Test(first) = lock { Settings::on_this_pc((u32::from(first) + u32::from(n) * 20).into()) } else { Settings { local: local(n), ..Settings::default() } };
        Settings { name: name.into(), version: "test".into(), ..base }
    };
    let name = format!("Connection test {}", std::process::id());
    let game = Game { name: name.clone(), map: "Moria".into(), mode: "conquest".into(), ..Default::default() };
    let host = match Host::start(side(0, "Test host"), HostSettings { game, players: 4, ask_router: false, public: true, meet: Some(tunnel::Meet { server: server.into(), hide: true }), ..Default::default() }) {
        Ok(h) => h,
        Err(p) => return format!("meeting server: the host part could not start: {p}"),
    };
    let list = match tunnel::Public::look(side(1, "Test reader"), server) { Ok(l) => l, Err(p) => return format!("meeting server: the list could not be asked for: {p}") };
    let mut out = String::new();
    let found = loop {
        if let Some(g) = list.games().into_iter().find(|g| g.game.name == name) { break Some(g); }
        if start.elapsed() > Duration::from_secs(20) { break None; }
        std::thread::sleep(Duration::from_millis(50));
    };
    let _ = write!(out, "meeting server: {}\r\n", match list.answers() { Some(true) => "it answers", Some(false) if list.other_version() => "it needs another version", Some(false) => "NO ANSWER", None => "NO ANSWER yet" });
    match found.map(|g| Invite::read(&g.invite)) {
        None => { let _ = write!(out, "meeting server: the public game was NOT in the list within 20 seconds"); }
        Some(Err(_)) => { let _ = write!(out, "meeting server: the invite from the list could not be read"); }
        Some(Ok(invite)) => {
            let _ = write!(out, "meeting server: the public game was in the list after {} ms; addresses of the host in it: {}\r\n", start.elapsed().as_millis(), invite.addresses.len());
            let _ = write!(out, "meeting server: a guest from the list: {}", through(&invite, side(2, "Test guest")));
        }
    }
    host.stop();
    out
}
/// Joins with this invite, as it is, and stays for a moment: is it carried by the server?
fn through(invite: &Invite, settings: Settings) -> String {
    let start = Instant::now();
    let guest = match Guest::look(&invite.code(), settings) { Ok(g) => g, Err(p) => return format!("could not start: {p}") };
    let mut inside: Option<Instant> = None;
    let result = loop {
        match guest.state() {
            State::Found => if let Err(p) = guest.enter() { break format!("the host answered, but entering failed: {p}"); },
            State::In => {
                let since = *inside.get_or_insert_with(Instant::now);
                if since.elapsed() > Duration::from_secs(5) {
                    let f = guest.found();
                    break format!("WORKS: in after {} ms and still there 5 seconds later, {}, there and back {}", (since - start).as_millis(),
                        if f.as_ref().is_some_and(|f| f.road == Some(tunnel::Road::Relayed)) { "through the server" } else { "NOT through the server" }, f.and_then(|f| f.delay).map_or("not measured".into(), |d| format!("{d} ms")));
                }
            }
            State::Ended(p) => break format!("ended: {p}"),
            _ => {}
        }
        if start.elapsed() > Duration::from_secs(25) { break format!("NO ANSWER within 25 seconds (last state: {:?})", guest.state()); }
        std::thread::sleep(Duration::from_millis(50));
    };
    guest.stop();
    result
}

pub fn run(file: &Path, check_with: Option<String>) { try_out(file, check_with, lock::mode()) }
fn try_out(file: &Path, check_with: Option<String>, lock: Mode) {
    let begin = Instant::now();
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let log = lines.clone();
    let mut out = format!("Connection test of Conquest Launcher {}\r\n", crate::VERSION);
    if lock == Mode::Off { let _ = std::fs::write(file, out + "This is a test run that may not use the network (CONQUEST_ONLINE, CONQUEST_QUIET). Nothing was tried.\r\n"); return; }
    // Only the meeting server: "meet:" and its address.
    if let Some(server) = check_with.as_deref().and_then(|c| c.strip_prefix("meet:")) {
        let _ = write!(out, "{}\r\n", if lock.may_ask(server) { meeting(server, lock) } else { "This test run may not ask this server.".into() });
        let _ = std::fs::write(file, out);
        return;
    }
    // The router and the server for the address check are never on this PC.
    if let Some(server) = check_with.filter(|_| lock == Mode::On) { let _ = write!(out, "{}\r\n", outside(&server)); let _ = std::fs::write(file, &out); }
    let save = |out: &str| { let _ = std::fs::write(file, out); };
    let base = if lock == Mode::On { Settings { local: local(0), ..Settings::default() } } else { lock.settings() };
    let settings = Settings {
        name: "Test host".into(), version: crate::VERSION.into(),
        log: Some(Arc::new(move |s: &str| log.lock().unwrap().push(format!("{:6} ms  {s}", begin.elapsed().as_millis())))),
        ..base
    };
    let game = Game { name: "Connection test".into(), map: String::new(), mode: String::new(), ..Default::default() };
    let host = match Host::start(settings, HostSettings { game, players: 4, at_home: false, ..Default::default() }) {
        Ok(h) => h,
        Err(p) => { let _ = write!(out, "The host part could not start: {p}\r\n"); save(&out); return; }
    };
    let _ = write!(out, "listening on port {}\r\n", host.port());
    save(&out);
    // The invite exists once the router has answered or has had its time.
    let invite = loop {
        if let Some(i) = host.invite() { break Some(i); }
        if begin.elapsed() > Duration::from_secs(25) { break None; }
        std::thread::sleep(Duration::from_millis(100));
    };
    let reach = host.reach();
    let _ = write!(out, "after {} ms: {:?}: {} | {}\r\n", begin.elapsed().as_millis(), reach, reach.title(), reach.text());
    match invite.as_deref().map(Invite::read) {
        None => { let _ = write!(out, "no invite within 25 seconds\r\n"); }
        Some(Err(_)) => { let _ = write!(out, "the invite could not be read back\r\n"); }
        Some(Ok(invite)) => {
            let _ = write!(out, "ways in the invite, in its order:\r\n");
            for a in &invite.addresses { let _ = write!(out, "  {} ({})\r\n", short(a), words(kind(a.ip()))); }
            save(&out);
            let _ = write!(out, "a guest with the whole invite: {}\r\n", guest(&invite, invite.addresses.clone(), 1, lock));
            save(&out);
            for (n, k) in [Kind::Home, Kind::Shared, Kind::Internet, Kind::Internet6].into_iter().enumerate() {
                let only: Vec<SocketAddr> = invite.addresses.iter().copied().filter(|a| kind(a.ip()) == k).collect();
                if only.is_empty() { let _ = write!(out, "{}: no such way in the invite\r\n", words(k)); continue; }
                let _ = write!(out, "a guest that knows only the way \"{}\" ({} of them): {}\r\n", words(k), only.len(), guest(&invite, only, 2 + n as u8, lock));
                save(&out);
            }
            let reach = host.reach();
            let _ = write!(out, "at the end: {:?}: {} | players seen by the host: {}\r\n", reach, reach.title(), host.peers().len());
        }
    }
    save(&out);
    host.stop();
    let _ = write!(out, "closed after {} ms; the router was asked to close the port again\r\n\r\nwhat the connection noted:\r\n", begin.elapsed().as_millis());
    for l in lines.lock().unwrap().iter() { let _ = write!(out, "{l}\r\n"); }
    save(&out);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_of_addresses() {
        let k = |a: &str| kind(a.parse().unwrap());
        assert_eq!(k("127.0.0.1"), Kind::ThisPc);
        assert_eq!(k("192.168.1.20"), Kind::Home);
        assert_eq!(k("10.0.0.5"), Kind::Home);
        assert_eq!(k("169.254.3.4"), Kind::Home);
        assert_eq!(k("100.64.0.1"), Kind::Shared);
        assert_eq!(k("100.127.255.254"), Kind::Shared);
        assert_eq!(k("100.128.0.1"), Kind::Internet);
        assert_eq!(k("8.8.8.8"), Kind::Internet);
        assert_eq!(k("fe80::1"), Kind::Home);
        assert_eq!(k("fd12::1"), Kind::Home);
        assert_eq!(k("2001:db8::1"), Kind::Internet6);
        assert_eq!(short(&"203.0.113.77:2350".parse().unwrap()), "203.0.x.x port 2350");
    }

    /// In a test run (`lock.rs`) nothing leaves this PC, also not for the address check.
    #[test]
    fn a_locked_check() {
        let file = crate::tests::folder("check").join("out.txt");
        let run = |lock| { try_out(&file, Some("stun.example.org:3478".into()), lock); std::fs::read_to_string(&file).unwrap() };
        let off = run(Mode::Off);
        assert!(off.contains("Nothing was tried") && off.lines().count() == 2, "{off}");
        let test = run(Mode::Test(Ipv4Addr::new(127, 82, 17, 1)));
        assert!(!test.contains("address check") && test.contains("a guest with the whole invite: WORKS") && !test.contains("not start"), "{test}");
    }

    /// With a meeting server on this PC, and without asking one somewhere else.
    #[test]
    fn the_meeting_server() {
        let file = crate::tests::folder("check-meeting").join("out.txt");
        let lock = Mode::Test(Ipv4Addr::new(127, 82, 18, 1));
        let run = |server: &str| { try_out(&file, Some(format!("meet:{server}")), lock); std::fs::read_to_string(&file).unwrap() };
        assert!(run("meet.example.org").contains("may not ask"));
        let socket = std::net::UdpSocket::bind("127.82.18.100:0").unwrap();
        let at = socket.local_addr().unwrap().to_string();
        std::thread::spawn(move || {
            let (mut s, start, mut b) = (meet::server::Server::default(), Instant::now(), [0u8; 2048]);
            let _ = socket.set_read_timeout(Some(Duration::from_millis(20)));
            loop {
                let now = start.elapsed().as_millis() as u64;
                if let Ok((n, from)) = socket.recv_from(&mut b) { s.packet(now, from, &b[..n], &mut |to, p| { let _ = socket.send_to(p, to); }); }
                s.tick(now);
            }
        });
        let test = run(&at);
        assert!(test.contains("it answers") && test.contains("addresses of the host in it: 0") && test.contains("guest from the list: WORKS") && test.contains(", through the server"), "{test}");
    }

    #[test]
    fn reads_the_address_check_answer() {
        // The example answer of RFC 5769: 192.0.2.1 port 32853.
        let id = [0xb7, 0xe7, 0xa7, 0x01, 0xbc, 0x34, 0xd6, 0x86, 0xfa, 0x87, 0xdf, 0xae];
        let mut a = vec![0x01, 0x01, 0x00, 0x0c, 0x21, 0x12, 0xa4, 0x42];
        a.extend_from_slice(&id);
        a.extend_from_slice(&[0x00, 0x20, 0x00, 0x08, 0x00, 0x01, 0xa1, 0x47, 0xe1, 0x12, 0xa6, 0x43]);
        assert_eq!(seen(&a, &id), Some("192.0.2.1:32853".parse().unwrap()));
        assert_eq!(seen(&a, &[0; 12]), None);
        assert_eq!(seen(&a[..25], &id), None);
        assert_eq!(question(&id)[..8], [0, 1, 0, 0, 0x21, 0x12, 0xa4, 0x42]);
    }
}
