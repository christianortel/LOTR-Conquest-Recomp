//! What two players of a campaign are told on the screen about each other. The original
//! says nothing: the battle just goes on when one of them is gone.

use super::online::{call, string};
use conquest_cpu::*;
use std::sync::Mutex;

unsafe extern "Rust" {
    fn f_0073176c(c: &mut Cpu);
}

struct Friend { name: String, number: u32, here: bool }

/// Runs once per step of the game.
pub unsafe fn step(c: &mut Cpu) {
    static FRIENDS: Mutex<Vec<Friend>> = Mutex::new(Vec::new());
    let mut friends = FRIENDS.lock().unwrap();
    let (network, game, players) = (r32(0xcd_8038), r32(0xcd_7fdc), r32(0xcd_7f20));
    let server = if network == 0 || r32(network + 0xc) == 0 { 0 } else { r32(r32(network + 0xc)) };
    if server == 0 || game == 0 || players == 0 || r32(game + 0x3f0) != 0 { friends.clear(); return; }
    // Only while the mission runs (7): before and after it a player has no picture for this.
    if r32(server + 0xc) != 7 || picture() == 0 { return; }
    let mut now = Vec::new();
    for player in (0..16).map(|n| r32(players + 0x24 + 4 * n)).filter(|&p| p != 0 && r32(p + 0x1c88) == 0 && r8(p + 0x1ca4) != 0) {
        now.push((string(player + 0x1ca4, 24), r32(player + 0x1c40), r32(player + 0x1c94) != r32(0xcd_82f8)));
    }
    for line in changes(&mut friends, &now) { say(c, &line); }
}

/// What is new about the players from other PCs: name, number in this game, whether he has a body.
fn changes(friends: &mut Vec<Friend>, now: &[(String, u32, bool)]) -> Vec<String> {
    let mut lines = Vec::new();
    for f in friends.iter_mut() {
        // Somebody who comes back has another number, and at first no body.
        if f.here && !now.iter().any(|n| n.0 == f.name && n.1 == f.number) {
            f.here = false;
            lines.push(format!("{} is gone.", f.name));
        }
    }
    for (name, number, body) in now {
        match friends.iter_mut().find(|f| f.name == *name) {
            Some(f) if !f.here && *body => { (f.here, f.number) = (true, *number); lines.push(format!("{name} is back.")); }
            Some(_) => {}
            None => friends.push(Friend { name: name.clone(), number: *number, here: true }),
        }
    }
    lines
}

/// The picture over the level of the player here, or 0.
unsafe fn picture() -> u32 {
    let players = r32(0xcd_7f20);
    if players == 0 { return 0; }
    (0..16).map(|n| r32(players + 0x24 + 4 * n)).find(|&p| p != 0 && r32(p + 0x1c88) != 0 && r32(p + 0x84) != 0).map_or(0, |p| r32(r32(p + 0x84) + 0x10))
}
/// A line in the middle of it, as when a place is captured: at most 63 letters, white.
unsafe fn say(c: &mut Cpu, line: &str) {
    let picture = picture();
    if picture == 0 { return; }
    conquest_runtime::log(format!("on the screen: {line}"));
    let text: Vec<u16> = line.encode_utf16().take(63).chain([0]).collect();
    call(c, f_0073176c, |_| {}, &[picture, text.as_ptr() as u32, 0, 0, !0, 0]);
}

/// Who goes and comes back is told once each.
#[test]
fn gone_and_back() {
    let mut friends = Vec::new();
    let mut step = |now: &[(&str, u32, bool)]| changes(&mut friends, &now.iter().map(|n| (n.0.to_string(), n.1, n.2)).collect::<Vec<_>>());
    assert!(step(&[("Kim", 1, false)]).is_empty());
    assert!(step(&[("Kim", 1, true)]).is_empty());
    assert!(step(&[("Kim", 1, false)]).is_empty(), "a death is nothing");
    assert_eq!(step(&[]), ["Kim is gone."]);
    assert!(step(&[]).is_empty());
    assert!(step(&[("Kim", 2, false)]).is_empty());
    assert_eq!(step(&[("Kim", 2, true)]), ["Kim is back."]);
    assert_eq!(step(&[("Kim", 3, false)]), ["Kim is gone."], "he was quicker than the host noticed");
    assert_eq!(step(&[("Kim", 3, true)]), ["Kim is back."]);
}
