//! What the launcher knows and decides. The pages only show it.

use conquest_overlay::{Active, Mod};
use crate::files::{Report, Verdict};
use crate::game::{Battle, End, Games, Said, Start};
use crate::game_art::{GameArt, draw::Backdrop};
use crate::maps::{MAPS, Map, Mode};
use crate::net::*;
use crate::newest::{self, News, Version};
use crate::outside::{Look, Outside};
use crate::settings::{NAME, Settings, clean_name};
use crate::update::Step;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Section { Display, Controls, Sound, Network, Mods, Files }

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    /// Finding the game's files; also when something is wrong with them.
    Files,
    Name,
    Home,
    /// Choosing the battle.
    Host,
    /// The own game, open for others.
    Hosted,
    Join,
    /// In somebody else's game.
    Visit,
    Settings(Section),
    Help,
    HelpWith(Topic),
    Report,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    /// What Windows is about to ask when the first game is opened.
    Firewall,
    EndForAll,
    /// The window is to be closed while others play through it.
    Quit,
    Remove(u32, String),
    NewInvite,
    /// The map of a battlefield, large.
    Map(String),
    /// The new version is on its way (`App::updating`).
    Update,
}

/// The choices on the page "Host".
pub struct Form {
    pub map: usize,
    pub mode: usize,
    pub players: u32,
    pub name: String,
    pub show_home: bool,
    /// In the public list. Only counts if there is a meeting server.
    pub show_all: bool,
    pub rules: crate::rules::Chosen,
    /// The rules lie open over the page.
    pub see_rules: bool,
    pub trouble: Option<Trouble>,
}
pub struct Hosted {
    pub link: Box<dyn Hosting>,
    pub battle: Battle,
    /// The invite as it was copied last: a new address of this PC changes it.
    pub copied: Option<String>,
    /// Windows did not take it: another program had the clipboard.
    pub not_copied: bool,
    /// The newest of those who asked at the door.
    newest: u32,
    /// Whether guests of this game do not learn the address. The setting may have changed since.
    pub hidden: bool,
    /// A battle was played here already: playing on comes before the invite.
    pub played: bool,
    /// The host's game crashed: it said no goodbye, so the others' games wait for it.
    stopped: bool,
}
pub struct Visited {
    pub link: Box<dyn Visit>,
    /// The player pressed "Join".
    pub entered: bool,
    /// The game was started for this visit.
    pub started: bool,
    /// Kept for the time after the end.
    pub found: Option<Found>,
    /// The button "Join" got the keyboard when the game was found.
    pub offered: bool,
    /// The player has read how it ended.
    pub end_seen: bool,
    /// When the host or the host's game was found gone; the own game is closed soon after.
    gone: Option<std::time::Instant>,
    closing: bool,
    /// How often the own game was sent away from a full game, and when it was last.
    full: u32,
    refused: Option<std::time::Instant>,
    /// For joining the same game again.
    invite: String,
    /// Found at home or in the public list: such an invite is only good for this one game.
    near: bool,
    /// Found in the public list: this player has no invite and cannot ask the host.
    pub from_list: bool,
    /// The level files differ, and the player wants to try it all the same.
    anyway: bool,
    /// The player had a place: a third friend who only waited for one has no claim to it.
    inside: bool,
    /// It is a campaign, or was one before the host went back to the menus.
    campaign: bool,
    /// What the invite was for: the host may go over from a match to a campaign while the
    /// player is there, and that has an invite of its own.
    invited: Option<bool>,
    /// A campaign is over for now.
    pub again: Option<Again>,
}
/// The host's game opens a campaign again with the same invite, for some hours: until
/// then this launcher looks for it now and then, and goes in by itself.
pub struct Again {
    /// How the last one ended: `Closed` or `Failed`.
    pub how: Visiting,
    /// What the host's game answers if it is another one, for which this invite is not good.
    pub other: Option<Trouble>,
    /// The player pressed the button and wants to see that something happens.
    pub asked: bool,
    since: Instant,
    /// When to look again; None while it looks.
    next: Option<Instant>,
}
/// So long the invite of a campaign works on (`campaign.rs` of the game).
const WORKS: Duration = Duration::from_secs(3 * 3600);
/// Between two looks, of which each takes up to twelve seconds.
const PAUSE: Duration = Duration::from_secs(5);
/// The same while another game is open there: that goes on for a while.
const PAUSE_OTHER: Duration = Duration::from_secs(30);

impl Visited {
    /// The player wanted in, and it is not over.
    pub fn goes_on(&self) -> bool { self.entered && self.again.is_none() && matches!(self.link.state(), Visiting::Found | Visiting::Entering | Visiting::In | Visiting::Silent(_)) }
    /// The game was full, and the player's own will be started again in a moment.
    pub fn tries_again(&self) -> bool { self.refused.is_some() }
}
/// A game that was left while the player's own program was still in it. The program
/// says goodbye to the others through this connection, so it stays until the program
/// has ended; without that the others' games keep the place until they notice.
struct Ending { _own: Option<Hosted>, _theirs: Option<Visited>, since: std::time::Instant }
/// What the player's game says when all places are taken (`online.rs` there). The host's
/// launcher can have a free place sooner than the host's game: whoever left without a
/// goodbye keeps the place there for about 17 seconds.
const FULL: &str = "This game is full.";
const FULL_PAUSE: std::time::Duration = std::time::Duration::from_secs(5);
const FULL_TRIES: u32 = 5;
/// So long the player's game may go on without its host. It would notice by itself
/// after about 17 seconds.
const WITHOUT_HOST: std::time::Duration = std::time::Duration::from_secs(3);

/// What is known of a newer version, and whether somebody is asked about it just now.
#[derive(Default)]
pub struct Newest {
    known: Option<News>,
    asking: Option<Asking>,
    /// The day on which this launcher has looked whether it is time to ask.
    day: String,
    /// "Later" was pressed for this one. If it is needed that counts until the launcher is closed.
    later: Option<Version>,
    /// The new version that is being fetched and put in place.
    pub updating: Option<crate::update::Job>,
    /// What came of "Look now".
    pub looked: Option<Looked>,
}
struct Asking { answer: Receiver<Option<Vec<u8>>>, since: Instant, by_hand: bool }
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Looked { Asking, Answered, Silent }

/// What the window is asked to do after a page was shown.
#[derive(Default)]
pub struct Wishes {
    pub quit: bool,
    /// The text in the clipboard, for `App::pasted`.
    pub paste: bool,
    pub to_front: bool,
    /// This text was copied just now: is it really in the clipboard? For `App::copied`.
    pub copied: Option<String>,
}

pub struct App {
    pub out: Box<dyn Outside>,
    pub net: Box<dyn Net>,
    pub games: Box<dyn Games>,
    pub settings: Settings,
    pub page: Page,
    pub dialog: Option<Dialog>,
    pub wishes: Wishes,

    pub files: Option<Report>,
    pub look: Option<Look>,
    /// The search went through the whole PC and found nothing.
    pub nothing_found: bool,
    choosing: Option<Receiver<Option<PathBuf>>>,
    /// Letters, paintings and maps of this copy of the game, and the one behind the page.
    pub art: GameArt,
    pub backdrop: Backdrop,
    /// The first start: files, then the name.
    pub first: bool,

    pub name_form: String,
    pub name_missing: bool,
    /// Letters were typed that the game cannot show.
    pub name_odd: bool,
    pub form: Form,
    pub hosted: Option<Hosted>,
    pub visited: Option<Visited>,
    /// Stands below `games`, which waits for the game's end when the launcher closes.
    ending: Option<Ending>,
    pub typed: String,
    pub join_trouble: Option<Trouble>,

    pub started: Option<Start>,
    /// When it was started.
    pub begun: std::time::Instant,
    pub said: Option<Said>,
    /// Shown until the player has seen it.
    pub last_end: Option<End>,
    /// The same for a report, also after it was seen.
    pub ended: Option<End>,
    pub start_trouble: Option<String>,
    /// All mods in their folder, and whether those that are on change levels.
    pub mods: Vec<Mod>,
    pub mods_decide: bool,
    pub newest: Newest,

    pub screen: ((u32, u32, u32), Vec<(u32, u32)>),
    pub saved: Option<Result<PathBuf, String>>,
    pub not_saved: bool,
    /// Lines of the connection, for a report.
    pub log: Lines,
    awake: bool,
    listening: bool,
}

/// Where the pictures are kept that take long to make, below the launcher.
const PICTURES: &str = "user/battle pictures";

impl App {
    pub fn new(out: Box<dyn Outside>, net: Box<dyn Net>, mut games: Box<dyn Games>) -> Self {
        let screen = out.screen();
        let settings = crate::settings::open(&out.home(), screen.0);
        let own = |key: &str| settings.own.get(key).to_string();
        let name = clean_name(&own("name"), NAME);
        let mode = Mode::from_id(&own("mode")).unwrap_or(Mode::Conquest);
        let map = MAPS.iter().position(|m| m.id == own("map") && m.has(mode)).unwrap_or(if mode == Mode::Conquest { 1 } else { MAPS.iter().position(|m| m.has(mode)).unwrap_or(0) });
        let form = Form {
            map, mode: mode as usize, trouble: None, see_rules: false,
            players: own("players").parse().unwrap_or(8).clamp(2, 16),
            name: clean_name(&own("game"), 24),
            show_home: settings.own.yes("show_home", false),
            show_all: settings.own.yes("show_all", false),
            rules: std::array::from_fn(|n| crate::rules::RULES[n].read(&own(crate::rules::RULES[n].own))),
        };
        let look = Some(out.search(settings.port.get("game_folder")));
        let art = GameArt::new(out.wake());
        if let Some(game) = out.known_game(settings.port.get("game_folder")) { art.open(&game, &out.home().join(PICTURES)); }
        let first = name.is_empty();
        let known = if out.download_page().is_empty() { None } else { News::kept(&own("newest")) };
        // What it is playing is not known any more; its connection ended with the old launcher.
        let started = games.runs_already().then_some(Start::Alone);
        let mut app = Self {
            mods: vec![], mods_decide: false,
            out, net, games, page: if first { Page::Files } else { Page::Home }, dialog: None, wishes: Wishes::default(),
            files: None, look, nothing_found: false, choosing: None, art, backdrop: Backdrop::default(), first,
            name_form: name, name_missing: false, name_odd: false, form, hosted: None, visited: None, ending: None, typed: String::new(), join_trouble: None,
            started, begun: std::time::Instant::now(), said: None, last_end: None, ended: None, start_trouble: None, newest: Newest { known, ..Newest::default() },
            screen, settings, saved: None, not_saved: false, log: Lines::default(), awake: false, listening: false,
        };
        app.look_at_mods();
        app
    }

    /// Reads their folder again: the player may have put something there.
    pub fn look_at_mods(&mut self) {
        self.settings.port.refresh();
        let home = self.out.home();
        self.mods = conquest_overlay::all(&home);
        let on = Active::read(&home, self.settings.port.get("mods"));
        self.mods_decide = on.decides();
        self.net.mods(on);
    }
    pub fn mod_on(&self, folder: &str) -> bool { self.mods_on().iter().any(|n| n.to_lowercase() == folder.to_lowercase()) }
    /// Folders of those that are on, in the order they count.
    pub fn mods_on(&self) -> Vec<String> { conquest_overlay::chosen(self.settings.port.get("mods")) }
    pub fn switch_mod(&mut self, folder: &str, on: bool) {
        self.settings.port.refresh();
        let line = conquest_overlay::with(self.settings.port.get("mods"), folder, on);
        self.not_saved = !self.settings.port.set("mods", &line);
        self.look_at_mods();
    }
    /// Where they belong. Made when the player wants to see it.
    pub fn open_mods(&mut self) {
        let folder = self.out.home().join(conquest_overlay::FOLDER);
        self.not_saved = std::fs::create_dir_all(&folder).is_err();
        if !self.not_saved { self.out.open(&folder.display().to_string()); }
    }

    pub fn name(&self) -> String { clean_name(self.settings.own.get("name"), NAME) }
    /// The folder with the music, as long as no game is open: it has music of its own.
    pub fn music(&self) -> Option<&Path> {
        let game = self.files.as_ref().filter(|_| self.started.is_none())?;
        Some(&game.folder)
    }
    /// In percent, as chosen in the settings.
    pub fn loudness(&self) -> f64 {
        self.settings.own.number("music").unwrap_or_else(|| crate::music::USUAL.parse().unwrap_or(0.0))
    }
    pub fn keep(&mut self, key: &str, value: &str) {
        self.not_saved = !self.settings.own.set(key, value);
    }
    pub fn go(&mut self, page: Page) {
        // Without the game's files there is nothing to do on the first page.
        let page = if page == Page::Home && !self.files_fine() { Page::Files } else { page };
        if page == Page::Name { self.name_form = self.name(); (self.name_missing, self.name_odd) = (false, false); }
        if page == Page::Host && self.form.name.trim().is_empty() { self.form.name = clean_name(&format!("{}'s game", self.name()), 24); }
        if let Page::Settings(_) = page { self.settings.port.refresh(); self.settings.game.refresh(); }
        if matches!(page, Page::Settings(Section::Mods) | Page::Host) { self.look_at_mods(); }
        if page != Page::Report { self.saved = None; }
        if self.newest.asking.is_none() { self.newest.looked = None; }
        self.form.see_rules = false;
        self.page = page;
    }
    /// Home, or the game that is going on. A visit that is over counts until the player
    /// has read so; after a lost connection its page is kept for joining again.
    pub fn home_page(&self) -> Page {
        let visit = |v: &Visited| v.goes_on() || v.again.is_some() || v.entered && (!v.end_seen || self.page != Page::Visit && matches!(v.link.state(), Visiting::Failed(t) if t.again));
        if self.hosted.is_some() { Page::Hosted } else if self.visited.as_ref().is_some_and(visit) { Page::Visit } else { Page::Home }
    }
    pub fn go_home(&mut self) {
        let page = self.home_page();
        if page == Page::Home && self.visited.as_ref().is_some_and(|v| v.entered) { self.leave() } else { self.go(page) }
    }

    /// To be called before every picture and whenever something may have happened.
    pub fn logic(&mut self) {
        self.follow_files();
        self.follow_game();
        self.follow_ending();
        self.follow_hosting();
        self.follow_visit();
        self.follow_newest();
        self.follow_update();
        // Who only waits for the next evening may let the PC fall asleep.
        let busy = self.hosted.is_some() || self.visited.as_ref().is_some_and(Visited::goes_on);
        if busy != self.awake { self.awake = busy; self.out.stay_awake(busy); }
        let listen = self.page == Page::Join;
        if listen != self.listening { self.listening = listen; self.net.listen(listen); }
    }

    // ---- files ----

    pub fn search(&mut self) {
        self.nothing_found = false;
        self.look = Some(self.out.search(self.settings.port.get("game_folder")));
        self.go(Page::Files);
    }
    pub fn check_again(&mut self) {
        match &self.files { Some(r) => self.look = Some(self.out.check(&r.folder)), None => self.search() }
    }
    pub fn choose_folder(&mut self) {
        if self.choosing.is_some() { return; }
        let start = self.files.as_ref().map_or_else(|| self.out.home(), |r| r.folder.clone());
        self.choosing = Some(self.out.choose_folder(&start));
    }
    pub fn check_folder(&mut self, folder: PathBuf) {
        self.look = Some(self.out.check(&folder));
        self.go(Page::Files);
    }
    fn follow_files(&mut self) {
        if let Some(r) = &self.choosing {
            match r.try_recv() {
                Ok(Some(folder)) => { self.choosing = None; self.check_folder(folder); }
                Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => self.choosing = None,
                Err(_) => {}
            }
        }
        let Some(look) = &self.look else { return };
        let found = match look.result.try_recv() {
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            r => r.ok().flatten(),
        };
        self.look = None;
        self.nothing_found = found.is_none();
        if let Some(r) = &found { self.remember_folder(r); self.net.folder(&r.folder); }
        // The game was installed again, perhaps: what was missing may be there now.
        if self.files.is_some() && self.files != found { self.art.close(); }
        self.look_at_pictures(found.as_ref().map(|r| r.folder.clone()));
        self.files = found;
        if self.page == Page::Home && !self.files_fine() { self.page = Page::Files; }
    }
    fn look_at_pictures(&mut self, folder: Option<PathBuf>) {
        match folder.and_then(|f| self.out.art(&f)) {
            Some(game) => { self.art.open(&game, &self.out.home().join(PICTURES)); self.art.wait_for_letters(Duration::from_millis(60)); }
            None => self.art.close(),
        }
    }
    /// Whether the game can be played, or it is not known yet.
    fn files_fine(&self) -> bool {
        self.look.is_some() || self.files.as_ref().is_some_and(|r| r.verdict() == Verdict::Complete || r.playable() && self.accepted(r))
    }
    /// The port has to find the same folder: it reads its own file.
    fn remember_folder(&mut self, r: &Report) {
        if matches!(r.verdict(), Verdict::NotHere | Verdict::Locked | Verdict::Unusable) { return; }
        let home = self.out.home();
        let finds = |given: &str| crate::files::port_places(&home, given).into_iter().find(|d| d.join(crate::files::PROGRAM).is_file()).map(|d| crate::files::plain(&d));
        let given = self.settings.port.get("game_folder").to_string();
        if finds(&given).as_ref() == Some(&r.folder) { return; }
        let new = if finds("").as_ref() == Some(&r.folder) { String::new() } else { r.folder.display().to_string() };
        self.not_saved = !self.settings.port.set("game_folder", &new);
    }
    /// The player has said that the game is to be used without what it lacks.
    pub fn accepted(&self, r: &Report) -> bool { self.settings.own.get("accept_missing") == lacks(r) }
    pub fn accept(&mut self) {
        if let Some(r) = &self.files { let l = lacks(r); self.keep("accept_missing", &l); }
        self.files_done();
    }
    pub fn files_done(&mut self) {
        let page = if self.name().is_empty() { Page::Name } else { Page::Home };
        self.go(page);
    }

    // ---- name ----

    pub fn save_name(&mut self) {
        let name = clean_name(&self.name_form, NAME).trim().to_string();
        self.name_missing = name.is_empty();
        if self.name_missing { return; }
        let old = format!("{}'s game", self.name());
        if self.form.name == old { self.form.name.clear(); }
        self.keep("name", &name);
        self.first = false;
        self.go_home();
    }

    // ---- the game ----

    fn start(&mut self, how: Start, net: &str) {
        self.start_trouble = None;
        self.last_end = None;
        self.look_at_mods();
        match self.games.start(&how, &self.name(), net) {
            Ok(()) => { self.started = Some(how); self.begun = std::time::Instant::now(); self.said = Some(Said::Starting); }
            Err(e) => self.start_trouble = Some(e),
        }
    }
    pub fn play_alone(&mut self) {
        if self.started.is_some() { self.show_game(); return; }
        self.start(Start::Alone, "");
    }
    /// The player's game runs, but not with the others.
    pub fn plays_alone(&self) -> bool { self.started == Some(Start::Alone) }
    pub fn show_game(&mut self) { self.games.show(); }
    /// The game should long have come further: it shows a message, or it is an older
    /// one that does not know what the launcher wants and says nothing.
    pub fn late(&self) -> bool { self.getting_ready() && self.begun.elapsed().as_secs() >= 90 }
    fn getting_ready(&self) -> bool {
        match (&self.started, &self.said) {
            (None, _) => false,
            (Some(Start::Alone), s) => matches!(s, None | Some(Said::Starting)),
            (_, s) => matches!(s, None | Some(Said::Starting | Said::Menu | Said::Hosting | Said::Joining)),
        }
    }
    fn follow_game(&mut self) {
        if self.started.is_none() { return; }
        self.said = self.games.said();
        if self.said.is_some() { return; }
        let how = self.started.take();
        self.last_end = self.games.ended();
        self.ended = self.last_end.clone();
        if let (Some(Start::Host(_)), Some(h)) = (&how, &mut self.hosted) { (h.played, h.stopped) = (true, matches!(self.last_end, Some(End::Crashed(_)))); }
        if let (Some(Start::Join(_)), Some(v), Some(End::Over(why))) = (&how, &mut self.visited, &self.last_end) && why == FULL && v.full < FULL_TRIES {
            v.full += 1;
            v.refused = Some(std::time::Instant::now());
            self.last_end = None;
            return;
        }
        // After a normal end there is nothing to tell.
        if self.last_end == Some(End::Closed) { self.last_end = None; }
        self.wishes.to_front = self.last_end.is_some() || self.hosted.is_some() || self.visited.is_some();
    }
    /// Closes the player's game and lets go of the connection as soon as it has ended.
    fn part(&mut self, own: Option<Hosted>, theirs: Option<Visited>) {
        self.games.close();
        self.ending = Some(Ending { _own: own, _theirs: theirs, since: std::time::Instant::now() });
        self.follow_ending();
    }
    fn follow_ending(&mut self) {
        let Some(e) = &self.ending else { return };
        if self.games.said().is_none() || e.since.elapsed().as_secs() >= 3 { self.ending = None; }
    }
    /// What the player's own game does, for the others.
    pub fn doing(&self) -> Doing {
        match (&self.started, &self.said) {
            (None, _) if self.hosted.as_ref().is_some_and(|h| h.stopped) => Doing::Stopped,
            (None | Some(Start::Alone), _) => Doing::Waiting,
            // Only then others can reach the host's game.
            (Some(Start::Host(_)), Some(Said::Loading(_))) => Doing::Open,
            (_, Some(Said::Playing(..))) => Doing::Playing,
            _ => Doing::Loading,
        }
    }

    // ---- hosting ----

    pub fn map(&self) -> &'static Map { &MAPS[self.form.map] }
    pub fn mode(&self) -> Mode { Mode::ALL[self.form.mode] }
    pub fn lacks_level(&self, level: &str) -> bool { self.files.as_ref().is_some_and(|r| !r.has_level(level)) }
    /// After another kind of battle was chosen, or files turned out to be missing.
    pub fn fit_map(&mut self) {
        let good = |m: &Map| m.has(self.mode()) && !self.lacks_level(m.id);
        if !good(self.map()) { self.form.map = MAPS.iter().position(good).unwrap_or(self.form.map); }
    }
    /// The chosen rules as the game is told; they are remembered for the next time.
    fn rules(&mut self) -> String {
        use crate::rules::*;
        for (r, c) in RULES.iter().zip(self.form.rules) {
            let word = r.values[c].0;
            if r.read(self.settings.own.get(r.own)) != c { self.keep(r.own, word); }
        }
        words(self.mode(), &self.form.rules)
    }
    pub fn create(&mut self) {
        if !self.settings.own.yes("firewall_told", false) { self.dialog = Some(Dialog::Firewall); return; }
        let name = clean_name(&self.form.name, 24).trim().to_string();
        let name = if name.is_empty() { clean_name(&format!("{}'s game", self.name()), 24) } else { name };
        let battle = Battle { name, map: self.map().id.into(), mode: self.mode().id().into(), most: self.form.players, rules: self.rules() };
        for (key, value) in [("map", battle.map.clone()), ("mode", battle.mode.clone()), ("players", battle.most.to_string()), ("game", battle.name.clone())] { self.keep(key, &value); }
        let show = Shown { at_home: self.form.show_home, everybody: self.form.show_all && self.net.has_server() };
        for (key, on) in [("show_home", self.form.show_home), ("show_all", self.form.show_all)] { self.keep(key, if on { "yes" } else { "no" }); }
        (self.visited, self.ending) = (None, None);
        match self.net.host(&self.name(), &battle, show) {
            Ok(link) => {
                let hidden = self.net.has_server() && self.settings.own.yes("hide_address", false);
                self.hosted = Some(Hosted { link, battle, copied: None, not_copied: false, newest: 0, hidden, played: false, stopped: false });
                self.form.trouble = None;
                self.go(Page::Hosted);
            }
            Err(t) => self.form.trouble = Some(t),
        }
    }
    pub fn copied(&mut self, invite: String, there: bool) {
        let Some(h) = &mut self.hosted else { return };
        h.not_copied = !there;
        if there { h.copied = Some(invite); }
    }
    /// Remembered at once: the game reads it too, for battles that are hosted in there.
    pub fn show_all(&mut self, on: bool) { self.form.show_all = on; self.keep("show_all", if on { "yes" } else { "no" }); }
    /// Another battle for the same friends.
    pub fn change(&mut self) {
        let (map, mode) = (self.map().id.to_string(), self.mode().id().to_string());
        self.keep("map", &map);
        self.keep("mode", &mode);
        let rules = self.rules();
        let Some(h) = &mut self.hosted else { return };
        (h.battle.map, h.battle.mode, h.battle.rules) = (map, mode, rules);
        h.link.change(&h.battle);
        self.last_end = None;
        self.go(Page::Hosted);
    }
    pub fn start_hosted(&mut self) {
        if self.started.is_some() { self.show_game(); return; }
        let Some(h) = &self.hosted else { return };
        let (battle, address) = (h.battle.clone(), h.link.address());
        self.start(Start::Host(battle), &address);
    }
    pub fn end_for_all(&mut self) {
        let own = self.hosted.take();
        if matches!(self.started, Some(Start::Host(_))) { self.part(own, None); }
        self.last_end = None;
        self.go(Page::Home);
    }
    fn follow_hosting(&mut self) {
        let doing = self.doing();
        let Some(h) = &mut self.hosted else { return };
        h.link.tell(doing);
        // The host may be playing already and not look at this window.
        let newest = h.link.asking().iter().map(|a| a.0).max().unwrap_or(0);
        if newest > h.newest { (h.newest, self.wishes.to_front) = (newest, true); }
        if let Some(t) = h.link.failed() {
            self.hosted = None;
            self.form.trouble = Some(t);
            if self.page == Page::Hosted { self.go(Page::Host); }
        }
    }

    // ---- joining ----

    pub fn pasted(&mut self, text: Option<String>) {
        // Something else in the clipboard stays out of the field: it is nobody's business.
        match text.filter(|t| !t.trim().is_empty()) {
            None => self.join_trouble = Some(Trouble::new("Nothing was copied", "Copy the invite from your friend\u{2019}s message first, then press \u{201c}Paste\u{201d}.", false)),
            Some(t) => { let r = self.net.read(&t); self.look_at(r); }
        }
    }
    pub fn typed(&mut self) {
        let r = self.net.read(&self.typed);
        self.look_at(r);
    }
    fn look_at(&mut self, invite: Result<String, Trouble>) {
        (self.visited, self.ending) = (None, None);
        self.join_trouble = None;
        match invite {
            Ok(invite) => { self.typed = invite.clone(); self.visit(invite) }
            Err(t) => self.join_trouble = Some(t),
        }
    }
    fn visit(&mut self, invite: String) {
        let link = self.net.visit(&invite, &self.name());
        self.visiting(link, invite, false);
    }
    fn visiting(&mut self, link: Result<Box<dyn Visit>, Trouble>, invite: String, enter: bool) {
        match link {
            Ok(link) => {
                self.visited = Some(Visited { link, entered: false, started: false, found: None, offered: false, end_seen: false, gone: None, closing: false, full: 0, refused: None, invite, near: false, from_list: false, anyway: false, inside: false, campaign: false, invited: None, again: None });
                if enter { self.enter(); }
            }
            Err(t) => self.join_trouble = Some(t),
        }
    }
    pub fn visit_near(&mut self, near: &Near, from_list: bool) {
        self.ending = None;
        self.join_trouble = None;
        let link = self.net.visit_near(near, &self.name());
        self.visiting(link, near.invite.clone(), true);
        if let Some(v) = &mut self.visited { (v.found, v.near, v.from_list) = (Some(near.found.clone()), true, from_list); }
    }
    /// The player wants in.
    pub fn enter(&mut self) {
        let Some(v) = &mut self.visited else { return };
        v.link.enter();
        v.entered = true;
        v.started = false;
        (v.full, v.refused) = (0, None);
        self.last_end = None;
        self.go(Page::Visit);
    }
    pub fn join_again(&mut self) {
        // The old connection has to be gone first: both would be this PC's player.
        let Some(Visited { invite, near, from_list, anyway, .. }) = self.visited.take() else { return };
        self.join_trouble = None;
        self.visit(invite);
        if let Some(v) = &mut self.visited { (v.near, v.from_list, v.anyway) = (near, from_list, anyway); }
        if self.visited.is_some() { self.enter(); } else { self.go(Page::Join); }
    }
    /// Looks for the campaign at once instead of a little later.
    pub fn look_again(&mut self) {
        if let Some(a) = self.visited.as_mut().and_then(|v| v.again.as_mut()) { (a.asked, a.since) = (true, Instant::now()); if a.next.is_some() { a.next = Some(a.since); } }
    }
    fn follow_again(&mut self) {
        let name = self.name();
        let Some(v) = &mut self.visited else { return };
        let Some(a) = &mut v.again else { return };
        if let Some(next) = a.next {
            if a.since.elapsed() >= WORKS { v.again = None; return; }
            if Instant::now() < next { return; }
            // The old connection has to be gone first: both would be this PC's player.
            v.link = Box::new(Gone(None));
            v.link = self.net.visit(&v.invite, &name).unwrap_or_else(|t| Box::new(Gone(Some(t))));
            a.next = None;
            return;
        }
        match v.link.state() {
            Visiting::Looking => {}
            Visiting::Found => { v.link.enter(); (v.started, v.again, self.last_end) = (false, None, None); (v.end_seen, v.gone, v.closing, v.full, v.refused) = (false, None, false, 0, None); }
            // Whatever is no silence is an answer: another game is open there, or another version.
            state => {
                (a.asked, a.other) = (false, match state { Visiting::Failed(t) if !t.swap => Some(t), _ => None });
                a.next = Some(Instant::now() + if a.other.is_some() { PAUSE_OTHER } else { PAUSE });
            }
        }
    }
    pub fn leave(&mut self) {
        let theirs = self.visited.take();
        self.typed.clear();
        if matches!(self.started, Some(Start::Join(_))) { self.part(None, theirs); }
        self.last_end = None;
        self.go(Page::Home);
    }
    /// The player wants back into the battle.
    pub fn back(&mut self) {
        if let Some(v) = &mut self.visited { v.full = 0; }
        self.start_visit();
    }
    /// Starts the game that joins, now or again.
    pub fn start_visit(&mut self) {
        if self.started.is_some() { return; }
        let Some(v) = &mut self.visited else { return };
        v.started = true;
        v.refused = None;
        let (how, net) = (Start::Join(v.link.host_address()), v.link.address());
        self.start(how, &net);
    }
    pub fn host_doing(&self) -> Doing {
        self.visited.as_ref().and_then(|v| v.link.people().into_iter().find(|p| p.id == 0)).map_or(Doing::Waiting, |p| p.doing)
    }
    /// The host plays on a battlefield whose files are missing here.
    pub fn lacks_next(&self) -> bool { self.next_level().is_some_and(|(r, map)| r.no_level(map)) }
    fn next_level(&self) -> Option<(&Report, &str)> { Some((self.files.as_ref()?, self.visited.as_ref()?.found.as_ref()?.battle.map.as_str())) }
    /// The host's files for the battlefield are not the ones of this PC, or these have another size
    /// than they should: of another edition, or half copied.
    pub fn other_files(&self) -> bool {
        self.visited.as_ref().is_some_and(|v| !v.anyway && v.link.files() == Files::Other)
            || self.visited.as_ref().is_some_and(|v| !v.anyway) && self.next_level().is_some_and(|(r, map)| !r.has_level(map) && !r.no_level(map))
    }
    /// A friend may try it with other files. A game of strangers from the public list is not for trying.
    pub fn may_try(&self) -> bool { self.visited.as_ref().is_some_and(|v| !v.from_list) }
    pub fn try_anyway(&mut self) { if let Some(v) = &mut self.visited { v.anyway = !v.from_list; } }
    fn follow_visit(&mut self) {
        let doing = match self.doing() {
            // The host sees in the list why this player does not come.
            Doing::Waiting if self.lacks_next() => Doing::NoFiles,
            Doing::Waiting if self.other_files() => Doing::OtherFiles,
            doing => doing,
        };
        let host = self.host_doing();
        if self.visited.as_ref().is_some_and(|v| v.again.is_some()) { return self.follow_again(); }
        let Some(v) = &mut self.visited else { return };
        if let Some(f) = v.link.found() { v.found = Some(f); }
        if !v.entered { return; }
        let how = v.link.state();
        v.inside |= how == Visiting::In;
        if let Some(f) = v.found.as_ref().filter(|f| !f.battle.mode.is_empty()) { let is = f.battle.is_campaign(); v.campaign = *v.invited.get_or_insert(is) && is; }
        if v.inside && !v.near && v.campaign && (how == Visiting::Closed || matches!(&how, Visiting::Failed(t) if t.again)) {
            v.again = Some(Again { how, other: None, asked: false, since: Instant::now(), next: Some(Instant::now() + PAUSE) });
            return;
        }
        v.link.tell(doing);
        let state = v.link.state();
        if !matches!(self.started, Some(Start::Join(_))) { (v.gone, v.closing) = (None, false); }
        else {
            // A crash tells the others' games nothing. After a normal end they may still
            // show the score, so only this one counts; and it counts also when the host
            // has started again meanwhile.
            // A campaign: the host goes to the menus when his own film is over, and the guest
            // sees his to its end. Then his game goes by itself.
            if v.gone.is_none() && (state == Visiting::Removed || state == Visiting::Closed && !v.campaign || state == Visiting::In && host == Doing::Stopped) { v.gone = Some(std::time::Instant::now()); }
            // Once: closing takes a moment, and after a while it is done the hard way.
            if v.gone.is_some_and(|t| t.elapsed() >= WITHOUT_HOST) && !std::mem::replace(&mut v.closing, true) { self.games.close(); }
            if matches!(self.said, Some(Said::Playing(..))) { v.full = 0; }
        }
        if state != Visiting::In { return; }
        // The host's game has ended: the next one is joined by itself again.
        if matches!(host, Doing::Waiting | Doing::Stopped) { v.started = false; (v.full, v.refused) = (0, None); }
        // Between two missions of a campaign nobody gets in, and who left before is one who waits.
        if host == Doing::Loading && self.started.is_none() && v.refused.is_none() { v.started = false; }
        // Somebody's place was not free yet: once more.
        if v.refused.is_some_and(|t| t.elapsed() >= FULL_PAUSE) { v.started = false; }
        // Another battlefield may be next, one that this copy does not have.
        if self.lacks_next() || self.other_files() { return; }
        let Some(v) = &self.visited else { return };
        // With other files the two games may not show the same battle: the player decides.
        match v.link.files() { Files::Same => {} Files::Other if v.anyway => {} _ => return }
        // The game would find nobody before the host's is open.
        if matches!(host, Doing::Open | Doing::Playing) && !v.started && self.started.is_none() { self.start_visit(); }
    }

    // ---- a newer version ----

    /// Without a page for newer versions nothing is asked, and nothing is said of them.
    pub fn may_look(&self) -> bool { !self.out.download_page().is_empty() }
    /// The player's own choice.
    pub fn looks(&self) -> bool { self.settings.own.yes("look_for_new", true) }
    /// A game or a connection is open, and no question goes out beside it.
    pub fn busy(&self) -> bool { self.started.is_some() || self.hosted.is_some() || self.visited.is_some() || self.ending.is_some() }
    pub fn known_newer(&self) -> Option<&News> { self.newest.known.as_ref().filter(|n| n.newer()) }
    /// The one that the first page tells of.
    pub fn newer(&self) -> Option<&News> {
        let n = self.known_newer().filter(|_| self.looks() && self.started.is_none())?;
        let kept = Version::read(self.settings.own.get("newest_later")).filter(|_| !n.needed());
        // Only this one was put off: after a wrong number in the file the right one must still be told.
        (![self.newest.later, kept].contains(&Some(n.version))).then_some(n)
    }
    pub fn get_it(&mut self) { self.out.open(self.out.download_page()); }
    pub fn can_update(&self) -> bool { self.out.can_update() && !self.busy() }
    pub fn update(&mut self) {
        if !self.can_update() || self.newest.updating.is_some() { return; }
        self.newest.updating = Some(self.out.update());
        self.dialog = Some(Dialog::Update);
    }
    /// Closes the question; not while the files are being changed.
    pub fn stop_update(&mut self) {
        let failed = self.newest.updating.as_ref().is_none_or(|j| matches!(j.step(), Step::Failed(_)) || j.stop());
        if failed { self.newest.updating = None; self.dialog = None; }
    }
    fn follow_update(&mut self) {
        let Some(job) = &self.newest.updating else { return };
        // The new launcher is there and shows the first page.
        if job.step() == Step::Done { self.quit(); }
    }
    /// Not until the file names another one; one that is needed is told again at the next start.
    pub fn later(&mut self) {
        let Some((needed, version)) = self.known_newer().map(|n| (n.needed(), n.version)) else { return };
        self.newest.later = Some(version);
        // Nobody has to know if it cannot be kept.
        if !needed { self.settings.own.set("newest_later", &version.to_string()); }
    }
    pub fn look_now(&mut self) {
        if !self.may_look() || self.busy() { return; }
        self.newest.looked = Some(Looked::Asking);
        if let Some(a) = &mut self.newest.asking { a.by_hand = true; return; }
        self.newest.day = newest::day(self.out.today());
        if self.out.may_ask() { self.settings.own.set("newest_asked", &self.newest.day); }
        self.ask_newest(true);
    }
    fn ask_newest(&mut self, by_hand: bool) { self.newest.asking = Some(Asking { answer: self.out.ask_newest(), since: Instant::now(), by_hand }); }
    fn follow_newest(&mut self) {
        if !self.may_look() { return; }
        if let Some(a) = &self.newest.asking {
            let answer = match a.answer.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) if a.since.elapsed() < crate::web::PATIENCE => return,
                answer => answer.ok().flatten().and_then(|file| newest::read(&file)),
            };
            if a.by_hand { self.newest.looked = Some(if answer.is_some() { Looked::Answered } else { Looked::Silent }); }
            self.newest.asking = None;
            // Without a clear answer everything stays as it was.
            let Some(news) = answer else { return };
            let kept = if news.newer() { news.keep() } else { String::new() };
            if self.settings.own.get("newest") != kept { self.settings.own.set("newest", &kept); }
            self.newest.known = Some(news);
            return;
        }
        // Only from the first page, when nothing else goes on there.
        if self.page != Page::Home || self.look.is_some() || self.busy() || !self.looks() || !self.out.may_ask() { return; }
        let today = newest::day(self.out.today());
        if self.newest.day == today { return; }
        self.newest.day = today;
        // Where it cannot be remembered nobody is asked: it would be at every start.
        if self.settings.own.get("newest_asked") != self.newest.day && self.settings.own.set("newest_asked", &self.newest.day) { self.ask_newest(false); }
    }

    // ---- the window ----

    /// Whether something can change that nobody tells about: silence, for example.
    pub fn watching(&self) -> bool { self.hosted.is_some() || self.visited.is_some() || self.ending.is_some() || self.page == Page::Join || self.getting_ready() }
    /// Whether the window may close now; else the player is asked first.
    pub fn may_close(&mut self) -> bool {
        if self.newest.updating.as_ref().is_some_and(|j| !matches!(j.step(), Step::Done | Step::Failed(_)) && !j.stop()) { return false; }
        let guest = self.visited.as_ref().is_some_and(Visited::goes_on);
        if self.hosted.is_none() && !guest { return true; }
        self.dialog = Some(Dialog::Quit);
        false
    }
    pub fn quit(&mut self) {
        // `games` is dropped first and waits for the game; the connection goes after it.
        let (own, theirs) = (self.hosted.take(), self.visited.take());
        if self.ending.is_none() && matches!(self.started, Some(Start::Host(_) | Start::Join(_))) { self.part(own, theirs); }
        self.wishes.quit = true;
    }
}

/// In place of a connection that is no more, or could not be made.
struct Gone(Option<Trouble>);
impl Visit for Gone {
    fn state(&self) -> Visiting { self.0.clone().map_or(Visiting::Looking, Visiting::Failed) }
    fn found(&self) -> Option<Found> { None }
    fn asked(&self) -> bool { false }
    fn people(&self) -> Vec<Person> { Vec::new() }
    fn enter(&mut self) {}
    fn tell(&mut self, _: Doing) {}
    fn address(&self) -> String { String::new() }
    fn host_address(&self) -> String { String::new() }
}

pub type Lines = Arc<Mutex<Vec<String>>>;
/// Adds a line of the connection for a report; the oldest ones go.
pub fn keep_line(all: &Mutex<Vec<String>>, line: &str) {
    let mut all = all.lock().unwrap();
    if all.len() >= 2000 { all.drain(..500); }
    let [.., h, m] = crate::win::today();
    all.push(format!("{h:02}:{m:02} {line}"));
}

/// What a copy lacks, as one word to remember. Another file of the same number is
/// something else, and the player is told about it.
fn lacks(r: &Report) -> String {
    let mut all: Vec<&str> = r.levels.iter().chain(&r.rest).map(|f| f.0).collect();
    all.sort_unstable();
    // FNV-1a: the same number in every version of this program.
    let sum = all.iter().flat_map(|n| n.bytes().chain([0])).fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
    format!("{}+{}+{sum:016x}", r.levels.len(), r.rest.len())
}
#[test]
fn what_is_accepted() {
    use crate::files::Fault::Missing;
    let r = |level: &'static str| Report { levels: vec![(level, Missing), ("Levels/b", Missing)], ..Report::default() };
    assert_eq!(lacks(&r("Levels/a")), lacks(&Report { levels: r("Levels/a").levels.into_iter().rev().collect(), ..Report::default() }));
    assert_ne!(lacks(&r("Levels/a")), lacks(&r("Levels/c")));
}
