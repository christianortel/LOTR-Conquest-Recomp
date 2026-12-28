//! Keys and buttons the original's own menu cannot change.

use crate::{PROFILES, Saved, entries, play::hash, push};
use conquest_cpu::*;
use conquest_runtime::settings::settings;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::OnceLock;

unsafe extern "Rust" {
    fn o_00725534(c: &mut Cpu);
    fn o_00731216(c: &mut Cpu);
    fn f_00414d8a(c: &mut Cpu);
}

/// Reads the keys for one part of the interface (ecx) into its bytes +0x2f to
/// +0x48. "Play as hero?" looks at only two of them, the arrow keys. Here A and D
/// answer too while the player is dead (alive they walk), and at any time the
/// key of the class and map screen says yes: the game ignores it while a
/// message is up, and Esc on the class page takes the answer back.
#[unsafe(no_mangle)]
unsafe fn f_00725534(c: &mut Cpu) {
    let part = c.ecx;
    o_00725534(c);
    // Only the HUD's messages, and only this one.
    if r32(part) != 0x9e_c210 || r32(part + 0x144) != PLAY_AS_HERO { return; }
    let (hud, manager, dialogs) = (r32(part + 0x14), r32(0xcd_7fa8), r32(0xcd_8030));
    let (player, input) = of_part(part);
    // Bytes of an earlier frame, or keys meant for a dialog, chat or the pause menu.
    if input == 0 || manager == 0 || dialogs == 0 || r32(dialogs + 0x98c) != !0 || r8(hud + 0x3e) != 0 || r8(0xcd_8900) != 0 { return; }
    // A controller has buttons of its own for it, and in the first of the 20
    // seconds nobody has read the question yet.
    if on_controller(manager, input) || rf32(part + 0x118) > 19.0 { return; }
    let dead = !lives(c, player);
    let back = r32(0xcf_9a24); // KeyBack
    let class_key = [0x38, 0x60].into_iter().any(|map| entries(input + map).any(|e| r8(e + 4) != 0 && r32(e) == back && r8(e + 0xc) == 2));
    if class_key || dead && r8(part + 0x47) != 0 { w8(part + 0x43, 1); }
    if dead && r8(part + 0x48) != 0 { w8(part + 0x44, 1); }
}

const PLAY_AS_HERO: u32 = 0xb7bb_2561;

/// The player a part of the HUD belongs to, and its input object; 0 if there is none.
unsafe fn of_part(part: u32) -> (u32, u32) {
    let hud = r32(part + 0x14);
    let player = if hud == 0 { 0 } else { r32(hud + 0x28) };
    let profile = if player == 0 { 0 } else { r32(player + 0x1c88) };
    (player, if profile == 0 { 0 } else { r32(profile + 4) })
}
/// Whether the player used a controller in the last ten seconds.
unsafe fn on_controller(manager: u32, input: u32) -> bool {
    rf32(manager + 0x5570 + r32(input + 0x88) * 4) < 10.0
}
/// Whether the player has a living character.
unsafe fn lives(c: &mut Cpu, player: u32) -> bool {
    let saved = Saved::of(c);
    c.eax = player + 0x1c94;
    push(c, 0x72_5534);
    f_00414d8a(c);
    let found = c.eax != 0;
    saved.restore(c);
    found
}

/// Shows or hides a question of the HUD (edi): stack show, left answer, right
/// answer; eax: where its name is. "Play as hero?" does not tell its keys.
#[unsafe(no_mangle)]
unsafe fn f_00731216(c: &mut Cpu) {
    let part = c.edi;
    let (manager, input) = (r32(0xcd_7fa8), of_part(part).1);
    let mut texts = Vec::new();
    if r8(c.esp + 4) != 0 && r32(c.eax) == PLAY_AS_HERO && manager != 0 && input != 0 && !on_controller(manager, input) {
        let places = [c.esp + 8, c.esp + 12];
        let answers = places.map(|at| (0..).map(|i| unsafe { r16(r32(at) + i * 2) }).take_while(|&v| v != 0).take(100).collect::<Vec<u16>>());
        // "Yes" and "No"; longer words would not leave enough room.
        if answers.iter().all(|a| a.len() <= 4) {
            for (n, key) in ["left", "right"].into_iter().enumerate() {
                texts.push(answers[n].iter().copied().chain(format!(" ({key} arrow)\0").encode_utf16()).collect::<Vec<u16>>());
                w32(places[n], texts[n].as_ptr() as u32);
            }
        }
    }
    o_00731216(c); // copies them
    if texts.is_empty() { return; }
    let movie = r32(r32(0xcd_7fd8) + r32(r32(r32(part + 0x14) + 0x24) + 100) * 0xc + 0x6e8);
    if movie == 0 { return; }
    // The boxes of the answers are 231 wide, which cuts the last letter off.
    for (path, to) in [(c"_root.m_dialogbox.m_dialog.t_option_left._x", -297.0), (c"_root.m_dialogbox.m_dialog.t_option_left._width", 266.0), (c"_root.m_dialogbox.m_dialog.t_option_right._x", 39.0), (c"_root.m_dialogbox.m_dialog.t_option_right._width", 266.0)] {
        super::screen::set_number(c, movie, path, to);
    }
}

/// Esc leaves the class page at a control point and the map page, but it is also
/// the key of the pause menu, which opened at once. While such a page is open the
/// menu now finds the key held, not newly pressed. `input`: the player's.
pub unsafe fn esc_goes_back(c: &mut Cpu, input: u32) {
    let players = r32(0xcd_7f20);
    let player = if players == 0 { 0 } else { r32(players + 0x64) }; // the first one of this PC
    let hud = if player == 0 { 0 } else { r32(player + 0x84) };
    // +2c: 2 the classes, 4 the map; +3d: the pause menu is open.
    if hud == 0 || !matches!(r32(hud + 0x2c), 2 | 4) || r8(hud + 0x3d) != 0 { return; }
    let pause = r32(0xcf_9a70); // UIPause
    for e in entries(input + 0x60) {
        // Before the first life Esc on the class page is the way to the menu.
        if r8(e + 4) != 0 && r32(e) == pause && r8(e + 0xc) == 2 && lives(c, player) { w8(e + 0xc, 3); }
    }
}

/// Actions that share a button with another on the controller (input.xml).
const FOLLOW: [(&str, &str); 14] = [
    ("Jump", "MountSpur"), ("Jump", "SiegeFire1"), ("Interact", "Dismount"), ("MeleeModifier", "RangedModifier"),
    ("MeleeAttack1", "RangedAttack1"), ("MeleeAttack1", "MountAttackLeft"), ("MeleeAttack2", "RangedAttack2"),
    ("MeleeAttack2", "MountAttackFront"), ("MeleeAttack3", "RangedAttack3"), ("MeleeAttack3", "MountAttackRight"),
    ("Block", "Snipe"), ("Block", "SiegeZoom"), ("Throw", "Shoot"), ("Throw", "SiegeFire2"),
];

/// Gives a player (input object) the controller buttons of conquest.ini. The
/// game fills these tables anew with every profile.
pub unsafe fn own_buttons(player: u32) {
    static OWN: OnceLock<Vec<(u32, u32)>> = OnceLock::new();
    static CHANGED: AtomicU32 = AtomicU32::new(0);
    let own = OWN.get_or_init(|| {
        let named = &settings().controller;
        for (name, _) in named.iter().filter(|x| x.1 == 0) { conquest_runtime::log(format!("conquest.ini: \"{name}\" is to get a controller button that does not exist")); }
        let named = named.iter().filter(|x| x.1 != 0);
        let follow = named.clone().flat_map(|(a, b)| FOLLOW.iter().filter(move |f| f.0.eq_ignore_ascii_case(a)).map(move |f| (hash(f.1), *b)));
        // Those the player names come last and win.
        follow.chain(named.map(|(a, b)| (hash(a), *b))).collect()
    });
    if own.is_empty() || r32(PROFILES) == 0 { return; }
    static UNKNOWN: AtomicU32 = AtomicU32::new(1);
    // The table is empty until the game has read its file.
    if entries(player + 0x10).any(|e| r8(e + 4) == 3) && UNKNOWN.swap(0, Relaxed) != 0 {
        for (name, _) in &settings().controller {
            if !entries(player + 0x10).any(|e| r8(e + 4) == 3 && r32(e) == hash(name)) { conquest_runtime::log(format!("conquest.ini: the controller has no button for \"{name}\"")); }
        }
    }
    let mut changed = 0;
    for e in entries(player + 0x10) {
        if r8(e + 4) != 3 { continue; }
        let Some(&(_, button)) = own.iter().rev().find(|o| o.0 == r32(e)) else { continue };
        if r32(e + 8) != button { w32(e + 8, button); changed += 1; }
    }
    if changed != 0 && CHANGED.swap(changed, Relaxed) != changed { conquest_runtime::log(format!("controller: {changed} actions got the buttons of conquest.ini")); }
}
