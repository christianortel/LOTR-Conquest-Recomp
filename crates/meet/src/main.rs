//! The program: one UDP port, IPv4 and IPv6, nothing on the disk.
use meet::rules::Rules;
use meet::server::{Limits, Server};
use socket2::{Domain, Protocol, Socket, Type};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

const HELP: &str = "\
conquest-meet: the meeting server for Conquest Rust

It helps players find and reach each other. Start it without anything; it needs
one open UDP port and no other files.

  --port 2370          the UDP port to use
  --address 1.2.3.4    listen only on this address of this PC
  --speed 100          most traffic it passes along, in megabits per second
  --per-address 512    most launchers from one internet address; many homes can
                       share one. Of these a quarter may host.
  --blocked FILE       a text file with what you do not want on the server, one in
                       each line. You can change it at any time.
                         word gold              no public game with this in its name
                         address 203.0.113.7    nobody from there; also 2001:db8:7::/48
  --show-games         print the name and the address of each new public game
  --quiet              do not print the numbers every ten minutes
";

fn main() {
    let (mut port, mut address, mut speed, mut quiet) = (meet::PORT, None, 100.0f32, false);
    let (mut limits, mut blocked, mut show) = (Limits::default(), None, false);
    let mut words = std::env::args().skip(1);
    while let Some(w) = words.next() {
        let mut value = || words.next().unwrap_or_default();
        let ok = match w.as_str() {
            "--port" => value().parse().map(|p| port = p).is_ok(),
            "--address" => value().parse::<IpAddr>().map(|a| address = Some(a)).is_ok(),
            "--speed" => value().parse().is_ok_and(|s: f32| { speed = s; s > 0.0 }),
            "--per-address" => value().parse().is_ok_and(|n: u32| { (limits.talkers_per_address, limits.games_per_address, limits.listed_per_address) = (n, n.div_ceil(4), n.div_ceil(32)); n > 0 }),
            "--blocked" => { let f = value(); blocked = Some(f.clone()); !f.is_empty() }
            "--show-games" => { show = true; true }
            "--quiet" => { quiet = true; true }
            _ => false,
        };
        if !ok { eprint!("{HELP}"); std::process::exit(if w == "--help" { 0 } else { 2 }); }
    }
    let socket = match open(address, port) {
        Ok(s) => s,
        Err(e) => { eprintln!("The UDP port {port} cannot be used: {e}"); std::process::exit(1); }
    };
    println!("The meeting server runs on UDP port {port}. Players enter this PC's address and this port in their launcher. Stop it with Ctrl+C.");
    limits.all = speed * 125_000.0;
    run(&socket, limits, blocked, show, quiet);
}

fn open(address: Option<IpAddr>, port: u16) -> std::io::Result<UdpSocket> {
    let one = |at: IpAddr| {
        let s = Socket::new(Domain::for_address((at, port).into()), Type::DGRAM, Some(Protocol::UDP))?;
        // One socket for both kinds of address.
        if at == IpAddr::from(Ipv6Addr::UNSPECIFIED) { s.set_only_v6(false)?; }
        // Games send in bursts. The system may give less.
        let _ = s.set_recv_buffer_size(8 << 20);
        let _ = s.set_send_buffer_size(8 << 20);
        s.bind(&SocketAddr::new(at, port).into())?;
        Ok(UdpSocket::from(s))
    };
    match address { Some(a) => one(a), None => one(Ipv6Addr::UNSPECIFIED.into()).or_else(|_| one(Ipv4Addr::UNSPECIFIED.into())) }
}

/// The file with what is not wanted, read again when it was changed.
struct Blocked { file: String, seen: Option<Option<(std::time::SystemTime, u64)>> }
impl Blocked {
    fn look(&mut self) -> Option<Rules> {
        let now = std::fs::metadata(&self.file).ok().and_then(|m| Some((m.modified().ok()?, m.len())));
        if self.seen == Some(now) { return None; }
        // A file that is away for a moment, while an editor saves it, takes no rule back.
        let Some(text) = now.and_then(|_| std::fs::read(&self.file).ok()) else {
            if self.seen != Some(None) { println!("The file {} cannot be read. What was blocked stays blocked.", self.file); }
            self.seen = Some(None);
            return None;
        };
        self.seen = Some(now);
        let (rules, wrong) = Rules::read(&String::from_utf8_lossy(&text));
        println!("The file {} was read.", self.file);
        for n in wrong { println!("Line {n} of it is not understood: write \"word ...\" or \"address ...\"."); }
        Some(rules)
    }
}

/// The server also has something to do when nobody says anything. It wakes itself by an
/// empty packet and not by a time limit on receiving: Windows loses a packet that comes
/// just when such a wait ends.
fn wake(socket: &UdpSocket) {
    let (Ok(s), Ok(mut me)) = (socket.try_clone(), socket.local_addr()) else { return };
    if me.ip().is_unspecified() { me.set_ip(if me.is_ipv4() { Ipv4Addr::LOCALHOST.into() } else { Ipv6Addr::LOCALHOST.into() }); }
    std::thread::spawn(move || loop { std::thread::sleep(Duration::from_millis(500)); let _ = s.send_to(&[], me); });
}

fn run(socket: &UdpSocket, limits: Limits, blocked: Option<String>, show: bool, quiet: bool) {
    let both = socket.local_addr().is_ok_and(|a| a.is_ipv6());
    let mut server = Server::new(limits);
    let mut blocked = blocked.map(|file| Blocked { file, seen: None });
    let start = Instant::now();
    let (mut next, mut print, mut last) = (0, 0, None);
    // Room for the largest packet there can be: Windows calls a larger one than fits an error.
    let mut b = vec![0u8; 65_536];
    wake(socket);
    loop {
        let r = socket.recv_from(&mut b);
        let now = start.elapsed().as_millis() as u64;
        match r {
            // Only to wake up.
            Ok((0, _)) => {}
            Ok((n, from)) => server.packet(now, SocketAddr::new(from.ip().to_canonical(), from.port()), &b[..n], &mut |to, p| {
                let to = match to.ip() { IpAddr::V4(ip) if both => SocketAddr::new(ip.to_ipv6_mapped().into(), to.port()), _ => to };
                // What cannot be sent is lost, as on any line.
                let _ = socket.send_to(p, to);
            }),
            // Somebody an earlier packet went to is gone.
            Err(e) if matches!(e.kind(), std::io::ErrorKind::ConnectionReset | std::io::ErrorKind::Interrupted) => {}
            Err(_) => std::thread::sleep(Duration::from_millis(5)),
        }
        if now >= next {
            next = now + 1000;
            server.tick(now);
            if let Some(r) = blocked.as_mut().and_then(Blocked::look) { server.set_rules(now, r); }
            for (name, at) in server.new_games() { if show { println!("New public game: {:?} from {at}", name); } }
        }
        if !quiet && now >= print {
            print = now + 600_000;
            let c = server.counts();
            if last != Some(c) { println!("{:6} min: {} games ({} in the public list), {} guests; passed along {} MB in {} packets; {} refused", now / 60_000, c.games, c.listed, c.guests, c.bytes >> 20, c.passed, c.refused); }
            last = Some(c);
        }
    }
}
