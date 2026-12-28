//! TEST HELPER of mp/fight/duel, not part of the port: goes through the menus,
//! writes what both players look like in this copy's memory into user/table.tsv,
//! and plays through the game's own input samples (keys and mouse counts only).
//! It writes to the game's memory only on the command `poke` (rules of the match).
//!
//! CONQUEST_MENUS="6=UIDpadD,UIAccept 7=UIAccept" : keys for a menu page (hex number); a page named twice: first visit, second visit;
//!   a key with a star is repeated every 1.5 s while the page stays; `wait` waits 1 s.
//! CONQUEST_SIDE=L|R, CONQUEST_CLASS=<presses to the right> : choice in the level. CONQUEST_AUTO=0: no choice by itself.
//! Commands in user/do.txt: "0 bot still|go <distance>|fight <distance>|strafe|hold <action> [distance]", "0 class <n>", "0 poke <path> b|d|f <value>", "0 look".
use conquest_cpu::*;
use conquest_runtime::{log, readable_at};
use std::fmt::Write as _;
use std::io::Write as _;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

struct Key { name: String, until: Instant, ticks: u32 }
#[derive(Default)]
struct Duel {
    keys: Vec<Key>, mouse: (f32, f32), page: u32, page_at: Option<Instant>, next: Option<Instant>, queue: Vec<String>, visits: std::collections::HashMap<u32, usize>,
    hud: u32, sided: bool, right: u32, class: Option<u32>, spawned: u32, was: Vec<(u32, f32, [u32; 4])>, hits: u32, kills: u32, table: Option<std::io::BufWriter<std::fs::File>>, row: Option<Instant>, frames: u32,
    mode: String, near: f32, goal: [f32; 3], prey: (u32, f32, f32), hunted: u32, arg: String, last: [f32; 3], looked: Option<Instant>, turn: f32, turn_until: Option<Instant>, attack: Option<Instant>, n: u32, phase: u32, tick: Option<Instant>, level: bool, aim: bool, shot: Vec<(u32, u32, [f32; 3])>, classed: bool, at: u32, noted: Option<Instant>,
}
static DUEL: Mutex<Option<Duel>> = Mutex::new(None);

fn var(name: &str) -> Option<String> { std::env::var(name).ok() }
unsafe fn ok(at: u32, size: u32) -> bool { at > 0x10000 && at < 0xffff_0000 && at & 3 == 0 && readable_at(at).is_some_and(|end| end - at >= size) }
unsafe fn get(at: u32) -> u32 { if ok(at, 4) { r32(at) } else { 0 } }
unsafe fn resolve(handle: u32) -> u32 {
    let world = get(0xcd_7e2c);
    if world == 0 || handle == 0 || handle == !0 { return 0; }
    let (n, low) = (handle >> 18, handle & 0x3ffff);
    let e = get(world + if low == 1 { 0x274 } else { 0x270 }) + 12 * n;
    if !ok(e, 12) || r32(e) != (if low == 1 { n } else { low }) { return 0; }
    r32(e + 8)
}
unsafe fn is_creature(o: u32) -> bool { ok(o, 0xa60) && r32(o) == 0x9c_c900 }
unsafe fn place(o: u32) -> [f32; 3] {
    let node = get(o + 0x124);
    if !ok(node, 0x50) { return [0.0; 3]; }
    [rf32(node + 0x40), rf32(node + 0x44), rf32(node + 0x48)]
}
fn wrap(a: f32) -> f32 { (a + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI }
unsafe fn text(at: u32) -> String {
    if !ok(at & !3, 24) { return String::new(); }
    (0..20).map(|i| r8(at + i)).take_while(|&b| b != 0).map(|b| if b.is_ascii_graphic() { b as char } else { '_' }).collect()
}
fn unix() -> f64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs_f64() }

struct Player { i: u32, at: u32, local: bool, team: u32, name: String, creature: u32, place: [f32; 3], health: f32, dead: u32, hurt: u32, score: [u32; 3], state: u32, sprint: f32, flags: u32 }
unsafe fn players() -> Vec<Player> {
    let pm = get(0xcd_7f20);
    if pm == 0 || !ok(pm, 0x80) { return vec![]; }
    let level = get(0xcd_7e2c) != 0;
    (0..16).filter_map(|i| {
        let p = r32(pm + 0x24 + 4 * i);
        if !ok(p, 0x1d08) { return None; }
        let mut c = if level { resolve(r32(p + 0x1c94)) } else { 0 };
        if !is_creature(c) { c = 0; }
        let some = c != 0;
        Some(Player { i, at: p, local: r32(p + 0x1c88) != 0, team: r32(p + 0x1ca0), name: if r8(p + 0x1ca4) != 0 { text(p + 0x1ca4) } else { text(get(p + 0x84) + 0xac) }, creature: c,
            place: if some { place(c) } else { [0.0; 3] }, health: if some { rf32(c + 0x1ac) } else { 0.0 }, dead: if some { r8(c + 0x600) as u32 } else { 9 }, hurt: if some { r8(c + 0x601) as u32 } else { 9 },
            score: [r32(p + 0x1cf4), r32(p + 0x1cf8), r32(p + 0x1cfc)], state: if some { r32(c + 0x980) } else { 0 }, sprint: if some { rf32(c + 0x9bc) } else { 0.0 }, flags: if some { r8(c + 0xa5c) as u32 } else { 0 } })
    }).collect()
}

/// The keys and mouse counts per second the helper wants now.
pub fn wants() -> (Vec<u32>, (f32, f32)) {
    let mut d = DUEL.lock().unwrap();
    let Some(d) = d.as_mut() else { return (vec![], (0.0, 0.0)) };
    let now = Instant::now();
    d.keys.retain(|k| k.until > now || k.ticks < 2);
    for k in &mut d.keys { k.ticks += 1; }
    (d.keys.iter().map(|k| crate::play::hash(&k.name)).collect(), d.mouse)
}
impl Duel {
    fn press(&mut self, name: &str, seconds: f32) {
        let until = Instant::now() + Duration::from_secs_f32(seconds);
        if let Some(k) = self.keys.iter_mut().find(|k| k.name == name) { k.until = k.until.max(until) } else { self.keys.push(Key { name: name.into(), until, ticks: 0 }) }
    }
    unsafe fn menus(&mut self, now: Instant) {
        let menus = get(0xcd_800c);
        if !ok(menus, 0x184) { return; }
        let shown = r32(menus + 0xa0);
        let page = (0..0x24).find(|i| r32(menus + 0xf0 + 4 * i) == shown).unwrap_or(if shown == 0 { 1 } else { 0x60 });
        if page != self.page || self.page_at.is_none() {
            (self.page, self.page_at, self.next) = (page, Some(now), Some(now + Duration::from_millis(1200)));
            let goal = var("CONQUEST_MENUS").unwrap_or_default();
            let ways: Vec<&str> = goal.split_whitespace().filter_map(|g| g.split_once('=')).filter(|g| u32::from_str_radix(g.0, 16) == Ok(page)).map(|g| g.1).collect();
            let visit = self.visits.entry(page).or_insert(0);
            self.queue = ways.get(*visit).map_or(vec![], |w| w.split(',').map(String::from).collect());
            *visit += 1;
            log(format!("duel: page {page:x}, visit {visit}, keys {}", self.queue.join(",")));
        }
        if self.next.is_some_and(|t| t > now) || self.queue.is_empty() { return; }
        let key = self.queue[0].clone();
        if let Some(k) = key.strip_suffix('*') { self.press(k, 0.09); self.next = Some(now + Duration::from_millis(1500)); return; }
        if key == "others" { if players().len() < 2 { self.next = Some(now + Duration::from_millis(1500)); } else { self.queue.remove(0); self.next = Some(now + Duration::from_millis(3000)); } return; }
        if let Some(p) = key.strip_prefix("poke:") { self.queue.remove(0); let w: Vec<&str> = p.split(':').collect(); if w.len() == 3 { poke(w[0], w[1], w[2]); } return; }
        self.queue.remove(0);
        if key == "wait" { self.next = Some(now + Duration::from_millis(1000)); return; }
        self.next = Some(now + Duration::from_millis(if key == "UIAccept" { 1200 } else { 500 }));
        self.press(&key, 0.09);
    }
    unsafe fn choose(&mut self, state: u32, now: Instant) {
        if self.next.is_some_and(|t| t > now) || var("CONQUEST_AUTO").is_some_and(|a| a == "0") { return; }
        self.next = Some(now + Duration::from_millis(1100));
        let class = self.class.unwrap_or_else(|| var("CONQUEST_CLASS").and_then(|c| c.parse().ok()).unwrap_or(0));
        let key = match state {
            0 if !self.sided => { self.sided = true; if var("CONQUEST_SIDE").is_some_and(|s| s == "L") { "UIDpadL" } else { "UIDpadR" } }
            0 => { self.sided = false; "UIAccept" }
            1 | 2 if self.right < class && state == 1 && !self.classed => { self.right += 1; self.next = Some(now + Duration::from_millis(500)); "UIDpadR" }
            3 => "UIAccept",
            1 | 2 => { self.classed = true; "UIAccept" }
            _ => return,
        };
        log(format!("duel: HUD state {state}: {key}, class {:x}", get(get(self.at + 8) + 0xf0)));
        self.press(key, 0.1);
    }
    /// Once per game step, before the input is read.
    unsafe fn think(&mut self, player: u32) {
        let now = Instant::now();
        let dt = self.tick.replace(now).map_or(0.0, |t| (now - t).as_secs_f32()).min(0.5);
        self.frames += 1;
        let level = get(crate::WORLD) != 0;
        if level != self.level { self.level = level; log(format!("duel: level {}", if level { "is there" } else { "gone" })); self.keys.clear(); self.was.clear(); (self.hits, self.kills) = (0, 0); self.page_at = None; self.classed = false; }
        self.mouse = (0.0, 0.0);
        if !level { self.menus(now); return; }
        let all = players();
        self.record(&all, now);
        if player == 0 { return; }
        let Some(me) = all.iter().find(|p| p.local) else { return };
        let hud = get(me.at + 0x84);
        let state = if ok(hud, 0x200) { r32(hud + 0x2c) } else { 99 };
        self.at = hud;
        if state != self.hud { log(format!("duel: HUD state {state}")); self.hud = state; self.right = 0; self.next = Some(now + Duration::from_millis(900)); }
        if me.creature == 0 || me.dead != 0 || me.health <= 0.0 { self.keys.retain(|k| k.name.starts_with("UI")); self.choose(state, now); return; }
        if state == 1 || state == 2 || state == 3 { self.choose(state, now); return; }
        if self.mode.is_empty() || self.mode == "still" { return; }
        let goal = match self.mode.as_str() {
            "hunt" => {
                // The nearest living enemy; one that stands much higher or lower counts as farther away.
                let own: Vec<u32> = all.iter().map(|p| p.creature).collect();
                let far = |a: [f32; 3]| ((a[0] - me.place[0]).powi(2) + (a[2] - me.place[2]).powi(2)).sqrt() + 3.0 * (a[1] - me.place[1]).abs();
                let mut best: Option<(f32, u32, [f32; 3], f32)> = None;
                for (o, side, at, health) in crate::camp::figures() { if side as u32 == me.team || side == 0 || side > 2 || own.contains(&o) { continue; } let d = far(at); if best.is_none_or(|b| d < b.0) { best = Some((d, o, at, health)); } }
                let Some((d, o, at, health)) = best else { return };
                if o == self.prey.0 && health < self.prey.1 && d < 6.0 { log(format!("duel {:.3}: enemy {o:x} health {:.0} -> {health:.0}, {d:.1} m from me", unix(), self.prey.1)); }
                else if o != self.prey.0 { if self.prey.0 != 0 && self.prey.2 < 5.0 && self.hunted != self.prey.0 { self.hunted = self.prey.0; log(format!("duel {:.3}: enemy {:x} is gone or farther away, last health {:.0} at {:.1} m", unix(), self.prey.0, self.prey.1, self.prey.2)); } log(format!("duel {:.3}: hunts {o:x} health {health:.0} at {at:.1?}, {d:.1} m", unix())); }
                self.prey = (o, health, d);
                at
            }
            "to" => {
                let d = ((self.goal[0] - me.place[0]).powi(2) + (self.goal[2] - me.place[2]).powi(2)).sqrt();
                if d < self.near { log(format!("duel {:.3}: arrived at {:.1?}, {d:.1} m from {:.1?}", unix(), me.place, self.goal)); self.mode = "still".into(); return; }
                self.goal
            }
            _ => { let Some(foe) = all.iter().find(|p| !p.local && p.creature != 0 && p.health > 0.0 && p.dead == 0) else { return }; foe.place }
        };
        self.fight(me, goal, now, dt);
    }
    unsafe fn fight(&mut self, me: &Player, b: [f32; 3], now: Instant, dt: f32) {
        let a = me.place;
        let flat = ((a[0] - b[0]).powi(2) + (a[2] - b[2]).powi(2)).sqrt();
        // One above the other on a rock is not near: go on until the upper one falls down.
        let far = if self.mode == "to" { flat } else if (a[1] - b[1]).abs() > 1.5 { flat + (a[1] - b[1]).abs() } else { flat };
        let look = [rf32(me.creature + 0x830), rf32(me.creature + 0x838)];
        let yaw = look[0].atan2(look[1]);
        let mut want = (b[0] - a[0]).atan2(b[2] - a[2]);
        if self.turn_until.is_some_and(|t| t > now) { want += self.turn; }
        let error = wrap(want - yaw);
        // Never more than the rest of the way in one step: the picture may be slow.
        let speed = (error.abs() * 4.0).min(4.0).min(error.abs() * 0.7 / dt.max(0.005));
        self.mouse.0 = if error.abs() < 0.03 { 0.0 } else { -error.signum() * speed * 1300.0 };
        self.n += 1;
        // Level the view: look a little down at somebody near.
        let up = rf32(me.creature + 0x834).clamp(-1.0, 1.0).asin();
        // CONQUEST_AIM: at the chest (1.1 m) from the eye (1.85 m), as somebody with a bow does it at close range.
        self.aim = var("CONQUEST_AIM").is_some();
        let goal = if self.aim { ((b[1] + 1.1 - a[1] - 1.85) / flat.max(0.5)).atan().clamp(-1.0, 0.6) } else { ((b[1] - a[1]) / flat.max(1.0)).atan().clamp(-0.6, 0.6) - 0.05 };
        self.mouse.1 = ((up - goal) * 1500.0).clamp(-600.0, 600.0);
        if (up - goal).abs() < 0.05 { self.mouse.1 = 0.0; }
        if self.noted.is_none_or(|t| t.elapsed().as_secs_f32() > 2.0) { self.noted = Some(now); log(format!("duel: {} me {:.1?} foe {:.1?} far {far:.1} yaw {yaw:.2} want {want:.2} up {up:.2} mouse {:.0} {:.0} dt {dt:.3}", self.mode, a, b, self.mouse.0, self.mouse.1)); }
        if far > self.near && error.abs() < 1.2 { self.press("KeyLJoyU", 0.05); }
        if self.looked.is_none_or(|t| t.elapsed().as_secs_f32() > 1.0) {
            let step = ((a[0] - self.last[0]).powi(2) + (a[2] - self.last[2]).powi(2)).sqrt();
            if step < 0.8 && far > self.near + 1.0 {
                self.phase += 1;
                self.turn = [1.3, -1.3, 2.2, -2.2][(self.phase / 2 % 4) as usize];
                self.turn_until = Some(now + Duration::from_millis(1300));
                self.press("Jump", 0.1);
            }
            self.last = a;
            self.looked = Some(now);
        }
        let ready = self.attack.is_none_or(|t| t < now) && error.abs() < 0.5;
        match self.mode.as_str() {
            "fight" | "hunt" if ready && far < self.near.max(2.0) + 1.5 => { self.press("MeleeAttack1", 0.12); self.attack = Some(now + Duration::from_millis(420)); }
            "strafe" => { let k = if (unix() as u64) / 2 % 2 == 0 { "KeyLJoyL" } else { "KeyLJoyR" }; self.press(k, 0.05); }
            "hold" if ready => { let k = self.arg.clone(); self.press(&k, 0.15); self.attack = Some(now + Duration::from_millis(900)); }
            _ => {}
        }
    }
    unsafe fn record(&mut self, all: &[Player], now: Instant) {
        let t = unix();
        for p in all {
            let new = (p.creature, p.health, [p.dead, p.score[0], p.score[1], p.score[2]]);
            while self.was.len() <= p.i as usize { self.was.push((0, 0.0, [0; 4])); }
            let old = std::mem::replace(&mut self.was[p.i as usize], new);
            if old != new { log(format!("duel {t:.3}: player {} {}{} team {} creature {:x} -> {:x}, health {:.1} -> {:.1}, dead {} -> {}, score/kills/deaths {:?} -> {:?}, at {:.2?}", p.i, p.name, if p.local { " (me)" } else { "" }, p.team, old.0, new.0, old.1, new.1, old.2[0], new.2[0], &old.2[1..].iter().map(|&v| v as i32).collect::<Vec<_>>(), &new.2[1..].iter().map(|&v| v as i32).collect::<Vec<_>>(), p.place)); }
        }
        self.logs(t);
        if var("CONQUEST_SHOTS").is_some() { self.shots(t, all); }
        if self.row.is_some_and(|r| r.elapsed().as_millis() < 100) { return; }
        let fps = self.frames as f32 / self.row.map_or(0.1, |r| r.elapsed().as_secs_f32());
        (self.row, self.frames) = (Some(now), 0);
        let f = self.table.get_or_insert_with(|| {
            let mut f = std::io::BufWriter::new(std::fs::File::create(conquest_runtime::user_file("table.tsv")).unwrap());
            let _ = writeln!(f, "unix\tgame\tfps\tphase (host)\tlist of player: index name local team creature x y z health dead hurtable state score kills deaths sprint flags(4 = sprinting)");
            f
        });
        let phase = get(get(get(crate::WORLD) + 0x70) + 0x28) as i32;
        let mut line = format!("{t:.3}\t{:.3}\t{fps:.0}\t{phase}", rf32(0xcd_8930));
        for p in all { let _ = write!(line, "\t{} {} {} {} {:x} {:.3} {:.3} {:.3} {:.2} {} {} {:x} {} {} {} {:.3} {:x}", p.i, if p.name.is_empty() { "?" } else { &p.name }, p.local as u8, p.team, p.creature, p.place[0], p.place[1], p.place[2], p.health, p.dead, p.hurt, p.state, p.score[0] as i32, p.score[1] as i32, p.score[2] as i32, p.sprint, p.flags); }
        let _ = writeln!(f, "{line}");
        let _ = f.flush();
    }
    /// Arrows, bolts and thrown things (class table 9cf070): where each appears and where it was last.
    unsafe fn shots(&mut self, t: f64, all: &[Player]) {
        let world = get(0xcd_7e2c);
        if world == 0 { return; }
        let list = get(world + 0x270);
        if !ok(list, 12 * 1024) { return; }
        let mut now = vec![];
        for i in 0..1024 { let o = r32(list + 12 * i + 8); if ok(o, 0x130) && (r32(o) == 0x9c_f070) { now.push((i, r32(list + 12 * i), place(o))); } }
        let near = |p: [f32; 3]| all.iter().filter(|a| a.creature != 0).map(|a| format!("{} {:.2}/{:+.2}", a.name, ((a.place[0] - p[0]).powi(2) + (a.place[2] - p[2]).powi(2)).sqrt(), p[1] - a.place[1])).collect::<Vec<_>>().join(", ");
        for s in &self.shot { if !now.iter().any(|n| (n.0, n.1) == (s.0, s.1)) { log(format!("duel {t:.3}: SHOT {} ends, last at {:.2?} (across/above: {})", s.0, s.2, near(s.2))); } }
        for s in &now { if !self.shot.iter().any(|n| (n.0, n.1) == (s.0, s.1)) { log(format!("duel {t:.3}: SHOT {} begins at {:.2?} (across/above: {})", s.0, s.2, near(s.2))); } }
        self.shot = now;
    }
    /// The host's own record of every hit and kill between players.
    unsafe fn logs(&mut self, t: f64) {
        let sm = get(0xcd_7f94);
        if !ok(sm, 0x100) || !ok(sm + 0x43d00, 0x18) { return; }
        let who = |e: u32| { let at = sm + 0x2bd0c + e * 0x18; format!("entry {e} player {} kind {} team {}", r32(at + 0xc) as i32, r8(at + 0x14), r8(at + 0x15)) };
        let (h, k) = (r16(sm + 0x43d0c) as u32, r16(sm + 0x43d10) as u32);
        for i in self.hits.max(1)..h { let r = sm + 0xc + i * 0x10; log(format!("duel {t:.3}: HIT {i}: at {} s, attacker {}, victim {}, damage {}, kind {:x}, flags {:x}", r16(r + 2), who(r16(r + 4) as u32), who(r16(r + 6) as u32), r16(r + 8), r8(r + 0xe), r8(r + 0xf))); }
        for i in self.kills.max(1)..k { let r = sm + 0x1b00c + i * 0x10; log(format!("duel {t:.3}: KILL {i}: at {} s, killer {}, victim {}, distance {}, kind {:x}", r16(r + 2), who(r16(r + 4) as u32), who(r16(r + 6) as u32), r16(r + 0xc), r8(r + 0xe))); }
        (self.hits, self.kills) = (h, k);
    }
}
/// Rules of a match only: AI soldiers, limits.
unsafe fn poke(path: &str, kind: &str, value: &str) {
    let (base, last) = path.rsplit_once('+').map_or((None, path), |(b, l)| (Some(b), l));
    let from = match base { Some(b) => match conquest_runtime::value_at(b) { Some(v) => v, None => return }, None => 0 };
    let at = from.wrapping_add(u32::from_str_radix(last, 16).unwrap_or(0));
    if readable_at(at).is_none() { log(format!("duel: cannot poke {path}")); return; }
    let old = r32(at & !3);
    match kind { "b" => w8(at, value.parse().unwrap_or(0)), "f" => wf32(at, value.parse().unwrap_or(0.0)), _ => w32(at, value.parse().unwrap_or(0)) }
    log(format!("duel: poke {at:x} {kind} {value}; the word there {old:x} -> {:x}", r32(at & !3)));
}
pub unsafe fn tick(player: u32) { DUEL.lock().unwrap().get_or_insert_with(Duel::default).think(player); }
/// A command from user/do.txt; false if it is none of the helper's.
pub fn command(w: &[&str]) -> bool {
    let mut d = DUEL.lock().unwrap();
    let d = d.get_or_insert_with(Duel::default);
    let n = |i: usize, o: f32| w.get(i).and_then(|v| v.parse().ok()).unwrap_or(o);
    match w {
        ["bot", mode, ..] => {
            d.mode = mode.to_string();
            if *mode == "to" { d.goal = [n(2, 0.0), n(3, 0.0), n(4, 0.0)]; d.near = n(5, 1.5); d.phase = 0; } else if *mode == "hold" { d.arg = w.get(2).unwrap_or(&"MeleeAttack1").to_string(); d.near = n(3, 1.6); } else { d.near = n(2, 1.6); }
            log(format!("duel {:.3}: now {}", unix(), w[1..].join(" ")));
        }
        ["class", c] => { d.class = c.parse().ok(); d.classed = false; }
        ["poke", path, kind, value] => unsafe { poke(path, kind, value) },
        ["look"] => unsafe { for p in players() { log(format!("duel: player {} {:x} {} local {} team {} creature {:x} at {:.2?} health {} id {:x} handle {:x}", p.i, p.at, p.name, p.local, p.team, p.creature, p.place, p.health, r32(p.at + 0x1c40), r32(p.at + 0x1c94))); } },
        _ => return false,
    }
    true
}
