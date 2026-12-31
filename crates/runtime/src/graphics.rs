//! Direct3D 9 stays the system's own. A few methods are watched on the way:
//! texture filtering, the frame limit, and errors that the game ignores.

use crate::settings::{UNSYNCED, settings};
use crate::win::*;
use crate::{log, screen};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

type Method2 = unsafe extern "system" fn(P, u32) -> u32;
type Method3 = unsafe extern "system" fn(P, u32, u32) -> u32;
type Method4 = unsafe extern "system" fn(P, u32, u32, u32) -> u32;
type Method5 = unsafe extern "system" fn(P, u32, u32, u32, u32) -> u32;
type CreateDevice = unsafe extern "system" fn(P, u32, u32, P, u32, *mut u32, *mut P) -> u32;

// The original methods, once replaced.
static CREATE_DEVICE: AtomicU32 = AtomicU32::new(0);
static RESET: AtomicU32 = AtomicU32::new(0);
static PRESENT: AtomicU32 = AtomicU32::new(0);
static SET_TEXTURE: AtomicU32 = AtomicU32::new(0);
static SET_SAMPLER: AtomicU32 = AtomicU32::new(0);
static CREATE_VERTEX_SHADER: AtomicU32 = AtomicU32::new(0);
static CREATE_PIXEL_SHADER: AtomicU32 = AtomicU32::new(0);

/// The limit if the player sets none. With vertical sync, which the game can
/// switch in its options, it is above what the screen does, and only counts if
/// the graphics driver is set to ignore sync.
static LIMIT: AtomicU32 = AtomicU32::new(UNSYNCED);
unsafe fn note_sync(p: *const u32) {
    let (rate, interval) = unsafe { (*p.add(12), *p.add(13)) };
    SYNCED.store(if interval == 0x8000_0000 { u32::MAX } else { screen::shown() }, Relaxed);
    LIMIT.store(if interval == 0x8000_0000 { UNSYNCED } else { UNSYNCED.max(screen::desktop().2.max(rate) * 5 / 4) }, Relaxed);
}

/// Replaces one method in the object's own table.
pub unsafe fn watch(object: P, index: usize, with: u32, original: &AtomicU32) {
    unsafe {
        let slot = (*(object as *const *mut u32)).add(index);
        if *slot == with { return; }
        let mut old = 0;
        VirtualProtect(slot as u32, 4, 0x40, &mut old);
        original.store(*slot, Relaxed);
        *slot = with;
        VirtualProtect(slot as u32, 4, old, &mut old);
    }
}
macro_rules! original { ($f:ident as $t:ty) => { core::mem::transmute::<u32, $t>($f.load(Relaxed)) }; }

pub unsafe extern "system" fn direct3d_create9(version: u32) -> P {
    unsafe {
        let f = GetProcAddress(LoadLibraryA(c"d3d9.dll".as_ptr() as _), c"Direct3DCreate9".as_ptr() as _);
        if f == 0 { return core::ptr::null_mut(); }
        let d = core::mem::transmute::<u32, unsafe extern "system" fn(u32) -> P>(f)(version);
        if !d.is_null() { watch(d, 16, create_device as *const () as u32, &CREATE_DEVICE); }
        d
    }
}

fn describe(p: *const u32) -> String {
    let p = unsafe { core::slice::from_raw_parts(p, 14) };
    format!("{} x {}, {} Hz, {}, {}", p[0], p[1], p[12], if p[8] != 0 { "window" } else { "full screen" }, if p[13] == 0x8000_0000 { "no vertical sync" } else { "vertical sync" })
}

unsafe extern "system" fn create_device(d: P, adapter: u32, kind: u32, w: P, flags: u32, p: *mut u32, out: *mut P) -> u32 {
    static FAILED: AtomicU32 = AtomicU32::new(0);
    unsafe {
        let r = original!(CREATE_DEVICE as CreateDevice)(d, adapter, kind, w, flags, p, out);
        if r != 0 {
            // The game tries again for ever, without a word.
            let n = FAILED.fetch_add(1, Relaxed);
            if n == 0 { log(format!("Direct3D: no device for {} (error {r:#x})", describe(p))); }
            if n == 500 {
                screen::tell("The Lord of the Rings: Conquest", &format!("Direct3D 9 cannot show {} (error {r:#x}).\n\nDelete pc.ini in the \"user\" folder to start with your desktop's resolution.", describe(p)), 0x10);
                crate::system::unlock();
                TerminateProcess(GetCurrentProcess(), 73);
            }
            return r;
        }
        log(format!("Direct3D device: {}", describe(p)));
        let v = *out;
        crate::smooth::prepare(v);
        watch(v, 16, reset as *const () as u32, &RESET);
        watch(v, 17, present as *const () as u32, &PRESENT);
        watch(v, 91, create_vertex_shader as *const () as u32, &CREATE_VERTEX_SHADER);
        watch(v, 106, create_pixel_shader as *const () as u32, &CREATE_PIXEL_SHADER);
        crate::trace::start(v);
        note_sync(p);
        if settings().anisotropy > 1 {
            watch(v, 65, set_texture as *const () as u32, &SET_TEXTURE);
            watch(v, 69, set_sampler as *const () as u32, &SET_SAMPLER);
            start_filters(v);
        }
        crate::smooth::start(v);
        r
    }
}
unsafe extern "system" fn reset(v: P, p: *mut u32) -> u32 {
    unsafe {
        crate::smooth::stop();
        let mut r = original!(RESET as Method2)(v, p as u32);
        // After a restart of the graphics driver this fails for a while. The game
        // does not look: in full screen it goes on in a window, there it would
        // read through a null pointer.
        let window = *p.add(8) != 0;
        let until = Instant::now() + if window { Duration::from_secs(10) } else { Duration::from_secs(1) };
        let first = r;
        while matches!(r, 0x8876_0827 | 0x8876_0868 | 0x8876_0869 | 0x8876_017c) && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
            r = original!(RESET as Method2)(v, p as u32);
        }
        if first != 0 && r == 0 { log(format!("Direct3D reset: worked after error {first:#x}")); }
        if r != 0 && window {
            log(format!("FATAL: Direct3D cannot show {} any more (error {r:#x}). The graphics driver may have stopped; start the game again.", describe(p)));
            crate::stopped();
        }
        log(format!("Direct3D reset: {}{}", describe(p), if r == 0 { String::new() } else { format!(" failed, error {r:#x}") }));
        if r == 0 { note_sync(p); }
        if r == 0 && settings().anisotropy > 1 { start_filters(v); }
        if r == 0 { crate::smooth::start(v); }
        r
    }
}

// ---- shaders: the game does not look whether it got them ----
/// The name (a hash) of the shader the game is about to create.
pub static SHADER: AtomicU32 = AtomicU32::new(0);
unsafe extern "system" fn create_vertex_shader(v: P, code: u32, out: u32) -> u32 {
    made("vertex", unsafe { original!(CREATE_VERTEX_SHADER as Method3)(v, code, out) })
}
unsafe extern "system" fn create_pixel_shader(v: P, code: u32, out: u32) -> u32 {
    made("pixel", unsafe { original!(CREATE_PIXEL_SHADER as Method3)(v, code, out) })
}
fn made(kind: &str, r: u32) -> u32 {
    static REFUSED: AtomicU32 = AtomicU32::new(0);
    if r != 0 && REFUSED.fetch_add(1, Relaxed) < 40 { log(format!("Direct3D refused the {kind} shader {:08x}, error {r:#x}: what uses it cannot be seen", SHADER.load(Relaxed))); }
    r
}

// ---- anisotropic filtering, which the game never asks for ----
const MIN: u32 = 6;
const MIP: u32 = 7;
const MAX_ANISOTROPY: u32 = 10;
#[derive(Clone, Copy)]
struct Sampler { min: u32, mip: u32, levels: u32, sent: u32 }
const FRESH: Sampler = Sampler { min: 1, mip: 0, levels: 1, sent: 1 };
static SAMPLERS: Mutex<[Sampler; 16]> = Mutex::new([FRESH; 16]);

impl Sampler {
    /// Only textures with smaller versions gain from it, and only where the
    /// game wants them smooth: not shadow maps, filters or the interface.
    fn wanted(&self) -> u32 { if self.min == 2 && self.mip != 0 && self.levels > 1 { 3 } else { self.min } }
}
unsafe fn start_filters(v: P) {
    *SAMPLERS.lock().unwrap() = [FRESH; 16];
    for s in 0..16 { unsafe { original!(SET_SAMPLER as Method4)(v, s, MAX_ANISOTROPY, settings().anisotropy) }; }
}
unsafe extern "system" fn set_sampler(v: P, stage: u32, state: u32, value: u32) -> u32 {
    let set = unsafe { original!(SET_SAMPLER as Method4) };
    if stage >= 16 || (state != MIN && state != MIP) { return unsafe { set(v, stage, state, value) }; }
    let mut all = SAMPLERS.lock().unwrap();
    let s = &mut all[stage as usize];
    if state == MIN { s.min = value } else {
        s.mip = value;
        unsafe { set(v, stage, MIP, value) };
    }
    s.sent = s.wanted();
    unsafe { set(v, stage, MIN, s.sent) }
}
unsafe extern "system" fn set_texture(v: P, stage: u32, t: P) -> u32 {
    unsafe {
        if stage < 16 {
            let mut all = SAMPLERS.lock().unwrap();
            let s = &mut all[stage as usize];
            s.levels = if t.is_null() { 1 } else { core::mem::transmute::<u32, unsafe extern "system" fn(P) -> u32>(*(*(t as *const *const u32)).add(13))(t) };
            if s.wanted() != s.sent {
                s.sent = s.wanted();
                original!(SET_SAMPLER as Method4)(v, stage, MIN, s.sent);
            }
        }
        original!(SET_TEXTURE as Method3)(v, stage, t as u32)
    }
}

// ---- once per frame ----
unsafe extern "system" fn present(v: P, a: u32, b: u32, c: u32, d: u32) -> u32 {
    (crate::game().program.frame)();
    crate::trace::present();
    crate::picture::take(v);
    crate::picture::peek();
    if !limit() { return 0; }
    crate::smooth::shown();
    count();
    let started = Instant::now();
    // The third is another window for this picture.
    let c = if c == 0 { screen::canvas() } else { c };
    let r = unsafe { original!(PRESENT as Method5)(v, a, b, c, d) };
    if STEPS.load(Relaxed) > 0 { unseen(started) }
    r
}

/// Windows takes 30 ms for each picture of a window that nobody sees, minimized or behind another
/// one. In a match that would hold everybody back, so such a window gets one picture per second.
/// Never the window in front: there it is a slow graphics card, and the match goes to fewer steps.
/// At any number of steps: they may be few just because of this, or after something else held the PC
/// up, and then this alone would keep them there.
struct Unseen { until: Option<Instant>, slow: u32, quick: u32 }
static UNSEEN: Mutex<Unseen> = Mutex::new(Unseen { until: None, slow: 0, quick: 0 });
impl Unseen {
    /// After a picture. Five slow ones in a row tell it. From then on one slow picture is enough, until
    /// ten in a row were quick: after a pause the first ones may only have gone into an empty queue.
    fn shown(&mut self, slow: bool, now: Instant) {
        if slow { (self.slow, self.quick) = (self.slow + 1, 0) } else {
            self.quick += 1;
            if self.slow < 5 || self.quick >= 10 { self.slow = 0 }
        }
        self.until = (slow && self.slow >= 5).then(|| now + Duration::from_secs(1));
    }
}
fn unseen(started: Instant) {
    let now = Instant::now();
    let slow = now - started > Duration::from_millis(20);
    let mut u = UNSEEN.lock().unwrap();
    if slow && crate::clipboard::in_front() { *u = Unseen { until: None, slow: 0, quick: 0 } } else { u.shown(slow, now) }
}
/// Steps per second of a match over the network, 0 outside of one. The game itself waits between them.
pub static STEPS: AtomicU32 = AtomicU32::new(0);
/// Pictures per second that the screen shows, if the driver holds them back until it is ready.
static SYNCED: AtomicU32 = AtomicU32::new(u32::MAX);

/// In a match all copies have to make the same steps. A screen that shows fewer gets only some of
/// the pictures, and nobody waits for it.
fn in_step(steps: u32) -> bool {
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    if UNSEEN.lock().unwrap().until.is_some_and(|until| Instant::now() < until) && !crate::clipboard::in_front() { return false; }
    let screen = SYNCED.load(Relaxed);
    let most = if settings().fps_limit == 0 { screen } else { screen.min(settings().fps_limit) };
    // A screen of "144 Hz" may say 143.
    if steps <= most.saturating_add(1) { return true; }
    let now = Instant::now();
    let mut next = NEXT.lock().unwrap();
    if next.is_some_and(|n| now < n) { return false; }
    // A little fewer than the screen shows, or pictures pile up and it waits after all.
    *next = Some((next.unwrap_or(now) + Duration::from_secs_f64(1.0 / (most as f64 * 0.98))).max(now));
    true
}

/// Waits until this many milliseconds have passed since the system's counter had this value.
pub fn wait_until(started: u64, ms: f32) {
    let (mut now, mut second) = (0u64, 0u64);
    unsafe { QueryPerformanceFrequency(&mut second); }
    let due = started + (second as f64 * ms as f64 / 1e3) as u64;
    loop {
        unsafe { QueryPerformanceCounter(&mut now); }
        if now >= due { break; }
        // Sleep is only exact to about a millisecond.
        if due - now > second / 500 { std::thread::sleep(Duration::from_millis(1)) } else { std::hint::spin_loop() }
    }
}

/// Waits until the next frame is due. False if this picture is not to be shown.
fn limit() -> bool {
    let steps = STEPS.load(Relaxed);
    if steps > 0 { return in_step(steps); }
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    let fps = match settings().fps_limit { 0 => LIMIT.load(Relaxed), chosen => chosen };
    let step = Duration::from_secs(1) / fps;
    let mut next = NEXT.lock().unwrap();
    let due = next.unwrap_or_else(Instant::now);
    loop {
        let now = Instant::now();
        if now >= due { break; }
        // Sleep is only exact to about a millisecond.
        if due - now > Duration::from_millis(2) { std::thread::sleep(Duration::from_millis(1)) } else { std::hint::spin_loop() }
    }
    // After a hitch, start afresh instead of rushing to catch up.
    *next = Some((due + step).max(Instant::now()));
    true
}

/// Notes the frame rate in the log now and then.
fn count() {
    static SINCE: Mutex<Option<(Instant, u32, Duration, Instant)>> = Mutex::new(None);
    let now = Instant::now();
    let mut s = SINCE.lock().unwrap();
    let (start, frames, worst, last) = s.get_or_insert((now, 0, Duration::ZERO, now));
    *worst = (*worst).max(now - *last);
    *last = now;
    *frames += 1;
    let passed = now - *start;
    if passed >= Duration::from_secs(20) {
        log(format!("{:.1} frames per second, longest frame {:.1} ms", *frames as f64 / passed.as_secs_f64(), worst.as_secs_f64() * 1e3));
        *s = Some((now, 0, Duration::ZERO, now));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_window_that_nobody_sees() {
        let now = Instant::now();
        let mut u = Unseen { until: None, slow: 0, quick: 0 };
        // Beside another program, with a slow picture now and then: all are shown.
        for i in 0..1000 { u.shown(i % 6 != 0, now); u.shown(false, now); assert!(u.until.is_none()); }
        // Minimized: after five of them there is a pause, and after each slow one from then on.
        for i in 0..5 { assert!(u.until.is_none()); u.shown(true, now); assert_eq!(u.until.is_some(), i == 4); }
        for _ in 0..100 {
            u.shown(true, now);
            assert!(u.until.is_some());
            for _ in 0..3 { u.shown(false, now); assert!(u.until.is_none()); }
        }
        // Back again: at once, and it is as before.
        for _ in 0..10 { u.shown(false, now); assert!(u.until.is_none()); }
        for _ in 0..4 { u.shown(true, now); assert!(u.until.is_none()); }
    }
}
