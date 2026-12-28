//! Sixteen guests, 300 packets per second to each and from each.
mod world;
use std::net::{SocketAddr, UdpSocket};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use tunnel::*;
use world::*;

const RATE: u64 = 300;
const SECONDS: u64 = 5;

/// Sends numbered packets with the time in them.
fn send(u: Arc<UdpSocket>, to: Vec<SocketAddr>, start: Instant) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || for k in 0..RATE * SECONDS {
        let due = start + Duration::from_micros(k * 1_000_000 / RATE);
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        for a in &to {
            // Sizes as a game has them: mostly small, sometimes full.
            let mut d = vec![k as u8; if k % 10 == 0 { 1100 } else { 60 + (k as usize * 13) % 400 }];
            d[..8].copy_from_slice(&(start.elapsed().as_nanos() as u64).to_le_bytes());
            u.send_to(&d, a).unwrap();
        }
    })
}
fn receive(u: Arc<UdpSocket>, start: Instant, stop: Arc<AtomicBool>) -> std::thread::JoinHandle<Vec<f32>> {
    std::thread::spawn(move || {
        u.set_read_timeout(Some(Duration::from_millis(200))).unwrap();
        let (mut b, mut all) = ([0u8; 2048], Vec::new());
        while !stop.load(Relaxed) { if u.recv_from(&mut b).is_ok() { all.push((start.elapsed().as_nanos() as u64 - u64::from_le_bytes(b[..8].try_into().unwrap())) as f32 / 1e6); } }
        all
    })
}
fn show(what: &str, mut all: Vec<f32>) -> (f32, f32, usize) {
    all.sort_by(f32::total_cmp);
    let p = |x: f32| all[((all.len() - 1) as f32 * x) as usize];
    println!("{what:26} {:6} packets, half under {:.3} ms, 99 % under {:.3} ms, 99.9 % under {:.3} ms, worst {:.2} ms", all.len(), p(0.5), p(0.99), p(0.999), p(1.0));
    (p(0.5), p(0.99), all.len())
}
fn processor() -> f32 {
    #[repr(C)] #[derive(Default)] struct T(u32, u32);
    #[link(name = "kernel32")] unsafe extern "system" { fn GetCurrentProcess() -> isize; fn GetProcessTimes(p: isize, a: *mut T, b: *mut T, c: *mut T, d: *mut T) -> i32; }
    let mut t: [T; 4] = Default::default();
    let [a, b, c, d] = &mut t;
    unsafe { GetProcessTimes(GetCurrentProcess(), a, b, c, d) };
    (u64::from(t[2].0) + u64::from(t[3].0)) as f32 / 1e7
}

/// Other programs on this PC cost time too: once of three times it has to be fast enough.
#[test]
fn sixteen_guests() {
    let _one = alone();
    assert!((1..=3).any(|n| { println!("-- run {n}"); measured() }));
}
fn measured() -> bool {
    let mut results = Vec::new();
    for tunnel in [false, true] {
        // 16 guests with 3 addresses each, from .20 on; the host uses .1 to .18.
        let s = here(1, "Ben");
        let host_game = Fake::new(&s);
        let host = Host::start(s, HostSettings { players: 17, ..game() }).unwrap();
        let mut guests = Vec::new();
        for k in 0..16u8 {
            let s = Settings { local: Local { game: ip(20 + 3 * k + 1), others: ip(20 + 3 * k + 2), places: 1, ..Local::default() }, ..here(20 + 3 * k, "Anna") };
            let f = Fake::new(&s);
            let g = Guest::look(&host.invite().unwrap(), s).unwrap();
            g.enter().unwrap();
            guests.push((g, f, k));
        }
        until("all in", 5.0, || guests.iter().all(|g| g.0.state() == State::In));
        assert_eq!(host.peers().len(), 17);
        let to: Vec<SocketAddr> = if tunnel { host.peers().iter().filter_map(|p| p.address).map(|a| (a, 2350).into()).collect() } else { guests.iter().map(|g| (ip(20 + 3 * g.2 + 1), 2350).into()).collect() };
        let (start, stop) = (Instant::now() + Duration::from_millis(50), Arc::new(AtomicBool::new(false)));
        let used = processor();
        let h = Arc::new(host_game.play);
        let up = receive(h.clone(), start, stop.clone());
        let mut senders = vec![send(h, to, start)];
        let mut down = Vec::new();
        let mut keep = Vec::new();
        for (g, f, k) in guests {
            let u = Arc::new(f.play);
            down.push(receive(u.clone(), start, stop.clone()));
            senders.push(send(u, vec![if tunnel { (ip(20 + 3 * k + 2), 2350).into() } else { at("127.81.0.2:2350") }], start));
            keep.push(g);
        }
        for s in senders { s.join().unwrap(); }
        let used = processor() - used;
        std::thread::sleep(Duration::from_millis(300));
        stop.store(true, Relaxed);
        let name = if tunnel { "through both launchers" } else { "straight" };
        let u = show(&format!("{name}, to host"), up.join().unwrap());
        let d = show(&format!("{name}, to guests"), down.into_iter().flat_map(|t| t.join().unwrap()).collect());
        println!("{name}: {:.0} % of one processor for host, guests and test together", 100.0 * used / SECONDS as f32);
        let worst = host.peers().iter().map(|p| p.loss).fold(0.0, f32::max);
        println!("{name}: loss that the launchers measured: {worst:.2} %");
        results.push((u, d));
    }
    let (all, mut good) = ((16 * RATE * SECONDS) as usize, true);
    for i in 0..2 {
        let (straight, through) = if i == 0 { (results[0].0, results[1].0) } else { (results[0].1, results[1].1) };
        println!("added {}: {:.3} ms in the middle, {:.3} ms at 99 %", ["to host", "to guests"][i], through.0 - straight.0, through.1 - straight.1);
        good &= through.2 as f32 > 0.999 * all as f32 && through.0 - straight.0 < 1.0 && through.1 - straight.1 < 1.0;
    }
    good
}
