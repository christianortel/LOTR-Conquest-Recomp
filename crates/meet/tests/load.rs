//! What one server can carry: the real program, with matches whose packets all go
//! through it. Takes a minute, so only on demand:
//! cargo test --release -p conquest-meet --test load -- --ignored --nocapture
use meet::client::{Client, Heard, Role, Status};
use meet::seal::{public_key, random};
use meet::words::{How, tag};
use std::net::{SocketAddr, UdpSocket};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Program(Child);
impl Program { fn new(port: &str) -> Self { Self(Command::new(env!("CARGO_BIN_EXE_conquest-meet")).args(["--address", "127.100.0.200", "--port", port, "--speed", "10000", "--quiet"]).stdout(Stdio::null()).spawn().unwrap()) } }
impl Drop for Program { fn drop(&mut self) { let _ = self.0.kill(); let _ = self.0.wait(); } }
/// Seconds of processor time so far, and megabytes of memory.
fn used(id: u32) -> (f64, f64) {
    let o = Command::new("powershell").args(["-NoProfile", "-Command", &format!("$p = Get-Process -Id {id}; '{{0}} {{1}}' -f $p.TotalProcessorTime.TotalMilliseconds, $p.PrivateMemorySize64")]).output().unwrap();
    let t = String::from_utf8_lossy(&o.stdout).replace(',', ".");
    let mut n = t.split_whitespace().map(|x| x.parse::<f64>().unwrap());
    (n.next().unwrap() / 1000.0, n.next().unwrap() / 1e6)
}
struct Player { socket: usize, c: Client, host: Option<usize>, channel: u32 }

#[test]
#[ignore]
fn how_much() {
    println!("matches guests  packets/s  Mbit/s out  lost     middle  99 %   processor  memory");
    for (n, matches) in [10usize, 50, 100, 200, 400].into_iter().enumerate() { run(23700 + n as u16, matches, 8, 0); }
    println!("the same with 50 matches while others flood the server, thousands of packets a second from 200 addresses:");
    for (n, thousands) in [20, 100].into_iter().enumerate() { run(23710 + n as u16, 50, 8, thousands); }
}
fn run(port: u16, matches: usize, guests: usize, flood: u64) {
    let program = Program::new(&port.to_string());
    let server: SocketAddr = format!("127.100.0.200:{port}").parse().unwrap();
    let start = Instant::now();
    let now = || 1_000_000 + start.elapsed().as_millis() as u64;
    let mut players: Vec<Player> = Vec::new();
    // Every match at an address of its own, all its players at one port of it.
    let sockets: Vec<UdpSocket> = (0..matches).map(|m| {
        let s = UdpSocket::bind((std::net::Ipv4Addr::new(127, 100, 10 + (m % 100) as u8, 1 + (m / 100) as u8), 0)).unwrap();
        s.set_nonblocking(true).unwrap();
        s
    }).collect();
    for m in 0..matches {
        let key: [u8; 32] = random();
        let host = players.len();
        players.push(Player { socket: m, c: Client::new(key, Role::Host { tags: vec![tag(&[1; 16])], public: None }), host: None, channel: 0 });
        for _ in 0..guests { players.push(Player { socket: m, c: Client::new(random(), Role::Guest { host: public_key(&key), tag: tag(&[1; 16]) }), host: Some(host), channel: 0 }); }
    }
    let per = guests + 1;
    let mut b = [0u8; 2048];
    // Everybody comes in, one after the other in each match.
    for turn in 0..per {
        loop {
            let mut waiting = 0;
            for m in 0..matches {
                let p = &mut players[m * per + turn];
                if p.c.status() == Status::Ready(How::Fine) { continue; }
                waiting += 1;
                p.c.tick(now());
                for out in p.c.take() { sockets[m].send_to(&out, server).unwrap(); }
                while let Ok((n, _)) = sockets[m].recv_from(&mut b) { p.c.heard(now(), &b[..n]); }
                for out in p.c.take() { sockets[m].send_to(&out, server).unwrap(); }
            }
            if waiting == 0 { break; }
            assert!(start.elapsed().as_secs() < 60, "{waiting} do not get in");
            std::thread::sleep(Duration::from_millis(2));
        }
    }
    // The hosts are told the whole numbers.
    let mut knock = [0u8; meet::KNOCK_LEN]; knock[0] = 1;
    for (m, s) in sockets.iter().enumerate() {
        while s.recv_from(&mut b).is_ok() {}
        for i in 1..per { let w = players[m * per + i].c.wrap(0, &knock).unwrap(); s.send_to(&w, server).unwrap(); let end = Instant::now() + Duration::from_secs(2); let c = loop { if let Ok((n, _)) = s.recv_from(&mut b) && let Heard::Packet { channel } = players[m * per].c.heard(now(), &b[..n]) { break channel; } assert!(Instant::now() < end); }; players[m * per + i].channel = c; }
    }
    for p in &players { if let Some(h) = p.host { let w = players[h].c.wrap(p.channel, &[2; 60]).unwrap(); sockets[p.socket].send_to(&w, server).unwrap(); } }
    std::thread::sleep(Duration::from_millis(100));
    for s in &sockets { while s.recv_from(&mut b).is_ok() {} }
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let over = stop.clone();
    let flooder = std::thread::spawn(move || {
        if flood == 0 { return 0; }
        let from: Vec<UdpSocket> = (1..=200u8).map(|n| UdpSocket::bind((std::net::Ipv4Addr::new(127, 100, 9, n), 0)).unwrap()).collect();
        let (t, mut n) = (Instant::now(), 0u64);
        while !over.load(std::sync::atomic::Ordering::Relaxed) {
            for _ in 0..2000 {
                if n >= t.elapsed().as_micros() as u64 * flood / 1000 { break; }
                // First words of the right form, openings that are nonsense, and stray game packets.
                let mut p = [n as u8; 128];
                p[0] = [32, 34, 37][(n % 3) as usize];
                let _ = from[(n % 200) as usize].send_to(&p, server);
                n += 1;
            }
            std::thread::yield_now();
        }
        (n as f32 / t.elapsed().as_secs_f32()) as u64
    });
    // As in a match: 25 packets a second of 320 bytes from the host to each guest
    // (8 KB/s) and 25 of 150 back.
    const SECONDS: f32 = 6.0;
    const RATE: f32 = 25.0;
    let (cpu, _) = used(program.0.id());
    let (t0, mut sent, mut got, mut bytes, mut rounds) = (Instant::now(), 0u64, 0u64, 0u64, 0u32);
    let mut delays: Vec<f32> = Vec::new();
    let total = players.len();
    let mut next = 0usize;
    let mut receive = |got: &mut u64, bytes: &mut u64| for s in &sockets {
        while let Ok((n, _)) = s.recv_from(&mut b) {
            if b[0] != meet::seal::RELAY || n < 60 { continue; }
            *got += 1;
            // With the head that every packet has on the line.
            *bytes += n as u64 + 28;
            delays.push(t0.elapsed().as_secs_f32() - f32::from_le_bytes(b[6..10].try_into().unwrap()));
        }
    };
    while t0.elapsed().as_secs_f32() < SECONDS {
        // Spread evenly over the time.
        let due = (t0.elapsed().as_secs_f32() * RATE * total as f32) as usize;
        let mut burst = 0;
        while next < due && burst < 64 {
            let i = next % total;
            if i == 0 { rounds += 1; }
            next += 1;
            burst += 1;
            let p = &players[i];
            let Some(h) = p.host else { continue };
            for (who, channel, len) in [(h, p.channel, 320), (i, 0, 150)] {
                let mut d = vec![4u8; len];
                d[1..5].copy_from_slice(&t0.elapsed().as_secs_f32().to_le_bytes());
                if sockets[p.socket].send_to(&players[who].c.wrap(channel, &d).unwrap(), server).is_ok() { sent += 1; }
            }
        }
        receive(&mut got, &mut bytes);
    }
    let took = t0.elapsed().as_secs_f32();
    let (cpu2, memory) = used(program.0.id());
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let flooded = flooder.join().unwrap();
    std::thread::sleep(Duration::from_millis(300));
    receive(&mut got, &mut bytes);
    delays.sort_by(f32::total_cmp);
    let at = |x: f32| delays[((delays.len() - 1) as f32 * x) as usize] * 1000.0;
    println!("{matches:7} {:6}  {:9.0}  {:10.1}  {:5.2} %  {:.2} ms  {:.2} ms   {:5.1} %  {memory:.0} MB   ({rounds} rounds, flood {flooded}/s)", matches * guests, got as f32 / took, bytes as f32 * 8.0 / took / 1e6, 100.0 * (sent - got) as f32 / sent as f32, at(0.5), at(0.99), (cpu2 - cpu) as f32 / took * 100.0);
}
