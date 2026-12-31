//! A pretended PC, connection and game, so that every page and state can be
//! shown and played through without any of them.
#![allow(dead_code)]

use launcher::app::App;
use conquest_pe::{Misfit, Why};
use launcher::files::{Fault, PROGRAM, Report};
use launcher::game::{Battle, End, Games, Said, Start};
use launcher::net::*;
use launcher::outside::{Look, Outside};
use launcher::parts::Kind;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};

pub const INVITE: &str = "CONQUEST0G4K7PQX2M9RTDW6HA3FJC81NVB5TE7M2QZKXP4WYS6HRG0D8CFAJ3N1V9TB5EKQ7M2XZP4WYS6HR";

/// What happens around the launcher; tests change it while the launcher runs.
pub struct World {
    pub home: PathBuf,
    /// `None` as long as the search goes on.
    pub report: Option<Option<Report>>,
    pub chosen: Option<PathBuf>,
    pub opened: Vec<String>,
    pub awake: bool,

    pub reach: Reach,
    pub invite: Option<String>,
    pub guests: Vec<Person>,
    pub removed: Vec<u32>,
    /// People from the home network at the door, and what the host said to them.
    pub asking: Vec<(u32, String)>,
    pub answered: Vec<(u32, bool)>,
    /// This player asks at somebody else's door.
    pub asked: bool,
    /// How often a new invite was made.
    pub renewed: u32,
    pub told: Vec<Doing>,
    pub hosting: Option<Battle>,
    pub host_trouble: Option<Trouble>,

    pub visiting: Visiting,
    pub found: Option<Found>,
    pub people: Vec<Person>,
    pub entered: bool,
    pub files: Files,
    pub refused: Vec<Trouble>,
    pub near: Vec<Near>,
    pub list: List,
    pub shown: Option<Shown>,
    pub listening: bool,

    pub starts: Vec<(Start, String, String)>,
    pub start_error: Option<String>,
    pub said: Option<Said>,
    pub end: Option<End>,
    /// The game takes its time to close.
    pub slow: bool,
    pub closed: u32,
    /// This copy of the game has pictures of its battlefields.
    pub pictures: bool,
    /// Where newer versions are; empty: this launcher knows no such page.
    pub page: &'static str,
    pub today: [u16; 5],
    /// A run in which nobody may be asked.
    pub locked: bool,
    /// The launcher may bring new versions itself; the last update that was begun.
    pub updates: bool,
    pub update: Option<launcher::update::Job>,
    /// How often that page was asked for the newest version, and what it says; None: nothing yet.
    pub asked_web: u32,
    pub file: Option<Option<Vec<u8>>>,
    /// Whoever still waits for it.
    pub waits: Vec<std::sync::mpsc::Sender<Option<Vec<u8>>>>,
    /// How often something came from another thread, for instance a picture.
    pub woken: Arc<std::sync::atomic::AtomicU32>,
}
pub type Shared = Rc<RefCell<World>>;

pub fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("conquest-launcher-pages-{}-{name}", std::process::id()));
    // Two tests with one folder would delete each other's files, only now and then.
    static TAKEN: std::sync::Mutex<Vec<(PathBuf, std::thread::ThreadId)>> = std::sync::Mutex::new(Vec::new());
    let mut taken = TAKEN.lock().unwrap_or_else(|e| e.into_inner());
    let me = std::thread::current().id();
    assert!(!taken.iter().any(|t| t.0 == d && t.1 != me), "another test uses the folder {name:?}");
    taken.push((d.clone(), me));
    drop(taken);
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(d.join("user")).unwrap();
    d
}
pub fn complete() -> Report { Report { folder: "D:\\Games\\The Lord of the Rings Conquest".into(), ..Default::default() } }
pub fn reach(kind: Kind) -> Reach {
    let (title, text, help) = match kind {
        Kind::Wait => ("Checking whether friends can reach you", "This takes a few seconds.", None),
        Kind::Ok => ("Friends on the internet should be able to join", "Your router says that it lets them through. If someone still cannot join, look in Help.", None),
        _ => ("Friends in other homes cannot join you", "Your router does not let them in. The quickest way: let a friend host, and join there.", Some(Topic::Router)),
    };
    Reach { kind, title: title.into(), text: text.into(), help, home_only: help.is_some() }
}
pub fn person(id: u32, name: &str, doing: Doing) -> Person { Person { id, you: false, name: name.into(), doing, delay: Some(20 + id * 13), loss: 0.0, silent: 0, by_server: false } }
pub fn found() -> Found {
    Found { host: "Ben".into(), battle: Battle { name: "Ben's game".into(), map: "PelennorFields".into(), mode: "ctr".into(), most: 8, ..Battle::default() }, players: 3, delay: Some(31), way: String::new() }
}

/// What the page says of a version so many after this launcher's own; the oldest that can
/// play with it is `together` after it.
pub fn news(newer: u32, together: u32, words: &str) -> Vec<u8> {
    let own = |more: u32| { let (front, last) = launcher::VERSION.rsplit_once('.').unwrap(); format!("{front}.{}", last.parse::<u32>().unwrap() + more) };
    format!("version {}\ntogether {}\nwords {words}\n", own(newer), own(together)).into_bytes()
}
pub const PAGE: &str = "https://example.org/conquest";

/// A launcher whose player has a name already, unless `first`.
pub fn launcher(name: &str, first: bool) -> (App, Shared) {
    let home = folder(name);
    if !first { std::fs::write(home.join("user/launcher.ini"), "name = Anna\r\n").unwrap(); }
    let w = Rc::new(RefCell::new(World {
        home, report: Some(Some(complete())), chosen: None, opened: vec![], awake: false,
        reach: reach(Kind::Wait), invite: None, guests: vec![], removed: vec![], asking: vec![], answered: vec![], asked: false, renewed: 0, told: vec![], hosting: None, host_trouble: None,
        visiting: Visiting::Looking, found: None, people: vec![], entered: false, files: Files::Same, refused: vec![], near: vec![], list: List::None, shown: None, listening: false,
        starts: vec![], start_error: None, said: None, end: None, slow: false, closed: 0, pictures: false, woken: Arc::default(),
        page: "", today: [2026, 12, 26, 17, 5], locked: false, updates: false, update: None, asked_web: 0, file: None, waits: vec![],
    }));
    (again(&w), w)
}
/// The launcher started once more, with the files it wrote before.
pub fn again(w: &Shared) -> App {
    launcher::parts::forget_pictures();
    App::new(Box::new(Pc(w.clone())), Box::new(Connection(w.clone())), Box::new(Game(w.clone())))
}
pub fn incomplete() -> Report {
    Report {
        levels: vec![("Levels/Moria.BIN", Fault::Missing), ("Levels/Moria.PAK", Fault::Missing), ("Levels/Shire.BIN", Fault::Size { is: 88_000_000, should: 145_000_000 })],
        rest: vec![("Video/intro.bik", Fault::Size { is: 0, should: 5 })], ..complete()
    }
}
/// One of the game's two programs does not fit.
pub fn misfit(file: &'static str, why: Why) -> Report {
    Report { needed: vec![(file, Fault::Program(Misfit { file: file.into(), why, facts: "7340032 bytes, built 13 January 2009 (496d0000), sections .text .rdata .data .rsrc; differs in 198 of 215 pages of data: 970000".into() }))], ..complete() }
}
pub fn other_edition() -> Report { misfit(PROGRAM, Why::OtherBuild { time: 0x496d_0000 }) }

/// The player's own copy of the game, if LAUNCHER_GAME names one: its pictures are nobody
/// else's to show, so none come with the tests.
pub fn game() -> Option<PathBuf> { std::env::var_os("LAUNCHER_GAME").map(PathBuf::from) }
/// Without it a made-up one, with a red and blue area for each painting and map.
fn made_up_game() -> PathBuf {
    static ONE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
    ONE.get_or_init(|| {
        let g = folder("made-up-game");
        for f in ["Flash", "Levels"] { std::fs::create_dir_all(g.join(f)).unwrap(); }
        let area = |w: usize, h: usize| -> Vec<u8> { (0..w * h / 16).flat_map(|n| if n * 32 < w * h { [0x00, 0xf8, 0, 0, 0, 0, 0, 0] } else { [0x1f, 0, 0, 0, 0, 0, 0, 0] }).collect() };
        let put = |d: &mut [u8], at: usize, v: usize| d[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes());
        // One texture, "map", as the levels of the game have it.
        let map = area(64, 64);
        let mut list = vec![0; 96 + 0x48];
        put(&mut list, 96, launcher::game_art::read::hash("map"));
        put(&mut list, 96 + 8, 1000);
        list[96 + 0x30..96 + 0x34].copy_from_slice(&[64, 0, 64, 0]);
        let mut bin = vec![0; 0x100];
        put(&mut bin, 0x14, 2);
        put(&mut bin, 0x18, 0x100 + map.len());
        bin.extend(&map);
        for v in [1000, 0x100, 0, 0, 9, 77_000, 0x100, map.len(), 0, 9] { bin.extend((v as u32).to_le_bytes()); }
        let small = miniz_oxide::deflate::compress_to_vec_zlib(&list, 6);
        let mut pak = vec![0; 0x1d8];
        for (at, v) in [(0x1c, 0x1d8), (0x20, list.len()), (0x24, small.len()), (0x148, 96), (0xe4, 1)] { put(&mut pak, at, v); }
        pak.extend(small);
        let mut painting = vec![0; 128];
        painting[..4].copy_from_slice(b"DDS ");
        painting[84..88].copy_from_slice(b"DXT1");
        put(&mut painting, 12, 128);
        put(&mut painting, 16, 256);
        painting.extend(area(256, 128));
        std::fs::write(g.join("Flash/loadscreen_default.dds"), &painting).unwrap();
        for m in launcher::maps::MAPS.iter() {
            if let Some(launcher::game_art::Of::Painting(n)) = launcher::game_art::Of::painting(m.id) { std::fs::write(g.join(format!("Flash/loadscreen_{n}.dds")), &painting).unwrap(); }
            std::fs::write(g.join(format!("Levels/{}.PAK", m.id)), &pak).unwrap();
            std::fs::write(g.join(format!("Levels/{}.BIN", m.id)), &bin).unwrap();
        }
        g
    }).clone()
}

struct Pc(Shared);
impl Pc {
    fn look(&self) -> Look {
        let (send, result) = channel();
        if let Some(r) = self.0.borrow().report.clone() { send.send(r).unwrap(); } else { std::mem::forget(send); }
        Look { result, place: Arc::new(Mutex::new("C:\\Program Files (x86)\\EA GAMES".into())) }
    }
}
impl Outside for Pc {
    fn home(&self) -> PathBuf { self.0.borrow().home.clone() }
    fn search(&self, _: &str) -> Look { self.look() }
    fn check(&self, folder: &Path) -> Look {
        if let Some(Some(r)) = &mut self.0.borrow_mut().report { r.folder = folder.into(); }
        self.look()
    }
    fn wake(&self) -> launcher::Wake { let n = self.0.borrow().woken.clone(); Arc::new(move || { n.fetch_add(1, std::sync::atomic::Ordering::SeqCst); }) }
    fn art(&self, _: &Path) -> Option<PathBuf> { self.0.borrow().pictures.then(|| game().unwrap_or_else(made_up_game)) }
    fn choose_folder(&self, _: &Path) -> Receiver<Option<PathBuf>> {
        let (send, result) = channel();
        send.send(self.0.borrow().chosen.clone()).unwrap();
        result
    }
    fn open(&self, what: &str) -> bool { self.0.borrow_mut().opened.push(what.into()); true }
    fn open_firewall(&self) { self.open("firewall"); }
    fn screen(&self) -> ((u32, u32, u32), Vec<(u32, u32)>) { ((3840, 1080, 144), vec![(3840, 1080), (2560, 1080), (1920, 1080), (1280, 720)]) }
    fn desktop(&self) -> PathBuf { self.home() }
    fn today(&self) -> [u16; 5] { self.0.borrow().today }
    fn download_page(&self) -> &str { self.0.borrow().page }
    fn may_ask(&self) -> bool { !self.0.borrow().locked }
    fn ask_newest(&self) -> Receiver<Option<Vec<u8>>> {
        let mut w = self.0.borrow_mut();
        let (send, answer) = channel();
        if w.locked { return answer; }
        w.asked_web += 1;
        match w.file.clone() { Some(f) => send.send(f).unwrap(), None => w.waits.push(send) }
        answer
    }
    fn can_update(&self) -> bool { self.0.borrow().updates }
    fn update(&self) -> launcher::update::Job { let j = launcher::update::Job::new(); self.0.borrow_mut().update = Some(j.clone()); j }
    fn stay_awake(&self, on: bool) { self.0.borrow_mut().awake = on; }
}

struct Connection(Shared);
impl Net for Connection {
    fn host(&mut self, _: &str, battle: &Battle, show: Shown) -> Result<Box<dyn Hosting>, Trouble> {
        let mut w = self.0.borrow_mut();
        if let Some(t) = w.host_trouble.take() { return Err(t); }
        w.hosting = Some(battle.clone());
        w.shown = Some(show);
        Ok(Box::new(Host(self.0.clone())))
    }
    fn visit(&mut self, _: &str, _: &str) -> Result<Box<dyn Visit>, Trouble> { self.0.borrow_mut().entered = false; Ok(Box::new(Guest(self.0.clone()))) }
    fn listen(&mut self, on: bool) { self.0.borrow_mut().listening = on; }
    fn near(&self) -> Vec<Near> { self.0.borrow().near.clone() }
    fn public(&self) -> List { self.0.borrow().list.clone() }
    fn has_server(&self) -> bool { self.0.borrow().list != List::None }
    fn read(&self, pasted: &str) -> Result<String, Trouble> {
        if pasted.contains(INVITE) { Ok(INVITE.into()) }
        else if pasted.contains("CONQUEST") { Err(Trouble::new("This invite is not complete", "Copy the whole word again, from CONQUEST to its last letter.", false)) }
        else { Err(Trouble::new("This is not an invite", "Copy your friend's whole message, then press \u{201c}Paste\u{201d}. The invite in it starts with CONQUEST.", false)) }
    }
}
struct Host(Shared);
impl Drop for Host { fn drop(&mut self) { self.0.borrow_mut().hosting = None; } }
impl Hosting for Host {
    fn invite(&self) -> Option<String> { self.0.borrow().invite.clone() }
    fn reach(&self) -> Reach { self.0.borrow().reach.clone() }
    fn guests(&self) -> Vec<Person> { self.0.borrow().guests.clone() }
    fn asking(&self) -> Vec<(u32, String)> { self.0.borrow().asking.clone() }
    fn let_in(&mut self, id: u32) { let mut w = self.0.borrow_mut(); w.answered.push((id, true)); w.asking.retain(|a| a.0 != id); }
    fn decline(&mut self, id: u32) { let mut w = self.0.borrow_mut(); w.answered.push((id, false)); w.asking.retain(|a| a.0 != id); }
    fn remove(&mut self, id: u32) { let mut w = self.0.borrow_mut(); w.removed.push(id); w.guests.retain(|g| g.id != id); }
    fn new_invite(&mut self) { let mut w = self.0.borrow_mut(); w.renewed += 1; w.invite = Some(format!("{INVITE}{}", w.renewed)); }
    fn tell(&mut self, doing: Doing) { let mut w = self.0.borrow_mut(); if w.told.last() != Some(&doing) { w.told.push(doing); } }
    fn check_again(&mut self) { self.0.borrow_mut().reach = reach(Kind::Wait); }
    fn change(&mut self, battle: &Battle) { self.0.borrow_mut().hosting = Some(battle.clone()); }
    fn address(&self) -> String { "127.0.0.1".into() }
    fn listed(&self) -> Option<bool> { self.0.borrow().shown.filter(|s| s.everybody).map(|_| true) }
    fn failed(&self) -> Option<Trouble> { None }
    fn refused(&self) -> Vec<Trouble> { self.0.borrow().refused.clone() }
    fn forget_refused(&mut self) { self.0.borrow_mut().refused.clear(); }
}
struct Guest(Shared);
impl Visit for Guest {
    fn state(&self) -> Visiting { self.0.borrow().visiting.clone() }
    fn found(&self) -> Option<Found> { self.0.borrow().found.clone() }
    fn asked(&self) -> bool { self.0.borrow().asked }
    fn people(&self) -> Vec<Person> { self.0.borrow().people.clone() }
    fn files(&self) -> Files { self.0.borrow().files }
    fn enter(&mut self) { self.0.borrow_mut().entered = true; }
    fn tell(&mut self, doing: Doing) { let mut w = self.0.borrow_mut(); if w.told.last() != Some(&doing) { w.told.push(doing); } }
    fn address(&self) -> String { "127.0.0.1,127.0.1.1".into() }
    fn host_address(&self) -> String { "127.0.1.1".into() }
}

struct Game(Shared);
impl Games for Game {
    fn start(&mut self, how: &Start, name: &str, net: &str) -> Result<(), String> {
        let mut w = self.0.borrow_mut();
        if let Some(e) = &w.start_error { return Err(e.clone()); }
        w.starts.push((how.clone(), name.into(), net.into()));
        w.said = Some(Said::Starting);
        Ok(())
    }
    fn said(&mut self) -> Option<Said> { self.0.borrow().said.clone() }
    fn ended(&mut self) -> Option<End> { self.0.borrow_mut().end.take() }
    fn show(&mut self) -> bool { self.0.borrow_mut().opened.push("game".into()); true }
    fn close(&mut self) { let mut w = self.0.borrow_mut(); w.closed += 1; if w.slow { return; } w.said = None; w.end = Some(End::Closed); }
}

/// The same PC and game, but with the real connection, which stays on loopback
/// addresses from 127.82.<n>.1 on.
pub fn with_connection(name: &str, player: &str, n: u8, ask: Vec<std::net::SocketAddr>) -> (App, Shared) {
    with_lock(name, player, launcher::lock::Mode::Test(std::net::Ipv4Addr::new(127, 82, n, 1)), ask)
}
pub fn with_lock(name: &str, player: &str, lock: launcher::lock::Mode, ask: Vec<std::net::SocketAddr>) -> (App, Shared) {
    let (_, w) = launcher(name, false);
    let own = w.borrow().home.join("user/launcher.ini");
    std::fs::write(&own, format!("name = {player}\r\nfirewall_told = yes\r\n")).unwrap();
    let lines = launcher::app::Lines::default();
    let log = lines.clone();
    let mut net = launcher::real_net::RealNet::new(&own, launcher::real_net::key(&own), lock, Arc::new(|| ()), Arc::new(move |s| launcher::app::keep_line(&log, s)));
    net.ask = Some(ask);
    let mut app = App::new(Box::new(Pc(w.clone())), Box::new(net), Box::new(Game(w.clone())));
    app.log = lines;
    app.logic();
    (app, w)
}
