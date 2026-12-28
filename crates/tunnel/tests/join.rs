//! Joining from the game's own list: a place is made before the game itself knocks.
mod world;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tunnel::*;
use world::*;

const ALL: Ipv4Addr = Ipv4Addr::BROADCAST;
const WISH: [u8; 5] = [0x0a, 0, 0, 0, 1];
const GOODBYE: [u8; 13] = [0x0a, 0, 0, 1, 0x40, 0, 0, 0, 0, 6, 0, 0, 0];
const HASHES: [u32; 3] = [0x7827e92a, 0x95555c43, 0x57554ce6];
fn question(id: u32) -> Vec<u8> { [&[0x0a, 0, 0, 0x0a, 0x23, 0xa4, 0xc1][..], &id.to_be_bytes(), &[1, 2, 3, 4], &[0x0e, 0xa1, 0xb3, 0x98, 0x0e, 0xa1, 0xb3, 0x98]].concat() }
fn inside(first: u8, name: &str) -> (Settings, Arc<GamePort>) { let p = GamePort::new(); (Settings { inside: Some(p.clone()), ..here(first, name) }, p) }
fn host(first: u8, name: &str, players: usize) -> (Host, Arc<GamePort>) { host_with(Key::new(), first, name, players) }
fn host_with(key: Key, first: u8, name: &str, players: usize) -> (Host, Arc<GamePort>) {
    let (s, p) = inside(first, name);
    let s = Settings { key, ..s };
    let game = Game { name: format!("{name}'s game"), map: "Helm'sDeep".into(), mode: "teamdm".into(), ..Game::default() };
    (Host::start(s, HostSettings { game, players, ..HostSettings::default() }).unwrap(), p)
}
/// What the host's game says when it is asked who is there: with this many players.
fn speak(p: &GamePort, players: u32) {
    let (q, _) = std::iter::from_fn(|| get(p, true)).last().unwrap_or_else(|| { let mut q = None; until("a question to the game", 5.0, || { q = get(p, true); q.is_some() }); q.unwrap() });
    let mut a = q[..15].to_vec();
    a[2] = 1;
    for v in [0, 2350, 1] { a.extend(u32::to_be_bytes(v)); }
    a.push(b'x');
    for v in [players, 8].into_iter().chain(HASHES).chain([0]) { a.extend(v.to_be_bytes()); }
    p.send(true, ALL, &a);
}
fn open(g: &Games, at: Ipv4Addr) -> Option<bool> { g.all().into_iter().find(|e| e.address == at).and_then(|e| e.open) }
/// More places than a test of the library otherwise has: the list may hold 32 games.
fn list() -> (Games, Arc<GamePort>) {
    let (mut s, p) = inside(100, "Anna");
    s.local.places = 60;
    (Games::open(s, Arc::new(|g: &Game| if g.map == NOT_OPEN { Some([1, 2, 3]) } else { ["", "Helm'sDeep"].contains(&&*g.map).then_some(HASHES) })).unwrap(), p)
}
fn get(p: &GamePort, search: bool) -> Option<(Vec<u8>, Ipv4Addr)> { let mut b = [0; 1100]; p.receive(search, &mut b).map(|(n, a)| (b[..n].to_vec(), a)) }
/// The names in the answers that wait for the game, with the players and the delay that its list shows.
fn names(p: &GamePort, q: &[u8], asked: Instant) -> Vec<(String, u32, u32)> {
    let v = |b: &[u8]| u32::from_be_bytes(b[..4].try_into().unwrap());
    std::iter::from_fn(|| get(p, true)).map(|(a, _)| { let n = v(&a[23..]) as usize; (String::from_utf8_lossy(&a[27..27 + n]).into_owned(), v(&a[27 + n..]), v(&q[11..]).wrapping_add(asked.elapsed().as_millis() as u32).wrapping_sub(v(&a[11..]))) }).collect()
}
fn state(g: &Games, at: Ipv4Addr) -> Option<State> { g.all().into_iter().find(|e| e.address == at).and_then(|e| e.state) }

#[test]
fn a_place_before_the_game_knocks() {
    let _one = alone();
    let (ben, ben_port) = host(1, "Ben", 8);
    until("an invite", 5.0, || ben.invite().is_some());
    let (games, port) = list();
    let (q, asked) = (question(9), Instant::now());
    port.send(true, ALL, &q);
    let at = games.invite(&ben.invite().unwrap()).unwrap();
    games.call(at, Game { name: "Your invite".into(), ..Game::default() });
    until("found", 3.0, || state(&games, at) == Some(State::Found));
    // The host's game says nothing yet; so the list shows what the host says of it.
    until("in the list", 3.0, || names(&port, &q, asked).iter().any(|n| n.0 == "Ben's game" && n.1 == 1));
    until("not open", 1.0, || open(&games, at) == Some(false));
    speak(&ben_port, 3);
    until("open", 3.0, || open(&games, at) == Some(true));
    until("in the words of the host's game", 3.0, || names(&port, &q, asked).iter().any(|n| n.0 == "Ben's game" && n.1 == 3));
    let t = Instant::now();
    games.join(at).unwrap();
    until("in", 2.0, || state(&games, at) == Some(State::In));
    println!("a place after {:.0} ms", t.elapsed().as_secs_f32() * 1000.0);
    // The game takes its time. The host's own is silent for too long.
    std::thread::sleep(Duration::from_secs(6));
    until("closed again", 5.0, || open(&games, at) == Some(false));
    speak(&ben_port, 1);
    until("open again", 3.0, || open(&games, at) == Some(true));
    assert_eq!((state(&games, at), ben.peers().len()), (Some(State::In), 2));
    port.send(false, at, &WISH);
    let mut guest = None;
    until("the wish", 1.0, || { while let Some(p) = get(&ben_port, false) { if p.0 == WISH { guest = Some(p.1); } } guest.is_some() });
    // Mallory unasked: the host's game sends search answers, with the right number, to a guest who is in. None gets to his game.
    while get(&port, true).is_some() {}
    let mut lie = q[..15].to_vec();
    lie[2] = 1;
    for v in [0, 2350, 7] { lie.extend(u32::to_be_bytes(v)); }
    lie.extend(b"Mallory");
    for v in [1, 8].into_iter().chain(HASHES).chain([0]) { lie.extend(v.to_be_bytes()); }
    for _ in 0..50 { assert!(ben_port.send(true, guest.unwrap(), &lie)); }
    ben_port.send(false, guest.unwrap(), b"0123456789");
    until("the packet of the game behind them", 1.0, || get(&port, false).is_some_and(|p| p.0 == b"0123456789"));
    let lies = std::iter::from_fn(|| get(&port, true)).filter(|a| a.0.windows(7).any(|w| w == b"Mallory")).count();
    assert_eq!(lies, 0, "search answers from the host got to the game");
    port.send(false, at, &GOODBYE);
    until("out", 1.0, || ben.peers().len() == 1);
    assert_eq!(state(&games, at), Some(State::Found));
    // Again; and he changes his mind.
    games.join(at).unwrap();
    until("in again", 2.0, || state(&games, at) == Some(State::In));
    games.leave(at);
    until("out again", 1.0, || ben.peers().len() == 1);
    // The host ends the game: it is not to be joined, and leaves the list.
    ben.stop();
    until("ended", 3.0, || matches!(state(&games, at), Some(State::Ended(Problem::HostClosed { .. }))));
    while get(&port, true).is_some() {}
    std::thread::sleep(Duration::from_millis(2500));
    assert!(names(&port, &q, asked).is_empty());
    until("gone", 11.0, || games.all().is_empty());
}

/// A host in a launcher, who shows his game at home and lets everybody in himself.
#[test]
fn a_host_who_is_asked() {
    let _one = alone();
    let (games, port) = list();
    port.send(true, ALL, &question(9));
    for (first, yes) in [(1, true), (21, false)] {
        let game = Game { name: format!("Game {first}"), map: "Helm'sDeep".into(), mode: "teamdm".into(), ..Game::default() };
        let ben = Host::start(here(first, "Ben"), HostSettings { game: game.clone(), ask_home: true, ..HostSettings::default() }).unwrap();
        games.search_home(false, None).unwrap();
        games.search_home(true, Some(vec![(ip(first), ben.port()).into()])).unwrap();
        let find = || games.all().into_iter().find(|e| e.game.name == game.name).map(|e| e.address);
        until("the game", 3.0, || find().is_some());
        let at = find().unwrap();
        let asked = || { let e = games.all().into_iter().find(|e| e.address == at).unwrap(); (e.state, e.asked) };
        games.join(at).unwrap();
        until("Ben is asked", 3.0, || ben.asking().len() == 1 && asked() == (Some(State::Entering), true));
        // For as long as he takes: longer than a place would wait for the game.
        std::thread::sleep(Duration::from_secs(if yes { 34 } else { 1 }));
        assert_eq!((asked(), ben.peers().len()), ((Some(State::Entering), true), 1));
        let (id, name) = ben.asking().remove(0);
        assert_eq!(name, "Anna");
        if yes {
            ben.let_in(id);
            until("in", 2.0, || asked() == (Some(State::In), false) && ben.peers().len() == 2);
            games.leave(at);
        } else {
            ben.decline(id);
            until("not let in", 2.0, || matches!(asked().0, Some(State::Ended(Problem::Declined { .. }))));
        }
    }
}

#[test]
fn full_and_dead() {
    let _one = alone();
    let (ben, _p) = host(1, "Ben", 2);
    until("an invite", 5.0, || ben.invite().is_some());
    let (s, _q) = inside(41, "Cleo");
    let cleo = Guest::look(&ben.invite().unwrap(), s).unwrap();
    cleo.enter().unwrap();
    until("Cleo is in", 3.0, || cleo.state() == State::In);
    let (games, port) = list();
    let at = games.invite(&ben.invite().unwrap()).unwrap();
    games.join(at).unwrap();
    until("he waits", 3.0, || state(&games, at) == Some(State::Entering));
    std::thread::sleep(Duration::from_millis(700));
    let e = games.all()[0].clone();
    assert_eq!((e.state, e.players, e.places), (Some(State::Entering), 2, 2));
    games.leave(at);
    until("he looks on", 1.0, || state(&games, at) == Some(State::Found));
    // A place becomes free: now it works.
    drop(cleo);
    until("free", 3.0, || games.all()[0].players == 1);
    games.join(at).unwrap();
    until("in", 2.0, || state(&games, at) == Some(State::In));
    games.leave(at);
    // An invite whose host is gone says so for as long as the list is open, and can be tried again.
    let old = ben.invite().unwrap();
    ben.stop();
    until("gone", 14.0, || games.all().is_empty());
    let (q, asked) = (question(9), Instant::now());
    port.send(true, ALL, &q);
    let at = games.invite(&old).unwrap();
    let call = |name: &str| games.call(at, Game { name: name.into(), ..Game::default() });
    call("Your invite: looking");
    until("the words", 1.0, || names(&port, &q, asked).iter().any(|n| n.0 == "Your invite: looking" && n.2 < 60));
    until("no answer", 14.0, || state(&games, at) == Some(State::Ended(Problem::NoAnswer)));
    call("Your invite: no answer");
    until("other words", 1.0, || names(&port, &q, asked).iter().any(|n| n.0 == "Your invite: no answer"));
    std::thread::sleep(Duration::from_secs(11));
    assert_eq!(state(&games, at), Some(State::Ended(Problem::NoAnswer)));
    // Without a wish for a place, and with one.
    games.again(at);
    assert_eq!(state(&games, at), Some(State::Looking));
    games.join(at).unwrap();
    assert_eq!(state(&games, at), Some(State::Looking));
    games.forget(at);
    assert!(games.all().is_empty() && games.join(at).is_err());
}

#[test]
fn from_home_and_from_a_list() {
    let _one = alone();
    let key = Key::new();
    let (ben, _p) = host_with(key.clone(), 1, "Ben", 8);
    let (cleo, _p2) = host(21, "Cleo", 8);
    until("invites", 5.0, || ben.invite().is_some() && cleo.invite().is_some());
    let (games, port) = list();
    let (q, asked) = (question(9), Instant::now());
    port.send(true, ALL, &q);
    // Forty in a list; one of them is there. Only it gets a delay, and 32 fit.
    let game = |n: usize| Game { name: format!("Game {n}"), map: "Helm'sDeep".into(), mode: "teamdm".into(), ..Game::default() };
    let mut all = vec![(game(0), 3, 8, cleo.invite().unwrap())];
    all.extend((1..40).map(|n| (game(n), 1, 8, Invite { host: Key::new().public, secret: [n as u8; 16], addresses: vec![(ip(250), 50_000 + n as u16).into()], server: None }.code())));
    games.public(&all);
    assert_eq!(games.all().len(), 32);
    // The home network comes first, also if it is slower.
    games.search_home(true, Some(vec![(ip(1), ben.port()).into()])).unwrap();
    until("Ben's game with its delay", 3.0, || names(&port, &q, asked).iter().any(|n| n.0 == "Ben's game" && (1..60).contains(&n.2)));
    games.public(&all);
    assert_eq!((games.all().len(), games.all().iter().filter(|e| e.source == Source::Home).count()), (32, 1));
    until("the delay of the one that is there", 6.0, || games.all().iter().any(|e| e.game.name == "Game 0" && e.delay.is_some()));
    assert_eq!((games.all().iter().filter(|e| e.delay.is_some()).count(), cleo.peers().len()), (2, 1));
    assert!(games.all().iter().all(|e| e.state.is_none()));
    // Straight into one of each.
    for (name, host) in [("Ben's game", &ben), ("Game 0", &cleo)] {
        let at = games.all().into_iter().find(|e| e.game.name == name).unwrap().address;
        let t = Instant::now();
        games.join(at).unwrap();
        until("in", 3.0, || state(&games, at) == Some(State::In));
        println!("{name}: in after {:.0} ms", t.elapsed().as_secs_f32() * 1000.0);
        assert_eq!(host.peers().len(), 2);
        port.send(false, at, &WISH);
        port.send(false, at, &GOODBYE);
        until("out", 1.0, || host.peers().len() == 1);
    }
    // With an invite, too, it keeps its row.
    let at = games.all().into_iter().find(|e| e.game.name == "Ben's game").unwrap().address;
    assert_eq!(games.invite(&ben.invite().unwrap()).unwrap(), at);
    assert_eq!(games.all().iter().filter(|e| e.game.name == "Ben's game" || e.address == at).count(), 1);
    // One that refuses: it stays in the list, also when nobody asks for it any more.
    let (s, _p3) = inside(41, "Kim");
    let kim = Host::start(Settings { build: Some(build(2)), ..s }, HostSettings { game: game(99), ..HostSettings::default() }).unwrap();
    until("Kim's invite", 5.0, || kim.invite().is_some());
    let mut all = all.clone();
    all[7] = (game(99), 1, 8, kim.invite().unwrap());
    games.public(&all);
    until("room for Kim's game", 11.0, || { games.public(&all); games.all().iter().any(|e| e.game.name == "Game 99") });
    let at = games.all().into_iter().find(|e| e.game.name == "Game 99").unwrap().address;
    for _ in 0..2 {
        games.join(at).unwrap();
        until("another version", 3.0, || matches!(state(&games, at), Some(State::Ended(Problem::OtherGame { .. }))));
        games.leave(at);
        assert_eq!(state(&games, at), None);
    }
    // One that nobody answers at.
    let at = games.all().into_iter().find(|e| e.game.name == "Game 9").unwrap().address;
    games.join(at).unwrap();
    until("no answer", 14.0, || { games.public(&all); state(&games, at) == Some(State::Ended(Problem::NoAnswer)) });
    // Ben ends his game and has a new one: in the same row, with a new invite.
    let at = games.all().into_iter().find(|e| e.source == Source::Invite).unwrap().address;
    drop(ben);
    until("ended", 3.0, || matches!(state(&games, at), Some(State::Ended(_))));
    let (ben, _p) = host_with(key, 1, "Ben", 8);
    games.search_home(false, None).unwrap();
    games.search_home(true, Some(vec![(ip(1), ben.port()).into()])).unwrap();
    until("the next game", 5.0, || games.all().iter().any(|e| e.address == at && e.state.is_none()));
    games.join(at).unwrap();
    until("in the next game", 3.0, || state(&games, at) == Some(State::In));
    games.leave(at);
    // The list becomes shorter, and Ben's game ends.
    drop(ben);
    let t = Instant::now();
    let short = &all[..5];
    until("the list has become shorter", 14.0, || { games.public(short); games.all().len() == 5 });
    println!("shorter after {:.1} s", t.elapsed().as_secs_f32());
    games.search_home(false, None).unwrap();
}
