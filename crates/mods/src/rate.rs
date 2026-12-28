//! Steps per second of a network match.
//!
//! In a match one step of the game is one picture, and all copies take steps of the same length:
//! the original's ran at 10 to 30 per second, 25 as delivered. Here the host chooses up to 144,
//! as many as its screen shows, and tells the guests in every packet, as the original does. When
//! the host or a guest cannot keep up, the host takes fewer; see `Watch`.
//!
//! The packets keep their format. Their field for the rate has room for -1 to 30, and the numbers
//! below 10 were never sent: here they stand for the rates in `HIGH`. A guest without this file
//! takes such a number for 10, the host sees him give ten commands per second and goes to 25.
//! With `match_rate` up to 30 nothing here has any effect.

use crate::WORLD;
use conquest_cpu::{x87::F80, *};
use core::arch::x86::{_mm_cvtss_f32, _mm_set_ss};
use conquest_runtime::{graphics, log, screen, settings::settings};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

unsafe extern "Rust" {
    fn o_0089e566(c: &mut Cpu);
    fn o_0089e49c(c: &mut Cpu);
    fn o_0089e534(c: &mut Cpu);
    fn o_0090640f(c: &mut Cpu);
    fn o_007d77a2(c: &mut Cpu);
    fn o_00680bd1(c: &mut Cpu);
    fn o_006817f3(c: &mut Cpu);
    fn o_00401f0f(c: &mut Cpu);
    fn o_0089b835(c: &mut Cpu);
    fn o_007a2925(c: &mut Cpu);
    fn o_0077f6fa(c: &mut Cpu);
    fn o_007d46a0(c: &mut Cpu);
    fn o_0040765f(c: &mut Cpu);
    fn o_004074ef(c: &mut Cpu);
    fn o_004081c9(c: &mut Cpu);
    fn o_0087c148(c: &mut Cpu);
    fn o_00860634(c: &mut Cpu);
    fn o_0040ddce(c: &mut Cpu);
    fn o_0081a2f1(c: &mut Cpu);
}

/// Steps per second of the match, -1 outside of one.
const RATE: u32 = 0xa3_e83c;
/// How often the host tells a guest the state of the world: four levels of (times per second,
/// bytes), of which the connection takes the third as long as it copes.
const SNAPSHOTS: u32 = 0x9b_bd80;
/// The original's highest. Up to here everything goes on as in the original.
const THIRTY: u32 = 30;
/// As delivered.
const ORIGINAL: u32 = 25;
/// Below 30 the original's numbers, for a PC that cannot do more.
const LOW: [u32; 4] = [15, 20, 25, 30];
/// Sent as 0 to 8.
const HIGH: [u32; 9] = [36, 40, 48, 60, 72, 90, 100, 120, 144];
/// Whether this copy is the host of a match.
static HOST: AtomicBool = AtomicBool::new(false);

fn code(rate: u32) -> u32 { HIGH.iter().position(|&h| h == rate).map_or(rate, |i| i as u32) }
fn rate_of(code: u32) -> Option<u32> { HIGH.get(code as usize).copied() }
/// The highest rate that is no more than this.
fn at_most(rate: f32) -> u32 { LOW.into_iter().chain(HIGH).rev().find(|&h| h as f32 <= rate).unwrap_or(LOW[0]) }
fn next(rate: u32) -> u32 { LOW.into_iter().chain(HIGH).find(|&h| h > rate).unwrap_or(rate) }

/// The most this host wants: what its screen shows, or the player's own number.
fn wanted() -> u32 {
    let own = settings().match_rate;
    if (1..=THIRTY).contains(&own) { return own; }
    // A screen of "144 Hz" may say 143.
    let most = if own != 0 { own } else { (screen::desktop().2 + 1).max(60) };
    at_most(if settings().fps_limit == 0 { most } else { most.min(settings().fps_limit) } as f32)
}

pub unsafe fn prepare() {
    // Two lower levels are for a connection that loses packets; the second was 15.
    unsafe { snapshots(ORIGINAL) }
}

/// Sets the rate (eax).
#[unsafe(no_mangle)]
unsafe fn f_0089e566(c: &mut Cpu) {
    let new = match r32(c.esp) {
        0x71_9cee => rate_of(c.eax),                                                 // from the host's packet
        0x71_c605 => { HOST.store(true, Relaxed); *WATCH.lock().unwrap() = None; Some(wanted()).filter(|&n| n != ORIGINAL) } // a new match, this copy is the host
        _ => { HOST.store(false, Relaxed); None }                                     // a guest, until the first packet
    };
    let Some(new) = new else { return o_0089e566(c) };
    if r32(RATE) != new { log(format!("the match runs at {new} steps per second")) }
    w32(RATE, new);
    c.esp += 4;
}
/// Microseconds per step (eax: rate). The guest asks with the number from the packet.
#[unsafe(no_mangle)]
unsafe fn f_0089e49c(c: &mut Cpu) {
    if r32(c.esp) == 0x71_9cf3 { if let Some(rate) = rate_of(c.eax) { c.eax = rate } }
    o_0089e49c(c)
}
/// Writes a number of a limited range ([esp+4]) into a packet; here only the rate is of interest.
#[unsafe(no_mangle)]
unsafe fn f_0090640f(c: &mut Cpu) {
    if r32(c.esp) == 0x71_9ea6 { w32(c.esp + 4, code(r32(c.esp + 4))) }
    o_0090640f(c)
}

/// The clocks go on, once per frame before anything else. The only time to change the rate: the
/// packets of a frame count the time in steps of the length it began with.
#[unsafe(no_mangle)]
unsafe fn f_0089e534(c: &mut Cpu) {
    let rate = r32(RATE) as i32;
    graphics::STEPS.store(rate.max(0) as u32, Relaxed);
    if rate > 0 && HOST.load(Relaxed) && wanted() > THIRTY { watch(rate as u32) }
    o_0089e534(c);
    w32(TURN, if r32(RATE) as i32 > THIRTY as i32 && HOST.load(Relaxed) { (1.0 / ORIGINAL as f32).to_bits() } else { r32(0xcd_8934) })
}

// ---- who keeps up ----
/// The clock of a match counts steps. If the host makes fewer than it should, everybody plays in
/// slow motion; if a guest does, he sees his own character jump. So the host counts both, two
/// seconds at a time. After two bad spells it takes the rate that all did reach, and tries the
/// next higher one after a while: 10 seconds, then twice as long after every failure. As long as
/// going up works, the next comes after two good spells.
struct Watch { since: Instant, last: Instant, steps: u32, guests: Vec<(u32, u16, u32)>, bad: u32, reached: f32, good: Instant, wait: u32, tried: Option<Instant>, tens: u32, old: bool, hitch: bool, rising: bool }
static WATCH: Mutex<Option<Watch>> = Mutex::new(None);
const SPELL: Duration = Duration::from_secs(2);

/// The guests who play: the player's address and the number of commands that came, a 16-bit count.
unsafe fn guests() -> Vec<(u32, u16)> {
    let table = r32(0xcd_7f20);
    if table == 0 || r32(WORLD) == 0 { return Vec::new(); }
    (0..16).map(|i| r32(table + 0x24 + 4 * i)).filter(|&p| p != 0 && r32(p + 0x1c88) == 0).filter(|&p| {
        let state = r32(p + 0x1c90);
        state == 0 || r32(state + 8) == 0xc
    }).map(|p| (p, r16(p + 0x90 + 0x1812))).collect()
}

unsafe fn watch(rate: u32) {
    let now = Instant::now();
    let all = guests();
    let mut watch = WATCH.lock().unwrap();
    let w = watch.get_or_insert_with(|| Watch { since: now, last: now, steps: 0, guests: Vec::new(), bad: 0, reached: 0.0, good: now, wait: 10, tried: None, tens: 0, old: false, hitch: true, rising: false });
    w.hitch |= now - w.last > Duration::from_millis(400) || r32(WORLD) == 0; // a level is loaded
    w.last = now;
    w.steps += 1;
    for &(player, count) in &all {
        match w.guests.iter_mut().find(|g| g.0 == player) {
            Some(g) => { g.2 += count.wrapping_sub(g.1) as u32; g.1 = count }
            None => w.guests.push((player, count, 0)),
        }
    }
    w.guests.retain(|g| all.iter().any(|a| a.0 == g.0));
    let passed = now - w.since;
    if passed < SPELL { return; }
    let seconds = passed.as_secs_f32();
    let own = w.steps as f32 / seconds;
    // A guest who gives hardly any commands is loading, or gone.
    let mut each: Vec<f32> = w.guests.iter().map(|g| g.2 as f32 / seconds).filter(|&n| n > 5.0).collect();
    (w.since, w.steps) = (now, 0);
    for g in &mut w.guests { g.2 = 0 }
    snapshots(rate);
    if std::mem::take(&mut w.hitch) { (w.bad, w.tens, w.good) = (0, 0, now); return; }
    // Three times in a row, or it is only a guest whose computer stutters.
    w.tens = if rate > THIRTY && each.iter().any(|n| (9.4..10.6).contains(n)) && own > 20.0 { w.tens + 1 } else { 0 };
    w.old |= w.tens > 2;
    each.sort_by(f32::total_cmp);
    // Below 60 steps a single slow guest among many holds nobody back.
    let slowest = each.first().copied().unwrap_or(f32::MAX);
    let most = each.get(each.len() / 4).copied().unwrap_or(f32::MAX);
    let guest = if w.old { slowest } else { slowest.max(most.min(60.0)) };
    let reached = own.min(guest);
    if reached < 0.93 * rate as f32 && rate > LOW[0] {
        w.bad += 1;
        w.reached = if w.bad == 1 { reached } else { w.reached.max(reached) };
        w.good = now;
        if !w.old && (w.bad < 2 || w.tens > 0) { return; }
        if w.old && rate <= ORIGINAL { return; }
        let lower = if w.old { ORIGINAL } else { at_most(w.reached * 1.02).min(at_most(rate as f32 - 1.0)) };
        // Failed soon after going up: longer until the next try.
        w.wait = if w.tried.take().is_some_and(|t| now - t < Duration::from_secs(30)) { (w.wait * 2).min(600) } else { 10 };
        let who = if w.old { "a guest has an older version".to_string() } else { format!("the host reaches {own:.0}, the slowest guest {:.0}", if slowest == f32::MAX { 0.0 } else { slowest }) };
        log(format!("the match runs at {lower} steps per second instead of {rate}: {who}"));
        (w.bad, w.rising) = (0, false);
        w32(RATE, lower);
    } else {
        w.bad = 0;
        if rate < wanted() && !w.old && now - w.good > if w.rising { SPELL * 3 / 2 } else { Duration::from_secs(w.wait as u64) } {
            let higher = next(rate).min(wanted());
            log(format!("the match runs at {higher} steps per second instead of {rate}: everybody keeps up"));
            (w.tried, w.good, w.rising) = (Some(now), now, true);
            w32(RATE, higher);
        }
    }
}

/// The original told every guest the state of the world once per step, 25 times per second in up to
/// 500 bytes. So it stays, about: at most 40 times, a whole number of steps apart. More would not be
/// smoother (see `f_00680bd1`), only more to send.
unsafe fn snapshots(rate: u32) {
    // From 60 on by the patch at 006809e1: with every step, as in the original.
    let (second, times) = if rate <= THIRTY { (15.0, 60.0) } else { (20.0, rate as f32 / rate.div_ceil(40) as f32 * 1.01) };
    if rf32(SNAPSHOTS + 16) == times { return; }
    for (level, times) in [(1, second), (2, times), (3, times)] {
        let bytes = r32(SNAPSHOTS + 8 * level + 4);
        conquest_runtime::set_constant(SNAPSHOTS + 8 * level, f64::from_bits((bytes as u64) << 32 | times.to_bits() as u64));
    }
}

/// How far behind a guest shows the others (delay: eax + 0x50, time between two states of the world: xmm1).
/// He remembers four states and shows what lies between two of them. The original's delay is two
/// states and two steps behind the last one. With a state per step that is before the oldest, which
/// he then shows as it is; with fewer he would stand still in between and jump. Two states behind the
/// last is the middle of the four.
#[unsafe(no_mangle)]
unsafe fn f_00680bd1(c: &mut Cpu) {
    let (all, rate) = (c.eax, r32(RATE) as i32);
    o_00680bd1(c);
    if rate > THIRTY as i32 { wf32(all + 0x50, (rf32(all + 0x50) - 2.0 / rate as f32).max(0.0)) }
}

/// A thing of the host at a guest: the time that he shows of it.
#[derive(Clone, Copy)]
struct Shown { clock: f64, time: f64, last: f64, wait: f64, room: f64, way: f64 }
static SHOWN: Mutex<Option<HashMap<u32, Shown>>> = Mutex::new(None);
/// How far behind a state that has just come at most, in seconds: four of the original's steps, where
/// it was three.
const LATEST: f64 = 4.0 / ORIGINAL as f64;

impl Shown {
    const NEW: Shown = Shown { clock: 0.0, time: f64::NAN, last: f64::NAN, wait: 0.0, room: f64::MAX, way: 0.0 };
    /// The next step, all in seconds. `delay`: the one for all things. `states`: the times of those
    /// remembered, the oldest first, at least two.
    fn next(&mut self, clock: f64, step: f64, delay: f64, states: &[f64]) -> f64 {
        let (oldest, before, last) = (states[0], states[states.len() - 2], states[states.len() - 1]);
        if last != self.last {
            // How long this one was on its way, how old the one before had become, and the room this
            // one leaves. Of the last two the worst counts, and is forgotten after a while.
            let (way, wait) = (clock - last, self.clock - self.last);
            if !(0.0..0.4).contains(&wait) {
                // One that rested sets out late, not in the middle of his way.
                let time = if wait.is_nan() { wait } else { last - step - LATEST };
                *self = Shown { time, way, ..Shown::NEW };
            }
            else {
                self.wait = wait.max(self.wait + (wait - self.wait) * 0.02);
                self.way += (way - self.way) * 0.05;
            }
            let room = if states.len() < 4 { f64::MAX } else { clock - oldest };
            self.room = room.min(self.room + (room - self.room) * 0.1);
            self.last = last;
        }
        self.clock = clock;
        let aim = clock - (self.wait + step).max(delay).min(self.room - step).min(self.way + LATEST);
        let time = self.time + step;
        self.time = if (aim - time).abs() < 0.15 { time + (aim - time).clamp(-0.1 * step, 0.2 * step) } else { aim };
        self.time = self.time.min(last + 0.2 * (last - before)).max(oldest);
        self.time
    }
}

/// A thing (esi) of the host is shown to a guest as it was at the time [esp+4]: the clock minus one
/// delay for all. But a packet has no room for thirty soldiers, so each of them is told less often
/// than there are packets: where that delay was too short he stood still and jumped, up to several
/// times per second. In the original it was five steps long, and one picture showed one packet.
#[unsafe(no_mangle)]
unsafe fn f_006817f3(c: &mut Cpu) {
    let (thing, first, end) = (c.esi, r16(c.esi + 0x2c), r16(c.esi + 0x2e));
    let count = end.wrapping_sub(first) as usize;
    // (From elsewhere: a new thing at once, as its first state says.)
    if r32(c.esp) == 0x68_0e9c && r32(RATE) as i32 > THIRTY as i32 && (2..=4).contains(&count) {
        let mut states = [0.0; 4];
        for (i, s) in states.iter_mut().enumerate() { *s = rf32(thing + 0x1c + 4 * (first as u32 + i as u32 & 3)) as f64 }
        let (delay, step) = (rf32(c.edi + 0x50) as f64, rf32(0xcd_8934) as f64);
        let clock = rf32(c.esp + 4) as f64 + delay;
        let mut shown = SHOWN.lock().unwrap();
        let shown = shown.get_or_insert_with(HashMap::new);
        if shown.len() > 1000 { shown.retain(|_, s| (0.0..5.0).contains(&(clock - s.clock))) }
        let time = shown.entry(thing).or_insert(Shown::NEW).next(clock, step, delay, &states[..count]);
        wf32(c.esp + 4, time as f32);
    }
    o_006817f3(c);
}

/// The host runs one command of a guest per step. If more than two wait, the one it runs included,
/// the original makes one of all but the last, and the guest is set back by the others' way. Two
/// steps were 80 ms; here about 45 ms may wait, and only what is beyond that is put together. As
/// what waits comes late, one is saved whenever two were to spare for two seconds.
/// ([esp+4]: the player's commands)
#[unsafe(no_mangle)]
unsafe fn f_007d77a2(c: &mut Cpu) {
    let queue = r32(c.esp + 4);
    let (first, end) = (r16(queue + 0x1810), r16(queue + 0x1812));
    let waiting = end.wrapping_sub(first);
    let most = ((r32(RATE) as i32).clamp(0, 144) as u16 * 45 + 500) / 1000;
    let spare = SPARE.lock().unwrap().iter_mut().find(|s| s.0 == queue).is_some_and(|s| std::mem::take(&mut s.3));
    if most < 3 { return o_007d77a2(c); }
    let most = if spare { most.min(waiting.saturating_sub(1)).max(2) } else { most };
    if waiting <= most {
        c.esp += 8;
        return;
    }
    w16(queue + 0x1812, first.wrapping_add(waiting - most + 2));
    o_007d77a2(c);
    w16(queue + 0x1812, end);
}

/// By player's commands: the fewest that waited in this spell, its steps so far, whether to save one.
static SPARE: Mutex<Vec<(u32, u16, u32, bool)>> = Mutex::new(Vec::new());
/// A step of the host takes the next of these commands; called by `line.rs`.
pub unsafe fn taken(commands: u32) {
    let rate = r32(RATE) as i32;
    if rate > THIRTY as i32 {
        let waiting = r16(commands + 0x1812).wrapping_sub(r16(commands + 0x1810));
        let mut all = SPARE.lock().unwrap();
        if all.len() > 64 { all.clear() } // players of matches long ago
        let s = match all.iter().position(|s| s.0 == commands) { Some(i) => &mut all[i], None => { all.push((commands, u16::MAX, 0, false)); all.last_mut().unwrap() } };
        (s.1, s.2) = (s.1.min(waiting), s.2 + 1);
        if s.2 >= 2 * rate as u32 { *s = (s.0, u16::MAX, 0, s.1 > 2) }
    }
}

/// Waits for the end of a step ([esp+4]: milliseconds since its start, a byte whether to wait). The
/// original sleeps whole milliseconds, which makes steps of 7 ms uneven.
#[unsafe(no_mangle)]
unsafe fn f_00401f0f(c: &mut Cpu) {
    if r32(RATE) as i32 <= THIRTY as i32 { return o_00401f0f(c); }
    let wait = r32(c.esp + 4);
    let started = r32(0xcd_88b0) as u64 | (r32(0xcd_88b4) as u64) << 32;
    let ms = rf32(wait);
    if r8(wait + 4) != 0 && ms > 0.0 && ms < 1000.0 { graphics::wait_until(started, ms) }
    c.esp += 8;
}

/// The cameras go on. In a match the mouse's speed is its way in this step divided by the length of
/// the step, but the original's cameras multiply it with the real time of the last picture: a
/// picture that took three times as long turned the view nine times as far. Here both are the step.
#[unsafe(no_mangle)]
unsafe fn f_0089b835(c: &mut Cpu) {
    let real = r32(0xcd_88f4);
    if r32(RATE) as i32 > 0 { w32(0xcd_88f4, r32(0xcd_8934)) }
    o_0089b835(c);
    w32(0xcd_88f4, real);
}

// ---- soldiers ----
/// When the soldiers decided last, by the clock of the match in microseconds.
static DECIDED: Mutex<u64> = Mutex::new(0);
/// Whether that was in the last step.
static NEW: AtomicBool = AtomicBool::new(true);
/// How many steps there are until the next time, this one included.
static LEFT: AtomicU32 = AtomicU32::new(1);
/// By soldier: the way he faces, and whether he turns by himself in this step.
static FACES: Mutex<Vec<(u32, f32, bool)>> = Mutex::new(Vec::new());
/// The length of a step for `f_0077f6fa`, at the end of the game's data where nothing else is. The
/// one of the match must not change meanwhile: the physics read it in their own thread.
const TURN: u32 = 0xe9_5ff0;
const PAUSE: u64 = 1_000_000 / ORIGINAL as u64;

/// Whether they decide in this step: the nearest one to every 40 ms, on average exactly that. In
/// another match or after a long break at once.
fn decide(last: &mut u64, now: u64, step: u64) -> bool {
    let since = match now.checked_sub(*last) { Some(n) if n < 250_000 => n, _ => PAUSE };
    if since + step / 2 < PAUSE { return false; }
    *last = if since < 2 * PAUSE { now - since + PAUSE } else { now };
    true
}

/// How many steps later that is the case again, if they decided at `now`.
fn until(last: u64, now: u64, step: u64) -> u32 { ((last + PAUSE - step / 2).saturating_sub(now).div_ceil(step.max(1)) as u32).max(1) }

/// All that the computer's soldiers see, plan and decide; only the host does it. Each of them has
/// its turn once per step, so with short steps they decided faster than in the original: more blows,
/// and slower ways. They keep the original's pace, and in between do what they decided last.
#[unsafe(no_mangle)]
unsafe fn f_007a2925(c: &mut Cpu) {
    if r32(RATE) as i32 <= THIRTY as i32 { return o_007a2925(c); }
    let now = r32(0xcd_8918) as u64 | (r32(0xcd_891c) as u64) << 32;
    let step = r32(0xcd_8920) as u64;
    let mut decided = DECIDED.lock().unwrap();
    if !decide(&mut decided, now, step) {
        NEW.store(false, Relaxed);
        LEFT.store(LEFT.load(Relaxed).max(2) - 1, Relaxed);
        // The living soldiers of both sides are counted anew in every step; who is too many leaves.
        w32(0xcd_7efc, 0);
        w32(0xcd_7f00, 0);
        c.esp += 4;
        return;
    }
    NEW.store(true, Relaxed);
    LEFT.store(until(*decided, now, step), Relaxed);
    drop(decided);
    // The only length of a step that is asked for in there: the real one, in microseconds, says how
    // many soldiers have their turn.
    let real = r32(0xcd_88e0);
    w32(0xcd_88e0, PAUSE as u32);
    o_007a2925(c);
    w32(0xcd_88e0, real);
}

/// A soldier (ecx) turns what was decided into a direction, a speed and pressed buttons: once after
/// every decision, as in the original. Turning covers a share of what is left in every step, so
/// with short steps it was over sooner. In between his body goes on by the length of the step; a
/// button that was just pressed is held, and one just let go is up.
#[unsafe(no_mangle)]
unsafe fn f_0077f6fa(c: &mut Cpu) {
    if r32(RATE) as i32 <= THIRTY as i32 || !HOST.load(Relaxed) { return o_0077f6fa(c); }
    let command = r32(c.ecx + 0xc);
    {
        let mut faces = FACES.lock().unwrap();
        match faces.iter_mut().find(|f| f.0 == command) { Some(f) => f.2 = true, None => { if faces.len() > 512 { faces.clear() } faces.push((command, rf32(command + 0x80), true)) } }
    }
    if NEW.load(Relaxed) { return o_0077f6fa(c); }
    let buttons = command + 0x13c;
    for i in 0..32 {
        let at = buttons + 4 * i;
        match r32(at) { 2 => w32(at, 3), 0 => w32(at, 1), _ => () }
    }
    c.esp += 4;
}

/// Where a body faces ([eax+40h], an angle), as a direction for [esp+4]. A soldier may turn a lot at
/// once; in the original that was one picture. Here it takes the steps until he decides again, so
/// that he turns as evenly as he goes. By then he faces where he would without this.
#[unsafe(no_mangle)]
unsafe fn f_007d46a0(c: &mut Cpu) {
    let at = c.eax + 0x40;
    let angle = rf32(at);
    if r32(c.esp) == 0x7d_63b8 {
        let mut faces = FACES.lock().unwrap();
        if let Some(i) = faces.iter().position(|f| f.0 == c.eax - 0x40) {
            if std::mem::take(&mut faces[i].2) {
                faces[i].1 = turned(faces[i].1, angle, LEFT.load(Relaxed));
                wf32(at, faces[i].1);
            } else { faces.swap_remove(i); }
        }
    }
    o_007d46a0(c);
    wf32(at, angle);
}
/// One of `left` steps from one angle to another, the short way round.
fn turned(from: f32, to: f32, left: u32) -> f32 {
    use core::f32::consts::{PI, TAU};
    let rest = (to - from + PI).rem_euclid(TAU) - PI;
    if rest.is_finite() { to - rest * (1.0 - 1.0 / left.max(1) as f32) } else { to }
}

// ---- animations ----
// In a match the original rounds how far a character's animations are after every step, to what
// the packets can carry, so that the host and the character's player go on from the same numbers.
// Short steps get lost in that: the clock of a state counts in units of 29 ms, and with less than
// half a unit per step it stands still. Characters then never got out of the state they are born
// in and could not strike. Above 30 only what is sent is rounded.

/// The unit of the clock of a state, in seconds.
const UNIT: f32 = 15.0 / 511.0;
/// By state machine: the state, its clock after the last step, and how much that added.
static CLOCKS: Mutex<Vec<(u32, u16, f32, f32)>> = Mutex::new(Vec::new());

/// What a state's clock goes on in one step, if it would go on `seconds` with a true clock. In
/// the original a step of 40 ms counts as one unit, 29 ms, so all that waits for this clock
/// takes a third longer than in the campaign. It stays so: the same fight at every rate.
fn on(seconds: f32, step: f32) -> f32 {
    let steps = 1.0 / ORIGINAL as f32 / step;
    (seconds * steps / UNIT).round() * UNIT / steps
}

/// Rounds a number from 0 to 1 (xmm1) to a number of steps ([esp+4]); used for how far
/// animations are and how much they count.
#[unsafe(no_mangle)]
unsafe fn f_0040765f(c: &mut Cpu) {
    if r32(RATE) as i32 <= THIRTY as i32 { return o_0040765f(c); }
    let mut way = _mm_cvtss_f32(c.xmm[1]).clamp(0.0, 1.0);
    // The clock of one animation (esi), if it runs by itself and is not set by something else.
    if r32(c.esp) == 0x87_e201 && r32(c.esi + 8) == r32(0xcd_8928) {
        let length = rf32(r32(c.esi + 0xc) + 8) - rf32(r32(c.esi + 0xc) + 4);
        let turns = r16(c.esi + 4).wrapping_sub(r16(c.esp + 8 + 0x2c)) as i16;
        way = pace(rf32(c.esp + 8 + 0x10) / length, way, turns, 1.0 / ORIGINAL as f32 / rf32(0xcd_8934));
    }
    c.fpush(F80::from_f64(way as f64));
    c.esp += 8;
}
/// How far an animation is after a step, 0 to 1. In the original its way in a step of 40 ms is
/// rounded to 511ths, up to some per cent more or less than it should be. All animations have
/// their own pace by that, and with it how fast somebody runs and how long a blow takes. So the
/// step here gets its share of that rounded way. (`steps`: how many of them make 40 ms)
fn pace(before: f32, after: f32, turns: i16, steps: f32) -> f32 {
    let more = after - before + turns as f32;
    if !(0..3).contains(&turns) || !(more > 0.0 && more * steps < 1.0) || !(1.0..20.0).contains(&steps) || (turns == 0 && after >= 1.0) { return after; }
    let more = (more * steps * 511.0).round() / 511.0 / steps;
    (before + more - turns as f32).clamp(0.0, 1.0)
}
/// Where one animation goes over into another, their shares come nearer to what they shall be by
/// a part of the rest in every step: `speed` * its length. Many small parts are less than a large one.
fn part(speed: f32, step: f32, steps: f32) -> f32 {
    let original = (speed * step * steps).clamp(0.0, 1.0);
    1.0 - (1.0 - original).powf(1.0 / steps)
}
/// A number of an animation (eax becomes its address less 4).
#[unsafe(no_mangle)]
unsafe fn f_004074ef(c: &mut Cpu) {
    let shares = r32(c.esp) == 0x88_1545 && r32(RATE) as i32 > THIRTY as i32;
    o_004074ef(c);
    if !shares { return; }
    let (speed, step, steps) = (rf32(c.eax + 4), rf32(c.ebp + 0xc), 1.0 / ORIGINAL as f32 / rf32(0xcd_8934));
    if !(speed > 0.0 && step > 0.0 && (1.0..20.0).contains(&steps)) { return; }
    thread_local! { static NUMBER: std::cell::Cell<[f32; 2]> = const { std::cell::Cell::new([0.0; 2]) }; }
    NUMBER.with(|n| { n.set([0.0, part(speed, step, steps) / step]); c.eax = n.as_ptr() as u32 });
}

/// The same for 0 to [eax]. Here only for the clock of a state (ebx: the state machine).
#[unsafe(no_mangle)]
unsafe fn f_004081c9(c: &mut Cpu) {
    let step = rf32(0xcd_8934);
    if r32(c.esp) != 0x87_ce9b || r32(RATE) as i32 <= THIRTY as i32 || step <= 0.0 { return o_004081c9(c); }
    let (before, after) = (rf32(c.ebx + 0x90), rf32(c.esp + 4));
    let more = on(after - before, step);
    let clock = (before + more).clamp(0.0, 15.0);
    let new = (c.ebx, r16(c.ebx + 0x8c), clock, more);
    let mut clocks = CLOCKS.lock().unwrap();
    match clocks.iter_mut().find(|k| k.0 == c.ebx) { Some(k) => *k = new, None => { if clocks.len() > 512 { clocks.clear() } clocks.push(new) } }
    c.fpush(F80::from_f64(clock as f64));
    c.esp += 8;
}
/// A state machine (esi) gets what the host says (edi: state, its clock, ...). The guest then plays
/// the commands again that the host did not know yet. The clock from the packet is off by up to
/// half a unit, more than a step: what a state does at a certain time would happen twice or not
/// at all. So his own clock stays, or moves only as far as the packet asks for.
#[unsafe(no_mangle)]
unsafe fn f_0087c148(c: &mut Cpu) {
    let (at, from) = (c.esi, c.edi);
    // The machine itself is already set back.
    let own = if r32(RATE) as i32 > THIRTY as i32 && !HOST.load(Relaxed) {
        CLOCKS.lock().unwrap().iter().find(|k| k.0 == at && k.1 == r16(from)).and_then(|k| kept(k.2, rf32(from + 4), k.3, again()))
    } else { None };
    o_0087c148(c);
    if let Some(own) = own { wf32(at + 0x90, own) }
}
/// The clock before the steps that are played again, as near to the player's own as the packet
/// allows; none if it is another visit of the same state.
fn kept(own: f32, sent: f32, more: f32, again: u32) -> Option<f32> {
    let then = own - more * again as f32;
    ((then - sent).abs() < 3.0 * UNIT).then(|| then.clamp(sent - UNIT / 2.0, sent + UNIT / 2.0).max(0.0))
}
/// How many commands this copy's player will play again: all that wait for the host's answer but the newest.
unsafe fn again() -> u32 {
    let table = r32(0xcd_7f20);
    let me = if table == 0 { 0 } else { r32(table + 0x64) };
    if me == 0 { return 0; }
    (r16(me + 0x18a2).wrapping_sub(r16(me + 0x18a0)) as u32).saturating_sub(1)
}

// ---- jumps ----
// A jump begins with two steps at full speed before gravity counts, however long a step is: 80 ms
// at 25 per second, 14 ms at 144. The same jump went up 1.14 m at 25, but 0.82 m at 144.

/// How high a jump of this speed gets.
fn jump(speed: f32, gravity: f32, step: f32) -> f32 {
    let (mut speed, mut up) = (speed, 2.0 * speed * step);
    loop {
        speed -= gravity * step;
        if speed <= 0.0 { return up; }
        up += speed * step;
    }
}
/// The speed for a jump as high as one at 25 steps per second with speed `v`.
fn leap(v: f32, gravity: f32, step: f32) -> f32 {
    let high = jump(v, gravity, 1.0 / ORIGINAL as f32);
    let (mut low, mut fast) = (v, v + 3.0 * gravity / ORIGINAL as f32);
    for _ in 0..20 {
        let middle = (low + fast) / 2.0;
        if jump(middle, gravity, step) < high { low = middle } else { fast = middle }
    }
    low
}
/// A jump begins (ecx: +0xc its height; [esp+4]: +0x2c steps so far; [esp+8]: +0xa0 gravity).
#[unsafe(no_mangle)]
unsafe fn f_00860634(c: &mut Cpu) {
    let (state, rate) = (c.ecx, r32(RATE) as i32);
    let input = r32(c.esp + 8);
    let gravity = (0..3).map(|i| rf32(input + 0xa0 + 4 * i).powi(2)).sum::<f32>().sqrt();
    let height = rf32(state + 0xc);
    if rate <= THIRTY as i32 || r32(r32(c.esp + 4) + 0x2c) != 0 || !(1.0..200.0).contains(&gravity) || !(0.01..50.0).contains(&height.abs()) { return o_00860634(c); }
    let v = leap((2.0 * gravity * height.abs()).sqrt(), gravity, 1.0 / rate as f32);
    wf32(state + 0xc, v * v / (2.0 * gravity));
    o_00860634(c);
    wf32(state + 0xc, height);
}

/// A character's movement in this step (esi: its state, edi: its surroundings).
///
/// On the ground its speed is set anew in every step, and the pull of the earth during one step is
/// added. The ground stops that part, but in the solver four fifths of the speed lost in it go on
/// along the ground. With 40 ms that makes everybody 0.05 to 0.15 m/s faster than he is asked to
/// be, on a flat field; with 7 ms almost nothing. So on the ground the pull stays that of 40 ms.
/// It also is what holds him there: he follows a slope, slides, or stands as before.
#[unsafe(no_mangle)]
unsafe fn f_0040ddce(c: &mut Cpu) {
    let (from, state, around) = (r32(c.esp), c.esi, c.edi);
    o_0040ddce(c);
    if from != 0x86_c8ef || r32(RATE) as i32 <= THIRTY as i32 || r32(state + 0x10) != 0 { return; }
    let more = 1.0 / ORIGINAL as f32 / rf32(around + 0x78);
    if !(1.0..20.0).contains(&more) { return; }
    // Only the addition that follows still reads it.
    for at in [0xa0, 0xa4, 0xa8] { wf32(around + at, rf32(around + at) * more) }
}

// ---- blows ----
/// By blow of a guest's soldier: when it last forgot whom it had hit, and who that was.
static FORGOTTEN: Mutex<Vec<(u32, f32, Vec<u32>)>> = Mutex::new(Vec::new());
/// Events of a blow. A whirl is several in one: before each the first ones are forgotten.
const FORGET: u32 = 0xcd0d_3cb9;

/// What an animation says about a blow (ecx: the blow, [esp+4]: what). Between "whoever was hit may be
/// hit again" and the next hit of a whirl there are 24 ms. After a hit the attacker stands still for a
/// moment, and with the soldier of a guest the host is one step late in that: in the original 40 ms, so
/// every other hit of a guest's whirl came before the word that allows it, and did nothing. With
/// short steps he would hit more often than there. So the word counts one step of the original later.
#[unsafe(no_mangle)]
unsafe fn f_0081a2f1(c: &mut Cpu) {
    let (blow, event) = (c.ecx, r32(r32(c.esp + 4) + 0x28));
    if r32(RATE) as i32 <= THIRTY as i32 || !HOST.load(Relaxed) || !of_guest(r32(blow + 0x10)) { return o_0081a2f1(c); }
    let (now, count, list) = (rf32(0xcd_8930), blow + 0xa0, blow + 0x20);
    let mut forgotten = FORGOTTEN.lock().unwrap();
    if event == FORGET {
        let hit: Vec<u32> = (0..r32(count).min(32)).map(|i| r32(list + 4 * i)).collect();
        forgotten.retain(|f| f.0 != blow && (0.0..1.0).contains(&(now - f.1)));
        if !hit.is_empty() { forgotten.push((blow, now, hit)) }
        drop(forgotten);
        return o_0081a2f1(c);
    }
    let still = |f: &&(u32, f32, Vec<u32>)| f.0 == blow && r32(count) == 0 && (0.0..1.0 / ORIGINAL as f32).contains(&(now - f.1));
    let hit = forgotten.iter().find(still).map(|f| f.2.clone());
    drop(forgotten);
    let Some(hit) = hit else { return o_0081a2f1(c) };
    for (i, &who) in hit.iter().enumerate() { w32(list + 4 * i as u32, who) }
    w32(count, hit.len() as u32);
    o_0081a2f1(c);
    // Who is hit now counts as well until the word does.
    let all: Vec<u32> = (0..r32(count).min(32)).map(|i| r32(list + 4 * i)).collect();
    if let Some(f) = FORGOTTEN.lock().unwrap().iter_mut().find(|f| f.0 == blow) { f.2 = all }
    w32(count, 0);
}
/// Whether a creature belongs to a player from another PC.
unsafe fn of_guest(creature: u32) -> bool {
    let (players, owner) = (r32(0xcd_7f20), if creature == 0 { return false } else { r32(creature + 0x958) });
    if players == 0 || owner >> 16 >= 16 { return false; }
    let player = r32(players + 0x24 + 4 * (owner >> 16));
    player != 0 && r32(player + 0x1c40) == owner && r32(player + 0x1c88) == 0
}

/// For `CONQUEST_CHECK=1`: every rate through the field of a packet and back, and the commands that
/// are put together when too many wait.
pub unsafe fn check(c: &mut Cpu) {
    let (mut cases, mut wrong) = (0, 0);
    let mut expect = |what: String, got: [u32; 3], want: [u32; 3]| {
        cases += 1;
        if got != want { wrong += 1; log(format!("rate: {what} gives {got:?} instead of {want:?}")) }
    };
    let before = r32(RATE);
    let mut call = |f: unsafe fn(&mut Cpu), from: u32, eax: u32, args: &[u32]| -> u32 {
        let saved = crate::Saved::of(c);
        for &a in args.iter().rev() { crate::push(c, a) }
        crate::push(c, from);
        c.eax = eax;
        f(c);
        let r = c.eax;
        saved.restore(c);
        r
    };
    for rate in (10..=30).chain(HIGH) {
        let sent = code(rate);
        call(f_0089e566, 0x71_9cee, sent, &[]);
        expect(format!("{rate} steps per second"), [r32(RATE), call(f_0089e49c, 0x71_9cf3, sent, &[]), (sent <= 30) as u32], [rate, 1_000_000 / rate, 1]);
    }
    #[repr(align(16))]
    struct Commands([u32; 0x640]);
    for (rate, waiting, stay) in [(144, 9, 6), (144, 7, 6), (144, 6, 6), (60, 5, 3), (60, 3, 3), (25, 4, 2), (25, 3, 2)] {
        let mut queue = Box::new(Commands([0; 0x640]));
        let at = queue.0.as_mut_ptr() as u32;
        w32(RATE, rate);
        let first = 30u16; // over the end of the ring
        for i in 0..waiting { w32(at + 0x10 + ((first + i) as u32 % 32) * 0xc0 + 0x68, 1 << i) }
        w16(at + 0x1810, first);
        w16(at + 0x1812, first + waiting);
        call(f_007d77a2, 0x7d_79f7, 0, &[at]);
        let now = r16(at + 0x1810);
        let put_together = (1 << (waiting - stay + 1)) - 1;
        expect(format!("{waiting} commands at {rate} per second"), [r16(at + 0x1812).wrapping_sub(now) as u32, r16(at + 0x1812) as u32, r32(at + 0x10 + (now as u32 % 32) * 0xc0 + 0x68)], [stay as u32, (first + waiting) as u32, put_together]);
    }
    // How often the soldiers decide in ten seconds.
    for rate in HIGH {
        let (mut last, step) = (0, 1_000_000 / rate as u64);
        // ... and whether each time was foreseen, and a soldier has turned by then.
        let (mut times, mut next, mut wrong, mut faces) = (0, 0, 0, 3.0);
        for i in 0..10 * rate as u64 {
            let now = 5_000_000 + i * step;
            if decide(&mut last, now, step) {
                wrong += (i != next || (faces - 3.0f32 - times as f32).abs() > 1e-3 * times as f32) as u32;
                times += 1;
                next = i + until(last, now, step) as u64;
            }
            faces = turned(faces, 3.0 + times as f32, (next - i) as u32);
        }
        expect(format!("{times} decisions at {rate} per second"), [(249..=251).contains(&times) as u32, wrong, 0], [1, 0, 0]);
    }
    // A soldier walks on evenly at a guest although every seventh packet, and then two in a row,
    // had no room for him: the steps out of ten seconds that are too short or too long, and how
    // late he is shown at most, in steps of the original.
    for rate in HIGH {
        let (step, every) = (1.0 / rate as f64, rate.div_ceil(40));
        let (mut shown, mut states, mut before, mut uneven, mut late) = (Shown::NEW, Vec::new(), 0.0, 0, 0.0f64);
        for i in 0..14 * rate {
            let clock = 7.0 + i as f64 * step;
            if i % every == 0 && ![0, 7, 8].contains(&(i / every % 15)) {
                if states.len() == 4 { states.remove(0); }
                states.push(clock);
            }
            if states.len() < 2 { continue; }
            let time = shown.next(clock, step, 2.0 * every as f64 * step, &states);
            if i > 4 * rate {
                uneven += !(0.89..1.21).contains(&((time - before) / step)) as u32;
                late = late.max(clock - time);
            }
            before = time;
        }
        expect(format!("others at {rate} per second, {:.0} ms late", late * 1000.0), [uneven, (late * ORIGINAL as f64 - 0.01).ceil() as u32 / 6, 0], [0; 3]);
    }
    // An animation's way and a state's clock after a second.
    for rate in [25, 72, 144] {
        w32(RATE, rate);
        let step = rf32(0xcd_8934);
        wf32(0xcd_8934, 1.0 / rate as f32);
        let mut state = Commands([0; 0x640]);
        let at = state.0.as_mut_ptr() as u32;
        let units = [511f32.to_bits(), 9, 0];
        let (mut way, range) = (0f32, [15f32.to_bits(), 511f32.to_bits(), 9]);
        for _ in 0..rate {
            let saved = crate::Saved::of(c);
            crate::push(c, units.as_ptr() as u32);
            crate::push(c, 0);
            c.xmm[1] = _mm_set_ss(way + 0.2 / rate as f32);
            f_0040765f(c);
            way = c.st(0).to_f64() as f32;
            c.fpop();
            crate::push(c, (rf32(at + 0x90) + 1.0 / rate as f32).to_bits());
            crate::push(c, 0x87_ce9b);
            c.eax = range.as_ptr() as u32;
            c.ebx = at;
            f_004081c9(c);
            wf32(at + 0x90, c.st(0).to_f64() as f32);
            c.fpop();
            saved.restore(c);
        }
        wf32(0xcd_8934, step);
        expect(format!("a second of animation at {rate} per second"), [(way * 50.0).round() as u32, (rf32(at + 0x90) * 1000.0).round() as u32, 0], [10, 734, 0]);
    }
    CLOCKS.lock().unwrap().clear();
    w32(RATE, before);
    log(format!("rate: {cases} cases, {wrong} not as expected"));
}
