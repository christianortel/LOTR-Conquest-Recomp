//! Invites that change, people who are sent away, and copies of one launcher.
mod world;
use std::time::Duration;
use tunnel::*;
use world::*;

const HOST: &str = "203.0.113.10:2350";
fn hosted(w: &World) -> Host {
    let pc = w.pc(HOST, None);
    Host::start(through(&pc, 1, "Ben"), HostSettings { by_hand: Some(at(HOST)), ask_home: true, ..game() }).unwrap()
}

/// "Who is here stays", also when the line breaks after the invite was changed.
#[test]
fn a_break_after_a_new_invite() {
    let _one = alone();
    let w = World::new(Line { delay: 10.0, ..Line::default() });
    let host = hosted(&w);
    let pc = w.pc("203.0.113.99:50000", None);
    let g = Guest::look(&host.invite().unwrap(), through(&pc, 20, "Anna")).unwrap();
    g.enter().unwrap();
    until("in", 3.0, || g.state() == State::In);
    let address = host.peers()[1].address;
    for round in 0..3 {
        host.new_invite();
        w.cut(true);
        std::thread::sleep(Duration::from_millis(5000));
        assert!(matches!(g.state(), State::Silent(_)));
        w.cut(false);
        // Also from another address: then the old connection does not come back by itself.
        if round == 2 { w.moves(pc.node, "198.51.100.7:50000", None); }
        until("connected again", 4.0, || g.state() == State::In);
        std::thread::sleep(Duration::from_millis(700));
        assert_eq!((g.state(), host.peers().len(), host.peers()[1].address), (State::In, 2, address));
    }
}

/// Somebody who only looks is not in the host's list. A new invite shuts him out too:
/// else a person who was removed could wait there with a second launcher.
#[test]
fn lookers_and_a_new_invite() {
    let _one = alone();
    let host = Host::start(here(1, "Ben"), game()).unwrap();
    let g = Guest::look(&host.invite().unwrap(), here(20, "Eve")).unwrap();
    until("found", 2.0, || g.state() == State::Found);
    host.new_invite();
    std::thread::sleep(Duration::from_millis(300));
    let _ = g.enter();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!((g.state(), host.peers().len()), (State::Ended(Problem::OldInvite), 1));
}

/// People give each other the whole folder, with the launcher's key in it.
#[test]
fn copies_of_one_launcher() {
    let _one = alone();
    let text = Key::new().to_text();
    let key = || Key::from_text(&text).unwrap();
    let host = Host::start(Settings { key: key(), ..here(1, "Ben") }, game()).unwrap();
    let all: Vec<_> = [(20, "Anna"), (40, "Carl"), (60, "Dora")].into_iter().map(|(n, name)| {
        let g = Guest::look(&host.invite().unwrap(), Settings { key: key(), ..here(n, name) }).unwrap();
        g.enter().unwrap();
        std::thread::sleep(Duration::from_millis(300));
        g
    }).collect();
    for _ in 0..16 {
        std::thread::sleep(Duration::from_millis(500));
        let names: Vec<_> = host.peers().into_iter().map(|p| p.name).collect();
        assert_eq!((names, all.iter().map(|g| g.state()).collect::<Vec<_>>()), (["Ben", "Anna", "Carl", "Dora"].map(String::from).into(), vec![State::In; 3]));
    }
}

/// A guest who came in at home, without a real invite, goes on over his phone.
#[test]
fn from_home_to_the_phone() {
    let _one = alone();
    let w = World::new(Line { delay: 10.0, ..Line::default() });
    let host = hosted(&w);
    // Loopback counts as home: ask there, through a second host's eyes.
    let pc = w.pc("127.81.0.250:50000", None);
    let home = Home::look(Settings { outside: Outside::Through(vec![w.pc("127.81.0.251:50001", None).wire]), ..here(180, "Anna") }, Some(vec![at(HOST)])).unwrap();
    until("found", 2.0, || home.games().len() == 1);
    let invite = home.games().remove(0).invite;
    let g = Guest::look(&invite, through(&pc, 20, "Anna")).unwrap();
    g.enter().unwrap();
    until("asks", 3.0, || g.asked() && host.asking().len() == 1);
    host.let_in(host.asking()[0].0);
    until("in", 3.0, || g.state() == State::In);
    // A break long enough for a new knock, and then from outside.
    w.cut(true);
    std::thread::sleep(Duration::from_secs(4));
    w.moves(pc.node, "198.51.100.7:50000", None);
    w.cut(false);
    until("connected again", 4.0, || g.state() == State::In);
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!((g.state(), host.peers().len()), (State::In, 2));
    // Somebody else out there cannot use it.
    let other = w.pc("198.51.100.8:50000", None);
    let e = Guest::look(&invite, through(&other, 40, "Eve")).unwrap();
    until("refused", 2.0, || e.state() == State::Ended(Problem::OldInvite));
}

/// The host opens the game again for the same friends: with the secret of the first time their
/// invite leads in again, without it they need the new one.
#[test]
fn opened_again_with_the_same_invite() {
    let _one = alone();
    let text = Key::new().to_text();
    let open = |port, secret| Host::start(Settings { key: Key::from_text(&text).unwrap(), port, ..here(1, "Ben") }, HostSettings { secret, ..game() }).unwrap();
    let first = open(0, None);
    let old = first.invite().unwrap();
    let Invite { secret, addresses, .. } = Invite::read(&old).unwrap();
    let port = addresses[0].port();
    let g = Guest::look(&old, here(20, "Anna")).unwrap();
    g.enter().unwrap();
    until("in", 3.0, || g.state() == State::In);
    drop(first);
    until("told that it is closed", 3.0, || matches!(g.state(), State::Ended(Problem::HostClosed { .. })));
    drop(g);
    // The same port at once, although it was in use a moment ago. No message shows an invite.
    let again = open(port, Some(secret));
    assert!(again.invite().unwrap() == old, "another invite");
    let g = Guest::look(&old, here(20, "Anna")).unwrap();
    g.enter().unwrap();
    until("in again", 3.0, || g.state() == State::In);
    // It is an invite like any other: the host can still change it.
    again.new_invite();
    assert!(again.invite().unwrap() != old, "the same invite");
    let eve = Guest::look(&old, here(40, "Eve")).unwrap();
    until("the changed invite", 3.0, || eve.state() == State::Ended(Problem::OldInvite));
    drop((g, eve, again));
    // Without the secret everything is new, on the same port too.
    let other = open(port, None);
    let late = Guest::look(&old, here(20, "Anna")).unwrap();
    until("the old invite", 3.0, || late.state() == State::Ended(Problem::OldInvite));
    // Another program has the port: a game with a new invite is better than none.
    let beside = Host::start(Settings { outside: Outside::Only(ip(1).into()), key: Key::from_text(&text).unwrap(), port, ..here(60, "Ben") }, HostSettings { secret: Some(secret), ..game() }).unwrap();
    assert!(beside.invite().unwrap() != old && Invite::read(&beside.invite().unwrap()).unwrap().secret == secret, "the port");
    drop((late, beside, other));
}

/// After a match the host opens his campaign, and the other way round: the friend who is here
/// stays, and the invite of the one lets nobody into the other.
#[test]
fn another_kind_of_game() {
    let _one = alone();
    let h = Host::start(here(1, "Ben"), game()).unwrap();
    let of_match = h.invite().unwrap();
    let g = Guest::look(&of_match, here(20, "Anna")).unwrap();
    g.enter().unwrap();
    until("in", 3.0, || g.state() == State::In);
    let kept = [7; 16];
    for _ in 0..3 {
        h.change_invite(Some(kept));
        let of_campaign = h.invite().unwrap();
        assert!(Invite::read(&of_campaign).unwrap().secret == kept, "not the campaign's");
        let eve = Guest::look(&of_match, here(40, "Eve")).unwrap();
        until("the match's invite", 3.0, || eve.state() == State::Ended(Problem::OldInvite));
        drop(eve);
        let dora = Guest::look(&of_campaign, here(40, "Dora")).unwrap();
        until("the campaign's invite", 3.0, || dora.found().is_some());
        drop(dora);
        h.change_invite(None);
        assert!(h.invite().unwrap() != of_match && h.invite().unwrap() != of_campaign);
        let eve = Guest::look(&of_campaign, here(40, "Eve")).unwrap();
        until("the campaign's invite in a match", 3.0, || eve.state() == State::Ended(Problem::OldInvite));
        assert!(g.state() == State::In && h.peers().len() == 2, "Anna has to go");
    }
}
