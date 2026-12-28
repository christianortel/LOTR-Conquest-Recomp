//! Battlefields and kinds of battle, read from the game's own list of levels
//! (bits 1, 2, 0x20 and 0x40 of each level in `level_info.dat`).

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode { Conquest, Ring, Team, Hero }

impl Mode {
    pub const ALL: [Mode; 4] = [Mode::Conquest, Mode::Ring, Mode::Team, Mode::Hero];
    /// The names the game itself has for them; it is told these, see `game.rs`.
    pub fn id(self) -> &'static str {
        ["conquest", "ctr", "teamdm", "hero_teamdm"][self as usize]
    }
    pub fn from_id(id: &str) -> Option<Mode> {
        Self::ALL.into_iter().find(|m| m.id() == id)
    }
    pub fn name(self) -> &'static str {
        ["Conquest", "Capture the Ring", "Team Deathmatch", "Hero Team Deathmatch"][self as usize]
    }
    pub fn say(self) -> &'static str {
        [
            "Hold the control points. The more you hold, the faster your army earns points.",
            "Find the Ring and carry it into the other army\u{2019}s camp.",
            "Two armies, no control points. Every fallen enemy is a point.",
            "Like Team Deathmatch, but everybody plays a hero.",
        ][self as usize]
    }
}

#[derive(Debug, PartialEq)]
pub struct Map {
    /// Name of its files in `Levels`, which is also what the game is told.
    pub id: &'static str,
    pub name: &'static str,
    modes: &'static [Mode],
}
impl Map {
    pub fn has(&self, mode: Mode) -> bool {
        self.modes.contains(&mode)
    }
}

use Mode::*;
pub const MAPS: [Map; 13] = [
    Map { id: "BlackGates", name: "The Black Gate", modes: &[Conquest, Hero] },
    Map { id: "Helm'sDeep", name: "Helm\u{2019}s Deep", modes: &[Conquest, Team] },
    Map { id: "Isengard", name: "Isengard", modes: &[Conquest, Team] },
    Map { id: "Minas_Morgul", name: "Minas Morgul", modes: &[Conquest, Ring, Hero] },
    Map { id: "MinasTirith", name: "Minas Tirith", modes: &[Conquest, Team] },
    Map { id: "MinasTirith_Top", name: "Minas Tirith Top", modes: &[Ring, Team] },
    Map { id: "Moria", name: "Mines of Moria", modes: &[Conquest, Ring, Team] },
    Map { id: "Mount_Doom", name: "Mount Doom", modes: &[Conquest, Ring, Hero] },
    Map { id: "Osgiliath", name: "Osgiliath", modes: &[Conquest, Team] },
    Map { id: "PelennorFields", name: "Pelennor Fields", modes: &[Conquest, Ring, Team] },
    Map { id: "Rivendell", name: "Rivendell", modes: &[Conquest, Ring, Team] },
    Map { id: "Shire", name: "The Shire", modes: &[Conquest, Ring, Hero] },
    Map { id: "Weathertop", name: "Weathertop", modes: &[Conquest, Team] },
];

pub fn map(id: &str) -> Option<&'static Map> {
    MAPS.iter().find(|m| m.id.eq_ignore_ascii_case(id))
}
/// For a level's name as the game writes it; unknown ones stay as they are.
pub fn name_of(id: &str) -> String {
    map(id).map_or(id, |m| m.name).to_string()
}
