//! Friends on other PCs come into a game that is hosted in here, without the
//! launcher: opens the connection when the game begins to host, copies the invite,
//! and closes everything when it ends. `mods::hosting` says when that is, and shows
//! in the lobby what `notice` and `news` say.
//!
//! All of it happens on a thread of its own, one thing after the other: asking the
//! router takes seconds, and so may saying goodbye to it. Before the first game is
//! hosted there is no such thread, and nothing is open.

use crate::online::{self, Mode};
use crate::firewall::{self, Answer};
use crate::{campaign, clipboard, game, levels, log, net};
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tunnel::{Host, HostSettings, Key, Meet, Problem, Reach, Settings};

/// What other players are told, as the launcher says its own. Who may join is decided by
/// the builds' fingerprints, not by this.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Versions with the same fingerprint as this one, itself included: they play together. The same
/// ones stand in SAME_GAME of the launcher (real_net.rs). Empty if there is no other.
const SAME_GAME: &[&str] = &["0.5.0", "0.5.1", "0.5.2", "0.5.3"];
pub fn plays_with(version: &str) -> bool { version == VERSION || [version, VERSION].iter().all(|v| SAME_GAME.contains(v)) }
#[test]
fn the_list_shows_versions_that_fit() {
    assert!(plays_with(VERSION) && !plays_with("") && !plays_with("0.4.3") && !plays_with("9.9.9"));
    assert!(SAME_GAME.is_empty() || SAME_GAME.contains(&VERSION));
}

/// What is being played, in the words of the friends' launchers: the level's file
/// name, conquest, ctr, teamdm or hero_teamdm, and what the host is doing. They
/// start their game when that is "open" or "playing".
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Battle { pub map: String, pub mode: String, pub places: usize, pub doing: &'static str }
impl Battle {
    /// For two, whose invite works on for some hours (`campaign`).
    fn is_campaign(&self) -> bool { self.mode == "Campaign" }
}

enum Order { Begin(u32, String, Battle), Change(Battle), Copy, Rest(u32), End, Finish(Sender<()>), Look }
static ORDERS: OnceLock<Sender<Order>> = OnceLock::new();
/// A look is waiting already: one is enough for all that is new, and the player's wishes do not wait behind many.
static NEWS: AtomicBool = AtomicBool::new(false);
fn look_soon() { if !NEWS.swap(true, Relaxed) { order(Order::Look); } }
fn order(o: Order) { if let Some(orders) = ORDERS.get() { let _ = orders.send(o); } }

/// The game hosts from now on; the player goes by `profile` if he has not chosen a name.
pub fn begin(profile: String, battle: Battle) {
    if online::mode() == Mode::Off { return; }
    ORDERS.get_or_init(|| {
        let (send, orders) = channel();
        if let Err(e) = std::thread::Builder::new().name(THREAD.into()).spawn(move || work(orders)) { log(format!("no thread for hosting: {e}")); }
        send
    });
    let campaign = battle.is_campaign();
    let run = board(|b| {
        // After a match the invite is still good, and the friends are still here.
        if b.rests && b.campaign == campaign { (b.rests, b.run) = (false, b.run + 1); } else { *b = Board { run: b.run + 1, state: State::Preparing, windows: !known(FRIEND), campaign, ..Board::default() }; }
        // For a lobby that is open already; `notice` is for one that opens later.
        b.news = b.all();
        b.run
    });
    order(Order::Begin(run, profile, battle));
    // As long as the player is told that Windows may ask.
    firewall::watch(run, move || board(|b| b.run == run && b.windows && matches!(b.state, State::Preparing | State::Ready { .. })), move |old, new| board(|b| if b.run == run { b.answered(old, new) }));
}
pub fn change(battle: Battle) { order(Order::Change(battle)); }
/// The player wants the invite again.
pub fn copy() { order(Order::Copy); }
/// A match has ended by itself, and the game with it. The friends wait for the next
/// one, for which the invite stays good; if there is none, `end` follows.
pub fn rest() {
    if ORDERS.get().is_none() { return; }
    let run = board(|b| { b.rests = matches!(b.state, State::Ready { .. }); b.run += 1; b.told = true; b.run });
    order(Order::Rest(run));
}
/// How many friends wait for the next match, while there is none.
pub fn waiting() -> usize { board(|b| if b.rests { b.friends.len() } else { 0 }) }
/// So long at most.
const REST: Duration = Duration::from_secs(600);
/// The player does not host any more.
pub fn end() {
    if ORDERS.get().is_none() { return; }
    board(|b| *b = Board { run: b.run + 1, ..Board::default() });
    order(Order::End);
}
/// The program ends: tells the others and closes the router. Waits for that, but
/// not for ever.
pub fn finish() {
    // If the connection itself has failed, this is its own thread.
    if ORDERS.get().is_none() || std::thread::current().name() == Some(THREAD) { return; }
    let (done, wait) = channel();
    order(Order::Finish(done));
    let _ = wait.recv_timeout(Duration::from_millis(2200));
}
const THREAD: &str = "hosting";

// ---- what the player reads in the lobby ----

const PREPARING: &str = "Preparing your invite...";
const COPIED: &str = "Your invite is copied. Send it to your friends.";
const PRESS: &str = "Press F5 to copy it again.";
const AGAIN: &str = "Your invite is copied again.";
const NOT_COPIED: &str = "Your invite could not be copied. Press F5 to try again.";
/// The home got another address, or the router has answered late.
const AFRESH: &str = "Your invite has changed and is copied. Send this one.";
/// The same, but the player has copied something else since.
const CHANGED: &str = "Your invite has changed. Press F5 and send the new one.";
/// The lobby opens again: the player has the invite already.
const LATER: &str = "Your invite is still good. Press F5 to copy it again.";
/// What the launcher says beside the switch for it (`show_home`).
const HOME: &str = "People in your home network can join without an invite.";
/// Only if he has switched that on.
const LISTED: &str = "Your game is in the list of games. Anybody can join.";
/// He wants it, but the list is full, or the server does not take this name.
const UNLISTED: &str = "Your game is not in the list of games at the moment.";
/// Under who can join, if there is something that the player can do about it.
const OTHER_SERVER: &str = "The meeting server needs another version.";
/// The friend has it from the last time, and nothing was copied.
const WORKS: &str = "The invite of your last campaign still works.";
/// Until a friend has come in once. Windows asks as soon as the port is open.
const WINDOWS: &str = "If Windows asks, choose Allow, or nobody can join.";
/// In place of every promise, as long as Windows keeps friends out.
const BLOCKED: [&str; 2] = ["Windows still blocks this game.", "Press Alt+Tab and choose Allow."];
/// Somebody has said no before: then there is no question behind the game.
const SECURITY: &str = "No question there? Allow the game in Windows Security.";
const LETS: &str = "Windows lets your friends in now.";
fn promises(line: &str) -> bool { ["Friends ", "Some friends ", "Only friends "].iter().any(|p| line.starts_with(p)) }
/// What the lobby shows, once it is known what Windows does. `said`: it stands there
/// already that Windows keeps friends out.
fn honest(lines: Vec<String>, windows: Option<Answer>, said: &mut bool) -> Vec<String> {
    match windows {
        Some(Answer::Open) => { *said = false; lines.into_iter().filter(|l| l != WINDOWS).collect() }
        Some(_) if lines.iter().any(|l| promises(l)) => {
            let mut blocked = BLOCKED.iter().skip(if std::mem::replace(said, true) { 2 } else { 0 }).map(|l| l.to_string());
            lines.into_iter().filter(|l| l != WINDOWS).flat_map(|l| if promises(&l) { blocked.by_ref().collect() } else { vec![l] }).collect()
        }
        _ => { if lines.iter().any(|l| promises(l)) { *said = false; } lines }
    }
}
fn who(reach: Reach) -> &'static str {
    match reach {
        Reach::Checking => PREPARING,
        Reach::Proven => "Friends on the internet can join.",
        Reach::Internet => "Friends on the internet should be able to join.",
        Reach::Part => "Some friends on the internet can join.",
        Reach::ByHand => "Friends can join if your router is set up.",
        Reach::Server | Reach::Hidden => "Friends on the internet can join.",
        Reach::ServerSilent | Reach::ServerVersion => "Only friends in your home network can join now.",
        Reach::HomeOnly | Reach::Shared | Reach::Second => "Only friends in your home network can join.",
        Reach::Offline => "This PC is not connected to a network.",
        Reach::Vpn => "Switch off the VPN on this PC so that friends can join.",
    }
}
/// All that is to say about it.
fn joins(reach: Reach) -> impl Iterator<Item = &'static str> { [who(reach)].into_iter().chain((reach == Reach::ServerVersion).then_some(OTHER_SERVER)) }
fn why(p: &Problem) -> String {
    let reason = match p {
        Problem::PortInUse(_) | Problem::SecondCopy => "Close the other copy of Conquest Rust, then host again.".into(),
        Problem::NoNetwork => who(Reach::Offline).into(),
        // Windows' own words, perhaps in another language: they are in the log.
        Problem::Other(_) => "Start the game again, then host again.".into(),
        p => p.text(),
    };
    format!("Nobody can join from another PC. {reason}")
}

/// Friends who are here, in the lobby.
fn wait(names: &[String]) -> String {
    match names {
        [one] => format!("{one} is here and waits for you to start."),
        [some @ .., last] if some.len() < 3 => format!("{} and {last} are here and wait for you to start.", some.join(", ")),
        all => format!("{} friends are here and wait for you to start.", all.len()),
    }
}
fn listed(is: bool) -> &'static str { if is { LISTED } else { UNLISTED } }
/// For the host: `who` could not join because of another version.
fn other(who: &str, why: tunnel::Why) -> [String; 2] {
    let newer = match why { tunnel::Why::OtherGame { theirs, yours } => theirs.made > yours.made, tunnel::Why::OtherLauncher { newer } => newer };
    [format!("{who} could not join: another version."), if newer { NEWER } else { OLDER }.into()]
}
/// For the host: why `who` is here but will not come into the battle, as his launcher says it.
fn stuck(who: &str, status: &str) -> Option<[String; 2]> {
    Some(match status {
        "other files" => [format!("{who} has other game files than you."), "Your friend can press Play anyway in the launcher.".into()],
        "no files" => [format!("{who} does not have this battlefield."), "Choose another one, or start without your friend.".into()],
        _ => return None,
    })
}
const NEWER: &str = "That one is newer: you need the same.";
const OLDER: &str = "Send your friend the same files that you have.";
/// A friend's name comes from another PC: only letters that the game's box shows.
fn plain(name: &str) -> String {
    let name: String = name.chars().filter(|&c| c.is_ascii_alphanumeric() || " -_'".contains(c)).take(20).collect();
    if name.trim().is_empty() { "A friend".into() } else { name.trim().into() }
}

/// Whether the player has the invite that friends need: `Old` is one from before it changed.
#[derive(Clone, Copy, PartialEq)]
enum Copied { NotYet, Yes, Failed, Old }
/// `changes` counts how often the invite has become another one.
#[derive(Default, Clone, PartialEq)]
enum State { #[default] Nothing, Preparing, Ready { copied: Copied, reach: Reach, changes: u32 }, Failed(String) }
/// As many lines as the lobby's box shows at once.
const MOST_NEWS: usize = 8;
/// `run` counts beginnings and ends: what is about an earlier game is no news.
#[derive(Default)]
struct Board { run: u32, state: State, news: Vec<String>, told: bool, home: bool, windows: bool, friends: Vec<String>, rests: bool, listed: Option<bool>, campaign: bool, works: bool }
fn board<T>(f: impl FnOnce(&mut Board) -> T) -> T {
    static BOARD: Mutex<Option<Board>> = Mutex::new(None);
    f(BOARD.lock().unwrap().get_or_insert_default())
}
impl Board {
    fn lines(&self) -> Vec<String> {
        match &self.state {
            State::Nothing => Vec::new(),
            State::Preparing => vec![PREPARING.to_string()],
            State::Failed(why) => vec![why.clone()],
            // An invite has no address then, and would only mislead.
            State::Ready { reach: Reach::Offline, .. } => vec![who(Reach::Offline).into()],
            State::Ready { copied, reach, .. } => {
                let mut lines = match copied {
                    Copied::NotYet => vec![],
                    Copied::Yes if self.told => vec![LATER],
                    Copied::Yes if self.works => vec![WORKS, PRESS],
                    Copied::Yes => vec![COPIED, PRESS],
                    Copied::Failed => vec![NOT_COPIED],
                    Copied::Old => vec![CHANGED],
                };
                lines.extend(joins(*reach));
                if self.home && !self.told { lines.push(HOME); }
                lines.into_iter().map(String::from).collect()
            }
        }
    }
    /// What it was before is on the screen already.
    fn set(&mut self, new: State) {
        if self.state == new { return; }
        let State::Ready { copied, reach, changes } = new else { return };
        // If that is during a match, he reads it in the next lobby.
        if copied == Copied::Yes && matches!(self.state, State::Ready { changes: c, .. } if c != changes) { self.told = false; }
        let news = match std::mem::replace(&mut self.state, new) {
            State::Ready { copied: before, reach: old, changes: c } if before != Copied::NotYet => {
                let one = (c != changes).then_some(match copied { Copied::Yes => AFRESH, Copied::Failed => NOT_COPIED, _ => CHANGED });
                one.into_iter().chain(joins(reach).filter(|_| !joins(old).eq(joins(reach)))).map(String::from).collect()
            }
            _ => self.lines(),
        };
        self.news.extend(news);
    }
    fn all(&self) -> Vec<String> {
        let mut lines = self.lines();
        if self.windows && matches!(self.state, State::Preparing | State::Ready { .. }) { lines.push(WINDOWS.into()); }
        if let Some(is) = self.listed && matches!(self.state, State::Ready { .. }) { lines.push(listed(is).into()); }
        if !self.friends.is_empty() { lines.push(wait(&self.friends)); }
        lines
    }
    fn shorten(&mut self) { let more = self.news.len().saturating_sub(MOST_NEWS); self.news.drain(..more); }
    /// Windows' answer has changed. `honest` has the words for a promise that does not hold.
    fn answered(&mut self, old: Option<Answer>, new: Option<Answer>) {
        let State::Ready { reach, .. } = self.state else { return };
        let shut = |a: Option<Answer>| matches!(a, Some(Answer::Asks | Answer::Refused));
        if old == new { self.news.push(SECURITY.into()); }
        if shut(old) == shut(new) || !promises(who(reach)) { return; }
        if new == Some(Answer::Open) { self.news.push(LETS.into()); }
        // Also if it is not known any more, as after Allow for one of two networks: that
        // Windows blocks the game must not stay the last word.
        self.news.push(who(reach).into());
    }
    fn told(&mut self) { self.told |= matches!(self.state, State::Ready { copied: Copied::Yes, .. }); }
}
/// Everything the lobby has to say when it opens.
pub fn notice() -> Vec<String> {
    let mut said = SAID.lock().unwrap();
    *said = false;
    honest(board(|b| { b.news.clear(); let all = b.all(); b.told(); all }), firewall::answer(), &mut said)
}
/// What is new since then.
pub fn news() -> Vec<String> {
    honest(board(|b| { if !b.news.is_empty() { b.told(); } std::mem::take(&mut b.news) }), firewall::answer(), &mut SAID.lock().unwrap())
}
static SAID: Mutex<bool> = Mutex::new(false);

// ---- the thread ----

/// `files`: what the friends were told of the level files;
/// `home`: whether his home may find the game without an invite; `all`: whether everybody
/// may, and `listed`, what he knows of it; `given`: the invite that
/// he was told about last; `kept`:
/// that of a campaign, which works on after this game, and when that was written down.
struct Running { run: u32, host: Host, title: String, home: bool, all: bool, listed: Option<bool>, given: Option<String>, copied: Copied, changes: u32, battle: Battle, files: levels::Id, reach: Option<Reach>, friends: Vec<(u32, String)>, /** Those of them who will not come as it is, and what their launcher says. */ stuck: Vec<(u32, String)>, refused: Vec<tunnel::Refused>, rests: Option<Instant>, campaign: bool, kept: Option<String>, wrote: Instant }
/// So often: if the program ends without a word, the invite works on nearly as long.
const WRITE: Duration = Duration::from_secs(300);
impl Drop for Running { fn drop(&mut self) { self.keep(); } }
impl Running {
    /// Changes what the lobby shows, unless that is about another game by now.
    /// In a match nobody reads the news, and friends may come and go all evening.
    fn board(&self, f: impl FnOnce(&mut Board)) { board(|b| if b.run == self.run { f(b); b.shorten(); }) }
    fn tell(&mut self, new: Battle, first: bool) {
        let old = &self.battle;
        if first || old.places != new.places { self.host.set_places(new.places); }
        let files = levels::of(&new.map, look_soon);
        if first || (&old.map, &old.mode, self.files) != (&new.map, &new.mode, files) { self.host.set_game(game_of(&self.title, &new, files)); }
        self.files = files;
        if first || old.doing != new.doing { self.host.set_status(new.doing); }
        log(format!("hosting: {} {}, {} places, {}", new.map, new.mode, new.places, new.doing));
        self.battle = new;
    }
    fn copy(&mut self, invite: String) -> &'static str {
        let good = clipboard::copy(&invite);
        if good && self.campaign { self.kept = Some(invite.clone()); self.keep(); }
        self.given = Some(invite);
        self.copied = if good { Copied::Yes } else { Copied::Failed };
        if good { " and copied" } else { ", but could not be copied" }
    }
    fn keep(&mut self) {
        if let Some(invite) = &self.kept { campaign::keep(invite, self.host.port()); }
        self.wrote = Instant::now();
    }
    fn one_friend(&self) -> bool { self.host.peers().iter().filter(|p| !p.you).count() < 2 }
    /// After a match a campaign, or the other way round. Who was invited to the one must not
    /// take the friend's place in the other: the invite changes, and who is here stays.
    fn change_kind(&mut self, campaign: bool) {
        self.keep();
        let kept = campaign.then(campaign::kept).flatten();
        self.host.change_invite(kept.as_ref().map(|k| k.secret));
        (self.campaign, self.kept) = (campaign, kept.map(|k| k.invite));
        (self.given, self.copied, self.changes, self.reach, self.listed) = (None, Copied::NotYet, 0, None, None);
        let here: Vec<String> = self.friends.iter().map(|f| f.1.clone()).collect();
        self.board(|b| { b.home = self.home; if !here.is_empty() { b.news.push(wait(&here)); } b.friends = here; });
    }
    /// The player wants it again. While the router is still being asked there is none.
    fn again(&mut self) {
        let Some(reach) = self.reach else { return };
        // Without a network it has no address.
        let line = if reach == Reach::Offline { who(reach) } else if let Some(invite) = self.host.invite() {
            self.copy(invite);
            let good = self.copied == Copied::Yes;
            log(format!("hosting: the invite is {}", if good { "copied again" } else { "not copied" }));
            if good { AGAIN } else { NOT_COPIED }
        } else { return };
        let state = State::Ready { copied: self.copied, reach, changes: self.changes };
        self.board(|b| { b.state = state; b.news.push(line.into()); });
    }
    /// The router may answer late, the network may come later, and the home may get
    /// another address: then the invite that the player has lets nobody in.
    fn invite(&mut self, reach: Reach) {
        let before = self.reach.replace(reach);
        let hosts = self.rests.is_none();
        // What he has copied himself since then stays.
        let mine = hosts && self.given.as_deref().is_some_and(clipboard::untouched);
        match self.host.invite().filter(|i| reach != Reach::Offline && self.given.as_ref() != Some(i)) {
            // Letter by letter: with another address the friend may need the new one.
            Some(old) if self.given.is_none() && self.kept.as_ref() == Some(&old) => {
                (self.given, self.copied) = (Some(old), Copied::Yes);
                self.keep();
                log(format!("hosting: the invite of the last campaign still works; {reach:?}"));
                self.board(|b| b.works = true);
            }
            Some(first) if self.given.is_none() => if hosts { let how = self.copy(first); log(format!("hosting: the invite is ready{how}; {reach:?}")); },
            Some(other) => {
                self.changes += 1;
                let how = if mine { self.copy(other) } else { (self.given, self.copied) = (Some(other), Copied::Old); "" };
                log(format!("hosting: the invite has changed{how}; {reach:?}"));
            }
            None => if before != Some(reach) { log(format!("hosting: {reach:?}")); },
        }
        // What Windows may ask has been said when the lobby opened.
        let state = State::Ready { copied: self.copied, reach, changes: self.changes };
        self.board(|b| b.set(state));
    }
    fn look(&mut self) {
        // They are read beside, which takes a moment. Then the friends hear of them.
        let files = levels::of(&self.battle.map, look_soon);
        if files != self.files { self.files = files; self.host.set_game(game_of(&self.title, &self.battle, files)); }
        let reach = self.host.reach();
        if reach != Reach::Checking { self.invite(reach); }
        // Between two matches, and while the server is silent, there is nothing to say.
        if let Some(is) = self.host.listed().filter(|is| self.listed != Some(*is)) {
            self.listed = Some(is);
            log(format!("hosting: the game is {}in the public list", if is { "" } else { "not " }));
            self.board(|b| { b.listed = Some(is); b.news.push(listed(is).into()); });
        }
        if self.wrote.elapsed() > WRITE { self.keep(); }
        // Who could not join reads why, but not the one who could help.
        let refused = self.host.refused();
        for r in refused.iter().filter(|r| !self.refused.contains(r)) {
            log("hosting: somebody with another version could not join");
            let who = if r.name.is_empty() { "Somebody".into() } else { plain(&r.name) };
            self.board(|b| b.news.extend(other(&who, r.why)));
        }
        self.refused = refused;
        // The game shows them only once the match runs: until then their launchers wait.
        let peers: Vec<_> = self.host.peers().into_iter().filter(|p| !p.you).collect();
        let friends: Vec<(u32, String)> = peers.iter().map(|p| (p.id, plain(&p.name))).collect();
        let stuck: Vec<(u32, String)> = peers.into_iter().filter(|p| self::stuck("", &p.status).is_some()).map(|p| (p.id, p.status)).collect();
        if friends == self.friends && stuck == self.stuck { return; }
        let mut news: Vec<String> = self.friends.iter().filter(|f| !friends.iter().any(|n| n.0 == f.0)).map(|f| format!("{} has left.", f.1)).collect();
        news.extend(friends.iter().filter(|f| !self.friends.iter().any(|o| o.0 == f.0)).map(|f| wait(std::slice::from_ref(&f.1))));
        // Else the host starts and does not know why a friend stays away.
        for (id, name) in &friends {
            let is = |all: &[(u32, String)]| all.iter().find(|s| s.0 == *id).map(|s| s.1.clone());
            match (is(&self.stuck), is(&stuck)) {
                (old, Some(new)) if old.as_ref() != Some(&new) => news.extend(self::stuck(name, &new).into_iter().flatten()),
                (Some(_), None) => news.push(wait(std::slice::from_ref(name))),
                _ => {}
            }
        }
        if self.friends.is_empty() && !known(FRIEND) { remember(FRIEND, "yes"); }
        self.board(|b| { b.friends = friends.iter().map(|f| f.1.clone()).collect(); b.windows = false; b.news.extend(news); });
        (self.friends, self.stuck) = (friends, stuck);
    }
}

/// What the friends' launchers read about the battle.
fn game_of(title: &str, b: &Battle, files: levels::Id) -> tunnel::Game { tunnel::Game { name: title.into(), map: b.map.clone(), mode: b.mode.clone(), files } }

fn work(orders: Receiver<Order>) {
    let mut now: Option<Running> = None;
    loop {
        // The end of the first question to the router comes with the time only.
        let wait = now.as_ref().map(|n| Duration::from_millis(if n.reach.is_none() { 100 } else { 1000 }));
        let next = match wait { Some(t) => orders.recv_timeout(t), None => orders.recv().map_err(|_| RecvTimeoutError::Disconnected) };
        match next {
            // With more friends than one it begins anew, for the rest of them there is no place in a campaign.
            Ok(Order::Begin(run, _, battle)) if now.as_ref().is_some_and(|n| n.rests.is_some() && (n.campaign == battle.is_campaign() || n.one_friend())) => {
                let n = now.as_mut().unwrap();
                (n.run, n.rests) = (run, None);
                let same = n.campaign == battle.is_campaign();
                if !same { n.change_kind(battle.is_campaign()); }
                n.host.set_at_home(n.home);
                n.host.set_public(n.all && !n.campaign);
                log(format!("hosting: the next game, with {} invite", if same { "the same" } else { "another" }));
                n.tell(battle, false);
            }
            Ok(Order::Begin(run, profile, battle)) => {
                drop(now.take());
                crate::joining::finish();
                let campaign = battle.is_campaign();
                let kept = campaign.then(campaign::kept).flatten();
                match start(&profile, &battle, kept.as_ref()) {
                    Ok((host, title, home, all)) => {
                        // Nobody has this invite yet.
                        board(|b| if b.run == run { (b.told, b.home, b.friends) = (false, home, Vec::new()); });
                        let mut n = Running { run, host, title, home, all, listed: None, given: None, copied: Copied::NotYet, changes: 0, battle: Battle::default(), files: levels::NOT_TOLD, reach: None, friends: Vec::new(), stuck: Vec::new(), refused: Vec::new(), rests: None, campaign, kept: kept.map(|k| k.invite), wrote: Instant::now() };
                        n.tell(battle, true);
                        now = Some(n);
                    }
                    Err(p) => {
                        // Its text holds neither the invite nor anything about a friend.
                        log(format!("hosting: nobody can join: {}: {p}", p.kind()));
                        board(|b| if b.run == run { b.state = State::Failed(why(&p)); b.news = b.lines(); });
                    }
                }
            }
            Ok(Order::Change(battle)) => if let Some(n) = &mut now { n.tell(battle, false); },
            Ok(Order::Rest(run)) => if let Some(n) = &mut now {
                (n.run, n.rests) = (run, Some(Instant::now()));
                // There is no game that a stranger could find; who was here may stay.
                n.host.set_at_home(false);
                n.host.set_public(false);
                n.tell(Battle { places: n.battle.places, doing: "waiting", ..Battle::default() }, false);
                log("hosting: the match is over; the friends wait for the next one");
            },
            Ok(Order::Copy) => if let Some(n) = &mut now { n.again(); },
            // Takes a moment: the others are told, and the router closes the port.
            Ok(Order::End) => drop(now.take()),
            Ok(Order::Finish(done)) => { drop(now.take()); let _ = done.send(()); }
            Ok(Order::Look) => NEWS.store(false, Relaxed),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        if let Some(n) = &mut now { n.look(); }
        if let Some(n) = now.take_if(|n| n.rests.is_some_and(|t| t.elapsed() > REST)) {
            log("hosting: there was no other match");
            n.board(|b| *b = Board { run: b.run, ..Board::default() });
        }
    }
}

/// Host and guests need the same program: this one says in its own file which it is.
pub(crate) fn build() -> Option<tunnel::Build> { tunnel::Build::from_line(game().program.build) }
/// A setting that is yes or no, as the launcher writes and reads it.
fn yes(text: &str, key: &str, usual: bool) -> bool {
    get(text, key).filter(|v| !v.is_empty()).map_or(usual, |v| ["yes", "true", "on", "1"].iter().any(|y| v.eq_ignore_ascii_case(y)))
}

/// As the launcher hosts, with the same settings; `kept`: with this invite, if it can be.
fn start(profile: &str, battle: &Battle, kept: Option<&campaign::Kept>) -> Result<(Host, String, bool, bool), Problem> {
    let own = |key: &str| get(&read(&file()), key).unwrap_or("").to_string();
    let name = name(&own("name"), profile);
    let port: u16 = own("port").parse().unwrap_or(0);
    let by_hand = own("address").parse::<IpAddr>().ok().map(|ip| SocketAddr::new(ip, if port == 0 { tunnel::PORT } else { port }));
    let (base, router) = match online::mode() { Mode::Test(first) => (Settings::on_this_pc(first), online::router(first)), _ => (Settings::default(), None) };
    let settings = Settings {
        name: name.clone(), version: VERSION.into(), build: build(), port: if port == 0 && by_hand.is_none() { kept.map_or(0, |k| k.port) } else { port }, inside: net::connect_inside(), key: key(&file()),
        notify: Some(Arc::new(look_soon)), log: Some(Arc::new(|line: &str| log(format!("connection: {line}")))), ..base
    };
    let text = read(&file());
    let home = yes(&text, "show_home", true);
    let meet = online::server().map(|server| Meet { server, hide: yes(&text, "hide_address", false) });
    // Never in the public list: from here nobody can be removed, and a stranger may have to be.
    // Who wants strangers hosts in the launcher.
    let all = false;
    let title = format!("{name}'s game");
    let game = game_of(&title, battle, levels::of(&battle.map, look_soon));
    let host = Host::start(settings, HostSettings { game, players: battle.places, at_home: home, by_hand, router: router.unwrap_or_default(), meet, public: all && !battle.is_campaign(), secret: kept.map(|k| k.secret), ..HostSettings::default() })?;
    Ok((host, title, home, all))
}
/// The name that the player has in the battle, too: his profile's. `chosen` is the launcher's, which
/// counts there. Letters that the launchers show, at most 15 as there.
pub(crate) fn name(chosen: &str, profile: &str) -> String {
    let clean = |s: &str| {
        let good = |c: char| c.is_ascii_alphanumeric() || (c.is_alphabetic() && (c as u32) < 0x100) || " -_'".contains(c);
        s.chars().map(|c| if c == '\u{2019}' { '\'' } else { c }).filter(|&c| good(c)).collect::<String>().trim().chars().take(15).collect::<String>().trim_end().to_string()
    };
    [profile, chosen, "Player"].into_iter().map(clean).find(|n| !n.is_empty()).unwrap_or_default()
}

// ---- the launcher's own file, which it shares with this program ----

/// A friend has been here once: Windows lets them in.
const FRIEND: &str = "friend_was_here";
pub(crate) fn file() -> std::path::PathBuf { game().user.join("launcher.ini") }
pub(crate) fn read(file: &Path) -> String {
    // Older editors save it in the computer's own code page.
    std::fs::read(file).map(|b| String::from_utf8(b).unwrap_or_else(|e| { let mut b = e.into_bytes(); b.retain(|&c| c != 0); b.push(0); unsafe { crate::imports::text(b.as_ptr()) } })).unwrap_or_default()
}
fn pair(line: &str) -> Option<(&str, &str)> {
    let l = line.trim_start_matches('\u{feff}').trim();
    if l.starts_with([';', '[']) { return None; }
    l.split_once('=').map(|(k, v)| (k.trim(), v.trim()))
}
pub(crate) fn get<'a>(text: &'a str, key: &str) -> Option<&'a str> { text.lines().find_map(|l| pair(l).filter(|p| p.0.eq_ignore_ascii_case(key)).map(|p| p.1)) }
fn known(key: &str) -> bool { get(&read(&file()), key).is_some_and(|v| !v.is_empty()) }
/// The text with one line more, or that line changed.
fn with(text: &str, key: &str, value: &str) -> String {
    let mut out = if text.is_empty() { "; What the launcher remembers. It can be deleted.\r\n".to_string() } else { String::with_capacity(text.len() + 100) };
    let mut done = false;
    for l in text.split_inclusive('\n') {
        if !done && pair(l).is_some_and(|p| p.0.eq_ignore_ascii_case(key)) { out += &format!("{key} = {value}\r\n"); done = true; } else { out += l; }
    }
    if !done { out += &format!("{}{key} = {value}\r\n", if out.ends_with('\n') { "" } else { "\r\n" }); }
    out
}
/// Complete or not at all: a full disc must not cost the player the settings.
pub(crate) fn save(file: &Path, text: &str) -> std::io::Result<()> {
    let new = file.with_extension("new");
    std::fs::write(&new, text)?;
    // A virus scanner may hold either file for a moment.
    for _ in 0..20 { if std::fs::rename(&new, file).is_ok() { return Ok(()); } std::thread::sleep(Duration::from_millis(5)); }
    std::fs::rename(&new, file).inspect_err(|_| { let _ = std::fs::remove_file(&new); })
}
fn remember(key: &str, value: &str) {
    if let Err(e) = save(&file(), &with(&read(&file()), key, value)) { log(format!("cannot write launcher.ini: {e}")); }
}
/// By this key friends' launchers know this PC again: the same as the launcher's.
pub(crate) fn key(file: &Path) -> Key {
    let text = read(file);
    if let Some(k) = get(&text, "key").and_then(Key::from_text) { return k; }
    let k = Key::new();
    if let Err(e) = save(file, &with(&text, "key", &k.to_text())) { log(format!("cannot write launcher.ini: {e}")); }
    k
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names() {
        assert_eq!(name("x", "Zo\u{eb} the Brave and Bold"), "Zo\u{eb} the Brave a");
        assert_eq!((name("", " Ben "), name("Cara", "")), ("Ben".into(), "Cara".into()));
        assert_eq!(name("\u{4e00}", "\u{7}"), "Player");
    }
    #[test]
    fn the_file_keeps_what_is_in_it() {
        let folder = std::env::temp_dir().join(format!("conquest-hosting-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let f = folder.join("launcher.ini");
        let k = key(&f);
        assert_eq!(key(&f), k);
        let first = read(&f);
        assert!(first.starts_with("; What the launcher remembers. It can be deleted.\r\nkey = ") && first.ends_with("\r\n"));
        std::fs::write(&f, format!("; mine\r\nName = Anna\r\n{first}port=2400")).unwrap();
        assert_eq!(key(&f), k);
        let more = with(&with(&read(&f), FRIEND, "yes"), "port", "2500");
        assert_eq!(more, format!("; mine\r\nName = Anna\r\n{first}port = 2500\r\n{FRIEND} = yes\r\n"));
        assert_eq!((get(&more, "name"), get(&more, "nothing")), (Some("Anna"), None));
        // A spoiled key is replaced where it stands.
        std::fs::write(&f, "key = 12\r\nname = B\r\n").unwrap();
        let k = key(&f);
        assert_eq!(read(&f), format!("key = {}\r\nname = B\r\n", k.to_text()));
        std::fs::remove_dir_all(&folder).unwrap();
    }
    #[test]
    fn somebody_with_another_version() {
        let build = |made| tunnel::Build { made, id: [made as u8; 8] };
        assert_eq!(other("Kim", tunnel::Why::OtherLauncher { newer: false }), ["Kim could not join: another version.", OLDER]);
        assert_eq!(other("Kim", tunnel::Why::OtherGame { theirs: build(9), yours: build(8) })[1], NEWER);
        assert!(other(&plain("Bartholomew the Brave"), tunnel::Why::OtherLauncher { newer: true }).iter().all(|l| l.len() <= 56));
    }
    /// The words are those of the launcher (`Doing` in its net.rs).
    #[test]
    fn somebody_who_will_not_come() {
        let launcher = include_str!("../../../launcher/app/src/net.rs");
        for status in ["other files", "no files"] {
            assert!(launcher.contains(&format!("\"{status}\"")));
            assert!(stuck(&plain("Bartholomew the Brave"), status).unwrap().iter().all(|l| l.is_ascii() && l.len() <= 55), "{status}");
        }
        for status in ["waiting", "playing", ""] { assert_eq!(stuck("Kim", status), None); }
    }
    /// No promise that Windows does not keep; and what it says while it is not known.
    #[test]
    fn what_windows_does() {
        let honest = |lines, windows| super::honest(lines, windows, &mut false);
        let mut b = Board { state: State::Ready { copied: Copied::Yes, changes: 0, reach: Reach::Internet }, windows: true, ..Board::default() };
        let internet = who(Reach::Internet);
        assert_eq!(honest(b.all(), None), [COPIED, PRESS, internet, WINDOWS]);
        for a in [Answer::Asks, Answer::Refused] { assert_eq!(honest(b.all(), Some(a)), [COPIED, PRESS, BLOCKED[0], BLOCKED[1]]); }
        assert_eq!(honest(b.all(), Some(Answer::Open)), [COPIED, PRESS, internet]);
        assert_eq!(honest(vec![PREPARING.into(), WINDOWS.into()], Some(Answer::Asks)), [PREPARING, WINDOWS]);
        assert_eq!(honest(vec![internet.into(), "Kim has left.".into(), internet.into()], Some(Answer::Asks)), [BLOCKED[0], BLOCKED[1], "Kim has left."]);
        let mut news = |old, new| { b.news.clear(); b.answered(old, new); honest(b.news.clone(), new) };
        let (asks, refused, open) = (Some(Answer::Asks), Some(Answer::Refused), Some(Answer::Open));
        assert_eq!(news(None, asks), BLOCKED);
        assert_eq!(news(asks, open), [LETS, internet]);
        assert_eq!(news(asks, None), [internet]);
        assert!(news(None, open).is_empty() && news(asks, refused).is_empty() && news(open, None).is_empty());
        assert_eq!(news(refused, refused), [SECURITY]);
        // The router answers late, or a friend is there: not the same again. Then Windows lets them in, and stops.
        let mut said = false;
        for (new, windows, shows) in [(vec![PREPARING], None, vec![PREPARING]), (vec![COPIED, internet], Some(Answer::Asks), vec![COPIED, BLOCKED[0], BLOCKED[1]]), (vec![AFRESH, internet], Some(Answer::Asks), vec![AFRESH]),
            (vec![LETS, internet], Some(Answer::Open), vec![LETS, internet]), (vec![internet], Some(Answer::Refused), BLOCKED.to_vec()),
            (vec![internet], None, vec![internet]), (vec![internet], Some(Answer::Asks), BLOCKED.to_vec())] {
            assert_eq!(super::honest(new.into_iter().map(String::from).collect(), windows, &mut said), shows);
        }
        // Nobody comes in for other reasons: they are told instead.
        b.state = State::Ready { copied: Copied::Yes, changes: 0, reach: Reach::Vpn };
        b.news.clear();
        b.answered(None, Some(Answer::Asks));
        assert!(b.news.is_empty() && honest(b.all(), Some(Answer::Asks)).contains(&who(Reach::Vpn).to_string()));
        for r in [Reach::Proven, Reach::Internet, Reach::Part, Reach::ByHand, Reach::HomeOnly, Reach::Shared] { assert!(promises(who(r))); }
        for l in [COPIED, PRESS, AGAIN, NOT_COPIED, AFRESH, CHANGED, LATER, WINDOWS, LETS, SECURITY, PREPARING] { assert!(!promises(l)); }
        assert!(!promises("4 friends are here and wait for you to start."));
    }
    /// The box in the lobby takes about 55 letters in a line, and only plain ones.
    #[test]
    fn what_the_lobby_says() {
        let mut b = Board { state: State::Preparing, windows: true, ..Board::default() };
        assert_eq!(b.all(), [PREPARING, WINDOWS]);
        let ready = |copied, reach, changes| State::Ready { copied, reach, changes };
        b.state = ready(Copied::Yes, Reach::Internet, 0);
        assert_eq!(b.all(), [COPIED, PRESS, "Friends on the internet should be able to join.", WINDOWS]);
        b.home = true;
        assert_eq!(b.lines()[3], HOME);
        b.told();
        b.windows = false;
        assert_eq!(b.all(), [LATER, "Friends on the internet should be able to join."]);
        b.friends = vec!["Anna".into()];
        assert_eq!(b.all()[2], "Anna is here and waits for you to start.");
        b.friends = ["Anna", "Ben", "Cleo", "Kim"].map(String::from).into();
        assert_eq!(wait(&b.friends[..3]), "Anna, Ben and Cleo are here and wait for you to start.");
        assert_eq!(b.all()[2], "4 friends are here and wait for you to start.");
        // The campaign is opened again: once with both lines, then as every other lobby.
        let mut again = Board { state: State::Ready { copied: Copied::Yes, reach: Reach::Proven, changes: 0 }, works: true, ..Board::default() };
        assert_eq!(again.all(), [WORKS, PRESS, "Friends on the internet can join."]);
        again.told();
        assert_eq!(again.all()[0], LATER);
        assert_eq!((plain("<b>Zo\u{eb}"), plain("\u{44f}")), ("bZo".into(), "A friend".into()));
        b.state = ready(Copied::Failed, Reach::HomeOnly, 0);
        assert_eq!(b.all()[0], NOT_COPIED);
        b.friends.clear();
        b.news = (0..1000).map(|n| n.to_string()).collect();
        b.shorten();
        assert_eq!((b.news.len(), b.news[7].as_str()), (8, "999"));
        b.state = ready(Copied::Yes, Reach::Offline, 0);
        assert_eq!(b.all(), ["This PC is not connected to a network."]);
        assert_eq!(why(&Problem::Other("Zugriff verweigert".into())), "Nobody can join from another PC. Start the game again, then host again.");
        for line in [COPIED, PRESS, AGAIN, NOT_COPIED, AFRESH, CHANGED, LATER, WORKS, HOME, WINDOWS, LISTED, UNLISTED, OTHER_SERVER, BLOCKED[0], BLOCKED[1], SECURITY, LETS] { assert!(line.is_ascii() && line.len() <= 55, "{line}"); }
        assert!(yes("show_home = On", "show_home", false) && !yes("show_all=", "show_all", false) && yes("", "show_home", true) && !yes("show_home = no", "show_home", true));
        for r in [Reach::Vpn, Reach::Proven, Reach::Internet, Reach::Part, Reach::ByHand, Reach::HomeOnly, Reach::Shared, Reach::Offline, Reach::Server, Reach::Hidden, Reach::ServerSilent, Reach::ServerVersion, Reach::Second] { assert!(who(r).is_ascii() && who(r).len() <= 55); }
    }
    /// Only what is new, while the lobby is open.
    #[test]
    fn what_changes_in_the_lobby() {
        const HOME_ONLY: &str = "Only friends in your home network can join.";
        const INTERNET: &str = "Friends on the internet should be able to join.";
        const OFFLINE: &str = "This PC is not connected to a network.";
        let mut b = Board { state: State::Preparing, home: true, ..Board::default() };
        let set = |b: &mut Board, copied, reach, changes| { b.set(State::Ready { copied, reach, changes }); if !b.news.is_empty() { b.told(); } std::mem::take(&mut b.news) };
        // A router that answers late.
        assert_eq!(set(&mut b, Copied::Yes, Reach::HomeOnly, 0), [COPIED, PRESS, HOME_ONLY, HOME]);
        assert!(set(&mut b, Copied::Yes, Reach::HomeOnly, 0).is_empty());
        assert_eq!(set(&mut b, Copied::Yes, Reach::Internet, 1), [AFRESH, INTERNET]);
        // Another address much later, and again while the lobby is still open.
        for n in 2..4 { assert_eq!(set(&mut b, Copied::Old, Reach::Internet, n), [CHANGED]); }
        assert_eq!(b.all(), [CHANGED, INTERNET]);
        assert_eq!(set(&mut b, Copied::Old, Reach::Offline, 3), [OFFLINE]);
        assert_eq!(set(&mut b, Copied::Old, Reach::Internet, 3), [INTERNET]);
        // No network at first: no word about an invite before there is one.
        let mut b = Board { state: State::Preparing, home: true, ..Board::default() };
        assert_eq!(set(&mut b, Copied::NotYet, Reach::Offline, 0), [OFFLINE]);
        assert_eq!(set(&mut b, Copied::Yes, Reach::Internet, 0), [COPIED, PRESS, INTERNET, HOME]);
    }
    /// The words about the server come only if there is one: `Host` says the four below only then.
    #[test]
    fn with_a_meeting_server() {
        const FRIENDS: &str = "Friends on the internet can join.";
        const ONLY: &str = "Only friends in your home network can join now.";
        let mut b = Board { state: State::Preparing, ..Board::default() };
        let set = |b: &mut Board, reach| { b.set(State::Ready { copied: Copied::Yes, reach, changes: 0 }); if !b.news.is_empty() { b.told(); } std::mem::take(&mut b.news) };
        assert_eq!(set(&mut b, Reach::Server), [COPIED, PRESS, FRIENDS]);
        assert!(set(&mut b, Reach::Hidden).is_empty() && set(&mut b, Reach::Proven).is_empty(), "the same words");
        assert_eq!(set(&mut b, Reach::ServerSilent), [ONLY]);
        // It comes back, but as another version.
        assert_eq!(set(&mut b, Reach::ServerVersion), [ONLY, OTHER_SERVER]);
        assert_eq!(b.all(), [LATER, ONLY, OTHER_SERVER]);
        assert_eq!(set(&mut b, Reach::Server), [FRIENDS]);
        // In the list of games, or not, or not known.
        assert_eq!(b.all(), [LATER, FRIENDS]);
        for (is, line) in [(true, LISTED), (false, UNLISTED)] { b.listed = Some(is); assert_eq!(b.all(), [LATER, FRIENDS, line]); }
        b.state = State::Preparing;
        assert_eq!(b.all(), [PREPARING]);
        // As long as Windows keeps everybody out, no promise.
        b.state = State::Ready { copied: Copied::Yes, reach: Reach::ServerVersion, changes: 0 };
        b.listed = None;
        assert_eq!(super::honest(b.all(), Some(Answer::Asks), &mut false), [LATER, BLOCKED[0], BLOCKED[1], OTHER_SERVER]);
        // Without a server nothing of all this is ever said.
        for r in [Reach::Checking, Reach::Proven, Reach::Internet, Reach::Part, Reach::ByHand, Reach::HomeOnly, Reach::Shared, Reach::Second, Reach::Offline, Reach::Vpn] { assert!(joins(r).all(|l| !l.contains("server") && !l.contains("list"))); }
    }
}
