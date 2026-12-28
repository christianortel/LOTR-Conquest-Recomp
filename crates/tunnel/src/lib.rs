//! The connection between the players' PCs.
//!
//! The game itself speaks only to this PC (127.x.x.x). The launcher carries its
//! packets to the other PCs through one UDP port, encrypted. On the host's PC
//! every guest appears to the game under an address of its own (127.0.1.1,
//! 127.0.1.2, ...); on a guest's PC the host appears as 127.0.1.1. The game's
//! ports, 2350 and for its server list 2360, stay the same everywhere.
//!
//! Host:
//! ```no_run
//! # use tunnel::*;
//! let settings = Settings { name: "Ben".into(), version: "1.0".into(), ..Settings::default() };
//! let game = Game { name: "Ben's game".into(), map: "Moria".into(), mode: "Conquest".into(), ..Game::default() };
//! let host = Host::start(settings, HostSettings { game, players: 8, ..HostSettings::default() })?;
//! host.invite();      // None while it finds out how friends can reach this PC (a few seconds)
//! host.reach();       // what to tell the host about that: title(), text()
//! host.game_net();    // CONQUEST_NET for the game
//! host.peers();       // who is here, with delay and loss
//! host.asking();      // people from the home network without the invite: let_in, decline
//! host.stop();        // says goodbye and closes the router again
//! # Ok::<(), Problem>(())
//! ```
//! Guest:
//! ```no_run
//! # use tunnel::*;
//! # let settings = Settings::default();
//! let guest = Guest::look("CONQUEST...", settings)?;   // a wrong invite is an error at once
//! guest.state();      // Looking, Found, Entering, In, Silent, Ended(problem)
//! guest.found();      // what game it is, how many players, how fast
//! guest.enter();      // the player pressed "Join"; packets flow from State::In on
//! guest.game_net();   // CONQUEST_NET for the game
//! guest.host_address();   // CONQUEST_START=join <this>
//! # Ok::<(), Problem>(())
//! ```
//! Nothing here blocks for longer than a moment except `stop` (at most about two
//! seconds, for the router). The connection lives as long as `Host` or `Guest`:
//! **the launcher must keep running while the game does**, if only without a window.

mod addresses;
mod frames;
mod games;
mod guest;
mod home;
mod host;
mod inside;
mod invite;
mod link;
mod meeting;
mod problem;
mod public;
mod router;
mod seal;
mod shown;
mod wire;
#[cfg(test)]
mod rubbish;

pub use guest::{Found, Guest, State};
pub use games::{Describe, Entry, Games, NOT_OPEN, Source};
pub use home::{Home, HomeGame};
pub use host::{Host, HostSettings, Meet};
pub use inside::GamePort;
pub use meeting::{SERVER, server_name};
pub use problem::{Refused, Why};
pub use invite::{Invite, Wrong};
pub use problem::{Problem, Reach};
pub use public::{Public, PublicGame};
pub use router::{Closed, Opened, RouterPlace, Way};
pub use seal::Key;
pub use wire::Wire;

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;

/// The port towards the other PCs, as long as nobody chooses another.
pub const PORT: u16 = 2350;
/// The largest packet of the game: all its buffers have 0x44C bytes (0067e7c3,
/// 0067fa70, 00680343, 00905e0b). With what this library adds, a packet has at
/// most 1130 bytes and fits undivided through every usual line, IPv6 included.
pub const LARGEST: usize = 1100;
/// How many can be in one game, the host included (0071c6bb).
pub const MOST_PLAYERS: usize = 16;

/// What host and guest have in common.
#[derive(Clone)]
pub struct Settings {
    /// The player's name as the others see it. 32 bytes at most are used.
    pub name: String,
    /// To be read by people. Host and guests need the same one only if `build` is not known.
    pub version: String,
    /// The game program, if its build is known: then only the same one fits. None: only
    /// `version` is compared, as by launchers from before there were builds.
    pub build: Option<Build>,
    /// Port towards the other PCs. Host: 2350, or the next free one of the three
    /// after it. Guest: 0 is best, any free one; so two guests in one home, or
    /// host and guest on one PC, do not get in each other's way.
    pub port: u16,
    pub local: Local,
    /// The game, if it is in the same program. Else it is reached by sockets at `local`.
    pub inside: Option<Arc<GamePort>>,
    pub outside: Outside,
    /// Tells guests apart. A launcher that keeps it (`Key::to_text`) stays
    /// removed after it was removed, and gets its old place after a break. Keep it for
    /// this PC only: friends who pass the program on would pass on the key too. It
    /// works all the same, but who removes one of them removes all with this key.
    pub key: Key,
    /// Called from another thread whenever there is something new to show.
    pub notify: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Lines for a report. They contain no addresses, names or invites. Must not ask
    /// the `Host` or `Guest` anything: these are in the middle of something.
    pub log: Option<Arc<dyn Fn(&str) + Send + Sync>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { name: "Player".into(), version: String::new(), build: None, port: 0, local: Local::default(), inside: None, outside: Outside::Everywhere, key: Key::new(), notify: None, log: None }
    }
}

impl Settings {
    /// For tests with several launchers on one PC: everything on loopback
    /// addresses from `first` on, nothing leaves the PC and no router is asked.
    /// `first` is the outer address, the next one the game's (its CONQUEST_NET),
    /// and the 17 after it are the other players and everybody together.
    pub fn on_this_pc(first: Ipv4Addr) -> Self {
        let n = u32::from(first);
        assert!(first.is_loopback());
        Self {
            outside: Outside::Only(first.into()),
            local: Local { game: (n + 1).into(), others: (n + 2).into(), places: 16, ..Local::default() },
            ..Self::default()
        }
    }
    pub(crate) fn say(&self, text: impl AsRef<str>) { if let Some(log) = &self.log { log(text.as_ref()); } }
    pub(crate) fn changed(&self) { if let Some(notify) = &self.notify { notify(); } }
}

/// A build of the game program. Two builds may pack the same number into different
/// bits or count differently: together in one match they spoil it for both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Build {
    /// Equal only in builds that can play together. All 0: there is no game program.
    pub id: [u8; 8],
    /// When it was made, in seconds since 1970: tells who needs the other's version.
    pub made: u32,
}
impl Build {
    /// What stands before the fingerprint in the file of a game program.
    pub const MARK: &str = "CONQUEST-BUILD 1 ";
    /// From that line: the mark, the fingerprint and the time, both in hex, and `;`.
    /// A host or guest inside the game says with it which build it is.
    pub fn from_line(line: &str) -> Option<Self> {
        let (id, made) = line.strip_prefix(Self::MARK)?.split_once(';')?.0.split_once(' ')?;
        if (id.len(), made.len()) != (16, 8) { return None; }
        let build = Self { id: u64::from_str_radix(id, 16).ok()?.to_be_bytes(), made: u32::from_str_radix(made, 16).ok()? };
        Some(build).filter(|b| b.id != [0; 8])
    }
}

/// Where this PC's own game is, and from which address on the others appear to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Local {
    pub game: Ipv4Addr,
    pub others: Ipv4Addr,
    /// How many addresses from `others` on may be used, and one more on the host. More than there are
    /// players: a new guest gets one that the game has not seen for long, else it
    /// could take him for the one who has just left.
    pub places: u8,
    pub game_port: u16,
    pub search_port: u16,
}
impl Local {
    /// The address behind the last place. What the host's game sends there goes to
    /// all guests: it calls its answers to a search out to the whole network.
    pub fn everybody(&self) -> Ipv4Addr { (u32::from(self.others) + u32::from(self.places)).into() }
}
impl Default for Local {
    fn default() -> Self { Self { game: Ipv4Addr::LOCALHOST, others: Ipv4Addr::new(127, 0, 1, 1), places: 250, game_port: 2350, search_port: 2360 } }
}

/// Where the port towards the other PCs is opened.
#[derive(Clone)]
pub enum Outside {
    /// On every network of this PC, IPv4 and IPv6. The normal way.
    Everywhere,
    /// Only on this address. With 127.x.x.x nothing leaves the PC.
    Only(IpAddr),
    /// Something else that carries packets: a pretended network in tests.
    Through(Vec<Arc<dyn Wire>>),
}

/// What is being played. The launcher chooses the words; 32 bytes each are used.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Game {
    pub name: String,
    pub map: String,
    pub mode: String,
    /// Fingerprint of the host's files for this map; what it means is the launcher's
    /// business. All 0: not told, also in `HomeGame`.
    pub files: [u8; 8],
}

/// Somebody in the game.
#[derive(Debug, Clone, PartialEq)]
pub struct Peer {
    /// For `Host::remove`. 0 is the host.
    pub id: u32,
    /// The player at this PC.
    pub you: bool,
    pub name: String,
    /// What the player's launcher says it does (`set_status`), at most 24 bytes.
    pub status: String,
    /// The address under which this PC's own game sees the player.
    pub address: Option<Ipv4Addr>,
    /// There and back between this player and the host, in milliseconds.
    pub delay: Option<u32>,
    /// Lost on the way in the last ten seconds, in percent: the worse direction.
    pub loss: f32,
    /// Seconds without a sign of life, from the third on; 0 = all is well.
    pub silent: u32,
    /// How the player and this PC reach each other. None for oneself, and on a
    /// guest's PC for the other guests.
    pub road: Option<Road>,
}

/// The way between two PCs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Road {
    /// In the same home network.
    Home,
    /// Straight to a port that is open.
    Direct,
    /// Straight, after the meeting server has told both sides where the other one is.
    Punched,
    /// The meeting server passes the packets along.
    Relayed,
}
impl Road {
    pub fn text(self) -> &'static str {
        match self { Self::Home => "In your home network", Self::Direct | Self::Punched => "Directly", Self::Relayed => "Through the meeting server" }
    }
    /// `punched`: addresses that only the server has told.
    pub(crate) fn of(to: std::net::SocketAddr, punched: bool) -> Self {
        let home = match to.ip() { IpAddr::V4(ip) => ip.is_private() || ip.is_link_local(), IpAddr::V6(ip) => ip.segments()[0] & 0xFE00 == 0xFC00 || ip.segments()[0] & 0xFFC0 == 0xFE80 };
        if meeting::channel(to).is_some() { Self::Relayed } else if home { Self::Home } else if punched { Self::Punched } else { Self::Direct }
    }
}

/// Milliseconds since the first call.
pub(crate) fn now() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64 + 1_000_000
}

/// Lets threads wait and be woken for the end.
#[derive(Default)]
pub(crate) struct Stop { state: std::sync::Mutex<(bool, u32)>, bell: std::sync::Condvar }
impl Stop {
    pub fn now(&self) { self.state.lock().unwrap().0 = true; self.bell.notify_all(); }
    pub fn is(&self) -> bool { self.state.lock().unwrap().0 }
    /// Ends `wait` early in every thread that waits.
    pub fn poke(&self) { self.state.lock().unwrap().1 += 1; self.bell.notify_all(); }
    /// True: it is over.
    pub fn wait(&self, ms: u64) -> bool {
        let s = self.state.lock().unwrap();
        let before = s.1;
        self.bell.wait_timeout_while(s, std::time::Duration::from_millis(ms), |s| !s.0 && s.1 == before).unwrap().0.0
    }
}

/// Most need not be waited for: each ends when what it listens to is closed. A game that
/// has filled its memory may get no more threads; that must not end the match, so
/// it is an error like any other. `work` is dropped then.
pub(crate) fn thread(name: &str, work: impl FnOnce() + Send + 'static) -> Result<std::thread::JoinHandle<()>, Problem> {
    std::thread::Builder::new().name(name.into()).stack_size(STACK).spawn(work).map_err(|_| Problem::Other("This PC has no memory left for the connection. Close other programs and try again.".into()))
}
/// Enough for all threads here. The usual 2 MB each would be missed by a 32-bit game.
pub(crate) const STACK: usize = 256 << 10;
/// This thread carries the game's packets. It has little to do, but at once: without
/// this it would stand behind the game, which takes all the processor it gets, and
/// Windows would slow it down as part of a program whose window nobody sees.
#[cfg(windows)]
pub(crate) fn hurry() {
    use windows_sys::Win32::System::Threading::*;
    let state = THREAD_POWER_THROTTLING_STATE { Version: THREAD_POWER_THROTTLING_CURRENT_VERSION, ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED, StateMask: 0 };
    // If Windows does not want it, it goes on as usual.
    unsafe {
        SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        SetThreadInformation(GetCurrentThread(), ThreadPowerThrottling, (&raw const state).cast(), size_of_val(&state) as u32);
    }
}
#[cfg(not(windows))]
pub(crate) fn hurry() {}
/// Seconds of silence from which on a player counts as silent.
pub(crate) const SILENT: u64 = 3000;
/// After this silence the connection is given up. The game itself gives up a
/// little earlier, after 15.5 seconds (five repetitions, each after twice the
/// time: 0067f781).
pub(crate) const LOST: u64 = 20_000;
