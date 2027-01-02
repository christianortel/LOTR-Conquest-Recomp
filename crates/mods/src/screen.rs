//! Menus, HUD, loading screens and videos on screens of another shape than 16:9.
//! The game stretches or cuts them; here they get a 16:9 area in the middle.

use crate::{RENDERER, Saved, push};
use conquest_cpu::*;
use conquest_link::call_indirect;
use conquest_runtime::settings::settings;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

unsafe extern "Rust" {
    fn o_00746dea(c: &mut Cpu);
    fn o_00746e42(c: &mut Cpu);
    fn o_008ff874(c: &mut Cpu);
    fn o_00725c3b(c: &mut Cpu);
    fn o_00746d28(c: &mut Cpu);
    fn o_0074a1af(c: &mut Cpu);
    fn o_0069e741(c: &mut Cpu);
    fn o_0074a439(c: &mut Cpu);
    fn o_0073e096(c: &mut Cpu);
    fn f_0074a195(c: &mut Cpu);
    fn f_0068bc76(c: &mut Cpu);
    fn f_0068bc18(c: &mut Cpu);
}

/// Left and top of each movie's viewport, for the mouse.
static ORIGIN: Mutex<[(i32, i32); 32]> = Mutex::new([(0, 0); 32]);
/// Bit n: movie n is a loading screen and needs black sides.
static LOADING: AtomicU32 = AtomicU32::new(0);
/// How much the HUD was narrowed, and its left edge.
static HUD_CUT: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));
/// The view the HUD was last measured for (left edge, width), then its HUD's
/// area. Only for a narrowed HUD.
static VIEW: Mutex<Option<[f32; 4]>> = Mutex::new(None);
/// For each movie that is a narrowed HUD: how far its contents have to move to
/// the right, and the width of its view.
static SHIFT: Mutex<[(f64, f64); 32]> = Mutex::new([(0.0, 0.0); 32]);
/// Bit n: movie n belongs to the menus.
static MENU: AtomicU32 = AtomicU32::new(0);
/// Bit n: the film in slot n is the background of the menus.
static BACKGROUND: AtomicU32 = AtomicU32::new(0);
/// Frames for which the menus show a page without a film behind it.
static NO_FILM: AtomicU32 = AtomicU32::new(0);

unsafe fn size() -> (i32, i32) {
    (r32(RENDERER + 0x18) as i32, r32(RENDERER + 0x1c) as i32)
}
/// Width of the area for a screen; 16:9, 16:10, 4:3 and near misses such as
/// 1366 x 768 keep all of it.
fn width_for(w: i32, h: i32) -> i32 {
    if w as i64 * 10 <= h as i64 * 18 { w } else { h * 16 / 9 }
}

/// Every movie's viewport: (id, viewport by value).
#[unsafe(no_mangle)]
unsafe fn f_00746dea(c: &mut Cpu) {
    let caller = r32(c.esp);
    let id = r32(c.esp + 4) & 31;
    let v = c.esp + 8;
    let (w, h) = size();
    let r = width_for(w, h);
    let left = (w - r) / 2;
    LOADING.fetch_and(!(1 << id), Relaxed);
    if caller == 0x73_cfb5 { MENU.fetch_or(1 << id, Relaxed); } else { MENU.fetch_and(!(1 << id), Relaxed); }
    if left > 0 {
        let area = match caller {
            // Menus, dialogs, subtitles of cut scenes, power summary. The in-game menu
            // stays in the middle by itself, and its dark sheet covers the sides.
            0x73_cfb5 | 0x8c_c930 => Some((0, h)),
            // Loading screen and filler are 5:3 and cover the area.
            0x91_76bb | 0x72_1f42 => {
                if caller == 0x91_76bb { LOADING.fetch_or(1 << id, Relaxed); }
                Some(((h - r * 768 / 1280) / 2, r * 768 / 1280))
            }
            _ => None,
        };
        if let Some((top, height)) = area {
            for (at, value) in [(0x08, left), (0x0c, top), (0x10, r), (0x14, height), (0x18, left), (0x1c, 0), (0x20, r), (0x24, h)] {
                w32(v + at, value as u32);
            }
            w32(v + 0x30, r32(v + 0x30) | 4);
        }
    }
    // The HUD's own movie also draws dark sheets, the black bars of cut scenes and
    // fades. For those it gets the whole view; `f_00746d28` moves its contents.
    let view = VIEW.lock().unwrap().take().filter(|_| caller == 0x93_b9a5);
    SHIFT.lock().unwrap()[id as usize] = view.map_or((0.0, 0.0), |[x, w, left, _]| {
        for (at, value) in [(0x08, x), (0x10, w), (0x18, x), (0x20, w)] { w32(v + at, value as i32 as u32); } // view and scissor
        ((left - x) as f64, w as f64)
    });
    ORIGIN.lock().unwrap()[id as usize] = (r32(v + 0x08) as i32, r32(v + 0x0c) as i32);
    o_00746dea(c)
}

/// Mouse position for a movie, which counts from its viewport.
#[unsafe(no_mangle)]
unsafe fn f_00746e42(c: &mut Cpu) {
    let (left, top) = ORIGIN.lock().unwrap()[c.ecx as usize & 31];
    w32(c.esp + 4, r32(c.esp + 4).wrapping_sub(left as u32));
    w32(c.esp + 8, r32(c.esp + 8).wrapping_sub(top as u32));
    o_00746e42(c)
}

/// Camera viewport. Where the HUD asks, it gets the HUD's area.
#[unsafe(no_mangle)]
unsafe fn f_008ff874(c: &mut Cpu) {
    let (caller, at, size) = (r32(c.esp), c.ecx, c.esi);
    o_008ff874(c);
    let text_box = caller == 0x73_0a1e;
    if !text_box && !matches!(caller, 0x93_b885 | 0x93_b33b | 0x93_b496 | 0x8c_9a7e | 0x92_b6af | 0x72_59d1) { return; }
    let (w, h) = (rf32(size), rf32(size + 4));
    let r = (h * settings().hud).floor().min(w);
    let left = ((w - r) / 2.0).floor();
    let narrowed = left >= 2.0;
    if caller == 0x93_b885 {
        *HUD_CUT.lock().unwrap() = if narrowed { ((w - r) as f64, left as f64) } else { (0.0, 0.0) };
    }
    if caller == 0x93_b885 {
        // Also where the picture is larger than the sheets, as with 3840 x 2160.
        let (left, r) = if narrowed { (left, r) } else { (0.0, w) };
        *VIEW.lock().unwrap() = (narrowed || w > SHEET.0 || h > SHEET.1).then(|| [rf32(at), w, rf32(at) + left, r]);
    }
    if !narrowed { return; }
    wf32(size, r);
    wf32(at, if text_box { 0.0 } else { rf32(at) + left });
}

/// Script call(?, name, arguments). Two HUD calls carry positions.
#[unsafe(no_mangle)]
unsafe fn f_00725c3b(c: &mut Cpu) {
    let (name, args) = (r32(c.esp + 8), r32(c.esp + 0xc));
    let (cut, left) = *HUD_CUT.lock().unwrap();
    match name {
        // exSetScreenSize: the width, so the script sees a 16:9 screen.
        0x9e_b9a4 => wf64(args + 0x28, rf64(args + 0x28) - cut),
        // exSetCrosshairPos: x, counted from the HUD's area.
        0x9e_bb68 => wf64(args + 8, rf64(args + 8) - left),
        // exCloseTextBox
        0x9e_bca8 => crate::controls::hint_closed(rf64(args + 8)),
        _ => {}
    }
    o_00725c3b(c)
}

/// How large the HUD's black sheets are, in pixels of the screen.
const SHEET: (f32, f32) = (3000.0, 2000.0);

/// Draws movie eax.
#[unsafe(no_mangle)]
unsafe fn f_00746d28(c: &mut Cpu) {
    let id = c.eax as usize & 31;
    let movie = if r8(c.ecx + 0x6_c740) != 0 { r32(c.ecx + id as u32 * 0xc + 0x6e8) } else { 0 };
    if movie != 0 { DRAWN.fetch_or(1, Relaxed); }
    if LOADING.load(Relaxed) >> id & 1 != 0 || NO_FILM.load(Relaxed) > 0 && MENU.load(Relaxed) >> id & 1 != 0 { black_sides(c, false); }
    if movie != 0 && MENU.load(Relaxed) >> id & 1 != 0 { page_sides(c, movie, id as u32); }
    let (shift, wide) = SHIFT.lock().unwrap()[id];
    if movie != 0 && wide > 0.0 {
        set_number(c, movie, c"_root._x", shift);
        let over = |size: f64, sheet: f32| (size / sheet as f64 * 100.0).ceil().max(100.0);
        let scale = over(wide, SHEET.0);
        set_number(c, movie, c"_root.m_fade._yscale", over(size().1 as f64, SHEET.1));
        for path in [c"_root.m_fade._xscale", c"_root.m_letterbox_top._xscale", c"_root.m_letterbox_bottom._xscale"] { set_number(c, movie, path, scale); }
        if shift > 0.0 { widen_sheets(c, movie, shift, wide); }
    }
    o_00746d28(c);
}
/// The dark sheets behind the class page and the map end before the sides of a
/// very wide screen; this darkens the rest as much.
unsafe fn widen_sheets(c: &mut Cpu, movie: u32, shift: f64, wide: f64) {
    let (h, mut sheets) = (size().1 as f32, vec![]);
    // Clip, left and right of its sheet, how dark that is.
    for (name, left, right, dark) in [(["_root.m_charselect_left._visible\0", "_root.m_charselect_left._alpha\0", "_root.m_charselect_left._x\0", "_root.m_charselect_left._xscale\0"], -705.0, 1255.0, 0.755),
        (["_root.m_spawnselect._visible\0", "_root.m_spawnselect._alpha\0", "_root.m_spawnselect._x\0", "_root.m_spawnselect._xscale\0"], -1000.0, 1000.0, 0.70)] {
        let [seen, alpha, x, scale] = name.map(|n| unsafe { number(c, movie, core::ffi::CStr::from_bytes_with_nul_unchecked(n.as_bytes())) });
        if seen == 0.0 || alpha <= 0.0 || scale <= 0.0 { continue; }
        let much = (dark * alpha.min(100.0) / 100.0) as f32;
        let (from, to) = (shift + x + left * scale / 100.0, shift + x + right * scale / 100.0);

        if from > 0.0 { sheets.push(Sheet { part: [0.0, 0.0, from.round() as f32, h], left: much, right: much, down: false, colour: 0 }); }
        if to < wide { sheets.push(Sheet { part: [to.round() as f32, 0.0, wide as f32, h], left: much, right: much, down: false, colour: 0 }); }
    }
    if !sheets.is_empty() { darken(c, &sheets); }
}
/// What the menus lay over the film from one edge of their picture to the other
/// goes on at the sides of a wide screen. Rows are those of the movies: of 768
/// the screen shows 24 to 744.
unsafe fn page_sides(c: &mut Cpu, movie: u32, id: u32) {
    let (w, h) = size();
    let left = (w - width_for(w, h)) / 2;
    if left <= 0 { return; }
    let mut sheets = vec![];
    // Rows from and to, how dark at the first and the last, colour.
    let mut both = |from: f64, to: f64, first: f64, last: f64, colour: u32| {
        let y = |row: f64| ((row - 24.0) / 720.0 * h as f64).round() as f32;
        for (x0, x1) in [(0, left), (w - left, w)] {
            sheets.push(Sheet { part: [x0 as f32, y(from), x1 as f32, y(to)], left: first as f32, right: last as f32, down: true, colour });
        }
    };
    match file(c.ecx, id) {
        // The dark foot behind the buttons.
        "border" => {
            both(555.9, 687.2, 0.0, 0.5, 0);
            both(687.2, 769.1, 0.5, 0.85, 0);
        }
        "serverlistings" | "serversetup" | "leaderboard" => both(0.0, 768.0, 0.25, 0.25, 0),
        "controllerconfigpc" => {
            both(0.0, 768.0, 0.25, 0.25, 0);
            // The bar that asks for a key.
            if number(c, movie, c"_root.m_warning._visible") != 0.0 {
                for (from, to, much) in [(637.5, 638.9, 1.0), (638.9, 675.5, 0.3), (675.5, 676.8, 1.0)] { both(from, to, much, much, 0xeb1010); }
            }
        }
        // Entering a name.
        "profileselect" if number(c, movie, c"_root.m_overlay._visible") != 0.0 => {
            for (from, to, first, last) in [(-3.6, 234.3, 0.2, 1.0), (234.3, 600.3, 1.0, 1.0), (600.3, 774.3, 1.0, 0.2)] { both(from, to, first, last, 0); }
        }
        // The choice of games above the lobby.
        "pclobby" | "multibase" if number(c, movie, c"_root.Game_Selection._visible") != 0.0 => {
            let much = if number(c, movie, c"_root.Game_Selection._currentframe") == 2.0 { 0.8 } else { 0.95 };
            both(0.0, 768.0, much, much, 0);
        }
        // Black above and below; it comes with frames 2 to 15 and goes with 16 to 30.
        "credits" => {
            let frame = number(c, movie, c"_root._currentframe");
            let much = if frame > 15.0 { (30.0 - frame) / 14.0 } else { (frame - 2.0) / 13.0 }.clamp(0.0, 1.0);
            for (from, to, first, last) in [(0.0, 58.5, 1.0, 1.0), (58.5, 268.9, 1.0, 0.0), (491.3, 701.7, 0.0, 1.0), (701.7, 768.0, 1.0, 1.0)] { both(from, to, first * much, last * much, 0); }
        }
        "dialogbox" | "systemdialog" => go_on(c, movie, left),
        _ => {}
    }
    if !sheets.is_empty() { darken(c, &sheets); }
}
/// A movie's file name without folder and ending. `manager`: that of the movies.
unsafe fn file<'a>(manager: u32, id: u32) -> &'a str {
    let kind = r32(manager + id * 0xc + 0x6ec);
    let name = if kind == 0 { 0 } else { r32(kind) };
    if name == 0 { return ""; }
    let name = core::ffi::CStr::from_ptr(name as *const core::ffi::c_char).to_str().unwrap_or("");
    name.rsplit(['/', '\\']).next().unwrap_or("").split('.').next().unwrap_or("")
}
/// A dialog's haze, band and lines of runes go on to the edges of the screen: it is
/// drawn again beside itself, without its text and buttons. The runes repeat every 768 pixels.
unsafe fn go_on(c: &mut Cpu, movie: u32, left: i32) {
    let (w, h) = size();
    let step = (h as f64 * 768.0 / 720.0).round() as i32;
    let saved = Saved::of(c);
    c.esp = (c.esp - 0x80) & !7;
    let (kept, view) = (c.esp, c.esp + 0x40);
    let call = |c: &mut Cpu, index: u32, arg: Option<u32>| unsafe {
        let esp = c.esp;
        if let Some(arg) = arg { push(c, arg); }
        push(c, 0x74_6d28);
        c.ecx = movie;
        call_indirect(c, r32(r32(movie) + index));
        c.esp = esp;
    };
    call(c, 0x54, Some(kept)); // GetViewport
    // No text and no buttons there. The line above the buttons is bright in the
    // middle: it goes on as faint as at its end.
    let beside = [(c"_root.dialog_text._visible", 0.0), (c"_root.m_timer._visible", 0.0), (c"_root.button0._visible", 0.0), (c"_root.button1._visible", 0.0), (c"_root.button2._visible", 0.0), (c"_root.m_buttonBack._xscale", 10000.0), (c"_root.m_buttonBack._x", -1600.0)];
    let own = beside.map(|(path, to)| (path, to, unsafe { number(c, movie, path) }));
    for (path, to, v) in own { if v != 0.0 { set_number(c, movie, path, to); } }
    for n in 1.. {
        // Beside what is already drawn; `far` is how much of the side is left.
        let far = left - (n - 1) * step;
        if far <= 0 { break; }
        for (moved, from) in [(-n * step, (far - step).max(0)), (n * step, w - far)] {
            for k in 0..13 { w32(view + k * 4, r32(kept + k * 4)); }
            for (at, v) in [(0x08, r32(kept + 8) as i32 + moved), (0x18, from), (0x1c, 0), (0x20, far.min(step)), (0x24, h)] { w32(view + at, v as u32); }
            w32(view + 0x30, r32(view + 0x30) | 4);
            call(c, 0x50, Some(view)); // SetViewport
            call(c, 0x74, None); // Display
        }
    }
    for (path, _, v) in own { if v != 0.0 { set_number(c, movie, path, v); } }
    call(c, 0x50, Some(kept));
    saved.restore(c);
}
/// Reads a number or a yes/no from a movie; 0 if it has no such one.
unsafe fn number(c: &mut Cpu, movie: u32, path: &core::ffi::CStr) -> f64 {
    let saved = Saved::of(c);
    c.esp = (c.esp - 64) & !7;
    let value = c.esp;
    w32(value, 0);
    push(c, path.as_ptr() as u32);
    push(c, value);
    push(c, 0x74_6d28);
    c.ecx = movie;
    call_indirect(c, r32(r32(movie) + 0x30)); // GetVariable
    let found = match r32(value) { 2 => r8(value + 8) as f64, 3 => rf64(value + 8), _ => 0.0 };
    saved.restore(c);
    found
}
/// Sets a number in a movie, if it has such a one.
pub unsafe fn set_number(c: &mut Cpu, movie: u32, path: &core::ffi::CStr, to: f64) {
    let saved = Saved::of(c);
    c.esp = (c.esp - 64) & !7;
    let value = c.esp;
    w32(value, 3);
    wf64(value + 8, to);
    for a in [0, value, path.as_ptr() as u32, 0x74_6d28] { push(c, a); }
    c.ecx = movie;
    call_indirect(c, r32(r32(movie) + 0x2c)); // SetVariable
    saved.restore(c);
}

/// The menus draw themselves; eax or ecx: the menus. Page 8 (levels of a campaign) has no film.
#[unsafe(no_mangle)]
unsafe fn f_0073e096(c: &mut Cpu) {
    let menus = c.ecx;
    o_0073e096(c);
    let page = if r32(menus + 0x390) == 0 { r32(0xe5_60e0) } else { r32(r32(menus + 0x38c) + 8) };
    // A dialog leaves the page below it as it is.
    if page == 8 { NO_FILM.store(3, Relaxed); } else if page != 0 { NO_FILM.store(0, Relaxed); } else if NO_FILM.load(Relaxed) > 0 { NO_FILM.store(3, Relaxed); }
}
/// Once per frame.
pub fn frame() {
    let _ = NO_FILM.try_update(Relaxed, Relaxed, |n| n.checked_sub(1));
}
/// Opens a film; returns its slot.
#[unsafe(no_mangle)]
unsafe fn f_0074a439(c: &mut Cpu) {
    let caller = r32(c.esp);
    o_0074a439(c);
    let bit = 1u32.checked_shl(c.eax).unwrap_or(0);
    // The two places of the menus.
    if (0x73_d446..0x73_d560).contains(&caller) { BACKGROUND.fetch_or(bit, Relaxed); } else { BACKGROUND.fetch_and(!bit, Relaxed); }
}
/// Draws the video in a slot (eax: manager). Byte +0x122 of a slot asks for the
/// 16:9 area instead of the whole screen.
#[unsafe(no_mangle)]
unsafe fn f_0074a1af(c: &mut Cpu) {
    let index = r32(c.esp + 4);
    let slot = c.eax + 0x10 + index * 0x128;
    fit_video(c);
    let kept = r8(slot + 0x122) != 0;
    if kept { black_sides(c, true); }
    // The same tests as the game's: it draws nothing without a picture.
    let (picture, area) = (r32(slot + 0x11c), r32(c.eax + 0x604));
    let drawn = r32(slot) != 0 && r32(slot + 0x10c) == 0 && r8(slot + 0x120) == 0;
    if drawn { DRAWN.fetch_or(2, Relaxed); }
    o_0074a1af(c);
    if kept && drawn && BACKGROUND.load(Relaxed) >> (index & 31) & 1 != 0 { mirror_sides(c, picture, area); }
}

/// Continues the menus' background to the sides of a wide screen, as in a mirror
/// and darker towards the edges. `picture`: the film's textures.
/// `area`: the game's shape for films that fill the picture; it is lent to the
/// two sides in turn and then put back.
unsafe fn mirror_sides(c: &mut Cpu, picture: u32, area: u32) {
    let (w, h) = size();
    let r = width_for(w, h);
    let left = (w - r) / 2;
    if left <= 0 || area == 0 { return; }
    // From the edge of the film to the edge of the screen, and how much of the film fits there.
    let (edge, share) = (r as f32 / w as f32, left as f32 / r as f32);
    // They also cover two columns of the film: its outermost one shows a little
    // of the other side, as its texture repeats.
    let (over, first) = (4.0 / w as f32, 1.5 / r as f32);
    let shape = w as f32 / h as f32 / (16.0 / 9.0);
    let (l, m) = (0.5 - 1f32.min(shape) / 2.0, 0.5 + 1f32.min(shape) / 2.0);
    for (x, u, draw) in [([-1.0, over - edge], [share, first], true), ([edge - over, 1.0], [1.0 - first, 1.0 - share], true), ([-1.0, 1.0], [l, m], false)] {
        if !corners(c, area, &[(0, [x[0], x[1], x[0], x[1]]), (0xc, [u[0], u[1], u[0], u[1]])]) { return; }
        if !draw { break; }
        let saved = Saved::of(c);
        c.eax = picture;
        push(c, area);
        push(c, 0x74_a1af);
        f_0074a195(c);
        saved.restore(c);
    }
    let (w, h, left) = (w as f32, h as f32, left as f32);
    let dim = |x0: f32, x1: f32, left: f32, right: f32| Sheet { part: [x0, 0.0, x1, h], left, right, down: false, colour: 0 };
    let (near, far) = (left * 0.55, w - left * 0.55);
    darken(c, &[dim(0.0, near, 0.97, 0.6), dim(near, left, 0.6, 0.0), dim(w - left, far, 0.0, 0.6), dim(far, w, 0.6, 0.97)]);
}

/// The game shapes its two areas for films once, for the resolution it starts
/// with: +0x600 is 16:9 inside the picture, +0x604 the whole picture. The menus'
/// background uses the second on screens narrower than 16:9, always cut to 4:3.
/// This does both again for a new resolution, the second without distortion.
unsafe fn fit_video(c: &mut Cpu) {
    static BUILT: Mutex<(i32, i32)> = Mutex::new((0, 0));
    let (now, kept, filling) = (size(), r32(c.eax + 0x600), r32(c.eax + 0x604));
    let mut built = BUILT.lock().unwrap();
    if *built == now || now.0 <= 0 || now.1 <= 0 || kept == 0 || filling == 0 { return; }
    let shape = now.0 as f32 / now.1 as f32 / (16.0 / 9.0);
    let (x, y) = (1f32.min(1.0 / shape), 1f32.min(shape));
    let (l, r) = (0.5 - y / 2.0, 0.5 + y / 2.0); // 0.125 and 0.875 on 4:3, as in the game
    if corners(c, kept, &[(0, [-x, x, -x, x]), (4, [-y, -y, y, y])]) && corners(c, filling, &[(0xc, [l, r, l, r])]) { *built = now; }
}
/// Changes numbers of the four corners (0x14 bytes each) in a vertex buffer.
unsafe fn corners(c: &mut Cpu, buffer: u32, changes: &[(u32, [f32; 4])]) -> bool {
    let saved = Saved::of(c);
    (c.eax, c.ecx) = (0, buffer);
    push(c, 0);
    push(c, 0x74_a1af);
    f_0068bc76(c); // lock
    let at = c.eax;
    c.esp = saved.0[4];
    if at != 0 {
        for &(field, four) in changes {
            for (n, v) in four.into_iter().enumerate() { wf32(at + n as u32 * 0x14 + field, v); }
        }
        (c.eax, c.edi) = (!0, 0);
        push(c, buffer);
        push(c, 0x74_a1af);
        f_0068bc18(c); // unlock
    }
    saved.restore(c);
    at != 0
}

/// A sheet (0 is black) over a part of the picture (left, top, right, bottom), from 0
/// (clear) to 1 at its left and right side, or with `down` at its top and bottom.
#[derive(Clone, Copy)]
struct Sheet { part: [f32; 4], left: f32, right: f32, down: bool, colour: u32 }
unsafe fn darken(c: &mut Cpu, sheets: &[Sheet]) {
    let device = r32(RENDERER + 0x15688);
    if device == 0 { return; }
    let (w, h) = size();
    let saved = Saved::of(c);
    c.esp -= 256;
    let (data, state) = (c.esp, c.esp + 200);
    w32(state, 0);
    method(c, device, 59, &[1, state]); // CreateStateBlock: everything as it is
    let kept = r32(state);
    if kept != 0 {
        for (n, v) in [0, 0, w as u32, h as u32, 0, 1f32.to_bits()].into_iter().enumerate() { w32(data + n as u32 * 4, v); }
        method(c, device, 47, &[data]); // SetViewport
        for n in [92, 107] { method(c, device, n, &[0]); } // no shaders
        method(c, device, 65, &[0, 0]); // no texture
        method(c, device, 89, &[0x44]); // SetFVF: screen position and colour
        // No depth, alpha, stencil or scissor test, no culling, no fog; blend by alpha.
        for (n, v) in [(7, 0), (15, 0), (52, 0), (174, 0), (22, 1), (28, 0), (8, 3), (168, 15), (194, 0), (206, 0), (27, 1), (171, 1), (19, 5), (20, 6)] { method(c, device, 57, &[n, v]); }
        // The colour as given.
        for (stage, n, v) in [(0, 1, 2), (0, 2, 0), (0, 4, 2), (0, 5, 0), (1, 1, 1), (1, 4, 1)] { method(c, device, 67, &[stage, n, v]); }
        for &Sheet { part: [x0, y0, x1, y1], left, right, down, colour } in sheets {
            let (a, b) = if down { (left, right) } else { (right, left) };
            for (n, (x, y, much)) in [(x0, y0, left), (x1, y0, a), (x0, y1, b), (x1, y1, right)].into_iter().enumerate() {
                let at = data + n as u32 * 20;
                // Corners of pixels, half a pixel before their centres.
                for (k, v) in [x - 0.5, y - 0.5, 0.0, 1.0].into_iter().enumerate() { wf32(at + k as u32 * 4, v); }
                w32(at + 16, ((much.clamp(0.0, 1.0) * 255.0).round() as u32) << 24 | colour);
            }
            method(c, device, 83, &[5, 2, data, 20]); // DrawPrimitiveUP
        }
        method(c, kept, 5, &[]); // put everything back
        method(c, kept, 2, &[]);
    }
    saved.restore(c);
}

/// Paints what is left and right of the 16:9 area black, with a film also what is
/// above and below. The engine sets the state it needs again afterwards.
unsafe fn black_sides(c: &mut Cpu, film: bool) {
    let (w, h) = size();
    let r = width_for(w, h);
    let left = (w - r) / 2;
    let top = if film && left <= 0 { (h - w * 9 / 16) / 2 } else { 0 };
    let device = r32(RENDERER + 0x15688);
    if left <= 0 && top <= 0 || device == 0 { return; }
    let parts = if left > 0 { [0, 0, left, h, left + r, 0, w, h] } else { [0, 0, w, top, 0, h - top, w, h] };
    let saved = Saved::of(c);
    // Room for the viewport and two rectangles on the game's stack.
    c.esp -= 64;
    let data = c.esp;
    for (n, v) in [0, 0, w, h, 0, 1f32.to_bits() as i32].into_iter().chain(parts).enumerate() { w32(data + n as u32 * 4, v as u32); }
    method(c, device, 57, &[174, 0]); // SetRenderState: no scissor
    method(c, device, 47, &[data]); // SetViewport
    method(c, device, 43, &[2, data + 24, 1, 0xff00_0000, 0, 0]); // Clear the colour
    saved.restore(c);
}
/// Calls a method of a COM object on the game's stack.
unsafe fn method(c: &mut Cpu, object: u32, index: u32, args: &[u32]) {
    let esp = c.esp;
    for &a in args.iter().rev() { push(c, a); }
    push(c, object);
    push(c, 0x74_a1af);
    call_indirect(c, r32(r32(object) + index * 4));
    c.esp = esp;
}

/// What this frame shows on top of the scene: 1 a movie, 2 a film.
static DRAWN: AtomicU32 = AtomicU32::new(0);
/// Whether the level is over: 0 no, 1 yes, 2 and its film has been shown or the
/// picture has been faded out.
static OVER: AtomicU32 = AtomicU32::new(0);
/// Runs with every step of the game: a level is loaded and its HUD in state 8,
/// which is so before the first cut scene and after the end.
pub unsafe fn level_over() {
    let follow = |from: u32, by: u32| if from == 0 { 0 } else { r32(from + by) };
    let hud = follow(follow(r32(0xcd_7f20), 0x24), 0x84);
    if r32(crate::WORLD) != 0 && hud != 0 && r32(hud + 0x2c) == 8 {
        // The HUD's fade: at 100 the game itself wants the picture black.
        let movie = r32(hud + 0x10);
        let faded = movie != 0 && r32(movie + 0x94) == 100;
        OVER.fetch_max(1 + faded as u32, Relaxed);
    } else {
        OVER.store(0, Relaxed);
    }
}
/// The end of a frame's drawing. Between the film at the end of a mission (or the
/// page after a defeat) and the next loading screen the game draws the emptied
/// level, which is nothing but its haze: a grey flash of half a second and more.
/// Black instead.
#[unsafe(no_mangle)]
unsafe fn f_0069e741(c: &mut Cpu) {
    let drawn = DRAWN.swap(0, Relaxed);
    if drawn & 2 != 0 { let _ = OVER.compare_exchange(1, 2, Relaxed, Relaxed); }
    if drawn == 0 && OVER.load(Relaxed) == 2 {
        let (w, h) = size();
        darken(c, &[Sheet { part: [0.0, 0.0, w as f32, h as f32], left: 1.0, right: 1.0, down: false, colour: 0 }]);
    }
    o_0069e741(c)
}
