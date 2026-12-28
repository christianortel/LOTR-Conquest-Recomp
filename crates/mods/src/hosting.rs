//! Hosting without the launcher: tells the connection (`conquest_runtime::hosting`)
//! when the game begins and ends to host in its LAN mode and what it plays, and
//! shows in the lobby what the host has to do with the invite.

use super::online::{call, string};
use super::play;
use conquest_cpu::*;
use conquest_runtime::hosting::{self, Battle};
use conquest_runtime::online::{Mode, mode};
use conquest_runtime::{on_air, screen};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Instant;

unsafe extern "Rust" {
    fn o_0071c5f3(c: &mut Cpu);
    fn o_0071c47b(c: &mut Cpu);
    fn o_00727a45(c: &mut Cpu);
    fn f_00726a16(c: &mut Cpu);
    fn f_008c89fc(c: &mut Cpu);
}

/// The game's network: at +0c the way to its server, its client, and to the entry
/// for the list of games, which only the LAN mode has.
const NETWORK: u32 = 0xcd_8038;
/// What is played, and the levels and modes there are.
const MATCH: u32 = 0xcd_7fdc;

/// The entry of the game that this PC hosts in the LAN mode, or 0.
unsafe fn entry() -> u32 {
    let network = r32(NETWORK);
    let parts = if network == 0 { 0 } else { r32(network + 0xc) };
    if parts == 0 || r32(parts) == 0 { 0 } else { r32(parts + 8) }
}

/// A server starts, in the LAN mode if [esp+8] is not 0.
#[unsafe(no_mangle)]
unsafe fn f_0071c5f3(c: &mut Cpu) {
    let lan = r8(c.esp + 8) != 0;
    o_0071c5f3(c);
    if lan && entry() != 0 {
        (HOSTS.store(true, Relaxed), RESTS.store(false, Relaxed), OVER.store(false, Relaxed));
        *NEW.lock().unwrap() = Some(Instant::now());
    }
}
/// Since when it runs without the connection. The game enters the player's name
/// and the number of places a step later: they are asked for with the first packet.
static NEW: Mutex<Option<Instant>> = Mutex::new(None);
/// Whether it runs; whether the last match has come to its end, with a winner; and
/// whether the friends wait for the next one since.
static HOSTS: AtomicBool = AtomicBool::new(false);
static OVER: AtomicBool = AtomicBool::new(false);
static RESTS: AtomicBool = AtomicBool::new(false);
fn ended() {
    if !HOSTS.swap(false, Relaxed) { return; }
    *NEW.lock().unwrap() = None;
    // The original ends its server after the last level of the list, too.
    if OVER.swap(false, Relaxed) { RESTS.store(true, Relaxed); hosting::rest() } else { hosting::end() }
}
/// The game's network (eax) ends, as before nearly every menu: often there is none.
#[unsafe(no_mangle)]
unsafe fn f_0071c47b(c: &mut Cpu) {
    let hosted = r32(r32(c.eax + 0xc)) != 0;
    o_0071c47b(c);
    if hosted { ended(); }
}

/// The level that is played next, with its name first, or 0: the levels to play are
/// a ring that begins and ends at its owner.
unsafe fn next() -> u32 {
    let ring = r32(MATCH) + 0x6a4;
    match r32(ring) { 0 => 0, first if first == ring => 0, first => first + 8 }
}
/// Whether `battle` says something else than after the last question.
unsafe fn changed() -> bool {
    static LAST: Mutex<[u32; 6]> = Mutex::new([0; 6]);
    let (entry, next) = (entry(), next());
    let level = |at: u32| if next == 0 { 0 } else { r32(next + at) };
    let now = [r32(entry + 0x5c), r32(entry + 0x60), r32(entry + 0x58), level(0x20), level(0x2c), word().as_ptr() as u32];
    std::mem::replace(&mut *LAST.lock().unwrap(), now) != now
}
/// What the friends' launchers should show.
unsafe fn battle() -> Battle {
    let (entry, next, m) = (entry(), next(), r32(MATCH));
    let table = |at: u32, size: u32| { let (first, n) = (r32(m + at), r32(m + at + 4)); (0..n.min(100)).map(move |i| first + i * size) };
    // The entry has the level and the mode that are played, as hashes. In the lobby
    // there are none yet: then it is the level that comes first.
    let map = table(0x54, 0x30).map(|l| string(l, 32)).find(|name| play::hash(name) == r32(entry + 0x60)).or_else(|| (next != 0).then(|| string(next, 32)));
    let mode = table(0x60, 0xc).find(|&t| r32(t + 4) == r32(entry + 0x5c)).map_or(if next == 0 { 0 } else { r32(next + 0x2c) }, |t| r32(t));
    let mode = ["conquest", "ctr", "teamdm", "hero_teamdm"].into_iter().find(|n| play::hash(n) == mode).unwrap_or(if r32(m + 0x3f0) == 0 { "Campaign" } else { "" });
    Battle { map: map.unwrap_or_default(), mode: mode.into(), places: r32(entry + 0x58) as usize, doing: word() }
}
/// The words that the launchers know: at "open" and "playing" they start the friends'
/// games. Who comes into the lobby that way does not follow into the match, so
/// friends wait with "waiting" until the level is being loaded.
unsafe fn doing() -> &'static str {
    // The hosted game has been told to end (0088c559): on the way to the menus, where
    // it is gone before they come, nobody should follow any more.
    static ENDS: AtomicBool = AtomicBool::new(false);
    let (mut state, mut n, mut plays) = (r32(0xcd_8864), 0, false);
    while state != 0 && n < 8 {
        match r32(state) {
            SHELL => { ENDS.store(false, Relaxed); return "waiting"; }
            HOST => ENDS.store(r8(state + 0xa0) != 0, Relaxed),
            HOST_PLAYS => plays = true,
            _ => {}
        }
        (state, n) = (r32(state + 8), n + 1);
    }
    if ENDS.load(Relaxed) { "waiting" } else if plays { "playing" } else { "open" }
}
/// The same for the friends. In a campaign the host lets nobody in between the end of a
/// mission and the next one or its restart (states 8 and 9: 0071be1e): whoever is not in
/// the game then is to wait, and is started when it goes on.
unsafe fn word() -> &'static str {
    let (doing, server) = (doing(), if entry() == 0 { 0 } else { r32(r32(r32(NETWORK) + 0xc)) });
    if doing == "open" && server != 0 && matches!(r32(server + 0xc), 8 | 9) && r32(r32(MATCH) + 0x3f0) == 0 { "loading" } else { doing }
}
const SHELL: u32 = 0x9c_7e00;
const HOST: u32 = 0x9c_7b20;
const HOST_PLAYS: u32 = 0x9c_7b70;

/// The lobby's page, since it has opened.
static PAGE: AtomicU32 = AtomicU32::new(0);
/// The same while the player sees it, else 0. In a match the menus' pictures are
/// gone, and the pages with them.
unsafe fn lobby() -> u32 {
    let menus = r32(0xcd_800c);
    if menus == 0 || doing() != "waiting" { PAGE.store(0, Relaxed); }
    let page = PAGE.load(Relaxed);
    // The menus know their page by its name's hash; the lobby is the 24th of the list.
    if page != 0 && r32(menus + 0xa0) == r32(menus + 0xf0 + 4 * 0x17) && r32(page + 0x14) != !0 { page } else { 0 }
}
/// The lobby (ecx) opens: at first, after a page behind it, and after a match.
#[unsafe(no_mangle)]
unsafe fn f_00727a45(c: &mut Cpu) {
    let page = c.ecx;
    // Back from Add a Map or Setup the box still has its lines; else it is emptied now.
    let back = (0x10c..0x110).any(|at| r8(page + at) != 0);
    o_00727a45(c);
    PAGE.store(page, Relaxed);
    // If the connection is yet to begin, everything is news in a moment.
    if mode() == Mode::Off || back || entry() == 0 || NEW.lock().unwrap().is_some() { return; }
    for line in hosting::notice() { say(c, page, &line); }
}
/// A line in the box for messages; only this player sees it.
unsafe fn say(c: &mut Cpu, page: u32, line: &str) {
    let text = [line.as_bytes(), &[0]].concat();
    call(c, f_00726a16, |c| (c.esi, c.eax) = (page, text.as_ptr() as u32), &[]);
}

/// After a match the menus open at "Local Game" (page 19h, after f), and "Create Game"
/// (18h) leads to the lobby. Who goes anywhere else does not host again.
unsafe fn elsewhere() -> bool {
    let menus = r32(0xcd_800c);
    doing() != "waiting" || (menus != 0 && ![0xf, 0x17, 0x18, 0x19].iter().any(|id| r32(menus + 0xa0) == r32(menus + 0xf0 + 4 * id)))
}
/// The match is over and the player stands in the menu again: he cannot see there that
/// his friends have stayed, and that they are sent away if he goes elsewhere. Said once.
unsafe fn remind(c: &mut Cpu) {
    static SAID: AtomicBool = AtomicBool::new(false);
    static SINCE: Mutex<Option<Instant>> = Mutex::new(None);
    let (menus, boxes, friends) = (r32(0xcd_800c), r32(BOXES), hosting::waiting());
    if !RESTS.load(Relaxed) { SAID.store(false, Relaxed); }
    let here = RESTS.load(Relaxed) && menus != 0 && r32(menus + 0xa0) == r32(menus + 0xf0 + 4 * 0x19) && boxes != 0 && r32(boxes + 0x98c) == !0;
    if !here || friends == 0 || SAID.load(Relaxed) { *SINCE.lock().unwrap() = None; return; }
    // The page is still moving in.
    if SINCE.lock().unwrap().get_or_insert_with(Instant::now).elapsed().as_millis() < 700 { return; }
    SAID.store(true, Relaxed);
    // "Create Game" is chosen (2 is the key down): the key that closes the box must not
    // open "Join Game", which would send them away.
    let page = r32(r32(menus + 0x10) + 4 * 0x19);
    if page != 0 { call(c, f_008c89fc, |c| c.ecx = page, &[2, 0]); }
    conquest_runtime::log(format!("hosting: {friends} friends wait, and the player reads it"));
    super::joining::message(c, if friends == 1 { FRIEND_WAITS } else { FRIENDS_WAIT });
}
const FRIEND_WAITS: &str = "Your friend is still here. Choose Create Game for the next battle.";
const FRIENDS_WAIT: &str = "Your friends are still here. Choose Create Game for the next battle.";
/// The one who shows boxes; at +98c which one there is.
const BOXES: u32 = 0xcd_8030;
/// At +11 whether the match has come to its end: its winner is shown.
const ROUND: u32 = 0xcd_7fe0;

/// Hosting, or in the game of somebody else, also with a launcher: nobody has to touch a
/// key for hours who plays with a gamepad, and if the PC falls asleep it is over for all.
unsafe fn awake() {
    static ON: AtomicBool = AtomicBool::new(false);
    let network = r32(NETWORK);
    let parts = if network == 0 { 0 } else { r32(network + 0xc) };
    let on = parts != 0 && on_air() && (entry() != 0 || r32(parts + 4) != 0);
    if ON.swap(on, Relaxed) != on { screen::stay_awake(on); }
}

/// The game's keys; at +4318 as they are now, while it is the active window.
const INPUT: u32 = 0xcd_7fa8;
/// It belongs to no action of the game.
const F5: u32 = 0xf007;
/// Runs once per step of the game, with the menus as in a level.
pub unsafe fn step(c: &mut Cpu) {
    awake();
    if mode() == Mode::Off { return; }
    static DOWN: AtomicBool = AtomicBool::new(false);
    let hosts = entry() != 0;
    // However it ended: nobody may be let into a game that is not there.
    if !hosts { ended(); }
    if RESTS.load(Relaxed) && elsewhere() { RESTS.store(false, Relaxed); hosting::end(); }
    remind(c);
    if doing() == "playing" { OVER.store(r32(ROUND) != 0 && r8(r32(ROUND) + 0x11) != 0, Relaxed); }
    let input = r32(INPUT);
    let down = input != 0 && play::special(input, F5).is_some_and(|at| r8(input + 0x4318 + at) != 0);
    let pressed = !DOWN.swap(down, Relaxed) && down;
    if !hosts { PAGE.store(0, Relaxed); return; }
    let known = r8(entry() + 0x6c) != 0 && r32(entry() + 0x58) != 0;
    if NEW.lock().unwrap().take_if(|since| known || since.elapsed().as_secs() >= 2).is_some() {
        changed();
        hosting::begin(string(entry() + 0x6c, 32), battle());
    }
    if pressed { hosting::copy(); }
    if changed() { hosting::change(battle()); }
    let page = lobby();
    if page != 0 { for line in hosting::news() { say(c, page, &line); } }
}
