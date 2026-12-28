//! With the real game's files and the real game, both of which are not part of
//! the project. They run only when asked for, and nothing appears on the screen:
//!   LAUNCHER_GAME=<folder of the game> cargo test --test real -- --ignored files
//!   LAUNCHER_GAME=.. LAUNCHER_WORK=<empty folder> LAUNCHER_PORT=<program> CONQUEST_QUIET=1 cargo test --test real -- --ignored battle

use launcher::app::{App, Lines, Page};
use launcher::files::Verdict;
use launcher::game::{End, Real, Said, Start};
use launcher::net::Visiting;
use launcher::outside::Windows;
use launcher::real_net::{RealNet, key};
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

fn given(name: &str) -> PathBuf { std::env::var_os(name).unwrap_or_else(|| panic!("{name} is not set")).into() }

#[test]
#[ignore = "needs the game's files"]
fn files() {
    let folder = given("LAUNCHER_GAME");
    let from = Instant::now();
    let r = launcher::files::check(&folder, &[launcher::win::system32()]);
    println!("{:?} in {:?}: {r:?}", r.verdict(), from.elapsed());
    assert_eq!(r.verdict(), Verdict::Complete);
    // The folder above it, as people choose it.
    assert_eq!(launcher::files::meant(folder.parent().unwrap()), folder);
}

/// The player's own game: tests make room for it at once.
fn player_plays() -> bool {
    let list = std::process::Command::new("tasklist").args(["/NH", "/FI", "IMAGENAME eq Conquest Rust.exe"]).output().unwrap().stdout;
    String::from_utf8_lossy(&list).contains("Conquest Rust")
}
fn launcher(work: &Path, name: &str, n: u8) -> App {
    let home = work.join(name);
    std::fs::create_dir_all(home.join("user")).unwrap();
    std::fs::copy(given("LAUNCHER_PORT"), home.join("conquest.exe")).unwrap();
    std::fs::write(home.join("conquest.ini"), format!("game_folder = {}\r\nsound = no\r\n", given("LAUNCHER_GAME").display())).unwrap();
    let own = home.join("user/launcher.ini");
    std::fs::write(&own, format!("name = {name}\r\nfirewall_told = yes\r\n")).unwrap();
    let lines = Lines::default();
    let (log, wake): (_, launcher::Wake) = (lines.clone(), Arc::new(|| ()));
    let place = launcher::lock::Mode::Test(Ipv4Addr::new(127, 82, n, 1));
    let mut net = RealNet::new(&own, key(&own), place, wake.clone(), Arc::new(move |s| launcher::app::keep_line(&log, s)));
    net.program("conquest.exe");
    let mut a = App::new(Box::new(Windows { home: home.clone(), wake: wake.clone() }), Box::new(net), Box::new(Real::new(home, "conquest.exe", wake)));
    a.log = lines;
    a
}
struct Both { host: App, guest: App, from: Instant, asked: Instant, last: String }
impl Both {
    #[track_caller]
    fn until(&mut self, what: &str, most: u64, so: impl Fn(&App, &App) -> bool) {
        let from = Instant::now();
        loop {
            self.host.logic();
            self.guest.logic();
            let now = format!("host {:?} {:?}, guest {:?} {:?}", self.host.said, self.host.last_end, self.guest.said, self.guest.last_end);
            if now != self.last { println!("{:6.1} s  {now}", self.from.elapsed().as_secs_f32()); self.last = now; }
            if so(&self.host, &self.guest) { println!("{:6.1} s  {what}", self.from.elapsed().as_secs_f32()); return; }
            if self.asked.elapsed() > Duration::from_secs(1) {
                self.asked = Instant::now();
                assert!(!player_plays(), "STOPPED for the player");
            }
            assert!(from.elapsed() < Duration::from_secs(most), "not in {most} s: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
impl Drop for Both { fn drop(&mut self) { self.host.games.close(); self.guest.games.close(); std::thread::sleep(Duration::from_secs(3)); } }

#[test]
#[ignore = "needs the game"]
fn battle() {
    assert!(std::env::var_os("CONQUEST_QUIET").is_some() && !player_plays());
    let work = given("LAUNCHER_WORK");
    let mut b = Both { host: launcher(&work, "Anna", 41), guest: launcher(&work, "Ben", 42), from: Instant::now(), asked: Instant::now(), last: String::new() };
    b.until("both have found the game's files", 60, |h, g| h.files.is_some() && g.files.is_some());
    assert_eq!(b.host.files.as_ref().unwrap().verdict(), Verdict::Complete);
    b.host.go(Page::Host);
    // 500 points, 20 minutes, 5 computer soldiers of normal skill, no heroes, any side.
    b.host.form.rules = [4, 2, 2, 2, 1, 1, 2, 1];
    b.host.create();
    b.until("the invite", 10, |h, _| h.hosted.as_ref().unwrap().link.invite().is_some());
    let invite = b.host.hosted.as_ref().unwrap().link.invite();
    b.guest.go(Page::Join);
    b.guest.pasted(invite);
    b.guest.enter();
    b.until("Ben is in the group", 10, |_, g| g.visited.as_ref().unwrap().link.state() == Visiting::In);
    b.host.start_hosted();
    let two = |a: &App| matches!(a.said, Some(Said::Playing(2, _)));
    b.until("both are in one battle", 120, |h, g| two(h) && two(g));
    let one = |a: &App| matches!(a.said, Some(Said::Playing(1, _)));
    let log = std::fs::read(work.join("Anna/user/conquest.log")).unwrap();
    let log = String::from_utf8_lossy(&log).into_owned();
    let line = log.lines().find(|l| l.contains("rules of this match")).unwrap_or("the game does not tell its rules");
    println!("{line}");
    assert!(line.contains("500 to win, 1200 s, heroes 0, skill 1, soldiers 1, equal sides 0"));
    let from = Instant::now();
    b.until("still so 30 seconds later", 40, |h, g| { assert!(h.started.is_some() && g.started.is_some()); from.elapsed() > Duration::from_secs(30) && two(h) && two(g) });
    for p in b.host.hosted.as_ref().unwrap().link.guests() { println!("{p:?}"); }
    // The guest's game goes away without a word, as in a crash or a power cut.
    if let Some(Start::Join(_)) = b.guest.started { b.guest.games.close(); }
    b.until("Ben's game is closed", 20, |_, g| g.started.is_none());
    assert!(!matches!(b.guest.last_end, Some(End::Crashed(_))));
    b.guest.start_visit();
    b.until("Ben is back in the battle", 120, |h, g| two(h) && two(g));
    // He leaves by the launcher: his game's goodbye still gets through.
    b.guest.leave();
    b.until("his place is free in the host's game", 6, |h, _| one(h));
    b.until("and his game is closed", 20, |_, g| g.started.is_none());
    b.guest.go(Page::Join);
    b.guest.pasted(b.host.hosted.as_ref().unwrap().link.invite());
    b.guest.enter();
    b.until("Ben is in the battle for the third time", 120, |h, g| two(h) && two(g));
    // The host ends it; the guest's game closes and says why.
    b.host.end_for_all();
    b.until("the host's game is closed", 20, |h, _| h.started.is_none());
    b.until("Ben hears it", 40, |_, g| g.visited.as_ref().unwrap().link.state() == Visiting::Closed);
    let from = Instant::now();
    b.until("and his game closes too", 60, |_, g| g.started.is_none());
    // By itself or through the launcher, but without the long wait for a host who is silent.
    assert!(from.elapsed() < Duration::from_secs(10), "it took {:?}", from.elapsed());
    assert!(matches!(&b.guest.last_end, None | Some(End::Over(_))), "{:?}", b.guest.last_end);
}
