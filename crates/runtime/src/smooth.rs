//! Smooth edges and sharper shadows, `antialiasing` and `shadows` in conquest.ini. The game has no such option and leaves no room
//! for the graphics card's own (its shaders read the depth of the scene). So either the finished
//! picture is smoothed before health, map and text are drawn on it (`fast`), or the scene is drawn
//! larger and shrunk (`better`, `best`): the game's textures for it are made larger behind its back,
//! and so is every part of them it wants to draw into. The game goes on counting in its own size.
//!
//! One frame of the game: the depth of the scene, with the screen's picture as a target that gets
//! nothing; shadows; the scene in its own texture of the picture's size; effects in textures of the
//! size, half of it and a quarter; the result into the screen's picture; then the interface.
//!
//! Its shadows are four tiles, one above the other in one texture. Larger ones work the same way.

use crate::graphics::watch;
use crate::picture::method;
use crate::settings::settings;
use crate::smooth_code::{PIXEL, VERTEX};
use crate::win::*;
use crate::log;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

/// Halves: 2 is the game's own size, 3 is half as large again, 4 is twice.
static TIMES: AtomicU32 = AtomicU32::new(2);
static SHADOWS: AtomicU32 = AtomicU32::new(2);
static FAST: AtomicBool = AtomicBool::new(false);
/// The screen's picture and its size.
static BACK: AtomicU32 = AtomicU32::new(0);
static SIZE: Mutex<(u32, u32)> = Mutex::new((0, 0));
/// What is drawn into now, how much larger than the game thinks it is (in halves), and whether the
/// depth is the scene's and larger.
static TARGET: AtomicU32 = AtomicU32::new(0);
static LARGE: AtomicU32 = AtomicU32::new(2);
static DEEP: AtomicBool = AtomicBool::new(false);
/// The part that the game wants to draw into, in its own numbers.
static VIEW: Mutex<[u32; 6]> = Mutex::new([0; 6]);
/// Texture 0, and which colours are written.
static FIRST: AtomicU32 = AtomicU32::new(0);
static COLOURS: AtomicU32 = AtomicU32::new(15);
/// Whether this picture has been smoothed.
static DONE: AtomicBool = AtomicBool::new(false);
/// Ours: a target for the depth alone; copy of the picture, saved states. The last two shaders stay.
static NOTHING: AtomicU32 = AtomicU32::new(0);
static COPY: AtomicU32 = AtomicU32::new(0);
static STATES: AtomicU32 = AtomicU32::new(0);
static SHADERS: [AtomicU32; 2] = [AtomicU32::new(0), AtomicU32::new(0)];
/// The device's methods before anything was replaced.
static OWN: Mutex<[u32; 119]> = Mutex::new([0; 119]);

const HALF_FLOAT: u32 = 113;
const DEPTH_TO_READ: u32 = u32::from_le_bytes(*b"INTZ");
const NO_COLOUR: u32 = u32::from_le_bytes(*b"NULL");

/// All four tiles, as the port's changes to the game have them (Conquest.txt).
const TILES: (u32, u32) = (2048, 8192);

fn larger(times: u32, n: u32) -> u32 { (n as u64 * times as u64 / 2) as u32 }
/// How much larger a texture of this size has to be made.
fn wanted(size: (u32, u32), w: u32, h: u32) -> u32 {
    if (w, h) == TILES { SHADOWS.load(Relaxed) } else if of_the_scene(size, w, h) { TIMES.load(Relaxed) } else { 2 }
}
/// Which part of the picture's size this is, if the scene is drawn in it: all, half or a quarter.
fn of_the_scene(size: (u32, u32), w: u32, h: u32) -> bool { w > 0 && h > 0 && (0..3).any(|k| (size.0 >> k, size.1 >> k) == (w, h)) }

macro_rules! own { ($i:literal ($($a:expr),*) $v:expr) => {{ let f = OWN.lock().unwrap()[$i]; core::mem::transmute::<u32, unsafe extern "system" fn(P $(, own!(@ $a))*) -> u32>(f)($v $(, $a as u32)*) }}; (@ $a:expr) => { u32 }; }

/// Width, height and format of a surface.
unsafe fn about(surface: u32) -> (u32, u32, u32) {
    let mut d = [0u32; 8];
    if surface != 0 { unsafe { method(surface as P, 12, &[d.as_mut_ptr() as u32]) }; }
    (d[6], d[7], d[0])
}
unsafe fn release(o: &AtomicU32) { let o = o.swap(0, Relaxed); if o != 0 { unsafe { method(o as P, 2, &[]) }; } }
unsafe fn texture(v: P, w: u32, h: u32, usage: u32, format: u32) -> u32 {
    let mut t = 0u32;
    if unsafe { own!(23 (w, h, 1, usage, format, 0, &mut t as *mut u32, 0) v) } == 0 { t } else { 0 }
}

/// Before the other methods of the device are replaced.
pub unsafe fn prepare(v: P) {
    let mut own = OWN.lock().unwrap();
    if own[0] == 0 { own.copy_from_slice(unsafe { core::slice::from_raw_parts(*(v as *const *const u32), 119) }); }
}
/// For a new device, and after it changed the size of the picture.
pub unsafe fn start(v: P) {
    let (wish, sharp) = (settings().antialiasing, settings().shadows / 1024);
    if wish == 0 && sharp == 2 { return; }
    unsafe {
        let mut back = 0u32;
        if method(v, 18, &[0, 0, 0, &mut back as *mut u32 as u32]) != 0 { return; }
        let (w, h, format) = about(back);
        method(back as P, 2, &[]);
        BACK.store(back, Relaxed);
        TARGET.store(back, Relaxed);
        *SIZE.lock().unwrap() = (w, h);
        *VIEW.lock().unwrap() = [0, 0, w, h, 0, 1.0f32.to_bits()];
        LARGE.store(2, Relaxed);
        for b in [&DEEP, &DONE] { b.store(false, Relaxed); }
        // As large as wished, or as the graphics card allows.
        let fits = |times: u32| {
            // The scene has a colour texture and a copy of it, and the depth.
            let all = [(1, HALF_FLOAT), (1, HALF_FLOAT), (2, DEPTH_TO_READ)].map(|(usage, f)| texture(v, larger(times, w), larger(times, h), usage, f));
            let good = !all.contains(&0);
            for t in all { if t != 0 { method(t as P, 2, &[]); } }
            good
        };
        let times = (3..=wish).rev().find(|&t| fits(t)).unwrap_or(2);
        TIMES.store(times, Relaxed);
        let fast = wish > 0 && times == 2 && smoother(v, w, h, format);
        FAST.store(fast, Relaxed);
        if times < wish.max(2) { log(format!("the graphics card cannot draw the scene {}x{}", w * wish / 2, h * wish / 2)); }
        if wish > 0 { log(match times { 2 if fast => "smooth edges: in the finished picture".into(), 2 => "no smooth edges: the graphics card refused".into(), _ => format!("smooth edges: the scene is drawn {}x{}", larger(times, w), larger(times, h)) }); }
        let depth = |times: u32| { let t = texture(v, larger(times, TILES.0), larger(times, TILES.1), 2, 75); if t != 0 { method(t as P, 2, &[]); } t != 0 };
        let shadows = (3..=sharp).rev().find(|&t| depth(t)).unwrap_or(2);
        SHADOWS.store(shadows, Relaxed);
        if sharp > 2 { log(format!("shadows of {}{}", 1024 * shadows, if shadows < sharp { ", more is too much for the graphics card" } else { "" })); }
        hooks(v);
    }
}
/// Before the size of the picture changes nothing of ours may be left.
pub unsafe fn stop() { unsafe { for o in [&NOTHING, &COPY, &STATES] { release(o); } } }
pub fn shown() { DONE.store(false, Relaxed); }

/// What `fast` needs. False if something is refused.
unsafe fn smoother(v: P, w: u32, h: u32, format: u32) -> bool {
    unsafe {
        COPY.store(texture(v, w, h, 1, format), Relaxed);
        let made = |place: &AtomicU32, method: u32| if place.load(Relaxed) == 0 { place.store(method, Relaxed) };
        let mut s = [0u32; 3];
        own!(59 (1, &mut s[0] as *mut u32) v);
        STATES.store(s[0], Relaxed);
        if SHADERS[0].load(Relaxed) == 0 {
            own!(91 (VERTEX.as_ptr(), &mut s[1] as *mut u32) v);
            own!(106 (PIXEL.as_ptr(), &mut s[2] as *mut u32) v);
            made(&SHADERS[0], s[1]);
            made(&SHADERS[1], s[2]);
        }
        [&COPY, &STATES, &SHADERS[0], &SHADERS[1]].iter().all(|o| o.load(Relaxed) != 0)
    }
}

macro_rules! hook { ($($name:ident $old:ident $i:literal $v:ident ($($a:ident),*) { |$then:ident| $($body:tt)* })*) => {
    $(static $old: AtomicU32 = AtomicU32::new(0);
    unsafe extern "system" fn $name($v: P $(, $a: u32)*) -> u32 { unsafe {
        let $then = core::mem::transmute::<u32, unsafe extern "system" fn(P $(, hook!(@ $a))*) -> u32>($old.load(Relaxed));
        $($body)*
    } })*
}; (@ $a:ident) => { u32 }; }

hook! {
    create_texture CREATE_TEXTURE 23 v (w, h, levels, usage, format, pool, out, shared) { |then|
        let times = if usage & 3 == 0 { 2 } else { wanted(*SIZE.lock().unwrap(), w, h) };
        let r = then(v, larger(times, w), larger(times, h), levels, usage, format, pool, out, shared);
        if r != 0 && times > 2 { log(format!("Direct3D: no texture of {}x{} to draw into (error {r:#x})", larger(times, w), larger(times, h))); }
        r
    }
    create_target CREATE_TARGET 28 v (w, h, format, samples, quality, lock, out, shared) { |then|
        let times = wanted(*SIZE.lock().unwrap(), w, h);
        then(v, larger(times, w), larger(times, h), format, samples, quality, lock, out, shared)
    }
    create_depth CREATE_DEPTH 29 v (w, h, format, samples, quality, discard, out, shared) { |then|
        let times = wanted(*SIZE.lock().unwrap(), w, h);
        then(v, larger(times, w), larger(times, h), format, samples, quality, discard, out, shared)
    }
    set_target SET_TARGET 37 v (i, s) { |then|
        let r = then(v, i, s);
        if i == 0 && r == 0 {
            TARGET.store(s, Relaxed);
            let (w, h, large) = seen(s);
            LARGE.store(large, Relaxed);
            *VIEW.lock().unwrap() = [0, 0, w, h, 0, 1.0f32.to_bits()];
        }
        r
    }
    set_depth SET_DEPTH 39 v (s) { |then| { let (w, h, times) = seen(s); DEEP.store(times > 2 && (w, h) == *SIZE.lock().unwrap(), Relaxed); }; then(v, s) }
    clear CLEAR 43 v (n, rects, flags, colour, z, stencil) { |then|
        // The depth of the scene alone, with the screen's picture as target: that is smaller, and
        // nothing beyond its corner would be drawn. Something as large takes its place.
        if DEEP.load(Relaxed) && flags & 3 == 2 && TARGET.load(Relaxed) == BACK.load(Relaxed) { stand_in(v); }
        if n == 0 || rects == 0 || LARGE.load(Relaxed) == 2 { return then(v, n, rects, flags, colour, z, stencil); }
        let r: Vec<u32> = core::slice::from_raw_parts(rects as *const u32, n as usize * 4).iter().map(|&x| larger(LARGE.load(Relaxed), x)).collect();
        then(v, n, r.as_ptr() as u32, flags, colour, z, stencil)
    }
    set_view SET_VIEW 47 v (p) { |then|
        let mut p = *(p as *const [u32; 6]);
        *VIEW.lock().unwrap() = p;
        for x in &mut p[..4] { *x = larger(LARGE.load(Relaxed), *x); }
        then(v, p.as_ptr() as u32)
    }
    get_view GET_VIEW 48 v (p) { |then|
        if LARGE.load(Relaxed) == 2 { return then(v, p); }
        *(p as *mut [u32; 6]) = *VIEW.lock().unwrap();
        0
    }
    set_scissors SET_SCISSORS 75 v (p) { |then|
        if LARGE.load(Relaxed) == 2 { return then(v, p); }
        let p = (*(p as *const [u32; 4])).map(|x| larger(LARGE.load(Relaxed), x));
        then(v, p.as_ptr() as u32)
    }
}
hook! {
    set_state SET_STATE 57 v (s, x) { |then| if s == 168 { COLOURS.store(x, Relaxed); } then(v, s, x) }
    set_texture SET_TEXTURE 65 v (i, t) { |then| if i == 0 { FIRST.store(t, Relaxed); } then(v, i, t) }
    draw DRAW 81 v (a, b, n) { |then| let r = then(v, a, b, n); drawn(v, n); r }
    draw_indexed DRAW_INDEXED 82 v (a, b, c, d, e, n) { |then| let r = then(v, a, b, c, d, e, n); drawn(v, n); r }
    draw_memory DRAW_MEMORY 83 v (a, n, b, c) { |then| let r = then(v, a, n, b, c); drawn(v, n); r }
    draw_indexed_memory DRAW_INDEXED_MEMORY 84 v (a, b, c, n, d, e, f, g) { |then| let r = then(v, a, b, c, n, d, e, f, g); drawn(v, n); r }
}
unsafe fn hooks(v: P) {
    macro_rules! put { ($($i:literal $f:ident $old:ident)*) => { unsafe { $(watch(v, $i, $f as *const () as u32, &$old);)* } }; }
    if TIMES.load(Relaxed) > 2 || SHADOWS.load(Relaxed) > 2 { put!(23 create_texture CREATE_TEXTURE 28 create_target CREATE_TARGET 29 create_depth CREATE_DEPTH 37 set_target SET_TARGET 39 set_depth SET_DEPTH 43 clear CLEAR 47 set_view SET_VIEW 48 get_view GET_VIEW 75 set_scissors SET_SCISSORS); }
    if FAST.load(Relaxed) { put!(37 set_target SET_TARGET 57 set_state SET_STATE 65 set_texture SET_TEXTURE 81 draw DRAW 82 draw_indexed DRAW_INDEXED 83 draw_memory DRAW_MEMORY 84 draw_indexed_memory DRAW_INDEXED_MEMORY); }
}

/// The size of a surface as the game knows it, and how much larger it is.
unsafe fn seen(surface: u32) -> (u32, u32, u32) {
    let (w, h, _) = unsafe { about(surface) };
    let (size, times, shadows) = (*SIZE.lock().unwrap(), TIMES.load(Relaxed), SHADOWS.load(Relaxed));
    if surface == 0 || surface == BACK.load(Relaxed) { return (w, h, 2); }
    if (larger(shadows, TILES.0), larger(shadows, TILES.1)) == (w, h) { return (TILES.0, TILES.1, shadows); }
    (0..3).map(|k| (size.0 >> k, size.1 >> k)).find(|s| (larger(times, s.0), larger(times, s.1)) == (w, h)).map_or((w, h, 2), |s| (s.0, s.1, times))
}
unsafe fn stand_in(v: P) {
    let times = TIMES.load(Relaxed);
    unsafe {
        if NOTHING.load(Relaxed) == 0 {
            let (w, h) = *SIZE.lock().unwrap();
            let mut s = 0u32;
            for format in [NO_COLOUR, 21] { if own!(28 (larger(times, w), larger(times, h), format, 0, 0, 0, &mut s as *mut u32, 0) v) == 0 { break; } }
            NOTHING.store(s, Relaxed);
        }
        let s = NOTHING.load(Relaxed);
        if s == 0 || own!(37 (0, s) v) != 0 { return; }
        TARGET.store(s, Relaxed);
        LARGE.store(times, Relaxed);
        let mut p = *VIEW.lock().unwrap();
        for x in &mut p[..4] { *x = larger(times, *x); }
        own!(47 (p.as_ptr()) v);
    }
}

/// After the game has drawn something: if that was the finished scene, its edges get smooth.
unsafe fn drawn(v: P, triangles: u32) {
    if triangles > 2 || DONE.load(Relaxed) || COLOURS.load(Relaxed) == 0 || TARGET.load(Relaxed) != BACK.load(Relaxed) { return; }
    let t = FIRST.load(Relaxed);
    if t == 0 { return; }
    unsafe {
        // Only a texture has these; type 3.
        if method(t as P, 10, &[]) != 3 { return; }
        let mut d = [0u32; 8];
        method(t as P, 17, &[0, d.as_mut_ptr() as u32]);
        let (w, h) = *SIZE.lock().unwrap();
        if d[0] != HALF_FLOAT || (d[6], d[7]) != (w, h) { return; }
        DONE.store(true, Relaxed);
        smooth(v, w, h);
    }
}
unsafe fn smooth(v: P, w: u32, h: u32) {
    let (copy, states, back) = (COPY.load(Relaxed), STATES.load(Relaxed), BACK.load(Relaxed));
    if copy == 0 || states == 0 { return; }
    unsafe {
        let mut s = 0u32;
        method(copy as P, 18, &[0, &mut s as *mut u32 as u32]);
        let r = own!(34 (back, 0, s, 0, 1) v);
        method(s as P, 2, &[]);
        if r != 0 { return; }
        method(states as P, 4, &[]);
        // No depth, no blending, no cutting off, all colours, both sides, as they are.
        for (state, x) in [(7, 0), (14, 0), (15, 0), (27, 0), (52, 0), (174, 0), (8, 3), (22, 1), (168, 15), (194, 0)] { own!(57 (state, x) v); }
        for (state, x) in [(1, 3), (2, 3), (5, 2), (6, 2), (7, 0), (11, 0)] { own!(69 (0, state, x) v); }
        own!(65 (0, copy) v);
        let all = [0, 0, w, h, 0, 1.0f32.to_bits()];
        own!(47 (all.as_ptr()) v);
        own!(89 (0x102) v);
        own!(92 (SHADERS[0].load(Relaxed)) v);
        own!(107 (SHADERS[1].load(Relaxed)) v);
        let (x, y) = (1.0 / w as f32, 1.0 / h as f32);
        let size = [x, y, 0.0, 0.0];
        own!(109 (0, size.as_ptr(), 1) v);
        // Direct3D 9 counts from the middle of the first pixel.
        let corners: [[f32; 5]; 4] = [[-1.0 - x, 1.0 + y, 0.0, 0.0, 0.0], [1.0 - x, 1.0 + y, 0.0, 1.0, 0.0], [-1.0 - x, -1.0 + y, 0.0, 0.0, 1.0], [1.0 - x, -1.0 + y, 0.0, 1.0, 1.0]];
        own!(83 (5, 2, corners.as_ptr(), 20) v);
        method(states as P, 5, &[]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sizes() {
        for (times, all) in [(3, [(5760, 1620), (2880, 810), (1440, 405)]), (4, [(7680, 2160), (3840, 1080), (1920, 540)])] {
            for (k, a) in all.iter().enumerate() { assert_eq!((larger(times, 3840 >> k), larger(times, 1080 >> k)), *a); }
        }
        assert_eq!(larger(2, 1366), 1366);
        assert!(of_the_scene((1366, 768), 683, 384) && of_the_scene((1366, 768), 341, 192));
        // Shadows, the brightness of the scene, nothing.
        for (w, h) in [(2048, 8192), (512, 512), (64, 64), (1366, 384), (0, 0)] { assert!(!of_the_scene((1366, 768), w, h)); }
    }
}
