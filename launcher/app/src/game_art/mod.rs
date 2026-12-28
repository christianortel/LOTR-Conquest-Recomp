//! The game's own art for the launcher: its two fonts, its paintings and maps,
//! the gold name, the tengwar, and the lines, bands and frames of its menus.
//!
//! Nothing of it is in this program. It is read from the player's own files
//! while the launcher runs, on a thread of its own; until something has come, and
//! if a file is missing or damaged, `paint` says `false` and the page shows its
//! plain look. So a page is written once, like this:
//!
//! ```ignore
//! let logo = Want::new(Of::Logo);
//! if !app.art.paint(ui.painter(), rect, &logo, Color32::WHITE) { words(ui, "Conquest Launcher"); }
//! ```
//!
//! `read.rs` reads the files, `font.rs` writes the fonts, `make.rs` makes the
//! pictures, `store.rs` keeps what took long, `draw.rs` has the bands and frames.

pub mod draw;
pub mod font;
pub mod make;
pub mod read;
pub mod store;

pub use make::{Of, Shade, Tone, Want};

use crate::Wake;
use egui::{Color32, ColorImage, Context, Mesh, Painter, Rangef, Rect, TextureHandle, TextureOptions, pos2};
use font::Fonts;
use make::Maker;
use read::Picture;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

/// Pictures for the window are kept up to this many bytes; then the ones that
/// were not wanted for the longest time go. What a page wants all the time stays,
/// however much it is. At 1920 x 1080 a picture behind a whole page has 8 MB.
const MOST: usize = 48 << 20;
/// The thread that reads and makes them (`errors::watch` knows it by this).
pub const THREAD: &str = "game art";
/// It has had an error and does nothing any more: what was asked for will not come.
pub static BROKEN: AtomicBool = AtomicBool::new(false);
/// Between two pictures of something that moves.
pub const STEP: Duration = Duration::from_millis(33);
/// In how many seconds a picture appears that was not there before.
const APPEARS: f32 = 0.35;

/// What a picture is like at the moment.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    Ready,
    /// It is being made; the window is woken when it has come.
    Coming,
    /// No game, or its file is missing or not what it should be.
    Missing,
}

/// The game's art as far as it is there. A copy is the same collection.
#[derive(Clone)]
pub struct GameArt(Rc<RefCell<Inner>>);
struct Inner {
    wake: Wake,
    folder: Option<(PathBuf, PathBuf)>,
    maker: Option<(Sender<Ask>, Receiver<Told>)>,
    /// The game's letters, and which reading they are from.
    fonts: Option<Fonts>,
    waiting: bool,
    round: u64,
    ready: Vec<Ready>,
    /// Not made yet. Only one size of each part, so that a window which is being
    /// dragged does not ask for hundreds.
    asked: Vec<Want>,
    missing: Vec<Of>,
    glows: Vec<draw::Glow>,
    still: bool,
}
struct Ask { want: Want, size: [usize; 2], scale: f32 }
enum Told { Fonts(Option<Fonts>), Made(Ask, Option<Picture>) }
struct Ready {
    want: Want,
    size: [usize; 2],
    /// How many pixels a point had when it was made.
    scale: f32,
    /// More than one if it is larger than a texture may be: where each lies.
    parts: Vec<([usize; 4], TextureHandle)>,
    /// egui's number of the picture for which it was last wanted.
    used: u64,
    shown: bool,
    /// When it was first shown, if nothing was in its place before.
    since: Option<f64>,
}

impl GameArt {
    /// Without any pictures until `open`.
    pub fn new(wake: Wake) -> GameArt {
        GameArt(Rc::new(RefCell::new(Inner { wake, folder: None, maker: None, fonts: None, waiting: false, round: 0, ready: vec![], asked: vec![], missing: vec![], glows: vec![], still: !animations() })))
    }
    /// Reads from this folder of the game from now on, and keeps what takes long
    /// to make in `own`. Returns at once; the same folder again changes nothing.
    pub fn open(&self, game: &Path, own: &Path) {
        let folder = Some((game.to_path_buf(), own.to_path_buf()));
        let i = &mut *self.0.borrow_mut();
        if i.folder == folder { return; }
        i.forget();
        i.folder = folder;
        i.start();
    }
    /// Back to the plain look.
    pub fn close(&self) { let i = &mut *self.0.borrow_mut(); if i.folder.is_some() { i.forget(); } }

    /// Whether nothing fades or turns: as the player has set it in Windows, or
    /// as a test wants it.
    pub fn still(&self) -> bool { self.0.borrow().still }
    pub fn set_still(&self, still: bool) { self.0.borrow_mut().still = still; }

    /// Waits for the game's letters, but no longer than this. For the moment
    /// before the window opens: then its words do not change under the eyes.
    pub fn wait_for_letters(&self, most: Duration) {
        let end = Instant::now() + most;
        let i = &mut *self.0.borrow_mut();
        while i.waiting && let Some((_, told)) = &i.maker {
            match told.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(Told::Fonts(f)) => (i.fonts, i.waiting) = (f, false),
                // Too early for a picture; it will be asked for again.
                Ok(Told::Made(a, _)) => i.asked.retain(|w| *w != a.want),
                Err(_) => return,
            }
        }
    }
    /// Gives egui the game's letters if they have come, or the plain ones if the
    /// game has gone. To be called before the first picture and whenever the page
    /// changes, not at any moment: all words change their width. Tells whether
    /// anything changed; it counts from the next picture on.
    pub fn letters(&self, ctx: &Context) -> bool {
        let i = &mut *self.0.borrow_mut();
        i.hear(ctx);
        let now = if i.fonts.is_some() { i.round } else { 0 };
        if ctx.data(|d| d.get_temp(letters_id())) == Some(now) { return false; }
        ctx.set_fonts(font::definitions(i.fonts.as_ref()));
        ctx.data_mut(|d| d.insert_temp(letters_id(), now));
        ctx.request_repaint();
        i.glows.clear();
        true
    }
    /// Whether egui has the game's letters.
    pub fn has_letters(&self, ctx: &Context) -> bool { ctx.data(|d| d.get_temp::<u64>(letters_id())).is_some_and(|n| n > 0) }

    /// Fills `rect` with this picture, or says that it is not there (yet). The
    /// first time it appears slowly. A picture comes in exactly the size of its
    /// place, in the screen's own pixels; while the window is being resized, the
    /// one for the size before is shown.
    pub fn paint(&self, painter: &Painter, rect: Rect, want: &Want, tint: Color32) -> bool { self.show(painter, rect, want, tint, true) }

    /// Asks for a picture without showing it, for instance for the next page.
    pub fn state(&self, ctx: &Context, rect: Rect, want: &Want) -> State {
        let i = &mut *self.0.borrow_mut();
        i.hear(ctx);
        i.state(ctx, pixels(ctx, rect), want)
    }

    fn show(&self, painter: &Painter, rect: Rect, want: &Want, tint: Color32, slowly: bool) -> bool {
        let ctx = painter.ctx();
        let i = &mut *self.0.borrow_mut();
        i.hear(ctx);
        let size = pixels(ctx, rect);
        if i.state(ctx, size, want) == State::Missing { return false; }
        let scale = ctx.pixels_per_point();
        let exact = |r: &Ready| r.is(want, size, scale);
        // Nearly the same one: the window has another size now.
        let near = |r: &Ready| like(&r.want, want) && r.size.iter().zip(size).all(|(&a, b)| a * 2 >= b && b * 2 >= a);
        let Some(n) = i.ready.iter().position(exact).or_else(|| i.ready.iter().rposition(near)) else { return false };
        let (now, pass) = (ctx.input(|i| i.time), ctx.cumulative_pass_nr());
        let stood_in = i.ready.iter().any(|r| near(r) && r.shown);
        let r = &mut i.ready[n];
        if !r.shown && slowly && !i.still && !stood_in { r.since = Some(now); }
        (r.used, r.shown) = (pass, true);
        let light = r.since.map_or(1.0, |s| ((now - s) as f32 / APPEARS).clamp(0.0, 1.0));
        if light < 1.0 { ctx.request_repaint_after(STEP); } else { r.since = None; }
        r.put(painter, on_pixels(ctx, rect), size, if light < 1.0 { tint.gamma_multiply(light) } else { tint });
        // Those for the sizes before are not needed any more.
        if exact(r) { i.ready.retain(|r| r.used + 1 >= pass || exact(r) || !near(r)); }
        true
    }
}
fn letters_id() -> egui::Id { egui::Id::unique("letters of the game") }
/// The same picture, perhaps cut for another size of the window. Then the smaller
/// part lies in the larger one; two tiles with different places of one map are
/// two pictures.
fn like(a: &Want, b: &Want) -> bool {
    let near = |a: Rangef, b: Rangef| {
        let (short, long) = (a.span().min(b.span()), a.span().max(b.span()));
        a.max.min(b.max) - a.min.max(b.min) >= short / 2.0 && short >= long / 4.0
    };
    let part = a.part == b.part || near(a.part.x_range(), b.part.x_range()) && near(a.part.y_range(), b.part.y_range());
    part && a.of == b.of && a.tone == b.tone && a.round == b.round && a.shades.len() == b.shades.len()
}

impl Inner {
    fn forget(&mut self) {
        // The thread ends when nobody can ask it any more.
        (self.maker, self.folder, self.fonts, self.waiting) = (None, None, None, false);
        self.ready.retain(|r| r.want.of.ours());
        self.asked.clear();
        self.missing.clear();
    }
    fn start(&mut self) {
        let ((ask, asked), (tell, told)) = (channel::<Ask>(), channel());
        let (game, own) = self.folder.clone().unwrap_or_default();
        let (wake, with_game) = (self.wake.clone(), self.folder.is_some());
        let thread = std::thread::Builder::new().name(THREAD.into()).spawn(move || {
            if with_game {
                if tell.send(Told::Fonts(Fonts::read(&game))).is_err() { return; }
                wake();
            }
            let mut maker = Maker::new(game, own);
            loop {
                let next = asked.try_recv().or_else(|e| if e == TryRecvError::Empty { maker.keep(); asked.recv().map_err(|_| e) } else { Err(e) });
                let Ok(a) = next else { return };
                let made = maker.make(&a.want, a.size, a.scale);
                if tell.send(Told::Made(a, made)).is_err() { return; }
                wake();
            }
        });
        if thread.is_err() { return; }
        self.maker = Some((ask, told));
        self.waiting = with_game;
        self.round += 1;
    }
    /// Takes over what the thread has made.
    fn hear(&mut self, ctx: &Context) {
        loop {
            let Some((_, told)) = &self.maker else { return };
            match told.try_recv() {
                Ok(Told::Fonts(f)) => (self.fonts, self.waiting) = (f, false),
                Ok(Told::Made(a, made)) => {
                    self.asked.retain(|w| *w != a.want);
                    match made { Some(p) => self.add(ctx, a.want, p, a.scale), None => self.missing.push(a.want.of) }
                }
                Err(TryRecvError::Empty) if !BROKEN.swap(false, Relaxed) => return,
                // It cannot go on: what was asked for will not come.
                Err(_) => { self.missing.extend(self.asked.drain(..).map(|w| w.of)); self.maker = None; self.waiting = false; }
            }
        }
    }
    fn add(&mut self, ctx: &Context, want: Want, p: Picture, scale: f32) {
        let side = ctx.input(|i| i.max_texture_side).max(64);
        let [w, h] = p.size;
        let load = |image| ctx.load_texture("game art", image, TextureOptions::LINEAR);
        let parts = if w <= side && h <= side { vec![([0, 0, w, h], load(ColorImage::new(p.size, p.pixels)))] } else {
            (0..h).step_by(side).flat_map(|y| (0..w).step_by(side).map(move |x| [x, y, side.min(w - x), side.min(h - y)])).map(|[x, y, wide, high]| {
                let pixels = (y..y + high).flat_map(|y| p.pixels[y * w + x..][..wide].iter().copied()).collect();
                ([x, y, wide, high], load(ColorImage::new([wide, high], pixels)))
            }).collect()
        };
        let pass = ctx.cumulative_pass_nr();
        self.ready.push(Ready { want, size: p.size, scale, parts, used: pass, shown: false, since: None });
        loop {
            let bytes: usize = self.ready.iter().map(|r| r.size[0] * r.size[1] * 4).sum();
            let oldest = self.ready.iter().enumerate().filter(|(_, r)| r.used + 1 < pass).min_by_key(|(_, r)| r.used).map(|(n, _)| n);
            match oldest { Some(n) if bytes > MOST => { self.ready.remove(n); } _ => break }
        }
    }
    fn state(&mut self, ctx: &Context, size: [usize; 2], want: &Want) -> State {
        if !make::possible(size) || !want.real() || self.missing.contains(&want.of) || self.folder.is_none() && !want.of.ours() { return State::Missing; }
        let scale = ctx.pixels_per_point();
        if let Some(r) = self.ready.iter_mut().find(|r| r.is(want, size, scale)) { r.used = ctx.cumulative_pass_nr(); return State::Ready; }
        // These take less time than the way to the thread and back.
        if let Of::Ground | Of::Orb(_) = want.of {
            let p = make::ours(want, size, scale);
            self.add(ctx, want.clone(), p, scale);
            return State::Ready;
        }
        if self.asked.iter().any(|a| like(a, want)) { return State::Coming; }
        if self.maker.is_none() { self.start(); }
        let Some((ask, _)) = &self.maker else { return State::Missing };
        if ask.send(Ask { want: want.clone(), size, scale }).is_err() { return State::Missing; }
        self.asked.push(want.clone());
        State::Coming
    }
}
impl Ready {
    /// Whether it was made for exactly this. Layers and the edge of the parchment
    /// are measured in points, so with them the scale counts as well.
    fn is(&self, want: &Want, size: [usize; 2], scale: f32) -> bool {
        self.size == size && self.want == *want && (self.scale == scale || want.shades.is_empty() && want.of != Of::Sheet)
    }
    /// `size` is that of the place, in pixels. If this picture has another one, it
    /// is stretched. That takes ten times as long, so while a window is being drawn
    /// larger bit by bit, a large picture stays as it is and only its last pixels
    /// are repeated.
    fn put(&self, painter: &Painter, rect: Rect, size: [usize; 2], tint: Color32) {
        let nearly = size[0] * size[1] > 200_000 && size.iter().zip(self.size).all(|(a, b)| a.abs_diff(b) <= 64);
        // Where a part of the picture goes on one of the axes, and from where in its texture.
        let spans = |axis: usize, from: usize, long: usize| -> Vec<[f32; 4]> {
            let (old, new) = (self.size[axis], size[axis]);
            let (at, one) = ([rect.min.x, rect.min.y][axis], [rect.width(), rect.height()][axis] / new.max(1) as f32);
            let end = from + long;
            if !nearly { let k = new as f32 / old as f32; return vec![[at + from as f32 * k * one, at + end as f32 * k * one, 0.0, 1.0]]; }
            let place = |n: usize| at + n as f32 * one;
            let mut all = vec![];
            if from < new { all.push([place(from), place(end.min(new)), 0.0, (end.min(new) - from) as f32 / long as f32]); }
            if end == old && old < new { let last = 1.0 - 0.5 / long as f32; all.push([place(old), place(new), last, last]); }
            all
        };
        for ([x, y, wide, high], texture) in &self.parts {
            let mut m = Mesh::with_texture(texture.id());
            for [x0, x1, u0, u1] in spans(0, *x, *wide) {
                for [y0, y1, v0, v1] in spans(1, *y, *high) { m.add_rect_with_uv(Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), Rect::from_min_max(pos2(u0, v0), pos2(u1, v1)), tint); }
            }
            painter.add(m);
        }
    }
}

/// Exactly on the pixels of the screen.
pub fn on_pixels(ctx: &Context, r: Rect) -> Rect {
    let scale = ctx.pixels_per_point();
    let on = |p: egui::Pos2| pos2((p.x * scale).round() / scale, (p.y * scale).round() / scale);
    Rect::from_min_max(on(r.min), on(r.max))
}
fn pixels(ctx: &Context, r: Rect) -> [usize; 2] {
    let scale = ctx.pixels_per_point();
    if !r.is_finite() { return [0, 0]; }
    let size = |a: f32, b: f32| ((b * scale).round() - (a * scale).round()).clamp(0.0, 1e6) as usize;
    [size(r.min.x, r.max.x), size(r.min.y, r.max.y)]
}
/// "Animation effects" in the settings of Windows.
fn animations() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut on = 1i32;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    on != 0
}
