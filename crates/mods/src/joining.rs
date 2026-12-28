//! Joining from the game's own list of games (Multiplayer, Local Game, Join Game)
//! without the launcher. `conquest_runtime::joining` finds the games and makes the
//! connection to the one that is picked; the game's list and its box show it here.

use super::online::{call, string};
use super::play;
use conquest_cpu::*;
use conquest_runtime::joining::{self, Answer};
use conquest_runtime::online::{Mode, mode};
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

unsafe extern "Rust" {
    fn o_0072b256(c: &mut Cpu);
    fn o_0072a2c7(c: &mut Cpu);
    fn o_00729cdb(c: &mut Cpu);
    fn o_0072a13c(c: &mut Cpu);
    fn o_0072ad37(c: &mut Cpu);
    fn o_0072a6fe(c: &mut Cpu);
    fn o_0072a36c(c: &mut Cpu);
    fn o_00720b11(c: &mut Cpu);
    fn o_007224e3(c: &mut Cpu);
    fn f_004042b7(c: &mut Cpu);
    fn f_00722340(c: &mut Cpu);
    fn f_0073d6da(c: &mut Cpu);
    fn f_0073de27(c: &mut Cpu);
    fn f_00926c3c(c: &mut Cpu);
}

/// The menus: at +10 their pages, at +a0 the name of the one that is shown, from +f0 on
/// the names of all. Names are hashes.
const MENUS: u32 = 0xcd_800c;
const LIST: u32 = 0xb;
/// "Online Game", from which the list is opened, and "Multiplayer" before that.
const ONLINE: u32 = 0x19;
const MULTIPLAYER: u32 = 9;
/// The game's network: at +0c the way to its server, its client, and its search.
const NETWORK: u32 = 0xcd_8038;
/// The levels and modes there are; at +447 whether this is the LAN mode.
const MATCH: u32 = 0xcd_7fdc;
/// The one who shows boxes.
const BOXES: u32 = 0xcd_8030;
/// The keys and the mouse; F5 there, which no action of the game uses.
const INPUT: u32 = 0xcd_7fa8;
const F5: u32 = 0xf007;
/// All players there are.
const PLAYERS: u32 = 0xcd_7f20;
/// The game's word for a player without a name.
const PLAYER: u32 = 0xcd_8100;
/// The game's hash of no name at all.
const NOTHING: u32 = 0xe5_60e0;

/// The list is open, and the connection in this program looks after it.
static OPEN: AtomicBool = AtomicBool::new(false);
/// The game that has been picked, until there is a place in it: its address as the
/// game writes it, or 0.
static PICKED: AtomicU32 = AtomicU32::new(0);

/// The page (ecx) with the list opens.
#[unsafe(no_mangle)]
unsafe fn f_0072b256(c: &mut Cpu) {
    o_0072b256(c);
    if mode() == Mode::Off || r8(r32(MATCH) + 0x447) == 0 { return; }
    PICKED.store(0, Relaxed);
    OPEN.store(true, Relaxed);
    rest(MOMENT);
    of_use(c);
    joining::open(name(), words());
}
/// The name of the player's profile.
unsafe fn name() -> String {
    let all = r32(PLAYERS);
    let me = if all == 0 { 0 } else { r32(all + 0x24) };
    let profile = if me == 0 { 0 } else { r32(me + 0x84) };
    let name = if profile != 0 { profile + 0xac } else { r32(PLAYER) };
    if name == 0 { String::new() } else { string(name, 32) }
}
#[unsafe(no_mangle)]
unsafe fn f_0072a2c7(c: &mut Cpu) {
    o_0072a2c7(c);
    closed();
}
fn closed() {
    PICKED.store(0, Relaxed);
    if OPEN.swap(false, Relaxed) { joining::close(); }
}
/// The game's own words for a level and a mode, as hashes. The names are those in its
/// files, which all players have in common.
unsafe fn words() -> joining::Words {
    let m = r32(MATCH);
    let table = |at: u32, size: u32| { let (first, n) = (r32(m + at), r32(m + at + 4)); (0..n.min(100)).map(move |i| first + i * size) };
    let maps: Vec<(u32, u32)> = table(0x54, 0x30).map(|l| (play::hash(&string(l, 32)), r32(l + 0x20))).collect();
    let modes: Vec<(u32, u32)> = table(0x60, 0xc).map(|t| (r32(t), r32(t + 4))).collect();
    let nothing = r32(NOTHING);
    Arc::new(move |g| {
        let find = |all: &[(u32, u32)], name: &str| { let h = play::hash(name); all.iter().find(|w| w.0 == h).map(|w| w.1) };
        let mode = find(&modes, &g.mode).unwrap_or_else(|| play::hash(if g.mode.eq_ignore_ascii_case("campaign") { "goodcampaign" } else { "instantaction" }));
        match &*g.map {
            // The game's own texts "Waiting..." and "Unknown", and nothing for the mode.
            joining::NOT_OPEN => Some([0, nothing, 0xcc45_c48b]),
            joining::UNKNOWN => Some([0, nothing, 0x8497_0deb]),
            // Without a level the list shows "Lobby".
            "" => Some([mode, nothing, nothing]),
            // A level that is not here cannot be played.
            map => Some([mode, play::hash(map), find(&maps, map)?]),
        }
    })
}

/// The list asks who is there: by itself while it is empty, and when the player wants
/// to see what is new.
#[unsafe(no_mangle)]
unsafe fn f_00729cdb(c: &mut Cpu) {
    let by_hand = r32(c.esp) == 0x72_adaa;
    o_00729cdb(c);
    if by_hand && OPEN.load(Relaxed) { joining::refresh(); }
}

/// While its list is empty the game asks all the time by itself, and switches "Refresh"
/// off. But he may have copied an invite only now.
unsafe fn of_use(c: &mut Cpu) { call(c, f_0073d6da, |c| c.eax = r32(MENUS), &[0, 1]); }
#[unsafe(no_mangle)]
unsafe fn f_0072a13c(c: &mut Cpu) {
    o_0072a13c(c);
    if OPEN.load(Relaxed) { of_use(c); }
}
/// What happens on the page (ecx); 7 is "Refresh".
#[unsafe(no_mangle)]
unsafe fn f_0072ad37(c: &mut Cpu) {
    let empty = r8(c.ecx + 0xe6) != 0;
    if r32(c.esp + 4) == 7 && empty && OPEN.load(Relaxed) { joining::refresh(); }
    o_0072ad37(c);
}

/// The entries of the search: +08 the clock in the answer, +0c when that came; the time
/// between them is what the list shows. +1c the address.
unsafe fn entries(search: u32) -> impl Iterator<Item = u32> {
    let end = search + 0x40;
    let mut entry = r32(end);
    (0..64).map_while(move |_| { let now = entry; (now != end && now != 0).then(|| { entry = r32(now); now }) })
}
unsafe fn search() -> u32 { let network = r32(NETWORK); if network == 0 { 0 } else { r32(r32(network + 0xc) + 8) } }
/// The rows are made anew from the entries. By their clocks a delay would be wrong by up
/// to two pictures.
#[unsafe(no_mangle)]
unsafe fn f_0072a6fe(c: &mut Cpu) {
    let search = if OPEN.load(Relaxed) { search() } else { 0 };
    if search != 0 { for e in entries(search) { w32(e + 8, r32(e + 0xc).wrapping_sub(joining::delay(r32(e + 0x1c).into()))); } }
    o_0072a6fe(c)
}

/// The player has picked a row of the page (eax). The game would knock at once; it has
/// to wait until there is a connection and a place.
#[unsafe(no_mangle)]
unsafe fn f_0072a36c(c: &mut Cpu) {
    if !OPEN.load(Relaxed) { return o_0072a36c(c); }
    let (rows, row) = (r32(c.eax + 0xf0), r32(c.eax + 0xc8));
    let some = row < r32(c.eax + 0xf4);
    c.esp += 4;
    if !awake() || !some { return; }
    let address = r32(rows + row * 0xc8 + 0xbc);
    PICKED.store(address, Relaxed);
    joining::pick(address.into());
    // At once: as long as there is a box the list gets no keys.
    show(c, CONNECTING, 0);
}
/// There is a place: now the game may knock. The list may have changed meanwhile, so
/// it gets a row of its own, with an address and a port where it looks for them.
unsafe fn go(c: &mut Cpu, page: u32, address: Ipv4Addr) {
    static ROW: [AtomicU32; 0x32] = [const { AtomicU32::new(0) }; 0x32];
    ROW[0xbc / 4].store(address.into(), Relaxed);
    ROW[0xc0 / 4].store(2350, Relaxed);
    let (rows, row) = (r32(page + 0xf0), r32(page + 0xc8));
    w32(page + 0xf0, ROW.as_ptr() as u32);
    w32(page + 0xc8, 0);
    call(c, o_0072a36c, |c| c.eax = page, &[]);
    w32(page + 0xf0, rows);
    w32(page + 0xc8, row);
}

/// For a moment nothing is picked: the key that closes a box would do it right after that.
/// The least it lasts, and how much longer after each press in it: a worn key or a
/// quick finger presses more than once.
static REST: Mutex<Option<Instant>> = Mutex::new(None);
const MOMENT: Duration = Duration::from_millis(400);
const AGAIN: Duration = Duration::from_millis(300);
fn rest(time: Duration) {
    let mut rest = REST.lock().unwrap();
    *rest = (*rest).max(Some(Instant::now() + time));
}
fn awake() -> bool {
    let awake = REST.lock().unwrap().is_none_or(|t| t < Instant::now());
    if !awake { rest(AGAIN); }
    awake
}

// ---- the game's box ----

/// "Connecting..." with "Disconnect"; and the reason why there is no connection, with
/// "Continue".
const CONNECTING: u32 = 0;
const REFUSED: u32 = 9;
/// A reason that the game does not have.
const OWN: u32 = 7;
static MESSAGE: Mutex<&str> = Mutex::new("");
/// Since when it is there.
static SINCE: Mutex<Option<Instant>> = Mutex::new(None);

unsafe fn show(c: &mut Cpu, kind: u32, reason: u32) {
    static REQUEST: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
    let (boxes, request) = (r32(BOXES), REQUEST.as_ptr() as u32);
    if boxes == 0 { return; }
    call(c, f_004042b7, |c| c.ecx = request, &[]);
    w32(request + 8, kind);
    w32(request + 0x10, reason);
    call(c, f_00722340, |c| c.eax = boxes, &[request, 1]);
}
pub(super) unsafe fn message(c: &mut Cpu, text: &'static str) {
    *MESSAGE.lock().unwrap() = text;
    *SINCE.lock().unwrap() = Some(Instant::now());
    show(c, REFUSED, OWN);
}
/// The words for a reason (eax) go into the box (ecx). After this PC has left by itself the game
/// would say that the connection was lost: he reads why instead.
#[unsafe(no_mangle)]
unsafe fn f_00720b11(c: &mut Cpu) {
    let text = if c.eax == OWN { *MESSAGE.lock().unwrap() } else { joining::left().unwrap_or("") };
    if text.is_empty() { return o_00720b11(c); }
    if c.eax != OWN { conquest_runtime::log(format!("joining: the box says: {text}")); }
    for (i, u) in text.encode_utf16().chain([0]).enumerate() { w16(c.ecx + 0x10c + 2 * i as u32, u); }
    c.esp += 4;
}
/// A button of the box (eax): 4 is its first one, 5 the one to go back.
#[unsafe(no_mangle)]
unsafe fn f_007224e3(c: &mut Cpu) {
    let boxes = c.eax;
    // The second press of a double click on a game must not close what he is to read.
    if c.ecx == 4 && OPEN.load(Relaxed) && SINCE.lock().unwrap().is_some_and(|t| t.elapsed().as_millis() < 500) {
        c.esp += 4;
        return;
    }
    if c.ecx == 5 && r8(boxes + 0x84) != 0 && r32(boxes + 0x88) == 3 && PICKED.swap(0, Relaxed) != 0 {
        // "Disconnect", but the game has not begun yet to connect. So it is enough to
        // close the box, as "Continue" does with the other kind, and the list is there.
        joining::cancel();
        w32(boxes + 0x88, 0);
        c.ecx = 4;
    } else if c.ecx == 5 && r8(boxes + 0x84) != 0 && r32(boxes + 0x88) == 3 && OPEN.load(Relaxed) {
        // The game is connecting already: it gives that up in its own way, which ends at the
        // page "Multiplayer". From there he comes back to where he was.
        *LEFT.lock().unwrap() = Some(Instant::now());
    }
    o_007224e3(c);
}
/// When he pressed "Disconnect" while the game itself was connecting.
static LEFT: Mutex<Option<Instant>> = Mutex::new(None);
/// The way back to the list: the same pages as if he had opened it himself.
unsafe fn back_to_the_list(c: &mut Cpu, menus: u32) {
    let mut left = LEFT.lock().unwrap();
    let Some(since) = *left else { return };
    if since.elapsed().as_secs() >= 5 || mode() == Mode::Off { *left = None; return; }
    if menus == 0 || r32(menus + 0xa0) != r32(menus + 0xf0 + 4 * MULTIPLAYER) { return; }
    let boxes = r32(BOXES);
    if boxes == 0 || r32(boxes + 0x98c) != !0 { return; }
    // One has to be drawn (+1b) and the other not any more: a page that is still open would not begin anew.
    let open = |n: u32| { let page = r32(r32(menus + 0x10) + 4 * n); page != 0 && r8(page + 0x1b) != 0 };
    if !open(MULTIPLAYER) || open(LIST) { return; }
    *left = None;
    drop(left);
    // "Multiplayer" forgets which kind of game it was; choosing "Online Game" there says it (008cd781).
    let m = r32(MATCH);
    for (at, to) in [(0x450, 1), (0x446, 0), (0x447, 1)] { w8(m + at, to); }
    for page in [ONLINE, LIST] { call(c, f_0073de27, |c| c.esi = menus, &[page]); }
}

/// Runs once per step of the game, with the menus as in a level.
pub unsafe fn step(c: &mut Cpu) {
    let menus = r32(MENUS);
    back_to_the_list(c, menus);
    if !OPEN.load(Relaxed) { return; }
    // When a match begins the menus end without closing their pages.
    if menus == 0 || r32(menus + 0xa0) != r32(menus + 0xf0 + 4 * LIST) { return closed(); }
    let page = r32(r32(menus + 0x10) + 4 * LIST);
    if page == 0 { return closed(); }
    let boxes = r32(BOXES);
    let boxed = boxes != 0 && r32(boxes + 0x98c) != !0;
    if boxed { rest(MOMENT); }
    // "Refresh" has no key.
    static DOWN: AtomicBool = AtomicBool::new(false);
    let input = r32(INPUT);
    let down = input != 0 && play::special(input, F5).is_some_and(|at| r8(input + 0x4318 + at) != 0);
    if !DOWN.swap(down, Relaxed) && down && !boxed { joining::refresh(); }
    // Another game comes into the chosen row: that is not the one he means.
    static CHOSEN: Mutex<(u32, u32)> = Mutex::new((0, 0));
    let row = r32(page + 0xc8);
    let now = (row, if row < r32(page + 0xf4) { r32(r32(page + 0xf0) + row * 0xc8 + 0xbc) } else { 0 });
    let last = std::mem::replace(&mut *CHOSEN.lock().unwrap(), now);
    if last.0 == now.0 && last.1 != now.1 && last.1 != 0 { rest(MOMENT); }
    let news = joining::news(!boxed);
    let search = search();
    if search != 0 {
        if news.ask { call(c, f_00926c3c, |_| {}, &[search]); }
        // The game keeps whoever has answered once: it throws out the old ones five seconds
        // after a question, and it asks only while its list is empty.
        for e in entries(search) {
            if news.gone.contains(&r32(e + 0x1c).into()) {
                w32(e + 0xc, r32(e + 0xc).wrapping_sub(10_000));
                w32(search + 0x50, 1);
            }
        }
    }
    match news.answer {
        Some(answer) if PICKED.swap(0, Relaxed) != 0 => match answer { Answer::In(a) => go(c, page, a), Answer::Failed(why) => message(c, why) },
        _ => if let Some(text) = news.message { message(c, text) },
    }
}
