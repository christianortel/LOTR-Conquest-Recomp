//! What can go wrong, and what to tell the player about it.
use crate::Build;
use std::cmp::Ordering::{Equal, Greater, Less};

/// Why there is no connection. `title` and `text` are what the player reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The text is not an invite at all.
    NotAnInvite,
    /// Letters are missing at the end, or one is wrong.
    Incomplete,
    /// Made by a newer launcher.
    NewerInvite,
    /// Nobody answered at any of the invite's addresses.
    NoAnswer,
    /// The host is there but has made a new invite.
    OldInvite,
    /// All places are taken.
    Full,
    Removed { host: String },
    /// From the public list, and enough others from the same home are in the game.
    Crowd,
    /// Asked to join over the home network, and the host said no.
    Declined { host: String },
    /// The game programs differ. Everybody in a match needs the same one.
    OtherGame { host: String, theirs: Build, yours: Build },
    /// The two do not understand each other. `newer`: the host has the later version.
    OtherLauncher { host: String, newer: bool },
    HostClosed { host: String },
    /// The host was there and has not answered for twenty seconds.
    Lost { host: String },
    /// This launcher's port towards the others is taken.
    PortInUse(u16),
    /// The addresses for the game on this PC are taken: a second launcher or game.
    SecondCopy,
    /// This PC is in no network.
    NoNetwork,
    /// The meeting server does not answer, and there is no other way to the host.
    NoServer,
    /// It is newer or older than this launcher.
    ServerVersion,
    Other(String),
}

impl Problem {
    /// One word for a log: without the host's name.
    pub fn kind(&self) -> String { format!("{self:?}").split(|c: char| !c.is_alphanumeric()).next().unwrap_or_default().into() }
    pub fn title(&self) -> String {
        match self {
            Self::NotAnInvite => "This is not an invite".into(),
            Self::Incomplete => "This invite is not complete".into(),
            Self::NewerInvite => "This invite is from a newer version".into(),
            Self::NoAnswer => "The game does not answer".into(),
            Self::OldInvite => "This invite is no longer valid".into(),
            Self::Full => "All places are taken".into(),
            Self::Removed { .. } => "The host removed you from the game".into(),
            Self::Crowd => "Too many players from your home".into(),
            Self::Declined { host } => format!("{} did not let you in", who(host)),
            Self::OtherGame { yours, .. } if yours.id == NONE => "The game program is missing".into(),
            Self::OtherGame { theirs, .. } if theirs.id == NONE => "The host\u{2019}s game program is missing".into(),
            Self::OtherGame { .. } | Self::OtherLauncher { .. } => "You and the host have different versions".into(),
            Self::HostClosed { host } => format!("{} has closed the game", who(host)),
            Self::Lost { host } => format!("The connection to {} is lost", if host.is_empty() { "the host" } else { host }),
            Self::PortInUse(_) | Self::SecondCopy => "Conquest Rust is already open".into(),
            Self::NoNetwork => "This PC is not connected to a network".into(),
            Self::NoServer => "The meeting server does not answer".into(),
            Self::ServerVersion => "The meeting server needs another version".into(),
            Self::Other(_) => "This did not work".into(),
        }
    }
    pub fn text(&self) -> String {
        match self {
            Self::NotAnInvite => "Copy your friend's whole message, then press \u{201c}Paste\u{201d}. The invite in it starts with CONQUEST.".into(),
            Self::Incomplete => "Copy the whole message again. The invite in it goes from CONQUEST to its last letter.".into(),
            Self::NewerInvite => "Get the newest version of Conquest Rust, then try again.".into(),
            Self::NoAnswer => "Ask your friend whether the game is still open. If it is, swap: you host, and your friend joins you. That often works.".into(),
            Self::OldInvite => "The host has opened the game again or changed the invite. Ask for the new one.".into(),
            Self::Full => "Wait until somebody leaves. The host can also open a new game with more players.".into(),
            Self::Removed { .. } => "You can join other games, or open your own.".into(),
            Self::Crowd => "Only a few players from one internet connection can join a public game. Choose another game, or ask the host for an invite.".into(),
            Self::Declined { .. } => "With an invite from the host you can still join.".into(),
            Self::OtherGame { yours, .. } if yours.id == NONE => "\u{201c}Conquest Rust.exe\u{201d} is not in the launcher\u{2019}s folder. Copy it there again, then try again.".into(),
            Self::OtherGame { host, theirs, .. } if theirs.id == NONE => format!("{} has to copy \u{201c}Conquest Rust.exe\u{201d} into the folder of the launcher again. Then try again.", who(host)),
            Self::OtherGame { host, theirs, yours } => match theirs.made.cmp(&yours.made) {
                Greater => format!("{} has a newer version of the game program. Get the same version and try again.", who(host)),
                Less => format!("{} has an older version of the game program. Ask {} to get the same version as you, then try again.", who(host), host_name(host)),
                Equal => format!("Your game program is not the same as the one {} has. Both of you should get the newest version, then try again.", host_name(host)),
            },
            Self::OtherLauncher { host, newer: true } => format!("{} has a newer version of Conquest Rust. Get the same version and try again.", who(host)),
            Self::OtherLauncher { host, newer: false } => format!("{} has an older version of Conquest Rust. Ask {} to get the same version as you, then try again.", who(host), host_name(host)),
            Self::HostClosed { .. } => "Thanks for playing. When there is a new game, you need a new invite. A campaign invite keeps working for three hours.".into(),
            Self::Lost { .. } => "Maybe the game was closed there, or one of you lost the internet connection.".into(),
            Self::PortInUse(_) | Self::SecondCopy => "Close the other copy of the launcher and of the game, then try again.".into(),
            Self::NoNetwork => "Check the cable or the Wi-Fi, then try again.".into(),
            Self::NoServer => "It helps players find each other. Check your internet connection, or try again in a few minutes.".into(),
            Self::ServerVersion => "Get the newest version of Conquest Rust, then try again.".into(),
            Self::Other(text) => text.clone(),
        }
    }
}
/// Whether version `a` is the later one, as far as numbers tell.
pub fn later(a: &str, b: &str) -> bool {
    let n = |v: &str| v.split('.').map(|p| p.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    n(a) > n(b)
}
fn who(host: &str) -> &str { if host.is_empty() { "The host" } else { host } }
fn host_name(host: &str) -> &str { if host.is_empty() { "the host" } else { host } }
/// The build of a launcher that has no game program.
const NONE: [u8; 8] = [0; 8];

/// Somebody who had the invite but could not join. The words are for the host.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refused {
    /// Empty if the other launcher could not say it.
    pub name: String,
    pub why: Why,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    OtherGame { theirs: Build, yours: Build },
    /// `newer`: the guest has the later version.
    OtherLauncher { newer: bool },
}
impl Refused {
    pub fn title(&self) -> String { format!("{} could not join", self.who()) }
    pub fn text(&self) -> String {
        let (who, them) = (self.who(), if self.name.is_empty() { "them" } else { &self.name });
        match self.why {
            Why::OtherGame { yours, .. } if yours.id == NONE => "\u{201c}Conquest Rust.exe\u{201d} is not in your launcher\u{2019}s folder. Copy it there again, then open your game again.".into(),
            Why::OtherGame { theirs, .. } if theirs.id == NONE => format!("{who} has no \u{201c}Conquest Rust.exe\u{201d} in the folder of the launcher. It has to be copied there again."),
            Why::OtherGame { theirs, yours } => match theirs.made.cmp(&yours.made) {
                Greater => format!("{who} has a newer version of the game program. Get the same version, then open your game again."),
                Less => format!("{who} has an older version of the game program. Tell {them} to get the same version as you."),
                Equal => format!("{who} has a different game program. Everybody should get the newest version."),
            },
            Why::OtherLauncher { newer: true } => format!("{who} has a newer version of Conquest Rust. Get the same version, then open your game again."),
            Why::OtherLauncher { newer: false } => format!("{who} has an older version of Conquest Rust. Tell {them} to get the same version as you."),
        }
    }
    fn who(&self) -> &str { if self.name.is_empty() { "Somebody" } else { &self.name } }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "{}. {}", self.title(), self.text()) }
}
impl std::error::Error for Problem {}

/// Who can reach the host. Nobody can test this from the inside, so the words
/// promise only what is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reach {
    /// Still asking the router. There is no invite yet.
    Checking,
    /// A friend from outside the home has come in: it works.
    Proven,
    /// The router has opened the port, or this PC is directly on the internet.
    Internet,
    /// Only by the newer kind of address (IPv6), which not everybody has.
    Part,
    /// The meeting server leads everybody here who has the invite.
    Server,
    /// The same, and nobody but the server learns this PC's address.
    Hidden,
    /// There should be a meeting server, but it does not answer, and there is no other way.
    ServerSilent,
    /// It answers, but it is newer or older than this launcher.
    ServerVersion,
    /// The player has typed the address: works if the port is open by hand.
    ByHand,
    /// The router does not open the port, or does not answer such questions.
    HomeOnly,
    /// The provider shares one address among many customers: no router setting helps.
    Shared,
    /// The router is itself behind another one, which does not know of the open port.
    Second,
    /// This PC is in no network.
    Offline,
    /// A VPN carries everything past the router at home.
    Vpn,
}

impl Reach {
    /// Whether friends outside the home have a chance.
    pub fn good(self) -> bool { matches!(self, Self::Proven | Self::Internet | Self::Part | Self::ByHand | Self::Server | Self::Hidden) }
    pub fn title(self) -> &'static str {
        match self {
            Self::Checking => "Checking whether friends can reach you",
            Self::Proven | Self::Server | Self::Hidden => "Friends on the internet can join",
            Self::Internet => "Friends on the internet should be able to join",
            Self::Part => "Some friends on the internet can join",
            Self::ByHand => "Friends can join if your router is set up",
            Self::HomeOnly | Self::Shared | Self::Second => "Friends in other homes cannot join you",
            Self::ServerSilent | Self::ServerVersion => "Friends in other homes cannot join at the moment",
            Self::Offline => "This PC is not connected to a network",
            Self::Vpn => "A VPN is on at this PC",
        }
    }
    pub fn text(self) -> &'static str {
        match self {
            Self::Checking => "This takes a few seconds.",
            Self::Proven => "Somebody from outside your home is already here.",
            Self::Internet => "Your router says that it lets them through. If someone still cannot join, look in Help.",
            Self::Server => "The meeting server leads them to you. You do not have to set up anything.",
            Self::Hidden => "Everything goes through the meeting server. Your guests do not see your internet address.",
            Self::ServerSilent => "The meeting server does not answer at the moment. This changes by itself as soon as it is back.",
            Self::ServerVersion => "The meeting server needs another version of this launcher. Get the newest version of Conquest Rust.",
            Self::Part => "Your connection reaches only friends with a newer kind of internet connection. If somebody cannot join, let that friend host.",
            Self::ByHand => "The invite contains the address you typed.",
            Self::HomeOnly => "Your router does not let them in. The quickest way: let a friend host, and join there.",
            Self::Shared => "Your internet provider shares one connection among many customers, and you cannot change that. Let a friend host, and join there.",
            Self::Second => "There is a second router between you and the internet, often the box from your internet provider. It keeps friends out. Connect this PC directly to that box, or let a friend host.",
            Self::Offline => "Check the cable or the Wi-Fi.",
            Self::Vpn => "Friends on the internet will not reach you through it. Switch it off; then the invite is made anew.",
        }
    }
    /// What the host can do so that friends get in: steps for a help page.
    /// `inside` is `Host::by_hand`: this PC's address at home and the port.
    pub fn steps(self, inside: Option<std::net::SocketAddr>) -> Vec<String> {
        let mut steps = vec!["Let someone else host: one of your friends may have a connection that works without any change.".to_string()];
        if self == Self::Shared || self.good() { return steps; }
        if self == Self::Vpn { return vec!["Switch off the VPN on this PC. This page notices it within seconds.".into()]; }
        if self == Self::Second {
            steps.push("Or connect this PC directly to the box from your internet provider, by its cable or its own Wi-Fi. Then check again here.".into());
            return steps;
        }
        steps.push("If you know the settings page of your router, turn on UPnP there. Then check again here.".into());
        steps.push(match inside {
            Some(a) => format!("Or set up a port forwarding there: UDP, port {}, to this PC ({}). Then type your internet address here.", a.port(), a.ip()),
            None => "Or set up a port forwarding there: UDP 2350 to this PC. Then type your internet address here.".into(),
        });
        steps
    }
}

#[test]
fn kinds() {
    assert_eq!(Problem::Lost { host: "Ben".into() }.kind(), "Lost");
    assert_eq!(Problem::PortInUse(2350).kind(), "PortInUse");
}
