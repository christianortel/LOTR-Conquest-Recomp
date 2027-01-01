//! The port's changes to Conquest.exe: functions around the game's own, and
//! data changed before it starts. `Conquest.txt` lists the addresses; the
//! reasons are in `analysis/notes`.
//!
//! A function `f_XXXXXXXX` here takes the place of the original, which goes by
//! `o_XXXXXXXX`. On entry `[esp]` holds the return address. Only the
//! registers the original reads are up to date, and only those it may change
//! may differ afterwards; the recompiler's report lists both as "wrapped".
#![allow(unsafe_op_in_unsafe_fn)]

mod check;
mod controls;
mod fade;
pub mod guard;
mod guard_check;
mod hosting;
mod joining;
mod limits;
mod line;
mod messages;
mod online;
mod pace;
mod people;
mod play;
mod radar;
mod rate;
mod release;
mod scene;
mod screen;
mod view;
mod words;

use conquest_cpu::*;
use conquest_runtime::settings::settings;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

unsafe extern "Rust" {
    fn o_007da360(c: &mut Cpu);
    fn o_00560d90(c: &mut Cpu);
    fn o_008563ce(c: &mut Cpu);
    fn o_00610720(c: &mut Cpu);
    fn o_0089fbbb(c: &mut Cpu);
    fn o_00679485(c: &mut Cpu);
    fn o_18002100(c: &mut Cpu);
    fn o_00730926(c: &mut Cpu);
    fn f_0067b7f3(c: &mut Cpu);
    fn f_0067b19d(c: &mut Cpu);
    fn f_007d9d2e(c: &mut Cpu);
}

/// General and vector registers, to put back after a call in between.
struct Saved([u32; 8], [X; 8]);
impl Saved {
    fn of(c: &Cpu) -> Saved {
        Saved([c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi], c.xmm)
    }
    fn restore(self, c: &mut Cpu) {
        [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi] = self.0;
        c.xmm = self.1;
    }
}
unsafe fn push(c: &mut Cpu, v: u32) {
    c.esp -= 4;
    w32(c.esp, v);
}

/// One byte: whether there is sound. Everything about it asks here first.
const SOUND: u32 = 0xa3_e851;
const PROFILES: u32 = 0xcd_8048;
const RENDERER: u32 = 0xd0_2060;
/// The world, once a level is loaded; its detail threshold is at +0x344.
const WORLD: u32 = 0xcd_7f88;

/// Runs before the game's first instruction, while all its data is writable.
pub fn prepare() {
    let s = settings();
    unsafe {
        // Shadow tiles of 2048: the size, and texels to clip space both ways.
        // These three places at the end of .rdata are not used by the game.
        const SHADOW: f32 = 2048.0;
        for (at, v) in [(0xa2_bf70, SHADOW), (0xa2_bf74, 2.0 / SHADOW), (0xa2_bf78, -2.0 / SHADOW)] { wf32(at, v); }
        // The field of view may exceed the original limit on very wide views.
        wf32(0xa0_0310, 1000.0);
        wf64(0xa0_0318, 1000.0);
        // Degrees per unit; picture, aiming and culling all use these two.
        wf64(0xa0_0438, 0.5625 * s.view);
        wf64(0xa0_0758, 55.125 * s.view);
        // Menu pointer speed as on a 16:9 screen of the same height.
        wf64(0xa0_00a8, 1.0 / 576.0);
        limits::prepare();
        rate::prepare();
        // Test runs keep the sound on, unheard: see sound.rs in the runtime.
        if !s.sound { w8(SOUND, 0); }
    }
}

/// Runs once the game's functions can be called.
pub fn ready() {
    if std::env::var_os("CONQUEST_CHECK").is_some() {
        check::run();
    }
    play::load();
    // Before the game opens its LAN mode. Nothing is open by this.
    conquest_runtime::connect_inside();
}

/// Notes once how many actions have a key, to notice a table that did not load.
/// The game fills the tables some time after it has read the file.
unsafe fn count_keys() {
    static DONE: AtomicBool = AtomicBool::new(false);
    static TRIES: AtomicU32 = AtomicU32::new(0);
    let manager = r32(0xcd_7fa8);
    if DONE.load(Relaxed) || r8(0xcd_7fa5) == 0 || manager == 0 { return; }
    let players = r32(manager + 0x5554);
    if players == 0 || r32(players) == 0 { return; }
    let count = |map: u32, kind: u8| unsafe { entries(r32(players) + map).filter(|&e| r8(e + 4) == kind).count() };
    let (keys, mouse, pad) = (count(0x60, 1), count(0x38, 2), count(0x10, 3));
    if keys + mouse + pad == 0 && TRIES.fetch_add(1, Relaxed) < 2000 { return; }
    DONE.store(true, Relaxed);
    conquest_runtime::log(format!("actions with a key: {keys}, with a mouse button or movement: {mouse}, on the controller: {pad}"));
}

/// Runs before every frame is shown.
pub fn frame() {
    unsafe {
        count_keys();
        screen::frame();
        // With the option to turn by itself, the camera covers 35 or 50 % of
        // the way in each frame. Those are meant for 60 frames per second.
        let profiles = r32(PROFILES);
        let profile = if profiles == 0 { 0 } else { r32(profiles + 0x162c) };
        let share: f32 = if profile != 0 && r8(profile + 0x72) != 0 { 0.5 } else { 0.35 };
        wf32(0xa4_1bac, 1.0 - (1.0 - share).powf(rf32(0xcd_88f4).clamp(0.0, 0.25) * 60.0));
        // The picture adapts to the brightness of the scene by 1 - e^(-0.015 / AdaptationSpeed)
        // of the way in each frame. Only that place (006894df) uses this constant.
        conquest_runtime::set_constant(0xa0_0630, -0.015f32 as f64 * pace::steps(0xcd_88f4) as f64);
    }
}
/// How far away models keep their detail. Has to run on the thread that also
/// creates and frees the world (007e43a7); drawing has one of its own.
unsafe fn detail() {
    let world = r32(WORLD);
    if world == 0 { return; }
    // A model switches where this limit exceeds a number that falls with the
    // square of the distance, and with wider pictures. 1.0 is the original.
    let (w, h) = (r32(RENDERER + 0x18) as f32, r32(RENDERER + 0x1c) as f32);
    if w > 0.0 && h > 0.0 {
        wf32(world + 0x344, settings().detail.powi(2) * (w / h / (16.0 / 9.0)).max(1.0));
    }
}

/// The game keeps the height of its view and cuts the sides on screens narrower
/// than 16:9. Here those keep the width of 16:9 and show more above and below.
unsafe fn narrow_view() {
    static SET: std::sync::Mutex<f64> = std::sync::Mutex::new(1.0);
    let (w, h) = (r32(RENDERER + 0x18) as f64, r32(RENDERER + 0x1c) as f64);
    if w <= 0.0 || h <= 0.0 { return; }
    let taller = taller(w / h, settings().view);
    let mut set = SET.lock().unwrap();
    if *set == taller { return; }
    *set = taller;
    conquest_runtime::set_constant(0xa0_0438, 0.5625 * settings().view * taller);
    conquest_runtime::set_constant(0xa0_0758, 55.125 * settings().view * taller);
}
/// How much larger the vertical angle has to be for a picture of this shape.
fn taller(shape: f64, view: f64) -> f64 {
    let cut = 16.0 / 9.0 / shape;
    if cut <= 1.001 { return 1.0; } // 1366 x 768 counts as 16:9
    let half = (55.125 * view / 2.0).to_radians();
    (half.tan() * cut).atan() / half
}

/// Starts the sound system: (settings, settings for Windows). The byte at +0x28
/// of the latter lets it play on while another window is active.
#[unsafe(no_mangle)]
unsafe fn f_00560d90(c: &mut Cpu) {
    if settings().background_sound { w8(r32(c.esp + 8) + 0x28, 1); }
    o_00560d90(c)
}

/// The player closed the window. The game ends once the level it loads is
/// ready, which may be never. Before its first page is there the original
/// leaves a page that does not exist yet, and fails; nothing is open then that
/// could be lost, so the program just ends.
#[unsafe(no_mangle)]
unsafe fn f_0089fbbb(c: &mut Cpu) {
    if online::before_the_menus() { conquest_runtime::screen::end_now(); }
    conquest_runtime::screen::end_soon();
    o_0089fbbb(c)
}

/// Makes room for a stack frame of more than a page (eax bytes). Windows lets a
/// thread's stack grow only by the page that comes next, so the original reads
/// from each on the way down. The translation leaves out reads whose result
/// nobody uses, and the first large frame of a thread was an access violation.
#[unsafe(no_mangle)]
unsafe fn f_00610720(c: &mut Cpu) {
    touch_pages(c);
    o_00610720(c)
}
/// The same routine in binkw32.dll.
#[unsafe(no_mangle)]
unsafe fn f_18002100(c: &mut Cpu) {
    touch_pages(c);
    o_18002100(c)
}
unsafe fn touch_pages(c: &Cpu) {
    for page in 1..=c.eax / 4096 { core::ptr::read_volatile(c.esp.wrapping_sub(page * 4096) as *const u8); }
    core::ptr::read_volatile(c.esp.wrapping_sub(c.eax) as *const u8);
}

/// The game's own start of the sound system: al tells whether it worked. Nobody
/// looks at it, and the next step then writes to an address near 0.
#[unsafe(no_mangle)]
unsafe fn f_008563ce(c: &mut Cpu) {
    // For tests: as if it failed before it built anything.
    if std::env::var_os("CONQUEST_SOUND").is_some_and(|v| v == "fails") { (c.eax, c.esp) = (0, c.esp + 4) } else { o_008563ce(c) }
    if c.eax as u8 == 0 && r8(SOUND) != 0 {
        conquest_runtime::log("the sound system did not start: the game runs without sound");
        w8(SOUND, 0);
    }
}

/// Sets the HUD's fade (eax: 0 to 100, edx: the HUD's movie). 00745bf9 lowers it
/// by whole steps only: above 66 frames per second a step is less than one, and
/// the picture stays black. It gets here by a jump, so [esp] is where it returns.
#[unsafe(no_mangle)]
unsafe fn f_00730926(c: &mut Cpu) {
    whole_steps(c);
    o_00730926(c)
}
/// Replaces the new value in eax by one that keeps the fraction of each step.
unsafe fn whole_steps(c: &mut Cpu) {
    static REST: std::sync::Mutex<f64> = std::sync::Mutex::new(0.0);
    let hud = r32(c.edx + 0x14);
    if r32(c.esp) == 0x8b_54c3 && r8(hud + 0xd0) == 0 {
        let mut rest = REST.lock().unwrap();
        *rest += (if r8(hud + 0x74) != 0 { 50.0 } else { -200.0 / 3.0 }) * rf32(0xcd_88f4) as f64;
        let whole = rest.trunc();
        *rest -= whole;
        c.eax = r32(c.edx + 0x94).wrapping_add(whole as i32 as u32);
    }
}

/// Sets up the mouse (eax). What its buttons do (DIMOUSESTATE2 at +288h) stays as the
/// memory was before, until Windows lets the game read the mouse for the first time:
/// buttons that nobody presses, and that then never count as newly pressed.
#[unsafe(no_mangle)]
unsafe fn f_00679485(c: &mut Cpu) {
    for n in 0..5 { w32(c.eax + 0x288 + n * 4, 0); }
    o_00679485(c)
}

/// Input for one step of the game. Originally it uses whatever a thread
/// sampled some milliseconds ago, twice if the game is faster than that thread.
#[unsafe(no_mangle)]
unsafe fn f_007da360(c: &mut Cpu) {
    check::maths(c);
    detail();
    screen::level_over();
    narrow_view();
    play::resize(c);
    let manager = r32(c.esp + 4);
    let active = r8(0xa3_e850) != 0;
    if active && (r8(0xcd_7fa4) != 0 || r8(0xcd_7fa5) != 0) {
        // As in the input thread: take its lock (8), sample, release it.
        let saved = Saved::of(c);
        c.eax = 8;
        push(c, 0x7d_9ed3);
        f_0067b7f3(c);
        c.esp = saved.0[4];
        push(c, manager);
        push(c, 0x7d_9ed3);
        f_007d9d2e(c);
        c.esp = saved.0[4];
        c.eax = 8;
        push(c, 0x7d_9ed3);
        f_0067b19d(c);
        saved.restore(c);
    }
    let players = r32(manager + 0x5554);
    let player = if players == 0 { 0 } else { r32(players) };
    if player != 0 { controls::own_buttons(player); }
    play::press(manager, player);
    let sampled = r8(manager + 0x21e4) != 0 || r32(manager + 0x21d8) != r32(manager + 0x21dc);
    o_007da360(c);
    let players = r32(manager + 0x5554);
    let player = if players == 0 { 0 } else { r32(players) };
    if sampled {
        if player != 0 { smooth_mouse(manager, player); controls::esc_goes_back(c, player); controls::last_used(player); }
    } else {
        // The window is not active: nothing moves and no key stays down.
        for at in [0x44b4, 0x44b8, 0x44bc] { w32(manager + at, 0); }
        // Two more copies, of the last samples and of typed characters: a ring
        // is empty if it ends where it begins and is not marked as full.
        for (ends, begins, full) in [(0x4308, 0x430c, 0x4314), (0x45c0, 0x45c4, 0x45cc)] {
            w32(manager + ends, r32(manager + begins));
            w8(manager + full, 0);
        }
        if player != 0 {
            for map in [0x10, 0x38, 0x60] {
                for e in entries(player + map) {
                    w8(e + 0xc, if r8(e + 0xc) < 2 { 1 } else { 0 });
                    w32(e + 0x10, 0);
                    w8(e + 0x15, 0);
                }
            }
        }
    }
    play::observe(manager, player);
    online::step(c);
    hosting::step(c);
    people::step(c);
    joining::step(c);
    scene::step(c);
}
/// Entries of 0x18 bytes: action, type (one byte), channel, state (one byte),
/// value, two flags. A map has room for 256; unused ones have type 0.
unsafe fn entries(map: u32) -> impl Iterator<Item = u32> {
    let (n, first) = (r32(map), r32(map + 8));
    (0..if first == 0 { 0 } else { n.min(256) }).map(move |i| first + i * 0x18)
}
/// Two cameras read the mouse as if it were a stick, from movement per sample.
/// Give them movement per second with the player's own settings instead; at
/// the default sensitivity that equals the original.
unsafe fn smooth_mouse(manager: u32, player: u32) {
    let profiles = r32(PROFILES);
    let profile = if profiles == 0 { 0 } else { r32(profiles + 0x162c) };
    let axis = |rate: u32, inverted: u32| {
        let (s, turn) = if profile == 0 { (0.5, false) } else { (rf32(profile + 0x60), r8(profile + inverted) != 0) };
        let v = rf32(manager + rate) * (0.2 + 2.8 * s) / 1088.0 / 1.6;
        if turn { -v } else { v }
    };
    let (x, y) = (axis(0x44b4, 0x70), axis(0x44b8, 0x71));
    for e in entries(player + 0x38) {
        if r8(e + 4) != 2 { continue; }
        let v = match r32(e + 8) { 8 => -x, 9 => x, 10 => -y, 11 => y, _ => continue };
        wf32(e + 0x10, v.max(0.0));
    }
}
