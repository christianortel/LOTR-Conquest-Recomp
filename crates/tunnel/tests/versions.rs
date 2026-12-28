//! Host and guests with different builds of the game program, over real sockets and
//! with pretended games.
mod world;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tunnel::*;
use world::*;

fn wait(ms: u64) { std::thread::sleep(Duration::from_millis(ms)); }

/// What a game program carries, and what it tells when it hosts or joins by itself.
#[test]
fn the_line_in_a_game_program() {
    assert_eq!(Build::from_line("CONQUEST-BUILD 1 00000000deadbeef 6b49d200;"), Some(Build { id: [0, 0, 0, 0, 0xde, 0xad, 0xbe, 0xef], made: 0x6b49_d200 }));
    for bad in ["", "CONQUEST-BUILD 1 ", "CONQUEST-BUILD 1 00000000deadbeef 6b49d200", "CONQUEST-BUILD 1 0000000000000000 6b49d200;", "CONQUEST-BUILD 2 00000000deadbeef 6b49d200;", "CONQUEST-BUILD 1 deadbeef 6b49d200;"] {
        assert_eq!(Build::from_line(bad), None, "{bad:?}");
    }
}

/// The guest reads what differs and what to do, the host sees who could not join, and
/// no packet passes between the games. With the right version the same invite works.
#[test]
fn another_game_program() {
    let _one = alone();
    let calls = Arc::new(Mutex::new(0));
    let count = calls.clone();
    let sb = Settings { build: Some(build(5)), notify: Some(Arc::new(move || *count.lock().unwrap() += 1)), ..here(1, "Ben") };
    let host_game = Fake::new(&sb);
    let host = Host::start(sb, game()).unwrap();
    let invite = host.invite().unwrap();
    let none = Build::default();
    let key = Key::new().to_text();
    let cases = [
        (build(4), "Ben has a newer version of the game program. Get the same version and try again.", "Anna has an older version of the game program. Tell Anna to get the same version as you."),
        (build(6), "Ben has an older version of the game program. Ask Ben to get the same version as you, then try again.", "Anna has a newer version of the game program. Get the same version, then open your game again."),
        (Build { id: [9; 8], ..build(5) }, "Your game program is not the same as the one Ben has. Both of you should get the newest version, then try again.", "Anna has a different game program. Everybody should get the newest version."),
        (none, "\u{201c}Conquest Rust.exe\u{201d} is not in the launcher\u{2019}s folder. Copy it there again, then try again.", "Anna has no \u{201c}Conquest Rust.exe\u{201d} in the folder of the launcher. It has to be copied there again."),
    ];
    for (theirs, guest_reads, host_reads) in cases {
        let s = Settings { build: Some(theirs), key: Key::from_text(&key).unwrap(), ..here(20, "Anna") };
        let anna_game = Fake::new(&s);
        let anna = Guest::look(&invite, s).unwrap();
        // The game is already running and speaks as soon as it can.
        let _ = anna.enter();
        for _ in 0..10 { let _ = anna_game.play.send_to(&[1; 50], at("127.81.0.22:2350")); let _ = anna_game.search.send_to(&[1; 23], at("127.81.0.22:2360")); wait(10); }
        until("refused", 1.0, || matches!(anna.state(), State::Ended(_)));
        let State::Ended(problem) = anna.state() else { panic!() };
        println!("guest: {problem}\nhost:  {}. {}", host.refused()[0].title(), host.refused()[0].text());
        assert_eq!((problem.kind().as_str(), problem.text().as_str()), ("OtherGame", guest_reads));
        assert_eq!(host.refused().iter().map(|r| (r.title(), r.text())).collect::<Vec<_>>(), [("Anna could not join".into(), host_reads.into())], "one line for one player");
        assert_eq!((anna.found(), host.peers().len()), (None, 1));
        // The host's own launcher asks the game now and then what it says of itself.
        let search = std::iter::repeat_with(|| Fake::maybe(&host_game.search, 50)).find(|p| p.as_ref().is_none_or(|p| p.0[0] != 10)).flatten();
        assert_eq!((Fake::maybe(&host_game.play, 50), search), (None, None));
    }
    assert!(*calls.lock().unwrap() >= cases.len(), "the host's window is told");
    // Anna has got the right one.
    let s = Settings { build: Some(build(5)), key: Key::from_text(&key).unwrap(), version: "another launcher".into(), ..here(20, "Anna") };
    let anna_game = Fake::new(&s);
    let anna = Guest::look(&invite, s).unwrap();
    anna.enter().unwrap();
    until("in", 2.0, || anna.state() == State::In);
    assert!(host.refused().is_empty(), "nothing to complain about any more");
    anna_game.play.send_to(&[7; 300], at("127.81.0.22:2350")).unwrap();
    assert_eq!(Fake::get(&host_game.play).0, [7; 300]);
}

/// Sixteen people with an old version: the list stays short.
#[test]
fn many_with_another_version() {
    let _one = alone();
    let host = Host::start(here(1, "Ben"), game()).unwrap();
    for n in 0..12 {
        let g = Guest::look(&host.invite().unwrap(), Settings { build: Some(build(0)), ..here(20, &format!("Guest {n}")) }).unwrap();
        until("refused", 2.0, || matches!(g.state(), State::Ended(_)));
    }
    let names: Vec<_> = host.refused().into_iter().map(|r| r.name).collect();
    assert_eq!(names, (4..12).map(|n| format!("Guest {n}")).collect::<Vec<_>>());
    host.forget_refused();
    assert!(host.refused().is_empty());
}

/// The fingerprint of the map's files comes together with the map, never apart from it.
#[test]
fn files_of_the_map() {
    let _one = alone();
    let host = Host::start(here(1, "Ben"), HostSettings { game: Game { map: "0".into(), files: [0; 8], ..Game::default() }, ..HostSettings::default() }).unwrap();
    let anna = Guest::look(&host.invite().unwrap(), here(20, "Anna")).unwrap();
    anna.enter().unwrap();
    until("in", 2.0, || anna.state() == State::In);
    for n in 1..40u8 {
        host.set_game(Game { map: n.to_string(), files: [n; 8], ..Game::default() });
        until("told", 1.0, || {
            let g = anna.found().unwrap().game;
            assert_eq!(g.files, [g.map.parse::<u8>().unwrap(); 8]);
            g.files == [n; 8]
        });
    }
}
