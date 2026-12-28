//! Why a player's copy of a file cannot be used, in words for the player. The
//! game and the launcher say the same.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    Missing,
    /// Windows does not let this user read it.
    Locked,
    /// The virus protection does not let anybody read it.
    Blocked,
    /// The drive does not give it.
    Unreadable,
    Empty,
    /// It ends before the last part it should have. The length it should have is 0 if that part is not known.
    CutOff { is: u64, should: u64 },
    /// It is not a program of this kind at all.
    NoProgram,
    /// The right version, but some of what the port needs is different.
    Changed,
    /// Packed or encrypted, as far as one can tell from outside.
    Protected,
    OtherBuild { time: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Misfit {
    pub file: String,
    pub why: Why,
    /// For the log and for reports.
    pub facts: String,
}

impl Misfit {
    /// Whether this copy can never be used as it is, though the player's game may well be fine.
    pub fn is_other(&self) -> bool { matches!(self.why, Why::Changed | Why::Protected | Why::OtherBuild { .. }) }

    /// A heading, or the short form for a list.
    pub fn title(&self) -> &'static str {
        match self.why {
            Why::Missing => "is missing",
            Why::Locked => "may not be opened",
            Why::Blocked => "is blocked",
            Why::Unreadable => "cannot be read",
            Why::Empty => "is empty",
            Why::CutOff { .. } => "is not complete",
            Why::NoProgram => "is damaged",
            Why::Changed => "is changed or damaged",
            Why::Protected => "seems to be protected",
            Why::OtherBuild { .. } => "is a different version",
        }
    }

    /// What was found. `place` is the folder.
    pub fn found(&self, place: &str, known: u32) -> String {
        let f = &self.file;
        match self.why {
            Why::Missing => format!("There is no {f} in {place}."),
            Why::Locked => format!("The {f} in {place} may not be opened from your Windows account."),
            Why::Blocked => format!("Your virus protection has blocked the {f} in {place}, so Conquest Rust cannot read it."),
            Why::Unreadable => format!("Windows could not read the {f} in {place}."),
            Why::Empty => format!("The {f} in {place} is empty."),
            Why::CutOff { is, should: 0 } => format!("The {f} in {place} is not complete: only {} are there.", length(is)),
            Why::CutOff { is, should } if should - is < 10_000 => format!("The {f} in {place} is not complete: its last part is missing."),
            Why::CutOff { is, should } => format!("The {f} in {place} is not complete: {} of {} are missing at its end.", length(should - is), length(should)),
            Why::NoProgram => format!("The {f} in {place} is damaged: it does not hold a program for Windows."),
            Why::Changed => format!("The {f} in {place} is the right version, but some of its data is not as it should be. A mod can cause this, or a damaged file."),
            Why::Protected => format!("The {f} in {place} seems to be protected against copying. Conquest Rust cannot read what it needs from such a file."),
            Why::OtherBuild { time } if YEARS.contains(&time) && day(time) != day(known) => format!("The {f} in {place} is a different version: it was made on {}, and Conquest Rust only knows the one made on {}.", day(time), day(known)),
            Why::OtherBuild { .. } => format!("The {f} in {place} is a different version than the one that Conquest Rust knows."),
        }
    }

    /// What that means for the player.
    pub fn meaning(&self) -> &'static str {
        match self.why {
            Why::Missing => "It belongs to the game. Usually the installation was interrupted, or another program removed the file. Install the game again.",
            Why::Locked => "Copy the whole folder of the game to one of your own folders, for example your documents, and use that one.",
            Why::Blocked => "Your virus protection says why. In Windows Security, look under \"Protection history\".",
            Why::Unreadable => "Another program may be blocking it, or the drive may be damaged. Try again, or install the game again.",
            Why::Empty | Why::CutOff { .. } | Why::NoProgram => "Usually the installation was interrupted or the drive was full. Install the game again.",
            Why::Changed => "Conquest Rust cannot use this copy. If you added a mod that changes this file, take it out again. Otherwise install the game again.",
            Why::Protected | Why::OtherBuild { .. } => "Conquest Rust cannot use this copy yet. Your game itself is fine.",
        }
    }

    /// Both, for the game's own message.
    pub fn text(&self, place: &str, known: u32) -> String { format!("{}\n\n{}", self.found(place, known), self.meaning()) }
}

impl fmt::Display for Misfit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}{}{}", self.file, self.title(), if self.facts.is_empty() { "" } else { ": " }, self.facts)
    }
}

/// A length as people say it.
fn length(n: u64) -> String {
    match n { 0..10_000 => format!("{n} bytes"), 10_000..1_000_000 => format!("{} KB", n / 1000), _ => format!("{}.{} MB", n / 1_000_000, n / 100_000 % 10) }
}

/// 2000 to 2019. Some programs have a number there that is no time.
const YEARS: std::ops::Range<u32> = 0x386d_4380..0x5e0b_e100;

/// Day of a build time in a program's header.
pub fn day(time: u32) -> String {
    // Days since 1970 to a date (Howard Hinnant's method).
    let z = time as i64 / 86400 + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let m = (5 * doy + 2) / 153;
    let (d, month) = (doy - (153 * m + 2) / 5 + 1, if m < 10 { m + 2 } else { m - 10 });
    let year = yoe + era * 400 + (month < 2) as i64;
    let names = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
    format!("{d} {} {year}", names[month as usize])
}
