//! Faults that two reviewers have found, so that they do not come back.
mod world;
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tunnel::*;
use world::*;

const HOST: &str = "203.0.113.10:2350";
/// One after the other; the sockets of the one before are free a moment after its end.
fn alone() -> std::sync::MutexGuard<'static, ()> { let one = world::alone(); std::thread::sleep(Duration::from_millis(300)); one }

/// Somebody in the home network answers the search with a short text that is no invite.
/// The search goes on, and finds the real game.
#[test]
fn a_false_answer_at_home() {
    let _one = alone();
    let host = Host::start(Settings { port: 23520, ..here(1, "Ben") }, HostSettings { at_home: true, ..game() }).unwrap();
    let liar = UdpSocket::bind((ip(212), 0)).unwrap();
    let to = liar.local_addr().unwrap();
    liar.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let home = Home::look(here(180, "Anna"), Some(vec![to])).unwrap();
    let mut b = [0; 2048];
    let (_, from) = liar.recv_from(&mut b).unwrap();
    let code = b"CONQUEST23.SW2";
    let answer = [&[7, 1][..], &b[2..10], &[1, b'x', 0, 0, 0, 1, 8, code.len() as u8], code].concat();
    liar.send_to(&answer, from).unwrap();
    std::thread::sleep(Duration::from_millis(100));
    // The real answer comes by the same way, passed on.
    let ask = UdpSocket::bind((ip(212), 0)).unwrap();
    ask.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    ask.send_to(&b[..400], (ip(1), host.port())).unwrap();
    let (n, _) = ask.recv_from(&mut b).unwrap();
    liar.send_to(&b[..n], from).unwrap();
    until("the real game", 2.0, || home.games().iter().any(|g| g.host == "Ben"));
}

/// One person with many launchers only looks at the game. The host sees nobody, and
/// friends must still get in.
#[test]
fn one_person_at_the_door() {
    let _one = alone();
    let w = World::new(Line::default());
    let pc = w.pc(HOST, None);
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { by_hand: Some(at(HOST)), players: 4, ..game() }).unwrap();
    let invite = host.invite().unwrap();
    let friend = |n: u8, name: &str| Guest::look(&invite, through(&w.pc(&format!("203.0.113.{}:50000", 90 + n), None), 20 + 20 * n, name)).unwrap();
    // She looks first and thinks about it.
    let anna = friend(0, "Anna");
    until("Anna sees it", 2.0, || anna.state() == State::Found);
    let crowd: Vec<_> = (0..20).map(|k| {
        let g = Guest::look(&invite, through(&w.pc(&format!("198.51.100.66:{}", 4000 + k), None), 100, "Eve")).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        g
    }).collect();
    std::thread::sleep(Duration::from_millis(500));
    let here = crowd.iter().filter(|g| g.state() == State::Found).count();
    println!("{here} of 20 are still there");
    let carl = friend(1, "Carl");
    until("Carl gets an answer", 3.0, || carl.state() != State::Looking);
    assert_eq!((anna.state(), carl.state()), (State::Found, State::Found));
    assert!(here <= 4);
    for g in [&anna, &carl] { g.enter().unwrap(); until("in", 3.0, || g.state() == State::In); }
    assert_eq!(host.peers().len(), 3);
}

/// Whoever waits for a place keeps it, however many others look from everywhere.
#[test]
fn waiting_for_a_place() {
    let _one = alone();
    let w = World::new(Line::default());
    let pc = w.pc(HOST, None);
    let host = Host::start(through(&pc, 1, "Ben"), HostSettings { by_hand: Some(at(HOST)), players: 2, ..game() }).unwrap();
    let invite = host.invite().unwrap();
    let friend = |n: u8, name: &str| Guest::look(&invite, through(&w.pc(&format!("203.0.113.{}:50000", 90 + n), None), 20 + 20 * n, name)).unwrap();
    let anna = friend(0, "Anna");
    anna.enter().unwrap();
    until("Anna is in", 3.0, || anna.state() == State::In);
    let carl = friend(1, "Carl");
    carl.enter().unwrap();
    until("Carl waits", 3.0, || carl.state() == State::Entering);
    std::thread::sleep(Duration::from_millis(500));
    let crowd: Vec<_> = (0..14).map(|k| {
        let g = Guest::look(&invite, through(&w.pc(&format!("198.51.100.{}:4000", 10 + k), None), 100, "Eve")).unwrap();
        std::thread::sleep(Duration::from_millis(60));
        g
    }).collect();
    std::thread::sleep(Duration::from_millis(500));
    // The newest see the game; the oldest are told that there is no room.
    assert_eq!((crowd[13].state(), crowd[0].state(), carl.state()), (State::Found, State::Ended(Problem::Full), State::Entering));
    anna.stop();
    until("Carl is in", 3.0, || carl.state() == State::In);
}

/// A way that opens the port once, and then says what it is told to say.
struct Moody { times: u32, then: Closed }
impl Way for Moody {
    fn name(&self) -> &'static str { "moody" }
    fn look(&mut self, _: &(dyn Fn() -> bool + Sync)) -> bool { true }
    fn open(&mut self, _: u16) -> std::result::Result<Opened, Closed> {
        self.times += 1;
        if self.times == 1 { Ok(Opened { addresses: vec![at("203.0.113.10:2350")], seconds: 3600 }) } else { Err(self.then) }
    }
    fn close(&mut self) {}
}
/// The router answers but does not renew the port just now. It is open all the same.
#[test]
fn a_busy_router() {
    let _one = alone();
    let w = World::new(Line::default());
    for (outside, stays) in [(None, true), (Some([203, 0, 113, 10]), true), (Some([203, 0, 113, 77]), false)] {
        let pc = w.pc("192.168.1.5:2350", None);
        let way = Moody { times: 0, then: Closed { outside: outside.map(Into::into) } };
        let host = Host::start(through(&pc, 1, "Ben"), HostSettings { ways: vec![Box::new(way)], ..game() }).unwrap();
        until("open", 3.0, || host.reach() == Reach::Internet);
        let has = || Invite::read(&host.invite().unwrap()).unwrap().addresses.contains(&at(HOST));
        assert!(has());
        for _ in 0..3 {
            host.check_again();
            std::thread::sleep(Duration::from_millis(300));
            assert_eq!((host.reach() == Reach::Internet, has()), (stays, stays), "{outside:?}");
        }
    }
}

/// A router, or something that pretends to be one, answers without end.
#[test]
fn an_endless_answer() {
    let _one = alone();
    let router = Arc::new(UdpSocket::bind((ip(210), 0)).unwrap());
    let port = router.local_addr().unwrap().port();
    let end = Arc::new(AtomicBool::new(false));
    let asker = Arc::new(Mutex::new(None));
    // Two take turns, so that a busy PC makes no pause in it.
    let talk: Vec<_> = (0..2u32).map(|me| {
        let (router, stop, asker) = (router.clone(), end.clone(), asker.clone());
        std::thread::spawn(move || {
            router.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
            let (mut b, mut n) = ([0; 2048], me);
            while !stop.load(Relaxed) {
                let to = *asker.lock().unwrap();
                let Some(to) = to else { if let Ok((_, from)) = router.recv_from(&mut b) { *asker.lock().unwrap() = Some(from); } continue };
                n += 2;
                let _ = router.send_to(format!("HTTP/1.1 200 OK\r\nLOCATION: http://192.0.2.1/{n}\r\n\r\n").as_bytes(), to);
                if n % 20 == me { std::thread::sleep(Duration::from_millis(1)); }
            }
        })
    }).collect();
    let w = World::new(Line::default());
    let pc = w.pc("192.168.1.5:2350", None);
    let said = Arc::new(Mutex::new(Vec::<String>::new()));
    let log = said.clone();
    let s = Settings { log: Some(Arc::new(move |l: &str| log.lock().unwrap().push(l.into()))), ..through(&pc, 1, "Ben") };
    let host = Host::start(s, HostSettings { router: RouterPlace::pretend(ip(210), port, 9, ip(211)), ..game() }).unwrap();
    let t = std::time::Instant::now();
    while t.elapsed() < Duration::from_secs(7) && !said.lock().unwrap().iter().any(|l| l == "no router answers") { std::thread::sleep(Duration::from_millis(10)); }
    let ended = t.elapsed();
    end.store(true, Relaxed);
    for t in talk { t.join().unwrap(); }
    drop(host);
    println!("the search ended after {ended:?}: {:?}", said.lock().unwrap());
    assert!(ended < Duration::from_secs(6), "the search has no end");
}

/// The player has typed the address and opened this port in the router: another port
/// would let nobody in.
#[test]
fn a_typed_address_and_a_taken_port() {
    let _one = alone();
    let _taken = UdpSocket::bind((ip(1), 23530)).unwrap();
    let s = || Settings { port: 23530, ..here(1, "Ben") };
    let r = Host::start(s(), HostSettings { by_hand: Some(at("203.0.113.10:23530")), ..game() }).map(|h| h.port());
    assert_eq!(r, Err(Problem::PortInUse(23530)));
    // Without it the next one is as good.
    assert_eq!(Host::start(s(), game()).map(|h| h.port()), Ok(23531));
}

/// Whoever is told that something is new may ask at once, in the same thread: nothing is
/// told while it is locked.
#[test]
fn whoever_hears_may_ask_at_once() {
    use std::sync::{OnceLock, atomic::AtomicU64};
    const WISH: [u8; 5] = [0x0a, 0, 0, 0, 1];
    const GOODBYE: [u8; 13] = [0x0a, 0, 0, 1, 0x40, 0, 0, 0, 0, 6, 0, 0, 0];
    type Heard<T> = (Arc<OnceLock<T>>, Arc<AtomicU64>, Option<Arc<dyn Fn() + Send + Sync>>);
    fn hears<T: Send + Sync + 'static>(ask: fn(&T)) -> Heard<T> {
        let (it, times) = (Arc::new(OnceLock::<T>::new()), Arc::new(AtomicU64::new(0)));
        let (i, t) = (Arc::downgrade(&it), times.clone());
        (it, times, Some(Arc::new(move || if let Some(i) = i.upgrade() && let Some(i) = i.get() { ask(i); t.fetch_add(1, Relaxed); })))
    }
    let _one = alone();
    // If somebody waits for himself, the test would wait with him.
    let done = Arc::new(AtomicBool::new(false));
    let d = done.clone();
    std::thread::spawn(move || {
        for _ in 0..600 { std::thread::sleep(Duration::from_millis(100)); if d.load(Relaxed) { return; } }
        eprintln!("somebody waits for himself");
        std::process::exit(9);
    });
    let w = World::new(Line::default());
    let _meet = Meeting::new(&w);
    let friend = |n: u8, name: &str| through(&w.pc(&format!("203.0.113.{}:50000", 90 + n), None), 20 + 20 * n, name);
    let (host, by_host, notify) = hears::<Host>(|h| { (h.peers(), h.refused(), h.invite(), h.reach(), h.by_hand(), h.listed()); });
    let _ = host.set(Host::start(Settings { notify, ..through(&w.pc(HOST, None), 1, "Ben") }, met(false)).unwrap());
    let h = host.get().unwrap();
    h.set_public(true);
    until("an invite", 5.0, || h.invite().is_some());
    let (public, by_public, notify) = hears::<Public>(|p| { (p.games(), p.answers()); });
    let _ = public.set(Public::look(Settings { notify, ..friend(3, "Dora") }, MEET).unwrap());
    until("the public list", 6.0, || !public.get().unwrap().games().is_empty());
    // In, out, in again, and removed.
    let (guest, by_guest, notify) = hears::<Guest>(|g| { (g.state(), g.found(), g.peers(), g.busy()); });
    let _ = guest.set(Guest::look(&h.invite().unwrap(), Settings { notify, ..friend(0, "Anna") }).unwrap());
    let g = guest.get().unwrap();
    for _ in 0..2 {
        g.enter().unwrap();
        until("in", 3.0, || g.state() == State::In && h.peers().len() == 2);
        g.leave();
        until("out", 3.0, || h.peers().len() == 1);
    }
    g.enter().unwrap();
    until("in", 3.0, || h.peers().len() == 2);
    h.remove(h.peers()[1].id);
    until("removed", 3.0, || matches!(g.state(), State::Ended(Problem::Removed { .. })));
    // With another program; and without a name, as from somebody who only looks at the
    // list: the host does not hear of that one.
    for (n, name) in [(1, "Eve"), (2, "")] {
        let g = Guest::look(&h.invite().unwrap(), Settings { build: Some(build(2)), ..friend(n, name) }).unwrap();
        until("refused", 3.0, || matches!(g.state(), State::Ended(Problem::OtherGame { .. })));
    }
    assert_eq!(h.refused().iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Eve"]);
    h.forget_refused();
    h.new_invite();
    h.set_places(3);
    h.set_by_hand(None);
    h.check_again();
    // The list of games in the game: the wish for a place from the page, and from the game itself.
    let there = GamePort::new();
    let near = Host::start(Settings { inside: Some(there.clone()), ..here(141, "Gina") }, game()).unwrap();
    until("the other invite", 5.0, || near.invite().is_some());
    let port = GamePort::new();
    let (list, by_list, notify) = hears::<Games>(|g| { (g.all(), g.with_current(|g| (g.state(), g.found(), g.peers()))); });
    let _ = list.set(Games::open(Settings { inside: Some(port.clone()), notify, ..here(161, "Carl") }, Arc::new(|_: &Game| Some([1, 2, 3]))).unwrap());
    let l = list.get().unwrap();
    let state = || l.all().first().and_then(|e| e.state.clone());
    let a = l.invite(&near.invite().unwrap()).unwrap();
    until("found", 3.0, || state() == Some(State::Found));
    l.join(a).unwrap();
    until("in by the page", 3.0, || state() == Some(State::In));
    l.leave(a);
    until("out by the page", 3.0, || near.peers().len() == 1);
    port.send(false, a, &WISH);
    until("in by the game", 3.0, || state() == Some(State::In));
    port.send(false, a, &GOODBYE);
    until("out by the game", 3.0, || near.peers().len() == 1);
    l.forget(a);
    assert!(l.all().is_empty());
    l.search_home(true, Some(vec![(ip(141), near.port()).into()])).unwrap();
    until("found at home", 4.0, || !l.all().is_empty());
    let a = l.all()[0].address;
    // The first packet makes the connection, in the thread of the game.
    port.send(false, a, &WISH);
    until("straight in", 3.0, || state() == Some(State::In));
    let (home, by_home, notify) = hears::<Home>(|h| { h.games(); });
    let _ = home.set(Home::look(Settings { notify, ..here(181, "Hugo") }, Some(vec![(ip(141), near.port()).into()])).unwrap());
    until("found by the other", 4.0, || !home.get().unwrap().games().is_empty());
    drop(near);
    until("ended", 3.0, || matches!(state(), Some(State::Ended(_))));
    l.leave(a);
    until("gone from the list", 15.0, || l.all().is_empty());
    let asked = [&by_host, &by_public, &by_guest, &by_list, &by_home].map(|n| n.load(Relaxed));
    println!("asked at once: {asked:?}");
    assert!(asked.iter().all(|&n| n > 0));
    drop((home, list, guest, public, host));
    done.store(true, Relaxed);
}
