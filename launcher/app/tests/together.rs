//! Several launchers on this PC play together over the real connection. Only
//! loopback addresses (127.82.x.x) are used: nothing leaves the PC, no router is
//! asked. The game is pretended, but its packets are real.

mod pretend;
use launcher::app::{App, Page};
use launcher::game::{Cause, End, Said, Start};
use launcher::net::*;
use launcher::parts::Kind;
use pretend::*;
use std::net::{SocketAddr, UdpSocket};
use std::time::{Duration, Instant};

/// Lets all launchers run until it is so.
#[track_caller]
fn until(apps: &mut [&mut App], what: &str, so: impl Fn(&[&mut App]) -> bool) {
    let from = Instant::now();
    loop {
        for a in apps.iter_mut() { a.logic(); }
        if so(apps) { println!("{:5.0} ms: {what}", from.elapsed().as_secs_f32() * 1000.0); return; }
        assert!(from.elapsed() < Duration::from_secs(25), "not in 25 seconds: {what}. Log: {:?}", apps.iter().map(|a| a.log.lock().unwrap().clone()).collect::<Vec<_>>());
        std::thread::sleep(Duration::from_millis(10));
    }
}
fn invite(a: &App) -> Option<String> { a.hosted.as_ref()?.link.invite() }
fn state(a: &App) -> Option<Visiting> { Some(a.visited.as_ref()?.link.state()) }
fn guests(a: &App) -> Vec<String> { a.hosted.iter().flat_map(|h| h.link.guests()).map(|p| p.name).collect() }
fn open(a: &mut App, players: u32) {
    a.go(Page::Host);
    a.form.players = players;
    a.create();
    assert!(a.hosted.is_some(), "{:?}", a.form.trouble);
}
fn game(address: &str) -> UdpSocket {
    let s = UdpSocket::bind((address, 2350)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    s
}

#[test]
fn an_evening() {
    let (mut anna, a) = with_connection("anna", "Anna", 1, vec![]);
    let (mut ben, b) = with_connection("ben", "Ben", 2, vec![]);
    let (mut cleo, c) = with_connection("cleo", "Cleo", 3, vec![]);
    open(&mut anna, 2);
    until(&mut [&mut anna], "the invite", |x| invite(x[0]).is_some());
    let word = invite(&anna).unwrap();
    println!("{} letters: {word}; {:?}", word.len(), anna.hosted.as_ref().unwrap().link.reach());

    // Ben pastes the message he got.
    ben.go(Page::Join);
    ben.pasted(Some(format!("come and play!  {word}\r\n:-)")));
    until(&mut [&mut anna, &mut ben], "Ben sees the game", |x| state(x[1]) == Some(Visiting::Found));
    let found = ben.visited.as_ref().unwrap().found.clone().unwrap();
    assert_eq!((found.host.as_str(), found.battle.name.as_str(), found.battle.place(), found.battle.kind(), found.battle.most, found.players), ("Anna", "Anna's game", "Helm\u{2019}s Deep".into(), "Conquest".into(), 2, 1));
    assert!(guests(&anna).is_empty());
    ben.enter();
    until(&mut [&mut anna, &mut ben], "Ben is in", |x| state(x[1]) == Some(Visiting::In) && guests(x[0]) == ["Ben"]);
    assert_eq!(ben.host_doing(), Doing::Waiting);
    assert!(b.borrow().starts.is_empty());

    // Two places only: Cleo has to wait.
    cleo.go(Page::Join);
    cleo.pasted(Some(word.clone()));
    until(&mut [&mut anna, &mut ben, &mut cleo], "Cleo sees the game", |x| state(x[2]) == Some(Visiting::Found));
    cleo.enter();
    for _ in 0..50 { anna.logic(); ben.logic(); cleo.logic(); std::thread::sleep(Duration::from_millis(10)); }
    assert_eq!(state(&cleo), Some(Visiting::Entering));

    // Anna starts; Ben's game follows once hers takes players.
    anna.start_hosted();
    // The second address is where the guests' games look for servers.
    assert_eq!(a.borrow().starts[0].2.split(',').next(), Some("127.82.1.2"));
    until(&mut [&mut anna, &mut ben], "Ben hears that it is loading", |x| x[1].host_doing() == Doing::Loading);
    assert!(b.borrow().starts.is_empty());
    a.borrow_mut().said = Some(Said::Loading("Helm'sDeep".into()));
    until(&mut [&mut anna, &mut ben], "Ben's game starts", |_| !b.borrow().starts.is_empty());
    let (how, name, net) = b.borrow().starts[0].clone();
    assert_eq!((how, name.as_str(), net.as_str()), (Start::Join("127.82.2.3".into()), "Ben", "127.82.2.2,127.82.2.3"));

    // What the two games send arrives, from the address the other appears under.
    let (hers, his) = (game("127.82.1.2"), game("127.82.2.2"));
    let mut buffer = [0u8; 2000];
    his.send_to(&[7; 300], "127.82.2.3:2350").unwrap();
    let (n, from) = hers.recv_from(&mut buffer).unwrap();
    assert_eq!((n, from.to_string()), (300, "127.82.1.3:2350".into()));
    hers.send_to(&[8; 1100], from).unwrap();
    let (n, from) = his.recv_from(&mut buffer).unwrap();
    assert_eq!((n, from.to_string()), (1100, "127.82.2.3:2350".into()));

    b.borrow_mut().said = Some(Said::Playing(2, 2));
    until(&mut [&mut anna, &mut ben], "Anna sees Ben playing", |x| x[0].hosted.as_ref().unwrap().link.guests().iter().any(|p| p.doing == Doing::Playing && p.delay.is_some()));

    // Ben leaves, and the waiting Cleo gets his place by herself.
    ben.leave();
    assert_eq!((b.borrow().closed, ben.page), (1, Page::Home));
    until(&mut [&mut anna, &mut cleo], "Cleo gets the place", |x| state(x[1]) == Some(Visiting::In) && guests(x[0]) == ["Cleo"]);
    until(&mut [&mut anna, &mut cleo], "Cleo's game starts", |_| !c.borrow().starts.is_empty());

    // Anna removes her; the same invite does not help her any more.
    let id = anna.hosted.as_ref().unwrap().link.guests()[0].id;
    anna.hosted.as_mut().unwrap().link.remove(id);
    until(&mut [&mut anna, &mut cleo], "Cleo is told", |x| state(x[1]) == Some(Visiting::Removed));
    cleo.leave();
    cleo.go(Page::Join);
    cleo.pasted(Some(word));
    until(&mut [&mut anna, &mut cleo], "and stays out", |x| matches!(state(x[1]), Some(Visiting::Removed | Visiting::Failed(_))));

    // The window of a host is not simply closed.
    assert!(!anna.may_close());
    ben.go(Page::Join);
    ben.pasted(invite(&anna));
    ben.enter();
    until(&mut [&mut anna, &mut ben], "Ben is in again", |x| state(x[1]) == Some(Visiting::In));
    anna.quit();
    until(&mut [&mut anna, &mut ben], "Ben hears the goodbye", |x| state(x[1]) == Some(Visiting::Closed));
    assert_eq!(a.borrow().closed, 1);

    // The lines for a report name nobody.
    let lines = [&anna, &ben, &cleo].map(|x| x.log.lock().unwrap().join("\n")).join("\n");
    println!("{lines}");
    assert!(!["127.82", "Anna", "Ben", "Cleo", "CONQUEST"].iter().any(|s| lines.contains(s)));
}

/// CONQUEST_QUIET: host, join, the search and the list are as on a PC without a network.
#[test]
fn a_locked_launcher() {
    let (mut anna, _a) = with_connection("open-anna", "Anna", 15, vec![]);
    open(&mut anna, 2);
    until(&mut [&mut anna], "the invite", |x| invite(x[0]).is_some());
    let (mut ben, _b) = with_lock("locked-ben", "Ben", launcher::lock::Mode::Off, vec!["127.82.15.1:2350".parse().unwrap()]);
    const WORDS: &str = "This PC is not connected to a network";
    ben.keep("server", "127.82.15.40");
    ben.go(Page::Host);
    ben.create();
    assert!(ben.hosted.is_none() && ben.form.trouble.as_ref().is_some_and(|t| t.title == WORDS), "{:?}", ben.form.trouble);
    ben.go(Page::Join);
    ben.logic();
    ben.pasted(invite(&anna));
    for _ in 0..200 { anna.logic(); ben.logic(); std::thread::sleep(Duration::from_millis(10)); }
    assert!(ben.visited.is_none() && ben.join_trouble.as_ref().is_some_and(|t| t.title == WORDS), "{:?}", ben.join_trouble);
    assert!(ben.net.offline() && !ben.net.has_server() && ben.net.public() == List::None && ben.net.near().is_empty() && !anna.net.offline());
    assert!(ben.log.lock().unwrap().iter().any(|l| l.contains("uses no network")));
}

#[test]
fn a_game_at_home() {
    // Nobody finds a game that its host does not show.
    let (mut kurt, _k) = with_connection("kurt", "Kurt", 13, vec![]);
    let (mut lena, _l) = with_connection("lena", "Lena", 14, vec!["127.82.13.1:2350".parse().unwrap()]);
    kurt.keep("port", "2350");
    open(&mut kurt, 8);
    lena.go(Page::Join);
    for _ in 0..200 { kurt.logic(); lena.logic(); std::thread::sleep(Duration::from_millis(10)); }
    assert!(!kurt.form.show_home && lena.net.near().is_empty());
    drop((kurt, lena));

    let (mut dora, _d) = with_connection("dora", "Dora", 11, vec![]);
    let door: SocketAddr = "127.82.11.1:2350".parse().unwrap();
    let (mut emil, _e) = with_connection("emil", "Emil", 12, vec![door]);
    dora.keep("port", "2350");
    dora.form.show_home = true;
    open(&mut dora, 8);
    assert_eq!(dora.settings.own.get("show_home"), "yes");
    emil.go(Page::Join);
    until(&mut [&mut dora, &mut emil], "Emil sees the game without an invite", |x| !x[1].net.near().is_empty());
    let near = emil.net.near()[0].clone();
    assert_eq!((near.found.host.as_str(), near.found.battle.most), ("Dora", 8));
    emil.visit_near(&near, false);
    let asking = |a: &App| a.hosted.as_ref().unwrap().link.asking();
    until(&mut [&mut dora, &mut emil], "Dora is asked", |x| asking(x[0]).len() == 1 && x[1].visited.as_ref().unwrap().link.asked());
    for _ in 0..100 { dora.logic(); emil.logic(); std::thread::sleep(Duration::from_millis(10)); }
    assert_eq!((state(&emil), guests(&dora).len()), (Some(Visiting::Entering), 0));
    let (id, name) = asking(&dora).remove(0);
    assert_eq!(name, "Emil");
    dora.hosted.as_mut().unwrap().link.let_in(id);
    until(&mut [&mut dora, &mut emil], "Emil is in", |x| state(x[1]) == Some(Visiting::In));
    assert_eq!(emil.page, Page::Visit);
    // He was let in once: he comes back without another question.
    emil.join_again();
    until(&mut [&mut dora, &mut emil], "Emil is in again", |x| state(x[1]) == Some(Visiting::In) && guests(x[0]) == ["Emil"]);
}

#[test]
fn what_goes_wrong() {
    let (mut finn, _f) = with_connection("finn", "Finn", 21, vec![]);
    let (mut gina, _g) = with_connection("gina", "Gina", 22, vec![]);
    gina.go(Page::Join);
    open(&mut finn, 4);
    until(&mut [&mut finn], "the invite", |x| invite(x[0]).is_some());
    let word = invite(&finn).unwrap();
    assert_ne!(finn.hosted.as_ref().unwrap().link.reach().kind, Kind::Wait);
    for (text, title) in [("hello", "not an invite"), (&word[..60], "not complete"), (&word.replace(&word[20..22], "77"), "not complete")] {
        gina.pasted(Some(text.into()));
        let t = gina.join_trouble.clone().unwrap();
        println!("{t:?}");
        assert!(t.title.contains(title), "{t:?}");
    }
    // A game that is over does not answer any more.
    finn.end_for_all();
    let from = Instant::now();
    gina.pasted(Some(word.clone()));
    until(&mut [&mut finn, &mut gina], "nobody answers", |x| matches!(state(x[1]), Some(Visiting::Failed(_))));
    println!("after {:?}: {:?}", from.elapsed(), state(&gina));
    // A second game right after the first one: the port is free again.
    open(&mut finn, 4);
    until(&mut [&mut finn], "another invite", |x| invite(x[0]).is_some_and(|w| w != word));
}

/// Who was removed does not come back with the invite he has, not even as another
/// launcher. The others stay, and the new invite works.
#[test]
fn removed_is_removed() {
    let (mut anna, a) = with_connection("r-anna", "Anna", 5, vec![]);
    let (mut ben, b) = with_connection("r-ben", "Ben", 6, vec![]);
    let (mut cleo, _c) = with_connection("r-cleo", "Cleo", 7, vec![]);
    let _ = (&a, &b);
    open(&mut anna, 4);
    until(&mut [&mut anna], "the invite", |x| invite(x[0]).is_some());
    let old = invite(&anna).unwrap();
    for g in [&mut ben, &mut cleo] {
        g.pasted(Some(old.clone()));
        until(&mut [&mut anna, g], "found", |x| state(x[1]) == Some(Visiting::Found));
        g.enter();
        until(&mut [&mut anna, g], "in", |x| state(x[1]) == Some(Visiting::In));
    }
    until(&mut [&mut anna, &mut ben, &mut cleo], "both are listed", |x| guests(x[0]) == ["Ben", "Cleo"]);
    let id = anna.hosted.as_ref().unwrap().link.guests()[0].id;
    anna.hosted.as_mut().unwrap().link.remove(id);
    until(&mut [&mut anna, &mut ben, &mut cleo], "Ben is out", |x| state(x[1]) == Some(Visiting::Removed) && guests(x[0]) == ["Cleo"]);
    let new = invite(&anna).unwrap();
    assert_ne!(new, old);
    // He throws away what the launcher knows about itself and tries the old invite.
    drop(ben);
    let (mut eve, _e) = with_connection("r-eve", "Eve", 8, vec![]);
    eve.pasted(Some(old));
    until(&mut [&mut anna, &mut cleo, &mut eve], "the old invite is worth nothing", |x| matches!(state(x[2]), Some(Visiting::Failed(t)) if t.title == "This invite is no longer valid"));
    eve.pasted(Some(new));
    until(&mut [&mut anna, &mut cleo, &mut eve], "the new one works", |x| state(x[2]) == Some(Visiting::Found));
    assert_eq!((state(&cleo), guests(&anna)), (Some(Visiting::In), vec!["Cleo".to_string()]));
}

/// With a meeting server on this PC: seen in the public list, joined without an
/// invite, and the list no longer names a game that is not public.
#[test]
fn by_the_meeting_server() {
    let wire = UdpSocket::bind("127.82.20.1:0").unwrap();
    let place = wire.local_addr().unwrap().to_string();
    std::thread::spawn(move || {
        let (mut s, start, mut b) = (meet::server::Server::default(), Instant::now(), [0u8; 2048]);
        while let Ok((n, from)) = wire.recv_from(&mut b) {
            let now = 1_000_000 + start.elapsed().as_millis() as u64;
            s.packet(now, from, &b[..n], &mut |to, p| { let _ = wire.send_to(p, to); });
        }
    });
    let (mut anna, _) = with_connection("list-anna", "Anna", 61, vec![]);
    let (mut ben, _) = with_connection("list-ben", "Ben", 62, vec![]);
    ben.go(Page::Join);
    ben.logic();
    assert_eq!(ben.net.public(), List::None);
    ben.go(Page::Home);
    ben.logic();
    for a in [&mut anna, &mut ben] { a.keep("server", &place); }
    anna.form.show_all = true;
    open(&mut anna, 8);
    ben.go(Page::Join);
    until(&mut [&mut anna, &mut ben], "the game is in Ben's list", |x| matches!(x[1].net.public(), List::Games(g) if g.len() == 1));
    assert!(anna.hosted.as_ref().unwrap().link.listed() == Some(true));
    println!("{:?}", anna.hosted.as_ref().unwrap().link.reach());
    let List::Games(games) = ben.net.public() else { unreachable!() };
    assert_eq!((games[0].found.battle.name.as_str(), games[0].found.host.as_str(), games[0].other_version), ("Anna's game", "", false));
    ben.visit_near(&games[0], true);
    until(&mut [&mut anna, &mut ben], "Ben is in", |x| state(x[1]) == Some(Visiting::In) && guests(x[0]) == ["Ben"]);
    until(&mut [&mut anna, &mut ben], "and knows the way", |x| x[1].visited.as_ref().unwrap().found.as_ref().is_some_and(|f| !f.way.is_empty()));
    println!("{}", ben.visited.as_ref().unwrap().found.as_ref().unwrap().way);
    let lines = anna.log.lock().unwrap().iter().chain(ben.log.lock().unwrap().iter()).cloned().collect::<Vec<_>>().join("\n");
    assert!(!lines.contains(&place), "no address in the report: {lines}");
}

/// Whoever ends or leaves the game: his program says goodbye to the others' programs
/// first, and only then the connection goes. One that hangs does not keep it.
#[test]
fn the_games_say_goodbye() {
    let (mut anna, a) = with_connection("bye-anna", "Anna", 51, vec![]);
    let (mut ben, b) = with_connection("bye-ben", "Ben", 52, vec![]);
    for w in [&a, &b] { w.borrow_mut().slow = true; }
    let ended = |w: &Shared| { let mut w = w.borrow_mut(); w.said = None; w.end = Some(End::Closed); };
    let wait = |anna: &mut App, ben: &mut App| for _ in 0..100 { anna.logic(); ben.logic(); std::thread::sleep(Duration::from_millis(10)); };
    for hangs in [false, true] {
        open(&mut anna, 8);
        until(&mut [&mut anna], "the invite", |x| invite(x[0]).is_some());
        ben.go(Page::Join);
        ben.pasted(invite(&anna));
        until(&mut [&mut anna, &mut ben], "Ben sees the game", |x| state(x[1]) == Some(Visiting::Found));
        ben.enter();
        anna.start_hosted();
        a.borrow_mut().said = Some(Said::Playing(1, 1));
        let n = b.borrow().starts.len();
        until(&mut [&mut anna, &mut ben], "Ben's game starts", |_| b.borrow().starts.len() > n);
        if !hangs {
            // Ben leaves, and comes back.
            ben.leave();
            wait(&mut anna, &mut ben);
            assert_eq!((guests(&anna), ben.page, b.borrow().closed), (vec!["Ben".to_string()], Page::Home, 1));
            ended(&b);
            until(&mut [&mut anna, &mut ben], "his game has ended", |x| guests(x[0]).is_empty() && x[1].started.is_none());
            ben.go(Page::Join);
            ben.pasted(invite(&anna));
            ben.enter();
            until(&mut [&mut anna, &mut ben], "Ben's game starts again", |_| b.borrow().starts.len() > n + 1);
        }
        // Anna ends the game.
        let (closed, from) = (a.borrow().closed, Instant::now());
        anna.end_for_all();
        wait(&mut anna, &mut ben);
        assert_eq!((state(&ben), anna.page, anna.hosted.is_none(), a.borrow().closed), (Some(Visiting::In), Page::Home, true, closed + 1));
        if !hangs { ended(&a); }
        until(&mut [&mut anna, &mut ben], "Ben's launcher hears it", |x| state(x[1]) == Some(Visiting::Closed));
        assert!(hangs == (from.elapsed() > Duration::from_millis(2900)), "after {:?}", from.elapsed());
        if hangs { ended(&a); }
        ended(&b);
        until(&mut [&mut anna, &mut ben], "all is over", |x| x.iter().all(|a| a.started.is_none()));
        ben.leave();
    }
}

/// In place of the game's program: only text, and somewhere in it the fingerprint, as in the real one.
fn program(w: &Shared, id: &str, made: u32) {
    let bytes = [&[b'.'; 70_000][..], format!("CONQUEST-BUILD 1 {id} {made:08x};").as_bytes(), &[0; 500]].concat();
    std::fs::write(w.borrow().home.join(launcher::game::PROGRAM), bytes).unwrap();
}
/// Files of two battlefields.
fn files(a: &mut App, w: &Shared, shire: u8) {
    let folder = w.borrow().home.join("game");
    std::fs::create_dir_all(folder.join("Levels")).unwrap();
    std::fs::write(folder.join("Levels/level_info.dat"), b"levels").unwrap();
    std::fs::write(folder.join("Levels/Isengard.PAK"), [1; 500_000]).unwrap();
    std::fs::write(folder.join("Levels/Shire.PAK"), [shire; 500_000]).unwrap();
    a.check_folder(folder);
    a.logic();
    a.go(Page::Home);
}
/// A host in the game program itself, without a launcher: it tells its build, but nothing
/// about its files, and as long as it is in the game's lobby there is no battle yet.
#[test]
fn a_host_in_the_game_itself() {
    let (mut ben, b) = with_connection("inside-ben", "Ben", 42, vec![]);
    program(&b, "00112233445566aa", 2_000_000_000);
    files(&mut ben, &b, 6);
    let build = tunnel::Build::from_line("CONQUEST-BUILD 1 00112233445566aa 77359400;");
    assert_eq!(build.unwrap().made, 2_000_000_000);
    let place = tunnel::Settings::on_this_pc(std::net::Ipv4Addr::new(127, 82, 41, 1));
    let named = |map: &str, mode: &str| tunnel::Game { name: "Anna's game".into(), map: map.into(), mode: mode.into(), ..Default::default() };
    let host = tunnel::Host::start(tunnel::Settings { name: "Anna".into(), version: launcher::VERSION.into(), build, ..place }, tunnel::HostSettings { game: named("", ""), players: 8, ..Default::default() }).unwrap();
    host.set_status("waiting");
    until(&mut [&mut ben], "the invite", |_| host.invite().is_some());
    ben.go(Page::Join);
    ben.pasted(host.invite());
    until(&mut [&mut ben], "Ben sees the game", |x| state(x[0]) == Some(Visiting::Found));
    assert_eq!(ben.visited.as_ref().unwrap().found.as_ref().unwrap().battle.line(), "The host is choosing the battle");
    ben.enter();
    until(&mut [&mut ben], "Ben is in", |x| state(x[0]) == Some(Visiting::In) && host.peers().iter().any(|p| p.name == "Ben"));
    for _ in 0..50 { ben.logic(); std::thread::sleep(Duration::from_millis(10)); }
    assert!(b.borrow().starts.is_empty());

    // The battle begins, ends, and the next one begins.
    for n in 1..3 {
        host.set_game(named("Shire", "conquest"));
        host.set_status("playing");
        until(&mut [&mut ben], "Ben's game starts", |_| b.borrow().starts.len() == n);
        assert_eq!(ben.visited.as_ref().unwrap().found.as_ref().unwrap().battle.line(), "The Shire, Conquest");
        host.set_game(named("", ""));
        host.set_status("waiting");
        until(&mut [&mut ben], "the battle is over", |x| x[0].host_doing() == Doing::Waiting);
        { let mut w = b.borrow_mut(); w.said = None; w.end = Some(End::Closed); }
        until(&mut [&mut ben], "and Ben's game, too", |x| x[0].started.is_none());
    }
    drop(host);
    until(&mut [&mut ben], "Ben hears the goodbye", |x| state(x[0]) == Some(Visiting::Closed));
}

fn choose(a: &mut App, map: &str) { a.form.map = launcher::maps::MAPS.iter().position(|m| m.id == map).unwrap(); a.form.mode = 0; }

/// Ben's program is older, then newer, then the same; then his files differ in one of
/// two battlefields. No game starts before everything agrees.
#[test]
fn the_same_game_for_everybody() {
    let (mut anna, a) = with_connection("same-anna", "Anna", 31, vec![]);
    let (mut ben, b) = with_connection("same-ben", "Ben", 32, vec![]);
    program(&a, "00112233445566aa", 2_000_000_000);
    program(&b, "00112233445566bb", 1_900_000_000);
    files(&mut anna, &a, 5);
    files(&mut ben, &b, 6);
    choose(&mut anna, "Shire");
    anna.create();
    until(&mut [&mut anna], "the invite", |x| invite(x[0]).is_some());
    let word = invite(&anna);
    let failed = |x: &App| match state(x) { Some(Visiting::Failed(t)) => Some(t), _ => None };
    let refused = |x: &App| x.hosted.as_ref().unwrap().link.refused();

    ben.go(Page::Join);
    ben.pasted(word.clone());
    until(&mut [&mut anna, &mut ben], "Ben may not join", |x| failed(x[1]).is_some());
    println!("Ben reads:  {:?}\nAnna reads: {:?}", failed(&ben).unwrap(), refused(&anna));
    assert!(failed(&ben).unwrap().text.starts_with("Anna has a newer version of the game program. Get the same version"));
    assert_eq!(refused(&anna)[0].title, "Ben could not join");

    // Ben gets a program that is even newer, without closing his launcher.
    program(&b, "00112233445566cc", 2_100_000_000);
    ben.typed();
    until(&mut [&mut anna, &mut ben], "nor with this one", |x| failed(x[1]).is_some());
    assert!(failed(&ben).unwrap().text.starts_with("Anna has an older version"));
    assert_eq!((refused(&anna).len(), refused(&anna)[0].text.contains("newer version")), (1, true));

    program(&b, "00112233445566aa", 2_000_000_000);
    ben.typed();
    until(&mut [&mut anna, &mut ben], "Ben sees that his files differ", |x| state(x[1]) == Some(Visiting::Found) && x[1].other_files());
    ben.enter();
    anna.start_hosted();
    a.borrow_mut().said = Some(Said::Loading("Shire".into()));
    until(&mut [&mut anna, &mut ben], "Anna sees why he does not come", |x| x[0].hosted.as_ref().unwrap().link.guests().iter().any(|p| p.doing == Doing::OtherFiles));
    assert!(refused(&anna).is_empty());
    for _ in 0..50 { anna.logic(); ben.logic(); std::thread::sleep(Duration::from_millis(10)); }
    assert!(b.borrow().starts.is_empty());

    // Another battlefield, where the files are the same: his game starts by itself.
    a.borrow_mut().said = None;
    anna.logic();
    choose(&mut anna, "Isengard");
    anna.change();
    anna.start_hosted();
    a.borrow_mut().said = Some(Said::Loading("Isengard".into()));
    until(&mut [&mut anna, &mut ben], "Ben's game starts", |_| !b.borrow().starts.is_empty());
    assert_eq!(launcher::report::text(&ben).lines().find(|l| l.starts_with("Build of")).unwrap(), "Build of the game program: 00112233445566aa, made on 18 May 2033");
    let notes = std::fs::read_to_string(b.borrow().home.join("user/launcher-checked.txt")).unwrap();
    println!("{notes}");
    assert!(notes.lines().count() >= 4 && notes.contains("shire.pak") && !notes.contains("moria"), "only what was needed was read");
}

/// The host's launcher tells the others' that its game went away without a goodbye.
#[test]
fn a_crash_reaches_the_guests() {
    let (mut anna, a) = with_connection("crash-anna", "Anna", 53, vec![]);
    let (mut ben, b) = with_connection("crash-ben", "Ben", 54, vec![]);
    open(&mut anna, 8);
    until(&mut [&mut anna], "the invite", |x| invite(x[0]).is_some());
    ben.go(Page::Join);
    ben.pasted(invite(&anna));
    ben.enter();
    anna.start_hosted();
    a.borrow_mut().said = Some(Said::Playing(1, 8));
    until(&mut [&mut anna, &mut ben], "Ben's game starts", |_| b.borrow().starts.len() == 1);
    b.borrow_mut().said = Some(Said::Playing(2, 8));
    (a.borrow_mut().said, a.borrow_mut().end) = (None, Some(End::Crashed(Cause::Unknown)));
    let from = Instant::now();
    until(&mut [&mut anna, &mut ben], "Ben's game is closed", |x| b.borrow().closed == 1 && x[1].started.is_none());
    assert!((3..6).contains(&from.elapsed().as_secs()) && ben.host_doing() == Doing::Stopped && state(&ben) == Some(Visiting::In));
    anna.start_hosted();
    a.borrow_mut().said = Some(Said::Playing(1, 8));
    until(&mut [&mut anna, &mut ben], "Ben follows into the next battle", |_| b.borrow().starts.len() == 2);
}
