//! Launchers of one PC with each other, and with pretended games.
mod world;
use std::time::Duration;
use tunnel::*;
use world::*;

/// A guest who is in, with his game.
fn join(host: &Host, first: u8, name: &str) -> (Guest, Fake) {
    let s = here(first, name);
    let fake = Fake::new(&s);
    let g = Guest::look(&host.invite().unwrap(), s).unwrap();
    g.enter().unwrap();
    until("in", 2.0, || g.state() == State::In);
    (g, fake)
}
fn bytes(hex: &str) -> Vec<u8> { (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect() }

#[test]
fn two_guests_and_their_games() {
    let _one = alone();
    let s = here(1, "Ben");
    let host_game = Fake::new(&s);
    let host = Host::start(s, game()).unwrap();
    assert_eq!(host.game_net(), "127.81.0.2,127.81.0.19");
    let invite = host.invite().expect("no router to wait for");

    // First only a look: the game does not hear of it.
    let sa = here(20, "Anna");
    let anna_game = Fake::new(&sa);
    let anna = Guest::look(&format!("Ben: join us! {invite} :-)"), sa).unwrap();
    let took = until("found", 1.0, || anna.state() == State::Found);
    println!("found after {:.0} ms", took * 1000.0);
    let f = anna.found().unwrap();
    assert_eq!((f.host.as_str(), f.game.map.as_str(), f.players, f.places, f.full()), ("Ben", "Moria", 1, 8, false));
    assert_eq!(host.peers().len(), 1);
    anna.enter().unwrap();
    until("in", 1.0, || anna.state() == State::In);
    let (carl, carl_game) = join(&host, 40, "Carl");
    until("everybody in the list", 1.0, || anna.peers().len() == 3 && carl.peers().len() == 3);
    let names: Vec<_> = anna.peers().iter().map(|p| (p.name.clone(), p.you)).collect();
    assert_eq!(names, [("Ben".into(), false), ("Anna".into(), true), ("Carl".into(), false)]);
    assert_eq!(anna.game_net(), "127.81.0.21,127.81.0.22");

    // The game's packets, of every size, with the usual addresses and ports.
    let (a, c) = (at("127.81.0.3:2350"), at("127.81.0.4:2350"));
    assert_eq!(host.peers().iter().filter_map(|p| p.address).collect::<Vec<_>>(), [a.ip(), c.ip()]);
    for len in (1..=1100).step_by(7).chain([1100]) {
        let data: Vec<u8> = (0..len).map(|i| (i * 7 + len) as u8).collect();
        anna_game.play.send_to(&data, at("127.81.0.22:2350")).unwrap();
        assert_eq!(Fake::get(&host_game.play), (data.clone(), a));
        host_game.play.send_to(&data, a).unwrap();
        assert_eq!(Fake::get(&anna_game.play), (data.clone(), at("127.81.0.22:2350")));
        host_game.play.send_to(&data, c).unwrap();
        assert_eq!(Fake::get(&carl_game.play), (data, at("127.81.0.42:2350")));
    }
    // An empty packet would stop the game's reading; larger ones it cannot take.
    anna_game.play.send_to(&[], at("127.81.0.22:2350")).unwrap();
    anna_game.play.send_to(&[1; 1101], at("127.81.0.22:2350")).unwrap();
    anna_game.play.send_to(&[1; 1800], at("127.81.0.22:2350")).unwrap();
    assert_eq!(Fake::maybe(&host_game.play, 100), None);

    // The server list: question and answer as two real games sent them. The host's
    // game calls its answer out to everybody, so all guests get it.
    let question = bytes("0a00000a23a4c115e3dd1b02e16eb70ea1b3980ea1b398");
    let answer = bytes("0a00010a23a4c115e3dd1b02e16eb7000000000000092e0000000963687269737469616e0000000100000010c2b3be7b000000000000000000000000");
    anna_game.search.send_to(&question, at("127.81.0.22:2360")).unwrap();
    assert_eq!(search(&host_game.search, ip(19)), (question, at("127.81.0.3:2360")));
    host_game.search.send_to(&answer, at("127.81.0.19:2360")).unwrap();
    assert_eq!(Fake::get(&anna_game.search), (answer.clone(), at("127.81.0.22:2360")));
    assert_eq!(Fake::get(&carl_game.search), (answer, at("127.81.0.42:2360")));

    // What players do.
    anna.set_status("loading Moria");
    until("status at the host", 1.0, || host.peers()[1].status == "loading Moria");
    until("status at the other guest", 1.0, || carl.peers().iter().any(|p| p.status == "loading Moria"));
    host.set_game(Game { name: "Ben's game".into(), map: "Shire".into(), mode: "Hero".into(), ..Game::default() });
    until("new map", 1.0, || anna.found().unwrap().game.map == "Shire");
    until("delay", 3.0, || host.peers()[1].delay.is_some() && anna.found().unwrap().delay.is_some());
    assert_eq!(anna.found().unwrap().quality(), "Good connection");

    // Leaving, and the end.
    anna.stop();
    until("Anna is gone", 0.5, || host.peers().len() == 2);
    host.stop();
    until("Carl knows", 0.5, || carl.state() == State::Ended(Problem::HostClosed { host: "Ben".into() }));
    println!("{}", Problem::HostClosed { host: "Ben".into() });
    // Everything is free again.
    let again = Host::start(here(1, "Ben"), game()).unwrap();
    drop(again);
}

#[test]
fn places_removal_and_invites() {
    let _one = alone();
    let host = Host::start(here(1, "Ben"), HostSettings { players: 2, ..game() }).unwrap();
    let old = host.invite().unwrap();
    let (anna, _) = join(&host, 20, "Anna");
    // Full: a look still shows the game, and entering waits.
    let carl = Guest::look(&old, here(40, "Carl")).unwrap();
    carl.enter().unwrap();
    until("entering", 1.0, || carl.state() == State::Entering);
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!((carl.state(), carl.found().unwrap().full(), host.peers().len()), (State::Entering, true, 2));
    let first = host.peers()[1].address.unwrap();
    anna.stop();
    until("a place is free, Carl is in", 2.0, || carl.state() == State::In);
    assert_ne!(host.peers()[1].address, Some(first), "the game must not take Carl for Anna");

    // Sent away: this launcher does not come back, even with a new attempt.
    let key = Key::new();
    let s = Settings { key: key.clone(), ..here(60, "Dora") };
    carl.stop();
    until("empty", 1.0, || host.peers().len() == 1);
    let dora = Guest::look(&old, s.clone()).unwrap();
    dora.enter().unwrap();
    until("Dora in", 2.0, || dora.state() == State::In);
    host.remove(host.peers()[1].id);
    let removed = State::Ended(Problem::Removed { host: "Ben".into() });
    until("Dora knows", 0.5, || dora.state() == removed);
    drop(dora);
    let dora = Guest::look(&old, s).unwrap();
    until("still removed", 1.0, || dora.state() == removed);

    // A new invite makes the old one worthless, but not for who is here.
    let (emil, _) = join(&host, 80, "Emil");
    host.new_invite();
    assert_ne!(host.invite().unwrap(), old);
    let late = Guest::look(&old, here(100, "Fred")).unwrap();
    until("old invite", 1.0, || late.state() == State::Ended(Problem::OldInvite));
    assert_eq!(emil.state(), State::In);

    // Another version of the game.
    let other = Guest::look(&host.invite().unwrap(), Settings { version: "1.1".into(), build: Some(build(2)), ..here(120, "Gerd") }).unwrap();
    let problem = Problem::OtherGame { host: "Ben".into(), theirs: build(1), yours: build(2) };
    until("other version", 1.0, || other.state() == State::Ended(problem.clone()));
    println!("{problem}");

    // The same addresses twice on this PC.
    assert_eq!(emil.enter(), Ok(()), "a second click does no harm");
    let double = Guest::look(&host.invite().unwrap(), Settings { outside: Outside::Only(ip(140).into()), ..here(80, "Emil") }).unwrap();
    assert_eq!(double.enter(), Err(Problem::SecondCopy));
    assert!(matches!(Host::start(here(1, "Ben"), game()), Err(Problem::SecondCopy)));

    // Nobody there, and no invite at all.
    let gone = host.invite().unwrap();
    host.stop();
    let nobody = Guest::look(&gone, here(160, "Hugo")).unwrap();
    assert_eq!(nobody.state(), State::Looking);
    let took = until("no answer", 14.0, || nobody.state() == State::Ended(Problem::NoAnswer));
    println!("no answer after {took:.1} s");
    assert!(matches!(Guest::look("hello", here(1, "")), Err(Problem::NotAnInvite)));
    assert!(matches!(Guest::look(&gone[..100], here(1, "")), Err(Problem::Incomplete)));
}

#[test]
fn games_at_home() {
    let _one = alone();
    let host = Host::start(Settings { port: 23501, ..here(1, "Ben") }, HostSettings { ask_home: true, ..game() }).unwrap();
    let ask = Some(vec![at("127.81.0.1:23501"), at("127.81.0.1:23502")]);
    let home = Home::look(here(180, "Anna"), ask).unwrap();
    until("found", 1.0, || home.games().len() == 1);
    let g = home.games().remove(0);
    assert_eq!((g.host.as_str(), g.game.map.as_str(), g.players, g.places), ("Ben", "Moria", 1, 8));
    assert_ne!(Invite::read(&g.invite).unwrap().secret, Invite::read(&host.invite().unwrap()).unwrap().secret);
    let anna = Guest::look(&g.invite, here(20, "Anna")).unwrap();
    until("seen", 2.0, || anna.state() == State::Found);
    assert!(host.asking().is_empty(), "who only looks is no question");
    anna.enter().unwrap();
    until("asked", 2.0, || anna.asked() && host.asking().iter().map(|a| a.1.as_str()).eq(["Anna"]));
    // However long she asks, and also after somebody else was removed.
    host.new_invite();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!((anna.state(), host.peers().len(), host.asking().len()), (State::Entering, 1, 1));
    host.let_in(host.asking()[0].0);
    until("in", 2.0, || anna.state() == State::In);
    assert!(!anna.asked() && host.asking().is_empty() && host.peers().len() == 2);
    until("counted", 3.0, || home.games()[0].players == 2);
    host.set_at_home(false);
    until("hidden", 9.0, || home.games().is_empty());
    assert_eq!(anna.state(), State::In);
}

/// Without the invite nobody gets in who was not let in: not by asking again, not
/// after a no, not after being removed. Who was let in may come and go.
#[test]
fn asking_at_home() {
    let _one = alone();
    let host = Host::start(Settings { port: 23501, ..here(1, "Ben") }, HostSettings { ask_home: true, players: 3, ..game() }).unwrap();
    let home = Home::look(here(180, "Anna"), Some(vec![at("127.81.0.1:23501")])).unwrap();
    until("found", 1.0, || home.games().len() == 1);
    let told = || home.games()[0].invite.clone();
    let (anna, eve) = (here(20, "Anna"), here(60, "Eve"));
    let join = |code: &str, s: &Settings| { let g = Guest::look(code, s.clone()).unwrap(); g.enter().unwrap(); g };
    let one = |name: &str| { until("asks", 3.0, || host.asking().iter().any(|a| a.1 == name)); host.asking().iter().find(|a| a.1 == name).unwrap().0 };

    let a = join(&told(), &anna);
    host.let_in(one("Anna"));
    until("Anna is in", 2.0, || a.state() == State::In);
    a.stop();
    until("Anna is gone", 2.0, || host.peers().len() == 1);
    let a = join(&told(), &anna);
    until("Anna comes back without a question", 2.0, || a.state() == State::In);
    assert!(!a.asked());

    let e = join(&told(), &eve);
    host.decline(one("Eve"));
    until("Eve is told", 2.0, || matches!(e.state(), State::Ended(Problem::Declined { .. })));
    e.stop();
    let e = join(&told(), &eve);
    until("no is no", 2.0, || matches!(e.state(), State::Ended(Problem::Declined { .. })));
    assert_eq!((host.asking().len(), host.peers().len()), (0, 2));
    e.stop();
    // But the host may think better of it and send her the invite.
    let e = join(&host.invite().unwrap(), &eve);
    until("Eve is in", 2.0, || e.state() == State::In);

    let id = host.peers().iter().find(|p| p.name == "Anna").unwrap().id;
    host.remove(id);
    until("Anna is out", 2.0, || matches!(a.state(), State::Ended(Problem::Removed { .. })));
    a.stop();
    let a = join(&told(), &anna);
    until("and stays out", 2.0, || matches!(a.state(), State::Ended(Problem::Removed { .. })));
    assert_eq!((host.asking().len(), host.peers().len()), (0, 2));
}

/// People at home who ask without end are in nobody's way who has the invite.
#[test]
fn a_crowd_at_home() {
    let _one = alone();
    let host = Host::start(Settings { port: 23501, ..here(1, "Ben") }, HostSettings { ask_home: true, players: 2, ..game() }).unwrap();
    let home = Home::look(here(180, "Anna"), Some(vec![at("127.81.0.1:23501")])).unwrap();
    until("found", 1.0, || home.games().len() == 1);
    let code = home.games()[0].invite.clone();
    let crowd: Vec<_> = (0..12u8).map(|k| {
        let g = Guest::look(&code, Settings { local: Local { places: 1, ..here(100 + 3 * k, "").local }, ..here(100 + 3 * k, "Eve") }).unwrap();
        g.enter().unwrap();
        std::thread::sleep(Duration::from_millis(60));
        g
    }).collect();
    std::thread::sleep(Duration::from_millis(700));
    assert_eq!(host.peers().len(), 1);
    println!("{} of {} may ask", host.asking().len(), crowd.len());
    assert!((1..=10).contains(&host.asking().len()));
    let anna = Guest::look(&host.invite().unwrap(), here(20, "Anna")).unwrap();
    anna.enter().unwrap();
    until("Anna is in", 3.0, || anna.state() == State::In);
    assert_eq!(host.peers().len(), 2);
}
