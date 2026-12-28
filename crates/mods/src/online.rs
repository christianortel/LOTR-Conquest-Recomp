//! Hosts a game or joins one without the menus, as the launcher asks for it.
//!
//! The game still has the start its makers used: options read from the command
//! line (object 00cd8060) take it from the first window straight into a level,
//! as a host or as a guest. The reader (008b7e36) is there, but nothing fills
//! its list any more. Here `CONQUEST_START` does.

use super::Saved;
use conquest_cpu::*;
use conquest_runtime::{log, online, online::{Rules, Side, Start}};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

unsafe extern "Rust" {
    fn o_0088b5dc(c: &mut Cpu);
    fn o_0072bc30(c: &mut Cpu);
    fn o_0071fa0e(c: &mut Cpu);
    fn o_008fb2e5(c: &mut Cpu);
    fn o_008fb09f(c: &mut Cpu);
    fn o_008fc29e(c: &mut Cpu);
    fn o_008fc1d8(c: &mut Cpu);
    fn o_00722e3c(c: &mut Cpu);
    fn o_0041b664(c: &mut Cpu);
    fn o_0041b63b(c: &mut Cpu);
    fn o_0071be1e(c: &mut Cpu);
    fn o_007f4fe8(c: &mut Cpu);
    fn f_0088c559(c: &mut Cpu);
    fn f_0067e639(c: &mut Cpu);
    fn f_00715123(c: &mut Cpu);
    fn f_007240c7(c: &mut Cpu);
    fn f_0071f92e(c: &mut Cpu);
    fn f_0071fce9(c: &mut Cpu);
    fn f_00749d48(c: &mut Cpu);
    fn f_00720600(c: &mut Cpu);
    fn f_00720b72(c: &mut Cpu);
}

const OPTIONS: u32 = 0xcd_8060;
const SAVES: u32 = 0xcd_8048;
/// Hash of nothing: the value of a name that is not set.
const NO_NAME: u32 = 0xe5_60e0;

/// `CONQUEST_START` cannot be followed: the game ends as soon as it has a window.
static WRONG: AtomicBool = AtomicBool::new(false);
const WINDOW: u32 = 0xa4_a6ec;
fn start() -> Option<&'static Start> {
    static START: OnceLock<Option<Start>> = OnceLock::new();
    START.get_or_init(|| {
        let text = std::env::var("CONQUEST_START").ok()?;
        let start = online::parse(&text).filter(|_| conquest_runtime::on_air());
        if start.is_none() {
            log(format!("cannot start with \"{text}\", or there is no CONQUEST_NET"));
            online::say(&format!("error {}", online::encode("The launcher and the game are not from the same version.")));
            WRONG.store(true, Relaxed);
        }
        start
    }).as_ref()
}

/// Text that stays where it is, as the game keeps only its address.
fn text(s: &str) -> u32 {
    Box::leak([s.as_bytes(), &[0]].concat().into_boxed_slice()).as_ptr() as u32
}
/// Calls one of the game's functions and returns eax; everything else stays.
pub(super) unsafe fn call(c: &mut Cpu, f: unsafe fn(&mut Cpu), regs: impl Fn(&mut Cpu), args: &[u32]) -> u32 {
    let saved = Saved::of(c);
    for &a in args.iter().rev() { super::push(c, a); }
    regs(c);
    super::push(c, 0x8b_7e36);
    f(c);
    let r = c.eax;
    saved.restore(c);
    r
}
/// The same for a method of an object, by its place in the object's table.
unsafe fn method(c: &mut Cpu, object: u32, at: u32, args: &[u32]) -> u32 {
    let saved = Saved::of(c);
    for &a in args.iter().rev() { super::push(c, a); }
    c.ecx = object;
    super::push(c, 0x8b_7e36);
    conquest_link::call_indirect(c, r32(r32(object) + at));
    let r = c.eax;
    saved.restore(c);
    r
}

/// The menus begin (their state in ecx). With a level to host or a host to join
/// among its options the game goes there instead, so this is when they are set:
/// any earlier, and it would skip the legal page too, with which it loads its
/// texts, keys and sounds. An option is a value and a number, 0 if it is not set.
#[unsafe(no_mangle)]
unsafe fn f_0088b5dc(c: &mut Cpu) {
    if start().is_some() { options(c); }
    o_0088b5dc(c)
}
/// The battles to host, in their order: map and mode.
fn battles() -> Vec<(&'static str, &'static str)> {
    let Some(Start::Host { map, mode, rules, .. }) = start() else { return Vec::new() };
    std::iter::once((&**map, &**mode)).chain(rules.then.iter().map(|(map, mode)| (&**map, &**mode))).collect()
}
unsafe fn options(c: &mut Cpu) {
    let Some(start) = start() else { return };
    let o = r32(OPTIONS);
    let set = |at: u32, value: u32| { w32(o + at, value); w32(o + at + 4, 1); };
    w8(o + 0x200, 1); // The LAN mode, not EA's servers.
    w32(o + 0x204, 1);
    match start {
        Start::Host { players, name, .. } => {
            w8(o + 0xe0, 1);
            w32(o + 0xe4, 1);
            set(0x20c, *players);
            set(0x224, text(name));
            // The levels one after another, as the game's list of levels to play has them.
            let battles = battles();
            let levels = call(c, f_0067e639, |_| {}, &[0x50 * battles.len() as u32]);
            core::ptr::write_bytes(levels as *mut u8, 0, 0x50 * battles.len());
            let none = r32(NO_NAME);
            for (n, (map, mode)) in battles.iter().enumerate() {
                let level = levels + 0x50 * n as u32;
                core::ptr::copy_nonoverlapping(map.as_ptr(), level as *mut u8, map.len().min(31));
                for at in [0x20, 0x24, 0x34] { w32(level + at, none); }
                w32(level + 0x28, 1);
                w32(level + 0x2c, super::play::hash(mode));
            }
            w32(o + 0x638, levels);
            w32(o + 0x63c, battles.len() as u32);
            w32(o + 0x640, battles.len() as u32);
        }
        Start::Join(address, _) => set(0xec, text(address)),
    }
    log("starting a multiplayer game from CONQUEST_START");
}
/// The page with the logo films (ecx) begins. Whoever comes from the launcher has
/// waited for them often enough: then its list of films stays empty.
#[unsafe(no_mangle)]
unsafe fn f_0071fa0e(c: &mut Cpu) {
    if start().is_none() { return o_0071fa0e(c); }
    let page = c.ecx;
    call(c, f_007240c7, |c| c.ecx = page, &[]);
    w32(page + 0xd8, !0);
    w8(page + 0x1b, 1);
    FILMS.store(page, Relaxed);
    c.eax = 1;
    c.esp += 4;
}
/// Then it takes this to go on to the next page: no film ends that would do it.
unsafe fn skip_films(c: &mut Cpu) {
    let page = FILMS.swap(0, Relaxed);
    if page != 0 { call(c, f_0071f92e, |c| c.eax = page, &[]); }
}
static FILMS: AtomicU32 = AtomicU32::new(0);
/// The legal page (ecx) stays for 4 seconds and until the sounds are loaded.
#[unsafe(no_mangle)]
unsafe fn f_0072bc30(c: &mut Cpu) {
    if start().is_some() && r8(c.ecx + 0xc0) != 0 { wf32(c.ecx + 0xc4, 4.0); }
    o_0072bc30(c)
}

/// The state that starts a game from the command line (this in ecx). It wants a
/// player's profile, which the menus would have loaded.
#[unsafe(no_mangle)]
unsafe fn f_008fb2e5(c: &mut Cpu) {
    let state = c.ecx;
    let waits = start().is_some() && r32(state + 0xa8) == 1;
    let open = waits && r8(state + 0xa0) == 0;
    let free = !open || ports_free();
    let missing = if open { missing().or_else(|| if free { None } else { occupied() }) } else { None };
    if let Some(why) = missing { give_up(c, state, why); }
    if waits && (!open || missing.is_some() || !free || r32(r32(0xcd_7ef8) + 0x14) == 3 && !profile(c, state)) {
        // Also after giving up: what is ending must not start a game any more.
        // As the original does: tells whether this state is still the present one.
        c.eax = (r32(state + 0x9c) == 1) as u32;
        c.esp += 8;
        return;
    }
    if waits && r32(r32(0xcd_7ef8) + 0x14) == 3 {
        if let Some(rules) = rules() { set(rules); }
    }
    o_008fb2e5(c)
}

// ---- the rules of the match, as the page "Setup" of the menus stores them ----

const SKILL: u32 = 0xa4_1060;
const HEROES: u32 = 0xa4_1064;
const TIME: u32 = 0xa4_1078;
const BALANCE: u32 = 0xa4_1080;
const SOLDIERS: u32 = 0xa4_1082;
/// Whether the list of battles begins again after the last one (00746668). No page of the menus sets it.
const AGAIN: u32 = 0xa4_1084;
/// Players needed for a battle to begin.
const WAIT: u32 = 0xa4_107c;
/// Where a mode has the number that wins it: points, rings, kills.
fn win_at(mode: &str) -> u32 {
    match mode { "conquest" => 0xa4_1068, "ctr" => 0xa4_106c, _ => 0xa4_1074 }
}
fn rules() -> Option<&'static Rules> {
    match start() { Some(Start::Host { rules, .. }) => Some(rules), _ => None }
}
/// The player's profile brings its own rules, so these come after it.
unsafe fn set(rules: &Rules) {
    let Some(Start::Host { mode, .. }) = start() else { return };
    w8(AGAIN, rules.again as u8);
    for (at, value) in [(win_at("conquest"), rules.points), (win_at("ctr"), rules.rings), (win_at("teamdm"), rules.kills), (WAIT, rules.wait), (SKILL, rules.skill), (HEROES, rules.heroes), (win_at(mode), rules.win), (TIME, rules.time)] {
        if let Some(value) = value { w32(at, value); }
    }
    if let Some(on) = rules.balance { w8(BALANCE, on as u8); }
    if let Some(most) = rules.soldiers { w8(SOLDIERS, (most != 0) as u8); }
}
/// What the match really has, once it runs: for the log.
unsafe fn tell_rules() {
    static TOLD: OnceLock<()> = OnceLock::new();
    let world = r32(super::WORLD);
    if world == 0 || r32(world + 0x70) == 0 || TOLD.set(()).is_err() { return; }
    log(format!("rules of this match: kind {}, {} to win, {:.0} s, heroes {}, skill {}, soldiers {}, equal sides {}",
        r32(world + 0x74 + 4), r32(world + 0x80), rf32(world + 0x88), r32(world + 0x7c), r32(SKILL), r8(r32(0xcd_7fe0) + 0x32), r8(world + 0x94)));
}
/// How many may live on the first side. The game counts the players in; here
/// the number is that of the computer soldiers alone.
#[unsafe(no_mangle)]
unsafe fn f_0041b664(c: &mut Cpu) {
    o_0041b664(c);
    c.eax = most(c.eax, 1);
}
/// The same for the second side.
#[unsafe(no_mangle)]
unsafe fn f_0041b63b(c: &mut Cpu) {
    o_0041b63b(c);
    c.eax = most(c.eax, 2);
}
unsafe fn most(limit: u32, side: u32) -> u32 {
    let Some(n) = rules().and_then(|r| r.soldiers).filter(|&n| n != u32::MAX) else { return limit };
    let all = r32(0xcd_7f20);
    let players = if all == 0 { 0 } else { (0..16).map(|i| r32(all + 0x24 + 4 * i)).filter(|&p| p != 0 && r32(p + 0x1ca0) == side).count() as u32 };
    limit.min(n + players)
}
/// How often the side was asked for in this level, and when last.
static TRIES: Mutex<(u32, Option<Instant>)> = Mutex::new((0, None));
/// One step of the page "Choose Your Side" (eax). Whoever chose a side in the
/// launcher does not have to do it again; if the host refuses, the player can.
#[unsafe(no_mangle)]
unsafe fn f_00722e3c(c: &mut Cpu) {
    let page = c.eax;
    let side = match start() { Some(Start::Host { rules, .. }) => rules.side, Some(Start::Join(_, side)) => *side, None => None };
    if let Some(side) = side {
        let (world, wanted) = (r32(super::WORLD), if side == Side::Good { 1 } else { 2 });
        let mut tries = TRIES.lock().unwrap();
        // He has that side and opened the page again: now he wants to choose himself.
        if tries.0 > 0 && r32(r32(r32(page + 0x14) + 0x28) + 0x1ca0) == wanted { tries.0 = 3; }
        let place = if world == 0 { 0 } else if r32(world + 0x9c) == wanted { 1 } else if r32(world + 0x98) == wanted { !0 } else { 0 };
        if place != 0 && tries.0 < 3 && r8(page + 0x18c) == 0 && tries.1.is_none_or(|t| t.elapsed().as_secs() >= 1) {
            *tries = (tries.0 + 1, Some(Instant::now()));
            w32(page + 0xf4, place);
            w8(page + 0x37, 1);
            log(format!("choosing side {wanted}, as the launcher asked"));
        }
    }
    o_00722e3c(c)
}
/// Whether the game can open its sockets, asked until it can.
fn ports_free() -> bool {
    static FREE: AtomicBool = AtomicBool::new(false);
    if !FREE.load(Relaxed) && conquest_runtime::ports_free(matches!(start(), Some(Start::Host { .. }))) { FREE.store(true, Relaxed); }
    FREE.load(Relaxed)
}
/// Another copy that is just ending gets some seconds for it. One that a launcher
/// left behind keeps the port, and would get the packets meant for this one.
fn occupied() -> Option<&'static str> {
    static SINCE: OnceLock<Instant> = OnceLock::new();
    (SINCE.get_or_init(Instant::now).elapsed().as_secs() >= 8).then_some("The game could not open its connection. Another copy of the game may still be running. Close it and try again.")
}
/// What the game does not have of the level to host, by its own list of levels
/// (level_info.dat). It would wait for ever for one that is not there.
unsafe fn missing() -> Option<&'static str> {
    battles().iter().enumerate().find_map(|(n, (map, mode))| missing_of(r32(r32(OPTIONS) + 0x638) + 0x50 * n as u32, map, mode))
}
unsafe fn missing_of(record: u32, map: &str, mode: &str) -> Option<&'static str> {
    let list = r32(0xcd_7fdc) + 8;
    let (levels, modes) = (r32(list + 0x4c), r32(list + 0x58));
    let level = (0..r32(list + 0x50)).map(|n| levels + n * 0x30).find(|&l| string(l, 32).eq_ignore_ascii_case(map));
    let mode = super::play::hash(mode);
    let mode = (0..r32(list + 0x5c)).find(|n| r32(modes + n * 0xc) == mode);
    match (level, mode) {
        (None, _) => Some("The game does not have this map."),
        // The modes of a level are bits, in the order of the list of modes.
        (Some(l), Some(m)) if m < 32 && r32(l + 0x2c) >> m & 1 != 0 => {
            // From here on the game compares the name letter by letter.
            core::ptr::copy_nonoverlapping(l as *const u8, record as *mut u8, 32);
            ["BIN", "PAK"].iter().any(|kind| !std::path::Path::new(&format!("Levels/{map}.{kind}")).exists()).then_some("The files of this map are missing.")
        }
        _ => Some("This map cannot be played in this mode."),
    }
}
/// Ends the state that starts a game, and with it the program.
unsafe fn give_up(c: &mut Cpu, state: u32, why: &str) {
    online::say(&format!("error {}", online::encode(why)));
    call(c, f_0088c559, |c| c.ecx = state, &[1]);
}
/// Loads the last used profile, or a new one; true once it is there.
unsafe fn profile(c: &mut Cpu, state: u32) -> bool {
    static STEP: Mutex<u32> = Mutex::new(0);
    static SINCE: OnceLock<Instant> = OnceLock::new();
    let mut step = STEP.lock().unwrap();
    let saves = r32(SAVES);
    let area = saves + 0x118;
    // A slow PC may take that long, and a host may let them wait: then it is there.
    if SINCE.get_or_init(Instant::now).elapsed().as_secs() > 20 && r32(area + 4) == 0 && r8(state + 0xa0) == 0 { give_up(c, state, "Your saved game could not be loaded."); }
    // Reading and writing go on in the background.
    if r8(saves + 0x1618) != 0 || r8(saves + 0x1619) != 0 { return false; }
    match *step {
        0 => {
            w32(saves + 0x162c, area);
            method(c, r32(0xcd_7ef8), 0x1c, &[0]);
            *step = if method(c, saves, 0x58, &[]) as u8 != 0 { 2 } else {
                log("no profile to load: making one");
                call(c, f_00715123, |c| c.esi = saves, &[text("Player")]);
                1
            };
            false
        }
        1 => {
            let zero = Box::leak(Box::new(0u32)) as *const u32 as u32;
            let name = text("Player");
            method(c, saves, 0x24, &[zero, name]);
            method(c, saves, 0x5c, &[name]);
            *step = 2;
            false
        }
        // An event then gives the profile its player.
        _ => r32(area + 4) != 0,
    }
}

/// The name of a player (in esi). For the one at this PC the game takes the name
/// of the profile, which is often a name in Windows. The others see the one that
/// was chosen in the launcher.
#[unsafe(no_mangle)]
unsafe fn f_007f4fe8(c: &mut Cpu) {
    if start().is_none() || r32(c.esi + 0x1c88) == 0 { return o_007f4fe8(c); }
    static NAME: OnceLock<u32> = OnceLock::new();
    c.eax = *NAME.get_or_init(|| text(&online::player_name()));
    c.esp += 4;
}

// ---- on the way into the game and out of it ----

/// Kinds of events, as their first function names them.
const KICKED_OUT: u32 = 0xd0_1974; // The connection has ended.
const REFUSED: u32 = 0xd0_1980; // There was none.
const NEXT_LEVEL: u32 = 0xd0_1998;
const LEVEL: u32 = 0xd0_19a4; // From the host: this level is played.
const PROFILE_GONE: u32 = 0xd0_198c;
const TO_MENUS: u32 = 0xcd_82c8;

static MAP: Mutex<String> = Mutex::new(String::new());
/// Why the game is about to end, if there is more to say than that the player left.
static WHY: Mutex<Option<String>> = Mutex::new(None);

pub(super) unsafe fn string(at: u32, most: u32) -> String {
    (0..most).map(|n| r8(at + n)).take_while(|&b| b != 0).map(|b| b as char).collect()
}
/// The kind of an event on its way to a state, and what it says for the launcher.
unsafe fn look(c: &mut Cpu, playing: bool) -> u32 {
    let event = r32(c.esp + 4);
    let kind = method(c, event, 0, &[]);
    let reason = r32(event + 0x10);
    let text = match kind {
        LEVEL | NEXT_LEVEL => { *MAP.lock().unwrap() = string(event + 0x10, 32); return kind; }
        KICKED_OUT | REFUSED => match reason {
            1 => "The host removed you from the game.",
            2 => "The host has a different version of the game.",
            3 => "You do not have a map that the host wants to play.",
            4 => "This game is full.",
            5 => "The host has ended the game.",
            6 => return kind, // The player's own wish.
            _ if playing => "The connection to the host was lost.",
            _ => "The host does not answer.",
        },
        PROFILE_GONE => "The player's profile is no longer there.",
        TO_MENUS if r8(r32(0xcd_7fe0) + 0x11) != 0 => "The match is over.",
        _ => return kind,
    };
    log(format!("event {kind:x} {reason:x}: {text}"));
    WHY.lock().unwrap().get_or_insert(text.into());
    kind
}

/// Events for the state that starts the game (its part at +a4 in ecx). It knows
/// nothing of a connection that fails: with the menus, they would say so.
#[unsafe(no_mangle)]
unsafe fn f_008fb09f(c: &mut Cpu) {
    let state = c.ecx - 0xa4;
    if start().is_some() && r8(state + 0xa0) == 0 && matches!(look(c, false), KICKED_OUT | REFUSED) {
        let why = WHY.lock().unwrap().take().unwrap_or("The host does not answer.".into());
        give_up(c, state, &why);
        c.eax = 1;
        c.esp += 8;
        return;
    }
    o_008fb09f(c)
}
/// The same for the state in which levels are played.
#[unsafe(no_mangle)]
unsafe fn f_008fc29e(c: &mut Cpu) {
    if start().is_some() && r8(c.ecx - 4) == 0 && look(c, true) == KICKED_OUT && last_film() {
        let event = r32(c.esp + 4);
        *HELD.lock().unwrap() = Some((c.ecx, core::array::from_fn(|n| r32(event + 4 * n as u32))));
        log("the host is gone: first this player's film ends");
        c.eax = 1;
        c.esp += 8;
        return;
    }
    o_008fc29e(c)
}

// ---- the film after a mission that was won, when the host is gone already ----

/// The end of the connection: the part of the state that wants to know, and the event.
static HELD: Mutex<Option<(u32, [u32; 6])>> = Mutex::new(None);
/// The missions with which the two campaigns end.
const LAST: [&str; 2] = ["blackgates", "shire"];
/// Each player sees the film by himself. After the last mission the host goes to the
/// menus as soon as his own is over, and that is the end for everybody: a guest, who is
/// some seconds behind, would never see the end of the story.
unsafe fn last_film() -> bool {
    let film = r32(0xcd_7fdc) != 0 && r32(r32(0xcd_7fdc) + 0x3f0) == 0 && r32(r32(0xcd_7fe0) + 0xc) == 1;
    // 0Dh, 0Eh: the mission is over and won, whether he still looks at its film or not.
    if !film || !matches!(NUMBER.load(Relaxed), 0xd | 0xe) { return false; }
    if let Some(why) = WHY.lock().unwrap().as_mut() && why.starts_with("The host has ended") && LAST.contains(&MAP.lock().unwrap().to_ascii_lowercase().as_str()) { *why = "You have won the campaign.".into(); }
    in_film()
}
/// His number with the host when it was seen last: 0Ch plays, 0Dh and 0Eh as above, 11h has lost.
static NUMBER: AtomicU32 = AtomicU32::new(0);
/// What the connection to the host knows of this player.
unsafe fn client() -> Option<u32> { Some([0xc, 4, 0xc].iter().fold(r32(0xcd_8038), |at, step| if at == 0 { 0 } else { r32(at + step) })).filter(|at| *at != 0) }
unsafe fn in_film() -> bool { states().iter().any(|s| s == "Film") }
/// The film after a mission that another one follows.
unsafe fn next_mission() -> bool {
    let (game, round) = (r32(0xcd_7fdc), r32(0xcd_7fe0));
    game != 0 && r32(game + 0x3f0) == 0 && round != 0 && r32(round + 0xc) == 1 && matches!(NUMBER.load(Relaxed), 0xd | 0xe | 0x11) && !LAST.contains(&MAP.lock().unwrap().to_ascii_lowercase().as_str())
}
/// Once per step: his film ends by itself or with a key, as after every mission; then
/// comes what was held back.
unsafe fn after_film(c: &mut Cpu) {
    if let Some(at) = client() && r32(at + 8) != 0 { NUMBER.store(r32(at + 8), Relaxed); }
    let held = *HELD.lock().unwrap();
    let Some((state, event)) = held else { return };
    if in_film() {
        // His number with the host: 0Dh says that the host still looks at the film, and
        // until then no key ends it. The word that he has seen it cannot come any more.
        if let Some(at) = client() && r32(at + 8) == 0xd { w32(at + 8, 0xe); }
        return;
    }
    *HELD.lock().unwrap() = None;
    if !states().iter().any(|s| s == "Guest") { return; }
    let event = Box::leak(Box::new(event)).as_ptr() as u32;
    call(c, o_008fc29e, |c| c.ecx = state, &[event]);
}
/// The end of a game (its state in ecx): back to the menus, or if [esp+4] is 0,
/// as after "Exit" in the pause menu, out of the program. Whoever came from the
/// launcher goes back there.
#[unsafe(no_mangle)]
unsafe fn f_008fc1d8(c: &mut Cpu) {
    if start().is_some() {
        w8(c.esp + 4, 0);
        let why = WHY.lock().unwrap().take().unwrap_or("You left the game.".into());
        online::say(&format!("left {}", online::encode(&why)));
    }
    o_008fc1d8(c)
}

/// What the host does next for one guest (eax: his entry, step at +8), once per tick.
/// He tells a guest the level only after that one's game has said that it shows the
/// lobby. A game that a launcher started shows none and never says it: whoever has
/// not answered for some seconds is told all the same.
#[unsafe(no_mangle)]
unsafe fn f_0071be1e(c: &mut Cpu) {
    static ASKED: Mutex<Vec<(u32, Instant)>> = Mutex::new(Vec::new());
    let guest = c.eax;
    let mut asked = ASKED.lock().unwrap();
    if r32(guest + 8) != 4 { asked.retain(|a| a.0 != guest); }
    else if let Some(a) = asked.iter().find(|a| a.0 == guest) {
        // The host's own state: from 4 on his level is there or on its way.
        if a.1.elapsed().as_secs() >= 3 && (4..8).contains(&r32(r32(guest + 0x14) + 0xc)) { log("a guest without a lobby gets the level"); w32(guest + 8, 5); }
    } else { asked.push((guest, Instant::now())); }
    drop(asked);
    o_0071be1e(c)
}

/// What covers the time without a level is a page with nothing but "Loading" on it: a film
/// that is told its text, its number at [00cd8030]+20 (-1 without one). A host sends the
/// level only while he loads or plays one (0071be1e). Whoever joins while he looks at a
/// defeat, or at the film after a mission, stands there until he goes on: so after some
/// seconds the page says what they wait for, and "Loading" again when the level comes.
unsafe fn waiting(c: &mut Cpu, joining: bool) {
    static SINCE: Mutex<Option<Instant>> = Mutex::new(None);
    static SAID: AtomicBool = AtomicBool::new(false);
    // The guest's own number with the host: 3 when it knows what is played, 6 with a level.
    let client = [0xc, 4, 0xc].iter().fold(r32(0xcd_8038), |at, step| if at == 0 { 0 } else { r32(at + step) });
    let without_level = joining && client != 0 && (3..6).contains(&r32(client + 8));
    let mut since = SINCE.lock().unwrap();
    if !without_level { *since = None; }
    let long = without_level && since.get_or_insert_with(Instant::now).elapsed().as_secs() >= 3;
    let film = r32(r32(0xcd_8030) + 0x20);
    if long == SAID.load(Relaxed) || long && film == !0 { return; }
    SAID.store(long, Relaxed);
    if film == !0 { return; }
    let page = if long {
        // The page has one line, for about 40 letters.
        let page: Vec<u16> = "Waiting for the host to go on\0".encode_utf16().collect();
        Box::leak(page.into_boxed_slice()).as_ptr() as u32
    } else { call(c, f_0071fce9, |_| {}, &[]) };
    let value = [5, 0, page, 0]; // 5: a text
    call(c, f_00749d48, |_| {}, &[r32(0xcd_7fd8), film, 0x9c_78e4, value.as_ptr() as u32, 1]); // "exSetText"
}

/// The main menu, when it is entered for the first time (008f951b), fills two lists of
/// texts from the language file: what the system's boxes say and the hints on the
/// loading pages. A game that starts without the menus would say "Unknown System
/// Message" in every such box and show no hint.
unsafe fn menu_texts(c: &mut Cpu) {
    let boxes = r32(0xcd_8030);
    // Two language files: the one of all levels, and the one of this level, which comes later.
    let own = match r32(0xcd_7fdc) { 0 => 0, level => r32(level + 0x3dc) };
    if own == 0 { return; }
    let words = match r32(0xcd_7ea0) { 0 => 0, all => r32(all + 0xa44) };
    if words == 0 || r16(words) == 0 || r32(words + 4) == 0 { return; }
    if boxes == 0 || r32(boxes + 0x104) == 0 || r32(r32(boxes + 0x104) + 0x24) != 0 { return; }
    call(c, f_00720600, |c| c.esi = boxes, &[]);
    call(c, f_00720b72, |_| {}, &[r32(0xcd_8030)]);
    log(format!("the menus' texts: {} for boxes", r32(r32(boxes + 0x104) + 0x24)));
}

/// The game has not come further than the makers' names, which it shows first.
pub(super) unsafe fn before_the_menus() -> bool { states().get(1).is_none_or(|s| s.starts_with("Legal")) }
/// The active states, the innermost last.
unsafe fn states() -> Vec<String> {
    let mut s = r32(0xcd_8864);
    let mut chain = Vec::new();
    while s != 0 && chain.len() < 8 {
        let name = STATES.iter().find(|n| n.0 == r32(s)).map_or(format!("{:x}", r32(s)), |n| n.1.to_string());
        chain.push(name);
        s = r32(s + 8);
    }
    chain
}
const STATES: [(u32, &str); 19] = [
    (0x9c_7618, "System"), (0x9f_1438, "LegalLoad"), (0x9f_1464, "Legal"), (0x9f_149c, "LegalEnd"), (0x9c_7e00, "Shell"), (0x9c_7c6c, "ShellStart"), (0x9c_7cc0, "ShellLoad"), (0x9c_7d84, "Menus"),
    (0x9c_7b20, "Host"), (0x9c_7ba4, "HostLevel"), (0x9c_7b70, "HostPlays"), (0x9c_7800, "Guest"), (0x9c_7878, "GuestLevel"), (0x9c_7844, "GuestPlays"),
    (0x9c_79c8, "GameLoad"), (0x9c_75c8, "Delay"), (0x9c_7708, "Leaving"),
    (0x9c_7a98, "Scores"), (0x9c_78fc, "Film"),
];
/// Runs once per step of the game, with the menus as in a level.
pub unsafe fn step(c: &mut Cpu) {
    if WRONG.load(Relaxed) && r32(WINDOW) != 0 { WRONG.store(false, Relaxed); conquest_runtime::screen::close_window(); }
    super::guard::level(states);
    // Started by hand, as ever: there is nothing to tell and nobody to tell it to.
    if start().is_none() && !online::heard() { return; }
    let now = states();
    let is = |name: &str| now.iter().any(|s| s.contains(name));
    let Some(start) = start() else {
        // Somebody who only plays: the launcher just wants to know that the game is there.
        if is("Shell") { online::say("menu"); }
        return;
    };
    skip_films(c);
    menu_texts(c);
    after_film(c);
    static LAST: Mutex<Vec<String>> = Mutex::new(Vec::new());
    let mut last = LAST.lock().unwrap();
    if *last != now { log(format!("states: {}", now.join(" > "))); *last = now.clone(); }
    if !is("Plays") { TRIES.lock().unwrap().0 = 0; }
    waiting(c, is("ShellStart"));
    let players = r32(0xcd_7f20);
    if is("Plays") && players != 0 {
        let most = if let Start::Host { players, .. } = start { *players } else { 0 }; // A guest does not know how many places there are.
        let n = (0..16).filter(|n| r32(players + 0x24 + n * 4) != 0).count();
        tell_rules();
        if n > 0 { online::say(&format!("playing {n}/{most}")); }
    } else if is("Host") || is("Guest") {
        // After a mission that was won, the name of the next one is not known yet.
        let map = if next_mission() { "the next mission".into() } else { MAP.lock().unwrap().clone() };
        if !map.is_empty() { online::say(&format!("loading {}", online::encode(&map))); }
    } else if is("Shell") {
        match start {
            Start::Host { map, .. } => { *MAP.lock().unwrap() = map.clone(); online::say("hosting") }
            Start::Join(..) => online::say("joining"),
        }
    }
}
