//! The program itself: starts, answers, and says what is wrong with its words.
use meet::client::{Client, Role, Status};
use meet::seal::random;
use meet::words::{How, Listed};
use std::io::Read;
use std::net::UdpSocket;
use std::process::{Command, Stdio};
use std::time::Duration;

#[test]
fn starts_and_answers() {
    let exe = env!("CARGO_BIN_EXE_conquest-meet");
    let mut child = Command::new(exe).args(["--address", "127.100.0.201", "--port", "23790"]).stdout(Stdio::piped()).spawn().unwrap();
    let s = UdpSocket::bind("127.100.0.202:0").unwrap();
    s.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
    let mut c = Client::new(random(), Role::Reader);
    let mut b = [0u8; 2048];
    for k in 0..100u64 {
        c.tick(k * 100);
        for p in c.take() { let _ = s.send_to(&p, "127.100.0.201:23790"); }
        if let Ok((n, _)) = s.recv_from(&mut b) { c.heard(k * 100, &b[..n]); }
        if c.status() == Status::Ready(How::Fine) { break; }
    }
    let twice = Command::new(exe).args(["--address", "127.100.0.201", "--port", "23790"]).output().unwrap();
    child.kill().unwrap();
    let mut said = String::new();
    child.stdout.take().unwrap().read_to_string(&mut said).unwrap();
    let _ = child.wait();
    println!("{said}{}", String::from_utf8_lossy(&twice.stderr));
    assert_eq!(c.status(), Status::Ready(How::Fine));
    assert!(said.contains("runs on UDP port 23790") && !twice.status.success());
    assert!(!Command::new(exe).arg("--nonsense").output().unwrap().status.success());
}

/// Windows calls a packet larger than the room for it an error; the program must not
/// pause at errors that anybody can cause.
#[test]
fn large_packets() {
    let exe = env!("CARGO_BIN_EXE_conquest-meet");
    let mut child = Command::new(exe).args(["--address", "127.100.0.203", "--port", "23791"]).stdout(Stdio::null()).spawn().unwrap();
    std::thread::sleep(Duration::from_millis(500));
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let s2 = stop.clone();
    let noise = std::thread::spawn(move || {
        let (s, big) = (UdpSocket::bind("127.100.0.204:0").unwrap(), vec![1u8; 9000]);
        let mut n = 0u32;
        while !s2.load(std::sync::atomic::Ordering::Relaxed) { for _ in 0..20 { let _ = s.send_to(&big, "127.100.0.203:23791"); n += 1; } std::thread::sleep(Duration::from_millis(5)); }
        n
    });
    std::thread::sleep(Duration::from_millis(1000));
    // With the system's timer 20 packets every 5 to 15 ms: over 1000 a second.
    let s = UdpSocket::bind("127.100.0.202:0").unwrap();
    s.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let (mut b, mut slowest, mut lost) = ([0u8; 2048], 0.0f32, 0);
    for _ in 0..20 {
        let number = random();
        let t = std::time::Instant::now();
        s.send_to(&meet::seal::hello(&number), "127.100.0.203:23791").unwrap();
        if s.recv_from(&mut b).is_ok() { slowest = slowest.max(t.elapsed().as_secs_f32() * 1000.0); } else { lost += 1; }
        std::thread::sleep(Duration::from_millis(20));
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let sent = noise.join().unwrap();
    child.kill().unwrap();
    let _ = child.wait();
    println!("{sent} packets of 9000 bytes: of 20 questions {lost} got no answer, the slowest answer after {slowest:.1} ms");
    // A packet may get lost in such a flood when the PC is busy; launchers ask again.
    assert!(lost <= 3 && slowest < 250.0);
}

/// The file with what is not wanted, changed while the program runs.
#[test]
fn the_blocked_file() {
    let file = std::env::temp_dir().join(format!("conquest-meet-blocked-{}.txt", std::process::id()));
    std::fs::write(&file, "# nothing yet\nrubbish\n").unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_conquest-meet")).args(["--address", "127.100.0.205", "--port", "23792", "--show-games", "--blocked"]).arg(&file).stdout(Stdio::piped()).spawn().unwrap();
    let s = UdpSocket::bind("127.100.0.206:0").unwrap();
    s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
    let game = Listed { name: "Buy G0LD".into(), map: "Moria".into(), mode: "con".into(), version: "1".into(), players: 1, places: 8, ..Listed::default() };
    let mut c = Client::new(random(), Role::Host { tags: vec![[1; 16]], public: Some(game) });
    let (start, mut b) = (std::time::Instant::now(), [0u8; 2048]);
    let mut until = |c: &mut Client, how: How| {
        let t = std::time::Instant::now();
        while c.status() != Status::Ready(how) {
            let now = start.elapsed().as_millis() as u64;
            c.tick(now);
            for p in c.take() { let _ = s.send_to(&p, "127.100.0.205:23792"); }
            if let Ok((n, _)) = s.recv_from(&mut b) { c.heard(now, &b[..n]); }
            if t.elapsed() > Duration::from_secs(12) { return false; }
        }
        true
    };
    let first = until(&mut c, How::Fine);
    std::fs::write(&file, "word gold\n").unwrap();
    let then = until(&mut c, How::Unlisted);
    // Away for a moment: what was blocked stays blocked.
    std::fs::remove_file(&file).unwrap();
    std::thread::sleep(Duration::from_millis(1700));
    child.kill().unwrap();
    let mut said = String::new();
    child.stdout.take().unwrap().read_to_string(&mut said).unwrap();
    let _ = child.wait();
    println!("{said}");
    assert!(first && then);
    for word in ["Line 2 of it is not understood", "New public game: \"Buy G0LD\" from 127.100.0.206", "stays blocked"] { assert!(said.contains(word), "{word}"); }
}
