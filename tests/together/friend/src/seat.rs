//! One person at his launcher.

use crate::screen::{Screen, words};
use crate::since;
use launcher::app::{App, Lines};
use launcher::game::{End, Real, Said, Start};
use launcher::net::Visiting;
use launcher::outside::Windows;
use launcher::real_net::{RealNet, key};
use std::collections::HashMap;
use std::io::Write;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct Seat {
    pub name: String,
    pub app: App,
    /// Since when he is in the battle.
    pub in_battle: Option<f32>,
    /// When something was so for the first time.
    pub first: HashMap<&'static str, f32>,
    home: PathBuf,
    log: std::fs::File,
    lines: Lines,
    lines_told: usize,
    was: HashMap<&'static str, String>,
    screen: Screen,
    shown: Instant,
    pictures: bool,
}
impl Seat {
    pub fn new(work: &Path, program: &Path, name: &str, first: Ipv4Addr, pictures: bool) -> Self {
        let home = work.join(name);
        std::fs::create_dir_all(home.join("user")).unwrap();
        // The launcher's folder must be a full path: the game gets the place of its state file from it.
        let home = launcher::files::plain(&home.canonicalize().unwrap());
        std::fs::copy(program, home.join("conquest.exe")).expect("the game program");
        // Under this name the launcher looks which build it is. It is never started.
        std::fs::copy(program, home.join("Conquest Rust.exe")).expect("the game program");
        let files = std::env::var("LAUNCHER_GAME").expect("LAUNCHER_GAME: the folder of the game's files");
        // LINES=<text>: more settings, with \n between them. LINES_<name>: only for this player.
        let more = std::env::var(format!("LINES_{name}")).or(std::env::var("LINES")).unwrap_or_default().replace("\\n", "\r\n");
        std::fs::write(home.join("conquest.ini"), format!("game_folder = {files}\r\nsound = no\r\n{more}\r\n")).unwrap();
        let own = home.join("user/launcher.ini");
        if !own.exists() { std::fs::write(&own, format!("name = {name}\r\nfirewall_told = yes\r\n")).unwrap(); }
        // Without vertical sync, as the host in profile/: with it the game waits for a screen that shows
        // the picture, and a PC whose monitor is off lets it have 30 a second.
        let display = home.join("user/The Lord of the Rings - Conquest");
        std::fs::create_dir_all(&display).unwrap();
        // SYNC=<name>: he has it all the same, to test just that.
        let sync = if std::env::var("SYNC").is_ok_and(|n| n == name) { "Vsync 1" } else { "Vsync 0" };
        std::fs::write(display.join("pc.ini"), include_str!("../../profile/The Lord of the Rings - Conquest/pc.ini").replace("Vsync 0", sync)).unwrap();
        let lines = Lines::default();
        let (keep, wake): (_, launcher::Wake) = (lines.clone(), Arc::new(|| ()));
        let mut net = RealNet::new(&own, key(&own), launcher::lock::Mode::Test(first), wake.clone(), Arc::new(move |s| launcher::app::keep_line(&keep, s)));
        net.program("conquest.exe");
        let mut app = App::new(Box::new(Windows { home: home.clone(), wake: wake.clone() }), Box::new(net), Box::new(Real::new(home.clone(), "conquest.exe", wake)));
        app.log = lines.clone();
        let log = std::fs::File::create(home.join("friend.log")).unwrap();
        let mut seat = Seat { name: name.into(), app, in_battle: None, first: HashMap::new(), home, log, lines, lines_told: 0, was: HashMap::new(), screen: Screen::new(), shown: Instant::now(), pictures };
        seat.say(&format!("sits down at {first} with version {} of the launcher", launcher::VERSION));
        seat
    }
    pub fn say(&mut self, what: &str) {
        let what = no_invite(what);
        let _ = writeln!(self.log, "{:7.1} s  {what}", since());
        println!("{:7.1} s  {}: {what}", since(), self.name);
    }
    /// Says it if it is news.
    fn note(&mut self, what: &'static str, now: String) {
        if self.was.get(what) == Some(&now) { return; }
        if !now.is_empty() || self.was.contains_key(what) { self.say(&format!("{what}: {now}")); }
        self.was.insert(what, now);
    }
    pub fn mark(&mut self, what: &'static str) { self.first.entry(what).or_insert(since()); }
    pub fn result(&mut self) {
        let at = |what: &str| self.first.get(what).map_or("-".into(), |t| format!("{t:.1}"));
        let line = format!("RESULT {}: pasted {}, found {}, in {}, game started {}, in the battle {}, over {}", self.name, at("pasted"), at("found"), at("in"), at("started"), at("playing"), at("over"));
        self.say(&line);
    }

    /// What the launcher does all the time, and what is new after it.
    pub fn step(&mut self) {
        self.app.logic();
        let new: Vec<String> = self.lines.lock().unwrap().iter().skip(self.lines_told).cloned().collect();
        self.lines_told += new.len();
        for l in new { self.say(&format!("  connection: {l}")); }
        self.visit();
        if let Some(h) = &self.app.hosted {
            let reach = h.link.reach();
            let guests = h.link.guests().iter().map(|p| format!("{} {}", p.name, p.doing.text())).collect::<Vec<_>>().join(", ");
            self.note("reach", format!("{}. {}", reach.title, reach.text));
            self.note("guests", guests);
        }
        self.game();
        if self.shown.elapsed() > Duration::from_millis(250) {
            self.shown = Instant::now();
            self.window();
        }
    }
    /// The host he visits.
    fn visit(&mut self) {
        let Some(v) = &self.app.visited else { return };
        let state = v.link.state();
        let text = match &state {
            Visiting::Looking => "looks for the host".into(),
            Visiting::Found => "found".into(),
            Visiting::Entering => "wants in".into(),
            Visiting::In => "is in".into(),
            Visiting::Silent(_) => "the host is silent".into(),
            Visiting::Closed => "TOLD: the host has closed the game".into(),
            Visiting::Removed => "TOLD: the host removed you".into(),
            Visiting::Failed(t) => format!("TOLD: {}. {}", t.title, t.text),
        };
        let found = v.link.found().map_or(String::new(), |f| {
            format!("host {}, game \"{}\", map \"{}\", mode \"{}\", {} of {} players", f.host, f.battle.name, f.battle.map, f.battle.mode, f.players, f.battle.most)
        });
        let person = |name: &str, host: bool, me: bool, doing: &str| format!("{name}{}{} {doing}", if host { " (host)" } else { "" }, if me { " (me)" } else { "" });
        let list = v.link.people().iter().map(|p| person(&p.name, p.id == 0, p.you, p.doing.text())).collect::<Vec<_>>().join(", ");
        if !found.is_empty() { self.mark("found"); }
        match state {
            Visiting::In => self.mark("in"),
            Visiting::Closed | Visiting::Removed | Visiting::Failed(_) => self.mark("over"),
            _ => {}
        }
        self.note("connection", text);
        self.note("game", found);
        self.note("the host's word", self.app.host_doing().text().into());
        self.note("list", list);
    }
    /// His own copy of the game.
    fn game(&mut self) {
        let started = match &self.app.started {
            None => "does not run".into(),
            Some(Start::Join(a)) => format!("started with \"join {a}\""),
            Some(Start::Host(b)) => format!("started as the host of {} ({})", b.map, b.mode),
            Some(Start::Alone) => "started alone".into(),
        };
        if self.app.started.is_some() { self.mark("started"); }
        if let Some(Said::Playing(1.., _)) = self.app.said {
            self.mark("playing");
            self.in_battle.get_or_insert(since());
        } else {
            self.in_battle = None;
        }
        let said = self.app.said.as_ref().map_or(String::new(), |s| format!("{s:?}"));
        let end = match &self.app.last_end {
            Some(End::Over(t)) => format!("TOLD: {t}"),
            Some(e) => format!("TOLD: {e:?}"),
            None => String::new(),
        };
        let trouble = self.app.join_trouble.iter().map(|t| format!("TOLD: {}. {}", t.title, t.text)).chain(self.app.start_trouble.clone()).collect::<Vec<_>>().join(" ");
        self.note("his game", started);
        self.note("his game says", said);
        self.note("his game's end", end);
        self.note("trouble", trouble);
    }
    /// What stands in the launcher's window, whenever the words change. Numbers alone are no news.
    pub fn window(&mut self) {
        let out = self.screen.show(&mut self.app);
        let words = words(&out);
        let plain: String = words.chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect();
        if self.was.get("page") == Some(&plain) { return self.screen.forget(out); }
        self.was.insert("page", plain);
        self.say(&format!("  window: {words}"));
        if !self.pictures { return self.screen.forget(out); }
        let file = self.home.join(format!("window-{:05.1}.png", since()));
        self.screen.picture(out, &file);
    }
    /// The launcher's buttons; "close" closes the game's window.
    pub fn does(&mut self, what: &str) {
        self.say(&format!("does: {what}"));
        match what {
            "leave" => self.app.leave(),
            "back" => self.app.start_visit(),
            "again" => self.app.join_again(),
            "close" => self.app.games.close(),
            "start" => self.app.start_hosted(),
            "end" => self.app.end_for_all(),
            _ => self.say("unknown"),
        }
    }
}

/// An invite lets in whoever has it: it belongs into no log.
fn no_invite(text: &str) -> String {
    let hide = |w| if str::len(w) > 40 && w.to_ascii_uppercase().contains("CONQUEST") { "<invite>" } else { w };
    text.split(' ').map(hide).collect::<Vec<_>>().join(" ")
}
