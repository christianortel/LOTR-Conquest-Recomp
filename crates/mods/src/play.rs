//! Plays input from a script, to test without a hand on the keyboard:
//! `CONQUEST_PLAY="5 UIAccept, 7 KeyLJoyU 1.5, 9 mouse 300 0 2"` presses the
//! key or mouse button of an action after 5 seconds, holds another one for 1.5
//! seconds, and moves the mouse by 300 counts per second to the right for 2.
//! `9 F5` presses that key, which no action has.
//! `12 size 1920 1080` chooses another resolution, as the options menu does,
//! and `12 size 1920 1080 1` the same in exclusive full screen (only with
//! `CONQUEST_SHOW=1`). `20 close`
//! closes the window, at any time: also during films and while a level loads.
//! `8 playstation` and `8 xbox`: as if the controller were of that kind.
//! It goes into the game's input samples, not into Windows, so it reaches no
//! other program. The log tells what the game made of it.

use conquest_cpu::*;
use std::sync::Mutex;
use std::time::{Duration, Instant};

struct Step { from: f32, to: f32, action: u32, name: String, speed: (f32, f32), seen: Vec<(u8, u32)>, sums: [f64; 5], frames: u32 }
struct Script { start: Instant, last: Instant, steps: Vec<Step> }
/// Resolutions to choose: when, width, height and whether in full screen.
static SIZES: Mutex<Vec<(Instant, u32, u32, bool)>> = Mutex::new(Vec::new());
static SCRIPT: Mutex<Option<Script>> = Mutex::new(None);

/// The game's hash of a name: CRC-32, highest bit first, of its lower case.
pub fn hash(name: &str) -> u32 {
    !name.to_ascii_lowercase().bytes().fold(!0, |c, b| (0..8).fold(c ^ (b as u32) << 24, |c, _| c << 1 ^ if c >> 31 != 0 { 0x04c1_1db7 } else { 0 }))
}

pub fn load() {
    let Ok(text) = std::env::var("CONQUEST_PLAY") else { return };
    let steps = text.split(',').filter_map(|line| {
        let mut w = line.split_whitespace();
        let from: f32 = w.next()?.parse().ok()?;
        let name = w.next()?.to_string();
        let n: Vec<f32> = w.map_while(|v| v.parse().ok()).collect();
        let at = |i: usize, other: f32| n.get(i).copied().unwrap_or(other);
        if name == "close" {
            // Only a thread of its own gets to it whatever the game is doing.
            std::thread::spawn(move || { std::thread::sleep(Duration::from_secs_f32(from)); conquest_runtime::screen::close_window() });
            return None;
        }
        if name == "xbox" || name == "playstation" {
            let is = name == "playstation";
            std::thread::spawn(move || { std::thread::sleep(Duration::from_secs_f32(from)); conquest_runtime::controller::pretend(is) });
            return None;
        }
        if name == "size" {
            SIZES.lock().unwrap().push((Instant::now() + Duration::from_secs_f32(from), *n.first()? as u32, *n.get(1)? as u32, at(2, 0.0) != 0.0));
            return None;
        }
        let (speed, time) = if name == "mouse" { ((at(0, 0.0), at(1, 0.0)), at(2, 1.0)) } else { ((0.0, 0.0), at(0, 0.1)) };
        Some(Step { from, to: from + time, action: hash(&name), name, speed, seen: vec![], sums: [0.0; 5], frames: 0 })
    }).collect();
    *SCRIPT.lock().unwrap() = Some(Script { start: Instant::now(), last: Instant::now(), steps });
}

unsafe extern "Rust" {
    fn f_0070506b(c: &mut Cpu);
}
/// Chooses a resolution when its time has come: (settings, width, refresh
/// rate, windowed), height in eax, vertical sync in dl.
pub unsafe fn resize(c: &mut Cpu) {
    static LOOK: Mutex<Option<Instant>> = Mutex::new(None);
    let now = Instant::now();
    if LOOK.lock().unwrap().take_if(|t| *t < now).is_some() { conquest_runtime::log(conquest_runtime::screen::describe_window()); }
    let mut sizes = SIZES.lock().unwrap();
    let Some(n) = sizes.iter().position(|s| s.0 < now) else { return };
    let (_, w, h, full) = sizes.remove(n);
    // Full screen would take the monitor away from whoever works at it.
    let full = full && !conquest_runtime::screen::unseen();
    conquest_runtime::log(format!("choosing {w} x {h}{}; now {}", if full { " in full screen" } else { "" }, conquest_runtime::screen::describe_window()));
    // Without a refresh rate the game chooses a window. Its settings have none
    // before the options menu was open; it takes the best one if this is not there.
    let rate = match r32(0xd0_17f8) { 0 => 144, rate => rate };
    let saved = super::Saved::of(c);
    (c.eax, c.edx) = (h, r8(0xd1_7d38) as u32);
    for v in [!full as u32, rate, w, 0xd0_17f0, 0x7d_a360] { super::push(c, v); }
    f_0070506b(c);
    saved.restore(c);
    *LOOK.lock().unwrap() = Some(now + Duration::from_secs(1));
}

/// Adds the script's keys to all unread input samples, as the game's own input
/// thread takes some too, and its movement to the newest.
pub unsafe fn press(manager: u32, player: u32) {
    let mut script = SCRIPT.lock().unwrap();
    let Some(script) = &mut *script else { return };
    let (now, dt) = (script.start.elapsed().as_secs_f32(), script.last.elapsed().as_secs_f32());
    script.last = Instant::now();
    let (read, write) = (r32(manager + 0x21d8), r32(manager + 0x21dc));
    let unread = if r8(manager + 0x21e4) != 0 { 20 } else { (write + 20 - read) % 20 };
    if player == 0 || unread == 0 { return; }
    let samples = (1..=unread).map(|n| manager + 0xb8 + (write + 20 - n) % 20 * 0x1a8);
    let newest = manager + 0xb8 + (write + 19) % 20 * 0x1a8;
    for s in script.steps.iter().filter(|s| (s.from..s.to).contains(&now)) {
        if s.name == "mouse" {
            wf32(newest + 0x19c, rf32(newest + 0x19c) + s.speed.0 * dt);
            wf32(newest + 0x1a0, rf32(newest + 0x1a0) + s.speed.1 * dt);
        } else if let Some(at) = f_key(&s.name).and_then(|code| special(manager, code)) {
            samples.clone().for_each(|s| w8(s + at, 0xff));
        } else if let Some(name) = s.name.strip_prefix("pad:") {
            // The first controller's buttons, as if it were there.
            let found = super::entries(player + 0x10).find(|&e| r8(e + 4) == 3 && r32(e) == hash(name));
            if let Some(e) = found { samples.clone().for_each(|s| w8(s + 0x120 + r32(e + 8), 0xff)); }
        } else if let Some(e) = find(player, s.action) {
            let code = r32(e + 8);
            let at = match r8(e + 4) { 2 => Some(0x184 + code), _ if code < 0x100 => Some(code), _ => special(manager, code) };
            if let Some(at) = at { samples.clone().for_each(|s| w8(s + at, 0xff)); }
        }
    }
}
/// Notes the game's view of the script's actions, once each has ended.
pub unsafe fn observe(manager: u32, player: u32) {
    let mut script = SCRIPT.lock().unwrap();
    let Some(script) = &mut *script else { return };
    if player == 0 { return; }
    let now = script.start.elapsed().as_secs_f32();
    for s in &mut script.steps {
        if now < s.from || s.frames == u32::MAX { continue; }
        if now > s.to + 0.3 {
            let text = if s.name == "mouse" {
                let n = s.frames.max(1) as f64;
                format!("average speed {:.1} {:.1} counts per second, as a stick {:.4} {:.4}, over {} frames", s.sums[0] / n, s.sums[1] / n, s.sums[2] / n, s.sums[3] / n, s.frames)
            } else {
                let state = |s: u8| match s { 0 => "released", 1 => "up", 2 => "pressed", 3 => "held", _ => "?" };
                if s.seen.is_empty() { if s.name.starts_with("pad:") { "done" } else { "has no key" }.into() } else { s.seen.iter().map(|&(v, n)| format!("{} {n}x", state(v))).collect::<Vec<_>>().join(", ") }
            };
            conquest_runtime::log(format!("play {} after {} s: {text}", s.name, s.from));
            s.frames = u32::MAX;
            continue;
        }
        if s.name == "mouse" {
            if now >= s.to { continue; }
            let stick = |minus: u32, plus: u32| super::entries(player + 0x38).filter(|&e| r8(e + 4) == 2).map(|e| match r32(e + 8) { c if c == plus => rf32(e + 0x10), c if c == minus => -rf32(e + 0x10), _ => 0.0 }).sum::<f32>();
            for (sum, v) in s.sums.iter_mut().zip([rf32(manager + 0x44b4), rf32(manager + 0x44b8), stick(8, 9), stick(10, 11)]) { *sum += v as f64; }
            s.frames += 1;
        } else if let Some(e) = find(player, s.action) {
            let state = r8(e + 0xc);
            match s.seen.last_mut() { Some(last) if last.0 == state => last.1 += 1, _ => s.seen.push((state, 1)) }
        }
    }
}

/// The action's entry in the keyboard table, or else in the mouse table.
unsafe fn find(player: u32, action: u32) -> Option<u32> {
    [(0x60, 1), (0x38, 2)].into_iter().find_map(|(map, kind)| super::entries(player + map).find(|&e| r32(e) == action && r8(e + 4) == kind))
}
/// F1 to F12.
fn f_key(name: &str) -> Option<u32> { name.strip_prefix('F')?.parse::<u32>().ok().filter(|n| (1..=12).contains(n)).map(|n| 0xf002 + n) }
/// Place of a key without a character, from the game's search tree.
pub unsafe fn special(manager: u32, code: u32) -> Option<u32> {
    let mut node = r32(manager + 0x5568);
    while node != 0 {
        let key = r32(node + 0x10);
        if key == code { return Some(0x100 + r32(node + 0x14)); }
        node = r32(node + if code < key { 4 } else { 8 });
    }
    None
}
