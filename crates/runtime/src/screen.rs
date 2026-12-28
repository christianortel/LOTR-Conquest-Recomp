//! The game's window: borderless at desktop size, and the pointer kept inside.
//!
//! The game can only do exclusive full screen or a framed window. A framed
//! window that would not fit on the monitor is turned into a borderless one
//! here, so that the picture always gets exactly the size chosen in the game:
//! at any other size than it asked for, the game stops drawing.
//!
//! A borderless window always covers its monitor. If the picture is smaller, it goes to
//! the middle, into a window of its own inside, and what is beside it is black.

use crate::settings::settings;
use crate::log;
use crate::win::*;
use conquest_cpu::{r32, wf32};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rect { left: i32, top: i32, right: i32, bottom: i32 }

#[link(name = "user32")]
unsafe extern "system" {
    fn AdjustWindowRect(r: *mut Rect, style: u32, menu: i32) -> i32;
    fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: P, menu: P, inst: P, param: P) -> P;
    fn SetWindowLongA(w: P, index: i32, v: u32) -> u32;
    fn SetWindowPos(w: P, after: P, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
    fn GetSystemMetrics(n: i32) -> i32;
    fn SetProcessDpiAwarenessContext(c: i32) -> i32;
    fn EnumDisplaySettingsW(device: *const u16, n: u32, mode: *mut u16) -> i32;
    fn SetCursor(c: P) -> P;
    fn GetWindowRect(w: P, r: *mut Rect) -> i32;
    fn GetWindowLongA(w: P, index: i32) -> u32;
    fn ClipCursor(r: *const Rect) -> i32;
    fn GetForegroundWindow() -> P;
    fn AllowSetForegroundWindow(pid: u32) -> i32;
    fn GetClientRect(w: P, r: *mut Rect) -> i32;
    fn ClientToScreen(w: P, p: *mut Rect) -> i32;
    fn MessageBoxW(w: P, t: *const u16, c: *const u16, f: u32) -> i32;
    fn PostMessageA(w: P, message: u32, a: u32, b: u32) -> i32;
    fn ShowWindow(w: P, how: i32) -> i32;
    fn SetFocus(w: P) -> P;
    fn ScreenToClient(w: P, p: *mut Rect) -> i32;
    fn GetCursorPos(p: *mut Rect) -> i32;
    fn RegisterClassExW(c: *const u32) -> u16;
    fn DefWindowProcW(w: P, message: u32, a: u32, b: u32) -> u32;
    fn SetLayeredWindowAttributes(w: P, key: u32, alpha: u8, flags: u32) -> i32;
}
#[link(name = "gdi32")]
unsafe extern "system" { fn GetStockObject(n: i32) -> u32; }

/// The style the game gives its framed window.
const FRAMED: u32 = 0x90ce_0000;
static CLOSED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
/// For tests: closes the game's window as its close button does.
pub fn close_window() {
    let w = unsafe { r32(WINDOW) } as P;
    log(format!("closing the window {w:?}"));
    let _ = CLOSED.set(std::time::Instant::now());
    if !w.is_null() { unsafe { PostMessageA(w, 0x10, 0, 0) }; }
}
pub fn since_closing() -> String {
    CLOSED.get().map(|t| format!(", {:.1} s after its window was closed", t.elapsed().as_secs_f32())).unwrap_or_default()
}

/// Ends the program at once, as the game does it.
pub fn end_now() -> ! {
    log("the game was closed before its menus were there");
    crate::system::unlock();
    unsafe { TerminateProcess(GetCurrentProcess(), 0) };
    loop { std::thread::park(); }
}
/// Whether the player has closed the window: an error on the way out is not worth a message.
static ENDING: AtomicBool = AtomicBool::new(false);
pub(crate) fn ending() -> bool { ENDING.load(Relaxed) }
/// Ends the program if the game has not done so itself in 5 s.
pub fn end_soon() {
    ENDING.store(true, Relaxed);
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(5));
            log("the game did not end within 5 s after its window was closed, and was stopped");
            crate::system::unlock();
            unsafe { TerminateProcess(GetCurrentProcess(), 0) };
        });
    });
}

/// Without a frame. The system menu has to exist when the window is created, for
/// the game to take resizing out of it. Exclusive full screen looks the same.
const PLAIN: u32 = 0x900a_0000;
/// Not 0 in a window.
const WINDOWED: u32 = 0xd1_770c;
/// The scene; width, height and shape of its picture are at +0x40, +0x44, +0x50.
const SCENE: u32 = 0xcd_7e4c;
const WINDOW: u32 = 0xa4_a6ec;
const BACK_BUFFER: u32 = 0xd1_76ec;

/// Size and refresh rate of the primary monitor. While it sleeps, Windows may
/// report 1024 x 768.
pub fn desktop() -> (i32, i32, u32) {
    // DEVMODEW: its size is at byte 68, the refresh rate at byte 184.
    let mut mode = [0u16; 110];
    mode[34] = 220;
    let rate = if unsafe { EnumDisplaySettingsW(core::ptr::null(), !0, mode.as_mut_ptr()) } != 0 { mode[92] as u32 | (mode[93] as u32) << 16 } else { 60 };
    unsafe { (GetSystemMetrics(0), GetSystemMetrics(1), rate.max(60)) }
}
/// What the screen really shows per second. Windows says 0 or 1 if it does not know.
pub fn shown() -> u32 {
    let mut mode = [0u16; 110];
    mode[34] = 220;
    let rate = if unsafe { EnumDisplaySettingsW(core::ptr::null(), !0, mode.as_mut_ptr()) } != 0 { mode[92] as u32 | (mode[93] as u32) << 16 } else { 0 };
    if rate < 24 { 60 } else { rate }
}
/// The monitor the game chose; before it has, the primary one.
fn monitor() -> Rect {
    let m = unsafe { *((0xa4_a588 + (r32(0xa3_e854) & 7) * 16) as *const Rect) };
    if m.right > m.left && m.bottom > m.top { m } else { unsafe { Rect { left: 0, top: 0, right: GetSystemMetrics(0), bottom: GetSystemMetrics(1) } } }
}
/// The size of the picture in a borderless window, once there is one.
static INSIDE: Mutex<Option<(i32, i32)>> = Mutex::new(None);
/// Whether a picture of this size gets a window without a frame.
fn borderless(w: i32, h: i32) -> bool {
    // What became smaller by `shaped` stays what it was.
    if *INSIDE.lock().unwrap() == Some((w, h)) { return true; }
    let (m, mut r) = (monitor(), Rect { left: 0, top: 0, right: w, bottom: h });
    unsafe { AdjustWindowRect(&mut r, FRAMED, 0) };
    r.right - r.left > m.right - m.left || r.bottom - r.top > m.bottom - m.top
}
/// The picture with the widest shape that the player wants (`picture` in conquest.ini). What
/// is hardly wider stays as it is, such as 3440 x 1440 with 21:9.
fn shaped(w: i32, h: i32, widest: f64) -> (i32, i32) {
    if w as f64 <= h as f64 * widest * 1.02 { (w, h) } else { ((h as f64 * widest).round() as i32 & !1, h) }
}
/// A borderless window for a picture of this size: it covers the monitor, or more if the
/// picture is larger.
fn cover(w: i32, h: i32) -> (i32, i32, i32, i32) {
    let m = monitor();
    (m.left, m.top, w.max(m.right - m.left), h.max(m.bottom - m.top))
}
/// Where a picture of this size begins in a window whose inside is this large.
fn begin(outer: (i32, i32), inner: (i32, i32)) -> (i32, i32) { (((outer.0 - inner.0) / 2).max(0), ((outer.1 - inner.1) / 2).max(0)) }

/// Windows inside the game's one: for the picture, and the black ones beside it. They are
/// disabled, so that the mouse and the keys go to the game's window as ever.
static CANVAS: AtomicU32 = AtomicU32::new(0);
static BLACK: [AtomicU32; 4] = [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)];
/// Whether the picture is in `CANVAS`.
static BESIDE: AtomicBool = AtomicBool::new(false);
/// On the thread of the game's window, which has to look after them.
unsafe fn make_canvas(parent: P) {
    unsafe extern "system" fn quiet_window(w: P, message: u32, a: u32, b: u32) -> u32 { unsafe { DefWindowProcW(w, message, a, b) } }
    unsafe {
        let own = GetModuleHandleA(core::ptr::null()) as P;
        for (all, name, brush) in [(core::slice::from_ref(&CANVAS), "ConquestPicture", 0), (&BLACK[..], "ConquestBlack", GetStockObject(4))] {
            let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
            RegisterClassExW([48, 0, quiet_window as *const () as u32, 0, 0, own as u32, 0, 0, brush, 0, name.as_ptr() as u32, 0].as_ptr());
            for one in all { one.store(CreateWindowExW(0, name.as_ptr(), name.as_ptr(), 0x4800_0000, 0, 0, 0, 0, parent, core::ptr::null_mut(), own, core::ptr::null_mut()) as u32, Relaxed); }
        }
    }
}
/// Shares out the inside of a borderless window, after it got its place.
unsafe fn share_out(outer: (i32, i32), inner: (i32, i32)) {
    let (x, y) = begin(outer, inner);
    let beside = (x > 0 || y > 0) && CANVAS.load(Relaxed) != 0;
    // Left and right of it, above and below; a picture may be smaller both ways, such as 1680 x 1050 on 1920 x 1080.
    let (right, below) = (x + inner.0, y + inner.1);
    let black = [(0, 0, x, outer.1), (right, 0, outer.0 - right, outer.1), (x, 0, inner.0, y), (x, below, inner.0, outer.1 - below)];
    let all = core::iter::once((&CANVAS, (x, y, inner.0, inner.1))).chain(BLACK.iter().zip(black));
    for (one, (x, y, w, h)) in all {
        let one = one.load(Relaxed) as P;
        // No activation, no order; shown or hidden; without waiting for the window's thread.
        if !one.is_null() { unsafe { SetWindowPos(one, core::ptr::null_mut(), x, y, w, h, if beside { 0x4054 } else { 0x4097 }) }; }
    }
    BESIDE.store(beside, Relaxed);
}
/// The window that a picture is shown in: 0 for the game's own.
pub fn canvas() -> u32 { if BESIDE.load(Relaxed) && unsafe { r32(WINDOWED) } != 0 { CANVAS.load(Relaxed) } else { 0 } }
/// Where the picture begins in the game's window.
unsafe fn origin(w: P) -> (i32, i32) {
    if canvas() == 0 || w as u32 != unsafe { r32(WINDOW) } { return (0, 0); }
    let mut r = Rect::default();
    unsafe { GetClientRect(w, &mut r) };
    INSIDE.lock().unwrap().map_or((0, 0), |inner| begin((r.right, r.bottom), inner))
}
/// The game's pointer counts from the picture: it compares where the pointer is on the screen
/// with the inside of its window before it takes the mouse, and asks for the place in it after.
pub unsafe extern "system" fn cursor_pos(p: *mut Rect) -> i32 {
    unsafe {
        let ok = GetCursorPos(p);
        if let Some(r) = canvas_place() { (*p).left -= r.left; (*p).top -= r.top; }
        ok
    }
}
pub unsafe extern "system" fn screen_to_client(w: P, p: *mut Rect) -> i32 {
    if canvas() == 0 || w as u32 != unsafe { r32(WINDOW) } { return unsafe { ScreenToClient(w, p) }; }
    // `cursor_pos` has done it. What is left of the picture the game takes for far right of it.
    unsafe { (*p).left = (*p).left.max(0); (*p).top = (*p).top.max(0); }
    1
}
/// Really to the screen, for `SetCursorPos`.
pub unsafe extern "system" fn client_to_screen(w: P, p: *mut Rect) -> i32 {
    unsafe { let (x, y) = origin(w); (*p).left += x; (*p).top += y; ClientToScreen(w, p) }
}
/// The size of the picture, as the renderer has it.
fn picture() -> (i32, i32) {
    unsafe { (r32(BACK_BUFFER) as i32, r32(BACK_BUFFER + 4) as i32) }
}
/// What the game's last question about a window's outer size came to.
static PLAINLY: AtomicBool = AtomicBool::new(false);

/// Without this Windows reports a smaller screen when it scales the desktop.
pub fn use_real_pixels() {
    unsafe { SetProcessDpiAwarenessContext(-4) };
}

/// Lets the process that shows the game's window put it in front.
pub fn pass_on_front(pid: u32) {
    unsafe { AllowSetForegroundWindow(pid) };
}

/// A first `pc.ini` that fits this computer; the game's own is 800 x 600.
pub fn first_settings(path: &std::path::Path) -> std::io::Result<()> {
    if path.exists() { return Ok(()); }
    let (w, h, rate) = desktop();
    let mut s = format!("[Display]\r\nWidth {w}\r\nHeight {h}\r\nRefresh {rate}\r\nVsync 1\r\nFullscreen 0\r\nWidescreen 1\r\n");
    for name in ["Texture", "Model", "Shadow", "Particle", "Shader", "Environment", "Lighting", "Culling", "Bloom", "CorpseCount"] { s += &format!("Perf_{name} 2\r\n"); }
    s += "Perf_CorpseLifetime 3\r\n";
    std::fs::write(path, s)
}

pub unsafe extern "system" fn adjust_window_rect(r: *mut Rect, style: u32, menu: i32) -> i32 {
    unsafe {
        let n = *r;
        let plain = style == FRAMED && borderless(n.right - n.left, n.bottom - n.top);
        PLAINLY.store(plain, Relaxed);
        if plain { 1 } else { AdjustWindowRect(r, style, menu) }
    }
}
pub unsafe extern "system" fn create_window(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: P, menu: P, inst: P, param: P) -> P {
    let plain = style == FRAMED && PLAINLY.load(Relaxed);
    let inner = shaped(w, h, settings().picture);
    *INSIDE.lock().unwrap() = plain.then_some(inner);
    let (style, (x, y, w, h)) = if plain { (PLAIN, cover(w, h)) } else { (style, (x, y, w, h)) };
    // Never the sunken edge: it makes the inside smaller than the picture.
    let ex = ex & !0x300 | 0x4_0000;
    if unseen() {
        // Layered, let through by the mouse, not in the taskbar, never activated.
        let ex = ex & !0x4_0000 | 0x808_00a0;
        unsafe {
            let (outer, w) = ((w, h), CreateWindowExW(ex, class, name, style & !0x1000_0000, x, y, w, h, parent, menu, inst, param));
            SetLayeredWindowAttributes(w, 0, 0, 2);
            make_canvas(w);
            if plain { share_out(outer, inner); }
            ShowWindow(w, 8);
            // The game has to think that it is active: WM_ACTIVATEAPP.
            PostMessageA(w, 0x1c, 1, 0);
            return w;
        }
    }
    unsafe {
        let (outer, w) = ((w, h), CreateWindowExW(ex, class, name, style, x, y, w, h, parent, menu, inst, param));
        make_canvas(w);
        if plain { share_out(outer, inner); }
        w
    }
}
/// Test runs draw into a window that nobody sees and that takes neither the
/// keyboard nor the mouse. `CONQUEST_SHOW=1` shows it.
pub fn unseen() -> bool {
    static SHOW: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    quiet() && !*SHOW.get_or_init(|| std::env::var_os("CONQUEST_SHOW").is_some())
}
pub unsafe extern "system" fn show_window(w: P, how: i32) -> i32 {
    unsafe { ShowWindow(w, if unseen() && how != 0 { 8 } else { how }) }
}
pub unsafe extern "system" fn set_focus(w: P) -> P {
    if unseen() { return core::ptr::null_mut(); }
    unsafe { SetFocus(w) }
}
pub unsafe extern "system" fn set_window_long(w: P, index: i32, v: u32) -> u32 {
    unsafe {
        let plain = index == -16 && v == FRAMED && borderless(picture().0, picture().1);
        SetWindowLongA(w, index, if plain { PLAIN } else { v })
    }
}
/// The game sizes its window (flags 0x40), measures the inside and takes that
/// as the picture's size, and only later sets the window's style (then with
/// flags 0x60). The style has to be right before it measures.
pub unsafe extern "system" fn set_window_pos(w: P, after: P, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32 {
    let plain = borderless(picture().0, picture().1);
    // The game cuts what is larger than the monitor, but tells only the
    // renderer. It draws nothing until its next step corrects the scene too.
    // It also gets less if the player wants a picture that is less wide.
    let inner = if plain { shaped(width, height, settings().picture) } else { (width, height) };
    let cut = flags == 0x40 && plain && inner != picture();
    *INSIDE.lock().unwrap() = plain.then_some(inner);
    let ((x, y, width, height), flags) = (if plain { cover(width, height) } else { (x, y, width, height) }, if flags == 0x40 { 0x60 } else { flags });
    unsafe {
        SetWindowLongA(w, -16, if plain { PLAIN } else { FRAMED });
        let ok = SetWindowPos(w, after, x, y, width, height, if unseen() { flags | 0x14 } else { flags });
        share_out((width, height), inner);
        let scene = r32(SCENE);
        if cut && scene != 0 {
            for (at, v) in [(0x40, inner.0 as f32), (0x44, inner.1 as f32), (0x50, inner.0 as f32 / inner.1 as f32)] { wf32(scene + at, v); }
        }
        ok
    }
}

/// The picture gets the size of the window's inside, or of its part for the picture. `CONQUEST_SIZE=3840x1080`
/// draws for another size, to test without such a monitor.
pub unsafe extern "system" fn client_rect(w: P, r: *mut Rect) -> i32 {
    let size = std::env::var("CONQUEST_SIZE").ok().and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))));
    unsafe {
        let ok = GetClientRect(w, r);
        let ours = w as u32 == r32(WINDOW) || r32(WINDOW) == 0;
        if let Some((w, h)) = size.map(|(w, h)| shaped(w, h, settings().picture)).or(INSIDE.lock().unwrap().filter(|_| ours && canvas() != 0)) { *r = Rect { left: 0, top: 0, right: w, bottom: h }; }
        ok
    }
}

/// Test runs: they leave the player's pointer, ears and attention alone.
pub fn quiet() -> bool {
    static QUIET: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *QUIET.get_or_init(|| std::env::var_os("CONQUEST_QUIET").is_some())
}

/// Whether Windows has to keep the PC and its screen awake, until the same thread says
/// otherwise or ends. A test run leaves the screen of whoever works here alone.
pub fn stay_awake(on: bool) {
    let (before, what) = keep_awake(on);
    log(if before == 0 { "Windows does not say whether the PC stays awake".into() } else { format!("the PC {}", ["may fall asleep again", "stays awake", "", "and its screen stay awake"][(what & 3) as usize]) });
}
/// What was asked for before, 0 if Windows does not want it; and what is asked for now.
fn keep_awake(on: bool) -> (u32, u32) {
    // ES_CONTINUOUS, ES_SYSTEM_REQUIRED, ES_DISPLAY_REQUIRED.
    let what = 0x8000_0000 | if !on { 0 } else if quiet() { 1 } else { 3 };
    (unsafe { SetThreadExecutionState(what) }, what)
}

/// Where the picture's own window is on the screen, while there is one.
fn canvas_place() -> Option<Rect> {
    let mut r = Rect::default();
    let c = canvas();
    (c != 0 && unsafe { GetWindowRect(c as P, &mut r) } != 0).then_some(r)
}
/// The window and the picture in it, in words.
pub fn describe_window() -> String {
    let (mut outer, mut inner) = (Rect::default(), Rect::default());
    let style = unsafe {
        let w = r32(WINDOW) as P;
        GetWindowRect(w, &mut outer);
        GetClientRect(w, &mut inner);
        GetWindowLongA(w, -16)
    };
    let (w, h) = picture();
    let beside = canvas_place().map_or(String::new(), |r| format!(" at {},{} to {},{}, black beside it", r.left, r.top, r.right, r.bottom));
    format!("window {},{} to {},{} ({}), inside {} x {}, picture {w} x {h}{}", outer.left, outer.top, outer.right, outer.bottom, if style & 0xc0_0000 == 0 { "borderless" } else { "framed" }, inner.right, inner.bottom, beside)
}

static CLIPPED: AtomicBool = AtomicBool::new(false);
/// The game calls this every frame while its window is active.
pub unsafe extern "system" fn set_cursor(c: P) -> P {
    if settings().lock_pointer && !quiet() { unsafe { hold_pointer() } }
    unsafe { SetCursor(c) }
}
unsafe fn hold_pointer() {
    unsafe {
        let w = r32(WINDOW) as P;
        if w.is_null() || GetForegroundWindow() != w { return release_pointer(); }
        let mut r = Rect::default();
        client_rect(w, &mut r);
        // Works on one point; a rectangle is two of them.
        client_to_screen(w, &mut r);
        client_to_screen(w, (&raw mut r.right).cast());
        if r.right > r.left && r.bottom > r.top { ClipCursor(&r); CLIPPED.store(true, Relaxed); }
    }
}
/// Called while the game is not the active window.
pub fn release_pointer() {
    if CLIPPED.swap(false, Relaxed) { unsafe { ClipCursor(core::ptr::null()) }; }
}

/// Tells the player something. Runs that nobody watches only log it.
pub fn tell(title: &str, text: &str, kind: u32) -> i32 {
    crate::log(format!("message: [{title}] {text}"));
    if quiet() { return 1; }
    release_pointer();
    let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // Shown in front of the game's window.
    unsafe { MessageBoxW(core::ptr::null_mut(), w(text).as_ptr(), w(title).as_ptr(), kind | 0x5_0000) }
}

#[cfg(test)]
mod tests {
    use super::*;
    /// (screen, widest shape) and the picture in it.
    #[test]
    fn shapes() {
        const FULL: f64 = f64::INFINITY; const WIDE: f64 = 64.0 / 27.0; const NORMAL: f64 = 16.0 / 9.0;
        for (screen, shape, picture, at) in [((3840, 1080), FULL, (3840, 1080), (0, 0)), ((3840, 1080), WIDE, (2560, 1080), (640, 0)), ((3840, 1080), NORMAL, (1920, 1080), (960, 0)),
            ((5120, 1440), WIDE, (3412, 1440), (854, 0)), ((5120, 1440), NORMAL, (2560, 1440), (1280, 0)), ((3440, 1440), WIDE, (3440, 1440), (0, 0)), ((3440, 1440), NORMAL, (2560, 1440), (440, 0)),
            ((1920, 1080), NORMAL, (1920, 1080), (0, 0)), ((1920, 1080), WIDE, (1920, 1080), (0, 0)), ((1366, 768), NORMAL, (1366, 768), (0, 0)), ((1920, 1200), NORMAL, (1920, 1200), (0, 0)), ((1280, 1024), NORMAL, (1280, 1024), (0, 0))] {
            let got = shaped(screen.0, screen.1, shape);
            assert_eq!((got, begin(screen, got)), (picture, at), "{screen:?} {shape}");
            // The game asks again with what it got.
            assert_eq!(shaped(got.0, got.1, shape), got);
        }
        assert_eq!(begin((1920, 1080), (3840, 1080)), (0, 0));
    }
    /// Windows tells what the same thread has asked for before.
    #[test]
    fn awake_and_back() {
        // A test run too, and every test of this program asks only once whether it is one.
        unsafe { std::env::set_var("CONQUEST_QUIET", "1"); }
        let (_, what) = keep_awake(true);
        assert_eq!(keep_awake(false).0, what);
        assert_eq!(keep_awake(false).0, 0x8000_0000);
    }
}
