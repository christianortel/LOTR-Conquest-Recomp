//! `CONQUEST_FRAME=60` notes in the log how the game draws one picture after that many seconds:
//! where to, from which textures, and how much.
use crate::win::*;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Instant;

static ON: AtomicU32 = AtomicU32::new(0);
static DRAWS: AtomicU32 = AtomicU32::new(0);
static BOUND: Mutex<[u32; 16]> = Mutex::new([0; 16]);
static PIXEL: AtomicU32 = AtomicU32::new(0);

unsafe fn at(o: u32, i: usize) -> u32 { unsafe { *(*(o as *const *const u32)).add(i) } }
unsafe fn surface(s: u32) -> String {
    if s == 0 { return "none".into(); }
    unsafe {
        let mut d = [0u32; 8];
        core::mem::transmute::<u32, unsafe extern "system" fn(u32, *mut u32) -> u32>(at(s, 12))(s, d.as_mut_ptr());
        format!("{s:08x} {}x{} format {} use {:x} samples {}", d[6], d[7], d[0], d[2], d[4])
    }
}
unsafe fn texture(t: u32) -> String {
    unsafe {
        if core::mem::transmute::<u32, unsafe extern "system" fn(u32) -> u32>(at(t, 10))(t) != 3 { return format!("{t:08x} other"); }
        let mut s = 0u32;
        core::mem::transmute::<u32, unsafe extern "system" fn(u32, u32, *mut u32) -> u32>(at(t, 18))(t, 0, &mut s);
        let r = surface(s);
        if s != 0 { core::mem::transmute::<u32, unsafe extern "system" fn(u32) -> u32>(at(s, 2))(s); }
        format!("texture {t:08x} = {r}")
    }
}
fn say(t: String) { if ON.load(Relaxed) == 1 { crate::log(format!("  draw: {t}")); } }
fn flush() { let n = DRAWS.swap(0, Relaxed); if n > 0 { say(format!("    {n} draws")); } }

macro_rules! hook { ($($name:ident $old:ident $i:literal ($($a:ident),*) $body:block)*) => {
    $(static $old: AtomicU32 = AtomicU32::new(0);
    unsafe extern "system" fn $name(v: P, $($a: u32),*) -> u32 { #[allow(unused_unsafe)] unsafe {
        if ON.load(Relaxed) == 1 { $body }
        core::mem::transmute::<u32, unsafe extern "system" fn(P, $(hook!(@ $a)),*) -> u32>($old.load(Relaxed))(v, $($a),*)
    } })*
    pub unsafe fn start(v: P) { if std::env::var_os("CONQUEST_FRAME").is_none() { return; } unsafe { $(super::graphics::watch(v, $i, $name as *const () as u32, &$old);)* } }
}; (@ $a:ident) => { u32 }; }
fn sources() { unsafe {
    let b = BOUND.lock().unwrap();
    for (i, &t) in b.iter().enumerate() { if t != 0 { let s = texture(t); if s.contains("use 1") || s.contains("use 2") { say(format!("      reads {i}: {s}")); } } }
} }
hook! {
    target TARGET 37 (i, s) { flush(); say(format!("target {i}: {}", surface(s))); }
    depth DEPTH 39 (s) { flush(); say(format!("depth: {}", surface(s))); }
    stretch STRETCH 34 (a, ar, b, br, f) { flush(); say(format!("copy {} -> {} filter {f} {ar:x} {br:x}", surface(a), surface(b))); }
    clear CLEAR 43 (n, r, f, c, z, s) { flush(); say(format!("clear {f} colour {c:08x}")); let _ = (n, r, z, s); }
    view VIEW 47 (p) { let p = core::slice::from_raw_parts(p as *const u32, 4); flush(); say(format!("viewport {p:?}")); }
    bind BIND 65 (i, t) { if i < 16 { BOUND.lock().unwrap()[i as usize] = t; } }
    pixel PIX 107 (s) { PIXEL.store(s, Relaxed); }
    state STATE 57 (s, x) { if matches!(s, 161 | 162 | 168 | 194) { say(format!("state {s} = {x:x}")); } }
    draw1 DRAW1 81 (a, b, c) { drawn(c); let _ = (a, b); }
    draw2 DRAW2 82 (a, b, c, d, e, f) { drawn(f); let _ = (a, b, c, d, e); }
    draw3 DRAW3 83 (a, b, c, d) { drawn(b); let _ = (a, c, d); }
    draw4 DRAW4 84 (a, b, c, d, e, f, g, h) { drawn(d); let _ = (a, b, c, e, f, g, h); }
}
fn drawn(triangles: u32) {
    let n = DRAWS.fetch_add(1, Relaxed);
    // What fills the picture, and what reads another picture.
    if triangles <= 2 { say(format!("    draw {n}: {triangles} triangles, pixel shader {:x}", PIXEL.load(Relaxed))); sources(); }
    else if n == 0 { sources(); }
}
pub fn present() {
    static WHEN: Mutex<Option<(Instant, u32)>> = Mutex::new(None);
    let Ok(t) = std::env::var("CONQUEST_FRAME") else { return };
    flush();
    if ON.load(Relaxed) == 1 { say("shown".into()); ON.store(2, Relaxed); }
    let mut w = WHEN.lock().unwrap();
    let (s, t) = *w.get_or_insert_with(|| (Instant::now(), t.parse().unwrap_or(60)));
    if ON.load(Relaxed) == 0 && s.elapsed().as_secs() >= t as u64 { ON.store(1, Relaxed); say("next picture".into()); }
}
