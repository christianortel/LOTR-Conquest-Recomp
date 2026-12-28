//! A scene inside a level that ends for the host before it has begun for a guest.

use super::online::call;
use conquest_cpu::*;
use std::sync::Mutex;
use std::time::Instant;

unsafe extern "Rust" {
    fn f_00744ff2(c: &mut Cpu);
    fn f_00744d98(c: &mut Cpu);
}

/// States of a player's HUD, +2Ch: choosing a class, playing, watching a scene.
const CLASS: u32 = 1;
const PLAYS: u32 = 5;
const SCENE: u32 = 7;

/// Runs once per step of the game. A guest's HUD does what the host says: when a scene
/// begins, the guest asks for the state "scene" (008152d7), but only the host ends it, once
/// its own copy of the scene is over (00826a75). If that was already so when the
/// question came, nobody did: the guest looked through the scene's camera until the level's
/// end. Here the guest asks by himself for what the original gives a player alone. +41h of
/// the HUD is 1 as long as the scene runs, +15Ch of the player's camera is 2.
pub unsafe fn step(c: &mut Cpu) {
    static SINCE: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut since = SINCE.lock().unwrap();
    let Some((hud, player)) = left_behind() else { *since = None; return };
    let (start, asked) = since.get_or_insert_with(|| (Instant::now(), false));
    let creature = object(r32(player + 0x1c94));
    let alive = creature != 0 && rf32(creature + 0x1ac) > 0.0;
    let next = if alive { PLAYS } else { CLASS };
    let waited = start.elapsed().as_millis();
    if waited >= 500 && !*asked {
        *asked = true;
        conquest_runtime::log(format!("a scene is over that the host had ended before: asking for state {next}"));
        call(c, f_00744ff2, |c| c.ecx = hud, &[next]);
    } else if waited >= 2500 {
        // The host already has this state for him and sees no reason to send it.
        *since = None;
        call(c, f_00744d98, |c| c.edi = hud, &[next]);
    }
}

/// The HUD of the guest here, and himself, if it shows a scene that is over.
unsafe fn left_behind() -> Option<(u32, u32)> {
    let session = r32(0xcd_8038);
    let players = r32(0xcd_7f20);
    if session == 0 || players == 0 || r32(0xcd_7f88) == 0 { return None; }
    let parts = r32(session + 0xc);
    if parts == 0 || r32(parts) != 0 || r32(parts + 4) == 0 { return None; }
    let player = (0..16).map(|n| r32(players + 0x24 + 4 * n)).find(|&p| p != 0 && r32(p + 0x1c88) != 0)?;
    let hud = r32(player + 0x84);
    if hud == 0 || r32(hud + 0x2c) != SCENE || r8(hud + 0x41) != 0 { return None; }
    let camera = object(r32(player + 0x1c9c));
    (camera != 0 && r32(camera + 0x15c) != 2).then_some((hud, player))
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
