//! The invite of a campaign for two works on for some hours. Such an evening has many
//! games: the host quits to choose another mission, or a program ends by itself, and
//! the friend has the invite already. It lies in a file of its own, with the time when it
//! was last of use, because `launcher.ini` goes into the launcher's error reports. A file
//! that is broken, old or not there means a new invite, as for every other game.

use crate::hosting::{get, read, save};
use crate::{game, log};
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use tunnel::Invite;

/// So long after the last campaign, in seconds.
const WORKS: u64 = 3 * 3600;

/// The invite as it was copied last; its secret, and the port of this PC that it needs.
pub struct Kept { pub invite: String, pub secret: [u8; 16], pub port: u16 }

fn file() -> PathBuf { game().user.join("campaign.ini") }
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

/// What the next campaign can go on with.
pub fn kept() -> Option<Kept> { look(&read(&file()), now()) }
fn look(text: &str, now: u64) -> Option<Kept> {
    let used: u64 = get(text, "used")?.parse().ok()?;
    let port = get(text, "port")?.parse().ok().filter(|&p| p != 0)?;
    let invite = get(text, "invite")?;
    // Somebody may have put the clock back since.
    if now.abs_diff(used) >= WORKS { return None; }
    Some(Kept { secret: Invite::read(invite).ok()?.secret, invite: invite.into(), port })
}

/// It is of use now.
pub fn keep(invite: &str, port: u16) {
    // The text holds the invite, the error does not.
    if let Err(e) = save(&file(), &with(invite, port, now())) { log(format!("cannot write campaign.ini: {e}")); }
}
fn with(invite: &str, port: u16, now: u64) -> String {
    format!("; The invite of your campaign for two: it keeps working for three hours.\r\n; Give it to nobody but your friend. This file can be deleted.\r\ninvite = {invite}\r\nport = {port}\r\nused = {now}\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    const NOW: u64 = 1_800_000_000;
    /// Made up: nobody is there.
    const MADE_UP: &str = "CONQUEST243GE1R70W3GE1R70W3GE1R70W3GE1R70W3GE1R70W3GE1R70W3GE1850M2GA1850M2GA1850M2GA1895R27Y00014RET";
    fn code(secret: u8) -> String { let mut i = Invite::read(MADE_UP).unwrap(); i.secret = [secret; 16]; i.code() }

    #[test]
    fn three_hours() {
        let text = with(&code(5), 2351, NOW);
        for (later, works) in [(0, true), (60, true), (WORKS - 1, true), (WORKS, false), (24 * 3600, false)] {
            let k = look(&text, NOW + later);
            assert!(k.is_some() == works, "{later}");
            if let Some(k) = k { assert!(k.invite == code(5) && k.secret == [5; 16] && k.port == 2351); }
        }
        // The clock was put back a little, or it is wrong altogether.
        assert!(look(&text, NOW - 3000).is_some() && look(&text, NOW - WORKS).is_none() && look(&text, 0).is_none());
    }
    #[test]
    fn broken_files() {
        let good = with(&code(5), 2350, NOW);
        // Cut off anywhere: a time that lacks a figure is long past.
        for at in 0..good.trim_end().len() { assert!(look(&good[..at], NOW).is_none(), "cut at {at}"); }
        // One wrong letter in the invite.
        let at = good.find("CONQUEST").unwrap() + 20;
        let wrong = if &good[at..at + 1] == "7" { "8" } else { "7" };
        assert!(look(&format!("{}{wrong}{}", &good[..at], &good[at + 1..]), NOW).is_none());
        for bad in ["", "\0\0\0", "invite = \r\nport = 2350\r\nused = 1800000000", "used = 1800000000", "[invite]\r\nused = yesterday"] { assert!(look(bad, NOW).is_none(), "{bad}"); }
        for (key, value) in [("port", "0"), ("port", "70000"), ("port", ""), ("used", "-1"), ("used", "99999999999999999999999"), ("invite", "hello")] {
            let text: String = good.lines().map(|l| if l.starts_with(key) { format!("{key} = {value}\r\n") } else { format!("{l}\r\n") }).collect();
            assert!(look(&text, NOW).is_none(), "{key} = {value}");
        }
        // Whoever opens it with an editor may add lines and spaces.
        assert!(look(&good.replace("used = ", "\r\n USED=  "), NOW).is_some());
    }
    /// Written whole or not at all, over an older one as well.
    #[test]
    fn on_the_disc() {
        let folder = std::env::temp_dir().join(format!("conquest-campaign-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let f = folder.join("campaign.ini");
        assert!(look(&read(&f), NOW).is_none());
        for n in [1, 2] {
            save(&f, &with(&code(n), 2350, NOW)).unwrap();
            assert!(look(&read(&f), NOW).is_some_and(|k| k.secret == [n; 16]));
            assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 1, "nothing else stays behind");
        }
        std::fs::remove_dir_all(&folder).unwrap();
    }
}
