//! What a host can choose about a battle besides place and kind. The words are the
//! ones the game understands in CONQUEST_START; the first choice of the player is
//! what the game itself starts with.
//!
//! Every rule is always named: one that is left out would stay as the player set it
//! last in the game's own menu, and nobody would know why.

use crate::maps::Mode::{self, *};

pub struct Rule {
    /// The game's word for it.
    pub key: &'static str,
    /// Under which it is remembered in `launcher.ini`.
    pub own: &'static str,
    modes: &'static [Mode],
    pub title: &'static str,
    /// The word for the game, and what the player reads.
    pub values: &'static [(&'static str, &'static str)],
    pub usual: usize,
}
const ALL: &[Mode] = &Mode::ALL;
pub const RULES: [Rule; 8] = [
    Rule { key: "win", own: "win_points", modes: &[Conquest], title: "Points to win", usual: 2,
        values: &[("100", "100"), ("200", "200"), ("300", "300"), ("400", "400"), ("500", "500"), ("750", "750"), ("1000", "1000")] },
    Rule { key: "win", own: "win_rings", modes: &[Ring], title: "Rings to win", usual: 2,
        values: &[("1", "1"), ("2", "2"), ("3", "3"), ("5", "5"), ("10", "10"), ("15", "15")] },
    Rule { key: "win", own: "win_kills", modes: &[Team, Hero], title: "Fallen enemies to win", usual: 2,
        values: &[("10", "10"), ("25", "25"), ("50", "50"), ("75", "75"), ("100", "100")] },
    Rule { key: "time", own: "time", modes: ALL, title: "Time limit", usual: 0,
        values: &[("0", "No limit"), ("10", "10 minutes"), ("20", "20 minutes"), ("30", "30 minutes"), ("45", "45 minutes"), ("60", "60 minutes")] },
    Rule { key: "soldiers", own: "soldiers", modes: ALL, title: "Computer soldiers", usual: 0,
        values: &[("on", "As many as usual"), ("5", "5 on each side"), ("off", "None")] },
    Rule { key: "skill", own: "skill", modes: ALL, title: "Their skill", usual: 0,
        values: &[("easy", "Easy"), ("normal", "Normal"), ("difficult", "Difficult")] },
    Rule { key: "heroes", own: "heroes", modes: ALL, title: "Who becomes a hero", usual: 0,
        values: &[("best", "The best players"), ("random", "Anybody, by chance"), ("off", "Nobody")] },
    Rule { key: "balance", own: "balance", modes: ALL, title: "Choosing a side", usual: 0,
        values: &[("on", "Both sides stay equal"), ("off", "Everybody is free")] },
];
/// Which value of each rule is chosen.
pub type Chosen = [usize; RULES.len()];
pub const USUAL: Chosen = { let mut c = [0; RULES.len()]; let mut n = 0; while n < c.len() { c[n] = RULES[n].usual; n += 1; } c };

impl Rule {
    pub fn holds(&self, mode: Mode) -> bool { self.modes.contains(&mode) }
    /// Whether there is anything to choose now.
    pub fn open(&self, mode: Mode, chosen: &Chosen) -> bool {
        // In that mode everybody is a hero; nobody can have skill who is not there.
        self.holds(mode) && !(self.key == "heroes" && mode == Hero) && !(self.key == "skill" && word(chosen, "soldiers", mode) == Some("off"))
    }
    pub fn read(&self, word: &str) -> usize { self.values.iter().position(|v| v.0 == word).unwrap_or(self.usual) }
}
fn word(chosen: &Chosen, key: &str, mode: Mode) -> Option<&'static str> {
    RULES.iter().zip(chosen).find(|(r, _)| r.key == key && r.holds(mode)).map(|(r, c)| r.values[*c].0)
}
/// As the game is told.
pub fn words(mode: Mode, chosen: &Chosen) -> String {
    RULES.iter().zip(chosen).filter(|(r, _)| r.holds(mode)).map(|(r, c)| format!("{}={}", r.key, r.values[*c].0)).collect::<Vec<_>>().join(" ")
}

#[test]
fn the_games_own_rules() {
    // As a new profile of the game has them.
    assert_eq!(words(Conquest, &USUAL), "win=300 time=0 soldiers=on skill=easy heroes=best balance=on");
    assert_eq!(words(Ring, &USUAL), "win=3 time=0 soldiers=on skill=easy heroes=best balance=on");
    assert_eq!(words(Hero, &USUAL), "win=50 time=0 soldiers=on skill=easy heroes=best balance=on");
}
/// The game refuses a number outside the ranges of its own menu, and the whole start with it.
#[test]
fn nothing_the_game_refuses() {
    for r in &RULES {
        assert!(r.usual < r.values.len());
        for (w, _) in r.values {
            let within = |range: std::ops::RangeInclusive<u32>| w.parse().is_ok_and(|n| range.contains(&n));
            assert!(match r.own {
                "win_points" => within(100..=1000), "win_rings" => within(1..=15), "win_kills" => within(10..=100), "time" => within(0..=60),
                "soldiers" => ["on", "off"].contains(w) || within(0..=64), "skill" => ["easy", "normal", "difficult"].contains(w),
                "heroes" => ["best", "random", "off"].contains(w), "balance" => ["on", "off"].contains(w), _ => false,
            }, "{} {w}", r.own);
            assert_eq!(r.values[r.read(w)].0, *w);
        }
        assert_eq!(r.read("nonsense"), r.usual);
    }
    for m in Mode::ALL { assert_eq!(RULES.iter().filter(|r| r.key == "win" && r.holds(m)).count(), 1); }
    let mut c = USUAL;
    c[4] = 2;
    assert!(RULES[5].open(Conquest, &USUAL) && !RULES[5].open(Conquest, &c) && !RULES[6].open(Hero, &USUAL));
}
