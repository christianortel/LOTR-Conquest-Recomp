//! What the launcher needs from the connection between the PCs. The real one is
//! the crate `tunnel` (see `tunnel.rs`); tests and pictures use a pretended one.

use crate::game::Battle;
use crate::parts::Kind;
use std::net::IpAddr;

/// What a player's launcher says its player does.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub enum Doing {
    /// In the launcher; the game is not running.
    #[default]
    Waiting,
    /// The game starts or loads a battlefield.
    Loading,
    /// The host's game takes players from now on.
    Open,
    Playing,
    /// This copy of the game has no files for the battlefield.
    NoFiles,
    /// Its files for the battlefield are not the host's.
    OtherFiles,
    /// Only from the host: like `Waiting`, but the game ended without a goodbye to the
    /// others' games. Launchers that do not know the word read `Waiting`.
    Stopped,
}
impl Doing {
    const ALL: [(Doing, &str); 7] = [(Doing::Waiting, "waiting"), (Doing::Loading, "loading"), (Doing::Open, "open"), (Doing::Playing, "playing"), (Doing::NoFiles, "no files"), (Doing::OtherFiles, "other files"), (Doing::Stopped, "stopped")];
    pub fn text(self) -> &'static str { Self::ALL[self as usize].1 }
    /// Another version may say something unknown.
    pub fn read(s: &str) -> Doing { Self::ALL.iter().find(|d| d.1 == s).map_or(Doing::Waiting, |d| d.0) }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Person {
    pub id: u32,
    /// The player at this PC.
    pub you: bool,
    pub name: String,
    pub doing: Doing,
    /// There and back to the host, in thousandths of a second.
    pub delay: Option<u32>,
    /// Lost on the way, in percent.
    pub loss: f32,
    /// Seconds without a sign of life.
    pub silent: u32,
    /// Everything between this player and the host goes through the meeting server.
    pub by_server: bool,
}

/// Whether friends can use this address from outside the home. Those of Hamachi and
/// Radmin VPN (25 and 26) are fine for friends who have it as well.
pub fn from_outside(a: IpAddr) -> bool {
    match a {
        IpAddr::V4(a) => { let [x, y, ..] = a.octets(); !(a.is_private() || a.is_link_local() || x == 0 || x == 127 || x == 100 && y & 0xc0 == 64 || x >= 224) }
        IpAddr::V6(a) => a.segments()[0] & 0xe000 == 0x2000,
    }
}

/// Which page of the help belongs to a problem.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Topic { Together, InGame, Router, Joining, Firewall, Start, Lag }

/// How friends can get to this PC, as far as it is known.
#[derive(Clone, Debug, PartialEq)]
pub struct Reach {
    pub kind: Kind,
    pub title: String,
    pub text: String,
    pub help: Option<Topic>,
    /// Friends in other homes cannot come, and waiting does not change it.
    pub home_only: bool,
}

/// Something that went wrong, in words for the player.
#[derive(Clone, Debug, PartialEq)]
pub struct Trouble {
    pub title: String,
    pub text: String,
    /// Whether the same may work a moment later.
    pub again: bool,
    /// Whether it often works if the two swap: the guest hosts.
    pub swap: bool,
}
impl Trouble {
    pub fn new(title: &str, text: &str, again: bool) -> Self { Self { title: title.into(), text: text.into(), again, swap: false } }
}

/// Whether this PC has the same files for the host's battlefield.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Files {
    /// Not known yet; it takes a moment.
    Checking,
    Same,
    Other,
}

/// A game of one's own, open for others.
pub trait Hosting {
    /// `None` while it finds out how friends can reach this PC.
    fn invite(&self) -> Option<String>;
    fn reach(&self) -> Reach;
    fn guests(&self) -> Vec<Person>;
    /// People from the home network who want to join without the invite: number and
    /// name. They wait until the host says yes or no.
    fn asking(&self) -> Vec<(u32, String)>;
    fn let_in(&mut self, id: u32);
    fn decline(&mut self, id: u32);
    /// Sends somebody away. The invite is another one then: else he would come back with it.
    fn remove(&mut self, id: u32);
    /// The old invite stops working; who is in the game stays.
    fn new_invite(&mut self);
    fn tell(&mut self, doing: Doing);
    /// Checks again how friends can reach this PC.
    fn check_again(&mut self);
    /// What is played next; the guests stay.
    fn change(&mut self, battle: &Battle);
    /// Address for the game to listen on.
    fn address(&self) -> String;
    /// Whether everybody can see the game in the public list. False: the server does not show it.
    fn listed(&self) -> Option<bool>;
    /// `Some` if the connection cannot go on.
    fn failed(&self) -> Option<Trouble>;
    /// Who had the invite and could not join, in words; the newest last.
    fn refused(&self) -> Vec<Trouble> { Vec::new() }
    /// The player has read it.
    fn forget_refused(&mut self) {}
}

#[derive(Clone, Debug, PartialEq)]
pub enum Visiting {
    Looking,
    /// The host answered; nothing is decided yet.
    Found,
    Entering,
    In,
    /// The host's PC is silent for so many seconds, but it may come back.
    Silent(u32),
    /// The host ended it.
    Closed,
    Removed,
    Failed(Trouble),
}
/// What is known of the host's game.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub host: String,
    pub battle: Battle,
    pub players: u32,
    pub delay: Option<u32>,
    /// In words: "Directly", for example. Empty: not known.
    pub way: String,
}
/// Somebody else's game.
pub trait Visit {
    fn state(&self) -> Visiting;
    fn found(&self) -> Option<Found>;
    /// The host has been asked whether this player may come in.
    fn asked(&self) -> bool;
    /// Everybody in the game, the host (id 0) first.
    fn people(&self) -> Vec<Person>;
    fn files(&self) -> Files { Files::Same }
    fn enter(&mut self);
    fn tell(&mut self, doing: Doing);
    fn address(&self) -> String;
    /// Address under which the game reaches the host.
    fn host_address(&self) -> String;
}

/// A game somebody in the same home network has open, or one of the public list.
/// There the host's name is not told before one has joined.
#[derive(Clone, Debug, PartialEq)]
pub struct Near {
    pub found: Found,
    pub invite: String,
    /// The host has another version of the game.
    pub other_version: bool,
}
/// The public list.
#[derive(Clone, Debug, PartialEq)]
pub enum List {
    /// No meeting server is set, so there is none.
    None,
    Looking,
    /// The meeting server does not answer.
    Silent,
    /// It is newer or older than this launcher.
    OtherVersion,
    Games(Vec<Near>),
}
/// Who finds the own game without an invite.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown { pub at_home: bool, pub everybody: bool }

pub trait Net {
    /// `show`: who finds the game without an invite. People at home can then ask to join.
    fn host(&mut self, name: &str, battle: &Battle, show: Shown) -> Result<Box<dyn Hosting>, Trouble>;
    fn visit(&mut self, invite: &str, name: &str) -> Result<Box<dyn Visit>, Trouble>;
    fn visit_near(&mut self, near: &Near, name: &str) -> Result<Box<dyn Visit>, Trouble> { self.visit(&near.invite, name) }
    /// Looks for games in the home network and in the public list, or stops it.
    fn listen(&mut self, on: bool);
    fn near(&self) -> Vec<Near>;
    fn public(&self) -> List;
    /// Whether there is a meeting server. Without one nothing is said about it.
    fn has_server(&self) -> bool;
    /// Nothing can be hosted, joined or found: this run may not use the network (`lock.rs`).
    fn offline(&self) -> bool { false }
    /// Where the game's files are, as soon as it is known.
    fn folder(&mut self, _: &std::path::Path) {}
    /// The mods that are on.
    fn mods(&mut self, _: conquest_overlay::Active) {}
    /// What a report should say about the game's program.
    fn about(&self) -> String { String::new() }
    /// Finds an invite in what somebody pasted; an error says what is wrong with it.
    fn read(&self, pasted: &str) -> Result<String, Trouble>;
}

#[test]
fn addresses_for_friends() {
    for (a, good) in [("203.0.113.7", true), ("26.1.2.3", true), ("100.63.0.1", true), ("100.64.0.1", false), ("192.168.1.20", false), ("10.0.0.7", false), ("172.31.0.1", false), ("169.254.1.1", false),
        ("127.0.0.1", false), ("0.0.0.0", false), ("255.255.255.255", false), ("2a02:8108::1", true), ("fd00::1", false), ("fe80::1", false), ("::1", false)] {
        assert_eq!(from_outside(a.parse().unwrap()), good, "{a}");
    }
}
