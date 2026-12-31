//! A lock for test runs: they must not reach other PCs, not even the router or the
//! home network, and must not make Windows ask its firewall question on the screen of
//! whoever uses the PC. The game has the same one with the same words and rules
//! (`decide` in `crates/runtime/src/online.rs`), and it inherits both variables.
//! Without them everything is as if this file did not exist.

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// The player's own launcher. The network is used as soon as somebody hosts, joins or searches.
    On,
    /// This program opens nothing.
    Off,
    /// Everything works, but nothing leaves this PC. The first of its 64 addresses.
    Test(Ipv4Addr),
}
/// The one place that decides about it: by `CONQUEST_ONLINE` (`off`, or an address
/// 127.x.x.x for a test) and `CONQUEST_QUIET` (a run that nobody sees: off, unless
/// the address is given).
pub fn mode() -> Mode {
    static MODE: OnceLock<Mode> = OnceLock::new();
    *MODE.get_or_init(|| {
        let given = |name| std::env::var_os(name).map(|v| v.to_string_lossy().into_owned());
        decide(given("CONQUEST_ONLINE").as_deref(), given("CONQUEST_QUIET").is_some())
    })
}
fn decide(wish: Option<&str>, quiet: bool) -> Mode {
    let Some(wish) = wish else { return if quiet { Mode::Off } else { Mode::On } };
    // The host uses this address and the 18 after it, the connection check up to 58.
    // What is not understood means off, never open.
    let all = |a: &Ipv4Addr| a.is_loopback() && Ipv4Addr::from(u32::from(*a).saturating_add(63)).is_loopback();
    wish.trim().parse().ok().filter(all).map_or(Mode::Off, Mode::Test)
}
impl Mode {
    /// How the connection is opened. Off: it never is (`RealNet`, `check::run`).
    pub fn settings(self) -> tunnel::Settings {
        match self { Self::Test(first) => tunnel::Settings::on_this_pc(first), Self::On | Self::Off => tunnel::Settings::default() }
    }
    /// Whether this meeting server may be asked. No name is looked up in a test.
    pub fn may_ask(self, server: &str) -> bool {
        match self {
            Self::On => true,
            Self::Off => false,
            Self::Test(_) => server.trim().split(':').next().and_then(|a| a.parse::<Ipv4Addr>().ok()).is_some_and(|a| a.is_loopback()),
        }
    }
    /// Whether a web page may be asked for a newer version (`newest.rs`). Not when another launcher
    /// (RecompLauncher sets this) keeps the program up to date.
    pub fn may_look(self) -> bool {
        // This build can only ask a server on this PC (`update.rs`).
        #[cfg(feature = "try-update")]
        if std::env::var_os("CONQUEST_TRY_UPDATE").is_some() { return matches!(self, Self::Test(_)); }
        self == Self::On && std::env::var_os("RECOMPLAUNCHER").is_none()
    }
    /// The text of the clipboard is this file in a test: that of the PC belongs to
    /// whoever uses it. None: the real clipboard. `user`: the launcher's folder for its files.
    pub fn clipboard(self, user: &Path) -> Option<PathBuf> { (self != Self::On).then(|| user.join("clipboard.txt")) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_may_use_the_network() {
        let test = Mode::Test(Ipv4Addr::new(127, 162, 1, 1));
        assert_eq!(decide(None, false), Mode::On);
        assert_eq!(decide(None, true), Mode::Off);
        assert_eq!((decide(Some("127.162.1.1"), false), decide(Some(" 127.162.1.1 "), true)), (test, test));
        assert_eq!(decide(Some("127.255.255.192"), false), Mode::Test(Ipv4Addr::new(127, 255, 255, 192)));
        for wish in ["off", "OFF", " off ", "", " ", "on", "yes", "1", "0", "192.168.1.2", "0.0.0.0", "255.255.255.255", "::1", "localhost", "127.162.1", "127.162.1.1:2350", "127.0.0.256", "127.255.255.193", "128.0.0.1", "\u{fffd}"] {
            assert_eq!((decide(Some(wish), false), decide(Some(wish), true)), (Mode::Off, Mode::Off), "{wish}");
        }
    }
    #[test]
    fn a_test_stays_on_this_pc() {
        let test = Mode::Test(Ipv4Addr::new(127, 162, 1, 1));
        let s = test.settings();
        assert!(matches!(s.outside, tunnel::Outside::Only(ip) if ip.is_loopback()));
        assert!(s.local.game.is_loopback() && s.local.everybody().is_loopback() && u32::from(s.local.everybody()) < u32::from(Ipv4Addr::new(127, 162, 1, 1)) + 64);
        assert!(matches!(Mode::On.settings().outside, tunnel::Outside::Everywhere));
        assert_eq!(Mode::On.settings().local.game, Ipv4Addr::LOCALHOST);
        for server in ["127.0.0.1", "127.162.1.9:2400"] { assert_eq!([Mode::On, test, Mode::Off].map(|m| m.may_ask(server)), [true, true, false], "{server}"); }
        for server in ["meet.example.org", "192.168.1.2", "127.0.0.1.example.org", "localhost", "[::1]", "203.0.113.5:80"] { assert_eq!([Mode::On, test, Mode::Off].map(|m| m.may_ask(server)), [true, false, false], "{server}"); }
        assert_eq!([Mode::On, test, Mode::Off].map(Mode::may_look), [true, false, false]);
        assert_eq!(Mode::On.clipboard(Path::new("user")), None);
        for m in [test, Mode::Off] { assert_eq!(m.clipboard(Path::new("user")), Some(Path::new("user").join("clipboard.txt"))); }
    }
}
