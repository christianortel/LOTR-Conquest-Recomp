//! Keys and buttons the original's own menu cannot change.

use crate::{PROFILES, Saved, entries, play::hash, push};
use conquest_cpu::*;
use conquest_runtime::{buttons, buttons::From, controller, settings::settings};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};

unsafe extern "Rust" {
    fn o_00725534(c: &mut Cpu);
    fn o_00731216(c: &mut Cpu);
    fn o_00730074(c: &mut Cpu);
    fn o_0072fe1a(c: &mut Cpu);
    fn o_0087603a(c: &mut Cpu);
    fn o_007309db(c: &mut Cpu);
    fn o_0093ab54(c: &mut Cpu);
    fn o_00732c37(c: &mut Cpu);
    fn o_007303c7(c: &mut Cpu);
    fn o_00700ca8(c: &mut Cpu);
    fn o_00748a8a(c: &mut Cpu);
    fn o_008b2635(c: &mut Cpu);
    fn f_00452db5(c: &mut Cpu);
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

// ---- pictures of the buttons ----

/// Whether the player's last press was on a controller. Before the first one the keyboard counts.
static ON_PAD: AtomicBool = AtomicBool::new(false);
/// A text is being made for the other of the two, see `f_007309db`.
static OTHER: AtomicBool = AtomicBool::new(false);
/// Whether texts are to name the controller's buttons.
fn for_pad() -> bool { ON_PAD.load(Relaxed) != OTHER.load(Relaxed) }
/// Looks which of his keys and buttons are down, once per sample. A mouse that is only moved
/// says nothing: it may have been bumped.
pub unsafe fn last_used(player: u32) {
    let down = |map: u32, kind: u8| entries(player + map).any(|e| r8(e + 4) == kind && matches!(r8(e + 0xc), 2 | 3) && !(kind == 2 && r32(e + 8) >= 8));
    if down(0x10, 3) { if !ON_PAD.swap(true, Relaxed) { controller::look(None); } } else if down(0x60, 1) || down(0x38, 2) { ON_PAD.store(false, Relaxed); }
}

/// For each place in the controller's table, from 1 on: the picture, and its name in letters.
/// The HUD has no pictures of some.
const BUTTONS: [(&str, &str); 24] = [
    ("", "D-pad up"), ("", "D-pad down"), ("", "D-pad left"), ("", "D-pad right"), ("Y", "Y"), ("A", "A"), ("X", "X"), ("B", "B"),
    ("LS", "LS"), ("LS", "LS"), ("LS", "LS"), ("LS", "LS"), ("RS", "RS"), ("RS", "RS"), ("RS", "RS"), ("RS", "RS"),
    ("LT", "LT"), ("LB", "LB"), ("LSD", "LS"), ("RT", "RT"), ("RB", "RB"), ("RSD", "RS"), ("Start", "Start"), ("", "Back"),
];
/// The names of some on a PlayStation controller, by the picture or the name above.
const SONY: [(&str, &str); 14] = [
    ("Y", "Triangle"), ("A", "Cross"), ("X", "Square"), ("B", "Circle"), ("LS", "L"), ("RS", "R"), ("LT", "L2"), ("LB", "L1"),
    ("LSD", "L3"), ("RT", "R2"), ("RB", "R1"), ("RSD", "R3"), ("Start", "Options"), ("Back", "Share"),
];
/// The list of moves is being filled. Its lines are too low for pictures.
static IN_LETTERS: AtomicBool = AtomicBool::new(false);

/// What the game's texts call an action ([esp + 4]: its name's hash): the key's name, or the
/// picture of a mouse button. For the controller the PC version has nothing, though its texts are
/// shown to those who play with one as well. They get the button's picture, in the same way as the
/// mouse's.
#[unsafe(no_mangle)]
unsafe fn f_00730074(c: &mut Cpu) {
    if let Some(text) = name_of(r32(c.esp + 4)) {
        c.eax = text;
        c.esp += 4;
        return;
    }
    o_00730074(c)
}
unsafe fn name_of(action: u32) -> Option<u32> {
    static TEXTS: OnceLock<[[Vec<u16>; 4]; 24]> = OnceLock::new();
    if !for_pad() { return None; }
    let manager = r32(0xcd_7fa8);
    let players = if manager == 0 { 0 } else { r32(manager + 0x5554) };
    let player = if players == 0 { 0 } else { r32(players) };
    if player == 0 { return None; }
    let button = entries(player + 0x10).find(|&e| r8(e + 4) == 3 && r32(e) == action).map(|e| r32(e + 8) as usize)?;
    if !(1..=24).contains(&button) { return None; }
    let texts = TEXTS.get_or_init(|| BUTTONS.map(|(picture, letters)| {
        let sony = SONY.iter().find(|s| s.0 == if picture.is_empty() { letters } else { picture }).map_or(letters, |s| s.1);
        let shown = if picture.is_empty() { letters.into() } else {
            // These are twice as high.
            let down = if ["LSD", "RSD", "Start"].contains(&picture) { 22 } else { 6 };
            format!("<img src='{}.tga' vspace='-{down}'>", buttons::name(picture))
        };
        let other = if picture.is_empty() { sony.to_string() } else { shown.clone() };
        [shown, letters.to_string(), other, sony.to_string()].map(|t| t.encode_utf16().chain([0]).collect())
    }));
    let letters = IN_LETTERS.load(Relaxed) || !buttons::ready();
    Some(texts[button - 1][letters as usize + 2 * controller::playstation() as usize].as_ptr() as u32)
}
/// One line of the list of moves.
#[unsafe(no_mangle)]
unsafe fn f_007303c7(c: &mut Cpu) {
    IN_LETTERS.store(true, Relaxed);
    o_007303c7(c);
    IN_LETTERS.store(false, Relaxed);
}

/// Puts a name (fifth argument) in the place of a placeholder (fourth) in a text (third). The
/// texts name the four keys for walking, in every language in the same way; a controller has one
/// stick for them.
#[unsafe(no_mangle)]
unsafe fn f_0072fe1a(c: &mut Cpu) {
    static WALKING: OnceLock<[Vec<u16>; 2]> = OnceLock::new();
    let (text, what, with) = (r32(c.esp + 12), r32(c.esp + 16), r32(c.esp + 20));
    if for_pad() && (r16(with) == b'<' as u16 || r16(with) == b'L' as u16 && matches!(r16(with + 2), 0 | 0x53)) {
        let [one, four] = WALKING.get_or_init(|| ["(/KeyLJoyU/)", "(/KeyLJoyU/),(/KeyLJoyL/),(/KeyLJoyD/),(/KeyLJoyR/)"].map(|t| t.encode_utf16().chain([0]).collect()));
        let is = |at: u32, t: &[u16]| t.iter().enumerate().all(|(i, &v)| unsafe { r16(at + i as u32 * 2) } == v);
        // Only if they stand there: the caller repeats this until no placeholder is left.
        let end = (0..0x400).find(|i| unsafe { r16(text + i * 2) } == 0).unwrap_or(0);
        if is(what, one) && (0..end).any(|i| is(text + i * 2, &four[..four.len() - 1])) { w32(c.esp + 16, four.as_ptr() as u32); }
    }
    o_0072fe1a(c)
}

/// The hints in the HUD's four boxes; Training shows several at once. The game writes each once,
/// with the names of that moment, and it stays until the level takes it away. So it is made for the
/// keyboard and for the controller, and the other one is put there when the player changes: no
/// picture stands there for somebody at the keyboard, and no gap where one was.
struct Hint { hud: u32, call: [u32; 7], texts: [Vec<u16>; 2], pad: bool }
static HINTS: Mutex<[Option<Hint>; 4]> = Mutex::new([const { None }; 4]);
static OTHER_TEXT: Mutex<Vec<u16>> = Mutex::new(Vec::new());
static HINT_OF: AtomicU32 = AtomicU32::new(0);
/// Makes a hint ([esp + 4]: the HUD, [esp + 8]: what the level wants) and gives it to the film.
#[unsafe(no_mangle)]
unsafe fn f_007309db(c: &mut Cpu) {
    let args = [r32(c.esp + 4), r32(c.esp + 8)];
    HINT_OF.store(args[0], Relaxed);
    OTHER.store(true, Relaxed);
    crate::online::call(c, o_007309db, |_| {}, &args);
    OTHER.store(false, Relaxed);
    o_007309db(c);
    HINT_OF.store(0, Relaxed);
}
/// Gives it to the film: [esp + 4] the film, then the text, the number of the box and four about
/// its place.
#[unsafe(no_mangle)]
unsafe fn f_0093ab54(c: &mut Cpu) {
    let call: [u32; 7] = core::array::from_fn(|i| unsafe { r32(c.esp + 4 + 4 * i as u32) });
    let text: Vec<u16> = (0..0x3ff).map(|i| unsafe { r16(call[1] + 2 * i) }).take_while(|&v| v != 0).chain([0]).collect();
    if OTHER.load(Relaxed) {
        *OTHER_TEXT.lock().unwrap() = text;
        c.esp += 0x20;
        return;
    }
    let (hud, pad, other) = (HINT_OF.load(Relaxed), ON_PAD.load(Relaxed), std::mem::take(&mut *OTHER_TEXT.lock().unwrap()));
    HINTS.lock().unwrap()[call[2] as usize & 3] = (hud != 0 && !other.is_empty() && other != text).then(|| Hint { hud, call, pad, texts: if pad { [other, text] } else { [text, other] } });
    o_0093ab54(c)
}
/// The level has taken the hint of this box away.
pub fn hint_closed(number: f64) { if let Some(h) = HINTS.lock().unwrap().get_mut(number as usize) { *h = None; } }
/// The HUD (ecx), once per picture, also while a hint or the menu stops the game.
#[unsafe(no_mangle)]
unsafe fn f_00732c37(c: &mut Cpu) {
    let (hud, pad) = (c.ecx, ON_PAD.load(Relaxed));
    let again: Vec<_> = HINTS.lock().unwrap().iter_mut().flatten().filter(|h| h.hud == hud && h.pad != pad && h.call[0] == r32(r32(hud + 0x14) + 0x24))
        .map(|h| { h.pad = pad; (h.call, h.texts[pad as usize].clone()) }).collect();
    for (call, text) in again {
        for (i, &v) in text.iter().enumerate() { w16(call[1] + 2 * i as u32, v); }
        conquest_runtime::log(format!("hint {} now names the {}", call[2] & 3, if pad { "controller's buttons" } else { "keys" }));
        crate::online::call(c, o_0093ab54, |_| {}, &call);
    }
    o_00732c37(c)
}

// The films also have these pictures in fixed places, which the PC version hides by the empty
// texture. So nobody at the keyboard may see them. Only the HUD brings them in, but the library
// keeps pictures by their name: the pause menu, read later, gets the same ones. There they stand in
// fixed places too, in the list of moves beside "Back", on its first page without words.

/// The film that was read last is the HUD.
static HUD: AtomicBool = AtomicBool::new(false);
/// One of the film's pictures of buttons: which, where the game read it, and what is on its
/// texture now. The pixels are kept: the game lets go of them once the card has them, and when
/// Direct3D begins anew, after a change of the resolution, a grey square would stand there.
struct Image { at: u32, button: usize, read: From, shown: From, texture: u32, pixels: u32 }
/// Tells the game's pixels that there is one more who needs them, or one less.
unsafe fn needs(c: &mut Cpu, pixels: u32, more: bool) {
    let saved = Saved::of(c);
    (c.ecx, c.edx) = (pixels, 0);
    push(c, 0);
    conquest_link::call_indirect(c, r32(r32(pixels + 8) + 4 * !more as u32));
    saved.restore(c);
}
/// All of them, and one that is left empty.
static IMAGES: Mutex<(Vec<Image>, u32)> = Mutex::new((Vec::new(), 0));

/// Begins to read a film. The place of its path stands before [esp + 8].
#[unsafe(no_mangle)]
unsafe fn f_00700ca8(c: &mut Cpu) {
    if r32(c.esp) == 0x74_9910 {
        let name = r32(r32(c.esp + 8) - 4);
        let path: Vec<u8> = (0..if name == 0 { 0 } else { 260 }).map(|i| unsafe { r8(name + i) }).take_while(|&v| v != 0).collect();
        let file = path.rsplit(|&v| v == b'\\' || v == b'/').next().unwrap_or(&[]);
        let new = [&b"flashui.gfx"[..], b"flashui_mp.gfx"].iter().any(|n| file.eq_ignore_ascii_case(n));
        if new { *HINTS.lock().unwrap() = [const { None }; 4]; }
        let hud = new && buttons::ready();
        if hud {
            let old = std::mem::take(&mut *IMAGES.lock().unwrap());
            for i in old.0 { needs(c, i.pixels, false); }
        }
        HUD.store(hud, Relaxed);
    }
    o_00700ca8(c)
}
/// The texture all names of controller buttons lead to in the levels: nothing is on it.
const NOTHING: u32 = 0xcd82_8103;
/// What the texture of the picture that is being made was: 1 a button from a file, 2 left empty.
static MADE: AtomicU32 = AtomicU32::new(0);
/// And which button.
static BUTTON: AtomicU32 = AtomicU32::new(0);
/// Makes one picture of a film.
#[unsafe(no_mangle)]
unsafe fn f_00748a8a(c: &mut Cpu) {
    MADE.store(0, Relaxed);
    buttons::last_read();
    o_00748a8a(c);
    // Another picture may have got the place of one that is gone.
    let gone: Vec<Image> = IMAGES.lock().unwrap().0.extract_if(.., |i| i.at == c.eax).collect();
    for i in gone { needs(c, i.pixels, false); }
    match MADE.swap(0, Relaxed) { _ if c.eax == 0 => {} 1 => {
            // Its pixels go as soon as the card has them, and without them it has no size for a
            // text: then it would vanish from the texts once it was seen in a fixed place.
            let pixels = r32(c.eax + 0x18);
            if pixels == 0 { return; }
            needs(c, pixels, true);
            if r32(c.eax + 0x1c) == 0 { w32(c.eax + 0x1c, r32(pixels + 0x14)); w32(c.eax + 0x20, r32(pixels + 0x18)); }
            let read = if buttons::last_read() { From::Menus } else { From::Mod };
            IMAGES.lock().unwrap().0.push(Image { at: c.eax, button: BUTTON.load(Relaxed) as usize, read, shown: read, texture: 0, pixels })
        }
        2 => IMAGES.lock().unwrap().1 = c.eax, _ => {} }
}
/// A texture of the level by its name's hash (at [esp + 4]). To the HUD (films ask from this one
/// place) a button's picture that is empty counts as not there: then it is read from a file.
#[unsafe(no_mangle)]
unsafe fn f_0087603a(c: &mut Cpu) {
    static HASHES: OnceLock<[u32; buttons::NAMES.len()]> = OnceLock::new();
    if r32(c.esp) != 0x74_8afe || !HUD.load(Relaxed) { return o_0087603a(c); }
    let hashes = HASHES.get_or_init(|| buttons::NAMES.map(|n| buttons::hash(&buttons::name(n))));
    let name = r32(c.esp + 4);
    let was = (r32(name), c.esp, c.ebx, c.ebp, c.esi, c.edi);
    o_0087603a(c);
    if r32(c.eax + 0xc) != NOTHING { return; }
    let Some(button) = hashes.iter().position(|&h| h == was.0) else { MADE.store(2, Relaxed); return };
    BUTTON.store(button as u32, Relaxed);
    // Once more, for a name that no texture has. It is the caller's own copy.
    (c.esp, c.ebx, c.ebp, c.esi, c.edi) = (was.1, was.2, was.3, was.4, was.5);
    w32(c.esp, 0x74_8afe);
    w32(c.esp + 4, name);
    w32(name, 0);
    o_0087603a(c);
    w32(name, was.0);
    MADE.store(1, Relaxed);
}
/// What is drawn for a picture from a file (ecx). [esp + 4]: who draws.
#[unsafe(no_mangle)]
unsafe fn f_008b2635(c: &mut Cpu) {
    if !ON_PAD.load(Relaxed) {
        let images = IMAGES.lock().unwrap();
        // The same for a picture from the level.
        if images.1 != 0 && images.0.iter().any(|i| i.at == c.ecx) { c.ecx = images.1; drop(images); return f_00452db5(c); }
    }
    let image = c.ecx;
    let known = IMAGES.lock().unwrap().0.iter().find(|i| i.at == image).map(|i| i.pixels);
    let Some(pixels) = known else { return o_008b2635(c) };
    // It has neither a texture nor pixels to make one.
    let lost = r32(image + 0x14) == 0;
    if lost && r32(image + 0x18) == 0 { needs(c, pixels, true); w32(image + 0x18, pixels); }
    o_008b2635(c);
    let texture = if c.eax == 0 { 0 } else { r32(c.eax + 0x34) };
    let mut images = IMAGES.lock().unwrap();
    let Some(i) = images.0.iter_mut().find(|i| i.at == image).filter(|_| texture != 0) else { return };
    if lost || i.texture != texture { (i.texture, i.shown) = (texture, i.read); }
    // A mod's own picture stays, whatever the controller is.
    let wanted = if i.read == From::Menus && controller::playstation() { From::Drawn } else { i.read };
    if i.shown == wanted { return; }
    i.shown = wanted;
    buttons::draw(texture, i.button, wanted);
}
