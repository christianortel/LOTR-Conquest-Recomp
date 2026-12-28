//! A broken line to another player in a LAN game.

use conquest_cpu::*;
use conquest_runtime::log;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

unsafe extern "Rust" {
    fn o_007d773b(c: &mut Cpu);
    fn o_00840848(c: &mut Cpu);
    fn o_007f61f1(c: &mut Cpu);
    fn o_007f4fc1(c: &mut Cpu);
}

/// Seconds without a new command after which a guest lets go of everything.
const SILENCE: f32 = 0.5;

/// The host takes a player's next command (edx: the player's commands), once per step of the match.
/// Without a new one the original repeats the last one for as long as the line is broken, up to
/// 15 s: a guest who was walking walks on, off a cliff too. Here he lets go of sticks and buttons
/// after half a second, as his own copy does for him after 31 commands without an answer
/// (007d7a2d); only the direction he looks in stays.
#[unsafe(no_mangle)]
unsafe fn f_007d773b(c: &mut Cpu) {
    static SILENT: Mutex<BTreeMap<u32, f32>> = Mutex::new(BTreeMap::new());
    let commands = c.edx;
    let waiting = r16(commands + 0x1812) != r16(commands + 0x1810);
    let local = r32(r32(commands + 0x18fc) + 0x1c88) != 0;
    if !local {
        let mut silent = SILENT.lock().unwrap();
        let time = silent.entry(commands).or_default();
        *time = if waiting { 0.0 } else { *time + rf32(0xcd_8934) };
        if *time > SILENCE {
            // The command in use: two sticks, 128 actions, 2 x 32 buttons.
            for at in [0x00, 0x04, 0x08, 0x0c, 0x68, 0x6c, 0x70, 0x74, 0x78, 0x7c] { w32(commands + 0x1830 + at, 0) }
        }
    }
    crate::rate::taken(commands);
    o_007d773b(c)
}

// ---- a new life while the line was broken ----

/// The player whose place keeps its body while the word about an older one is read.
static KEEPS: AtomicU32 = AtomicU32::new(0);

/// A creature (ecx) reads an event. After a break the word that a player's old body has
/// fallen can come later than his new body. The original then empties his place without
/// asking whose it is, and he has none until his next life.
#[unsafe(no_mangle)]
unsafe fn f_00840848(c: &mut Cpu) {
    let before = KEEPS.swap(has_another(c.ecx), Relaxed);
    o_00840848(c);
    KEEPS.store(before, Relaxed);
}
/// The body that a player (eax) moves, from now on: [esp+4], or none.
#[unsafe(no_mangle)]
unsafe fn f_007f61f1(c: &mut Cpu) {
    if keeps(c) { log("a player's new body stays: the word was about the old one"); c.esp += 8; } else { o_007f61f1(c) }
}
/// The same for his own body while he rides.
#[unsafe(no_mangle)]
unsafe fn f_007f4fc1(c: &mut Cpu) {
    if keeps(c) { c.esp += 8; } else { o_007f4fc1(c) }
}
unsafe fn keeps(c: &Cpu) -> bool { c.eax != 0 && c.eax == KEEPS.load(Relaxed) && r32(c.esp + 4) == r32(0xcd_82f8) }

/// At a guest: the player from another PC whom this creature belonged to, if another
/// living one is in his place that is his as well; else 0. A mount he sits on is none.
unsafe fn has_another(creature: u32) -> u32 {
    let (network, players) = (r32(0xcd_8038), r32(0xcd_7f20));
    let parts = if network == 0 { 0 } else { r32(network + 0xc) };
    if creature == 0 || players == 0 || parts == 0 || r32(parts) != 0 || r32(parts + 4) == 0 { return 0; }
    let owner = r32(creature + 0x958);
    if owner >> 16 >= 16 { return 0; }
    let player = r32(players + 0x24 + 4 * (owner >> 16));
    if player == 0 || r32(player + 0x1c40) != owner || r32(player + 0x1c88) != 0 { return 0; }
    let (now, own) = (r32(player + 0x1c94), r32(r32(creature + 0x124) + 0x70));
    if now == own || r32(player + 0x1c98) == own || r32(creature + 0x95c) == now { return 0; }
    let other = object(now);
    if other != 0 && r32(other) == r32(creature) && r32(other + 0x958) == owner && rf32(other + 0x1ac) > 0.0 { player } else { 0 }
}
/// The object of the level with this number (008a3b26), 0 if there is none (any more).
unsafe fn object(number: u32) -> u32 {
    let world = r32(0xcd_7e2c);
    if number == r32(0xcd_82f8) || world == 0 { return 0; }
    let (kind, place) = (number & 0x3_ffff, number >> 18);
    let own = kind == 1;
    let table = r32(world + if own { 0x274 } else { 0x270 });
    if table == 0 { return 0; }
    let entry = table + 12 * place;
    if r32(entry) == if own { place } else { kind } { r32(entry + 8) } else { 0 }
}
