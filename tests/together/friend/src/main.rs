//! friend.exe: the other person of a test. It is the launcher without its window: the same `App`
//! (which decides when a game starts), the same connection and the same start of the game, so what
//! happens to these friends happens to people with the launcher built from this source.
//! Nothing leaves this PC, and its games are unseen and silent.
//!
//! friend join work=<folder> program=<game program> at=<127.x.y.z> invite=<file> [..]
//!     Friends paste the invite as soon as the file has one, press Join, and leave when it is over.
//!     names=Ben,Cleo   one friend for each name, at x.y.z, x.y+1.z ..      later=2   seconds between them
//!     wait=180         seconds to wait for the invite                      stay=0    leave after so many seconds in the battle
//! friend host work=<folder> program=<game program> at=<127.x.y.z> [..]
//!     The launcher as the host. Its invite goes to <work>/clipboard.txt.
//!     name=Anna   map=Weathertop   mode=teamdm   players=8   guests=1 (starts the battle when so many are there)
//! Both: seconds=300 (then all leave)   pictures=yes (of the launcher's window, whenever its words change)
//!
//! LAUNCHER_GAME is the folder of the game's files. Each person has a folder <work>/<name> with the
//! game's own user folder, window-<seconds>.png and friend.log: every state with its time, the words
//! in the window, TOLD: what the player is told at the end, and a last line RESULT.
//! Orders while it runs: lines in <work>/do.txt, "Ben leave", "all close", "host end", "quit" (`Seat::does`).
//! The exit code is 0 if all of them have been in a battle.

mod screen;
mod seat;

use launcher::app::Page;
use launcher::maps::{MAPS, Mode};
use launcher::net::Visiting;
use seat::Seat;
use std::collections::HashMap;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

/// Seconds since the start.
fn since() -> f32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}
fn pause(ms: u64) { std::thread::sleep(Duration::from_millis(ms)); }

struct Options(HashMap<String, String>);
impl Options {
    fn text(&self, key: &str) -> Option<&str> { self.0.get(key).map(String::as_str) }
    fn needed(&self, key: &str) -> &str { self.text(key).unwrap_or_else(|| panic!("{key}=.. is missing, see the top of main.rs")) }
    fn number<T: std::str::FromStr>(&self, key: &str, other: T) -> T { self.text(key).map_or(other, |v| v.parse().unwrap_or_else(|_| panic!("{key}={v} is no number"))) }
    fn work(&self) -> PathBuf { self.needed("work").into() }
    fn seat(&self, name: &str, n: u32) -> Seat {
        let first: Ipv4Addr = self.needed("at").parse().expect("at=127.x.y.z");
        assert!(first.is_loopback(), "tests stay on this PC");
        Seat::new(&self.work(), Path::new(self.needed("program")), name, (u32::from(first) + (n << 8)).into(), self.text("pictures") == Some("yes"))
    }
}

fn main() {
    since();
    // Whatever starts this program: its games are hidden and silent, and never outlive it.
    unsafe {
        std::env::set_var("CONQUEST_QUIET", "1");
        std::env::remove_var("CONQUEST_SHOW");
    }
    end_with_me();
    let mut words = std::env::args().skip(1);
    let task = words.next().unwrap_or_default();
    let options = Options(words.map(|w| w.split_once('=').map(|(k, v)| (k.into(), v.into())).unwrap_or_else(|| panic!("{w}: not key=value"))).collect());
    std::process::exit(match task.as_str() {
        "join" => join(&options),
        "host" => host(&options),
        _ => panic!("friend join .. or friend host .., see the top of main.rs"),
    });
}

/// What is in the clipboard file, once there is an invite in it.
fn invite(file: &str) -> Option<String> { std::fs::read_to_string(file).ok().filter(|t| tunnel::Invite::read(t).is_ok()) }

/// One friend while he joins: whether he has pressed Join, and since when it is over for him.
#[derive(Default, Clone)]
struct Visit { entered: bool, over: Option<Instant> }

fn join(o: &Options) -> i32 {
    let work = o.work();
    let names: Vec<&str> = o.text("names").unwrap_or("Ben").split(',').collect();
    let (later, stay): (f32, f32) = (o.number("later", 2.0), o.number("stay", 0.0));
    let mut seats: Vec<Seat> = names.iter().enumerate().map(|(n, name)| o.seat(name, n as u32)).collect();
    // As in the launcher's window: first it looks for the game's files.
    let begun = Instant::now();
    while seats.iter().any(|s| s.app.look.is_some()) && begun.elapsed().as_secs() < 90 {
        seats.iter_mut().for_each(Seat::step);
        pause(20);
    }
    for s in &mut seats {
        let files = s.app.files.as_ref().map(|r| r.verdict());
        s.say(&format!("the game's files: {files:?}"));
        s.app.go(Page::Join);
    }
    let begun = Instant::now();
    let text = loop {
        if let Some(t) = invite(o.needed("invite")) { break t; }
        if begun.elapsed().as_secs() > o.number("wait", 180) {
            println!("no invite came");
            return 2;
        }
        pause(100);
    };
    let begun = Instant::now();
    let mut visits = vec![Visit::default(); seats.len()];
    loop {
        for (n, (s, v)) in seats.iter_mut().zip(&mut visits).enumerate() {
            s.step();
            if !v.entered && s.app.visited.is_none() && s.app.join_trouble.is_none() && begun.elapsed().as_secs_f32() > later * n as f32 {
                s.mark("pasted");
                s.say("pastes the invite");
                s.app.pasted(Some(text.clone()));
            }
            // "Join" can be pressed as soon as the launcher shows the game.
            if !v.entered && s.app.visited.as_ref().is_some_and(|v| v.link.state() == Visiting::Found) {
                s.window();
                s.say("presses Join");
                s.app.enter();
                v.entered = true;
            }
            if stay > 0.0 && s.app.visited.is_some() && s.in_battle.is_some_and(|t| since() - t > stay) { s.does("leave"); }
            let gone = match &s.app.visited {
                None => v.entered || s.app.join_trouble.is_some(),
                Some(v) => matches!(v.link.state(), Visiting::Closed | Visiting::Removed | Visiting::Failed(_)),
            };
            v.over = if gone && s.app.started.is_none() { v.over.or(Some(Instant::now())) } else { None };
        }
        for (who, what) in orders(&work) {
            if what == "quit" { return finish(&mut seats, "quit"); }
            for s in seats.iter_mut().filter(|s| who == "all" || who == s.name) { s.does(&what); }
        }
        if visits.iter().all(|v| v.over.is_some_and(|t| t.elapsed().as_secs() >= 3)) { return finish(&mut seats, "all is over"); }
        if since() > o.number("seconds", 300.0) { return finish(&mut seats, "time is over"); }
        pause(20);
    }
}

fn host(o: &Options) -> i32 {
    let work = o.work();
    let mut s = o.seat(o.text("name").unwrap_or("Anna"), 0);
    while s.app.look.is_some() {
        s.step();
        pause(20);
    }
    let (map, mode) = (o.text("map").unwrap_or("Weathertop"), o.text("mode").unwrap_or("teamdm"));
    s.app.go(Page::Host);
    s.app.form.mode = Mode::from_id(mode).expect("a mode") as usize;
    s.app.form.map = MAPS.iter().position(|m| m.id == map).expect("a map");
    s.app.form.players = o.number("players", 8);
    s.app.create();
    let (mut told, mut started) = (String::new(), false);
    loop {
        s.step();
        let (invite, here) = s.app.hosted.as_ref().map_or((None, 0), |h| (h.link.invite(), h.link.guests().len()));
        if let Some(i) = invite && i != told {
            // So that nobody reads half of it.
            std::fs::write(work.join("clipboard.new"), &i).unwrap();
            std::fs::rename(work.join("clipboard.new"), work.join("clipboard.txt")).unwrap();
            s.say("invite copied");
            told = i;
        }
        if !started && here >= o.number("guests", 1) {
            started = true;
            s.does("start");
        }
        for (_, what) in orders(&work) {
            if what == "quit" { return finish(&mut [s], "quit"); }
            started |= what == "start";
            s.does(&what);
        }
        if since() > o.number("seconds", 300.0) { return finish(&mut [s], "time is over"); }
        if started && s.app.hosted.is_none() && s.app.started.is_none() { return finish(&mut [s], "over"); }
        pause(20);
    }
}

/// All leave, their games end, and each says when he got how far.
fn finish(seats: &mut [Seat], why: &str) -> i32 {
    for s in seats.iter_mut() {
        s.window();
        s.say(&format!("ends: {why}"));
        s.app.quit();
    }
    let begun = Instant::now();
    while seats.iter().any(|s| s.app.started.is_some()) && begun.elapsed().as_secs() < 14 {
        for s in seats.iter_mut() { s.app.logic(); }
        pause(50);
    }
    for s in seats.iter_mut() { s.result(); }
    if seats.iter().all(|s| s.first.contains_key("playing")) { 0 } else { 2 }
}

/// Lines of <work>/do.txt: who and what. A line of one word is for all.
fn orders(work: &Path) -> Vec<(String, String)> {
    let file = work.join("do.txt");
    let Ok(text) = std::fs::read_to_string(&file) else { return vec![] };
    let _ = std::fs::remove_file(&file);
    let split = |l: &str| l.split_once(' ').map_or(("all".into(), l.into()), |(who, what)| (who.into(), what.trim().into()));
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(split).collect()
}

/// Windows ends every game started from here together with this program, however that ends.
fn end_with_me() {
    use windows_sys::Win32::System::{JobObjects::*, Threading::GetCurrentProcess};
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let set = SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32);
        assert!(set != 0 && AssignProcessToJobObject(job, GetCurrentProcess()) != 0, "its games could outlive this program");
    }
}
