//! What the game's menus are made of, drawn by the launcher itself: bands and
//! lines that fade at their ends, silver frames, orbs; and the picture behind a
//! page, which slowly becomes another one.
//!
//! In software a pixel of a band costs about five times as much as one of a
//! picture that hides what is behind it. So bands are for small places; a layer
//! over a whole page belongs into its picture (`Shade`).

use super::{GameArt, Of, STEP, State, Want, on_pixels, pixels};
use egui::{Color32, ColorImage, Context, Galley, Mesh, Painter, Pos2, Rangef, Rect, TextureHandle, TextureOptions, Vec2, pos2, vec2};
use std::sync::Arc;

pub const fn rgb(c: u32) -> Color32 { Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8) }
pub const SILVER: Color32 = rgb(0xb9bcc0);

// ---- bands and lines ----

/// Colours at shares of the way, from 0 to 1.
pub type Stops<'a> = &'a [(f32, Color32)];

/// Full between two shares of the way, and fading to nothing at both ends.
pub fn fading(c: Color32, from: f32, to: f32) -> [(f32, Color32); 4] { [(0.0, Color32::TRANSPARENT), (from, c), (to, c), (1.0, Color32::TRANSPARENT)] }

/// A band whose colour changes from the left to the right.
pub fn band(painter: &Painter, rect: Rect, stops: Stops) { mesh(painter, rect, stops, false) }
/// The same from the top down.
pub fn band_down(painter: &Painter, rect: Rect, stops: Stops) { mesh(painter, rect, stops, true) }
fn mesh(painter: &Painter, rect: Rect, stops: Stops, down: bool) {
    let r = on_pixels(painter.ctx(), rect);
    if !r.is_positive() || !r.is_finite() { return; }
    let mut m = Mesh::default();
    for (at, c) in stops {
        let n = m.vertices.len() as u32;
        let (a, b) = if down { let y = egui::lerp(r.y_range(), *at); (pos2(r.min.x, y), pos2(r.max.x, y)) } else { let x = egui::lerp(r.x_range(), *at); (pos2(x, r.min.y), pos2(x, r.max.y)) };
        m.colored_vertex(a, *c);
        m.colored_vertex(b, *c);
        if n > 0 { m.add_triangle(n - 2, n - 1, n); m.add_triangle(n - 1, n, n + 1); }
    }
    painter.add(m);
}
/// A line of whole pixels of the screen, at least one, whose upper edge is at `y`.
pub fn line(painter: &Painter, x: impl Into<Rangef>, y: f32, thick: f32, stops: Stops) {
    let scale = painter.ctx().pixels_per_point();
    let (y, thick) = ((y * scale).round() / scale, (thick * scale).round().max(1.0) / scale);
    band(painter, Rect::from_x_y_ranges(x.into(), y..=y + thick), stops);
}

/// The ground of a title as on the game's pages: a grey bar, a thin line, a light
/// band for the words, a line and a bar. Looks best 66 high. Returns the middle of
/// the words: a little higher than that of the band, because so many of these
/// letters reach below the line.
pub fn heading(painter: &Painter, rect: Rect) -> Pos2 {
    let bar = [(0.0, Color32::TRANSPARENT), (0.25, rgb(0x9b9aa0)), (0.5, rgb(0xb9b9be)), (0.75, rgb(0x9b9aa0)), (1.0, Color32::TRANSPARENT)];
    let clear = Color32::TRANSPARENT;
    let (x, unit) = (rect.x_range(), rect.height() / 66.0);
    let row = |from: f32, to: f32| Rect::from_x_y_ranges(x, rect.min.y + from * unit..=rect.min.y + to * unit);
    let words = Color32::from_rgba_unmultiplied(0x78, 0x78, 0x7e, 0x55);
    band(painter, row(12.0, 54.0), &[(0.04, clear), (0.32, words), (0.68, words), (0.96, clear)]);
    band(painter, row(0.0, 6.0), &bar);
    band(painter, row(60.0, 66.0), &bar);
    for y in [11.0, 54.0] { line(painter, x, rect.min.y + y * unit, 1.0, &[(0.06, clear), (0.35, Color32::WHITE), (0.65, Color32::WHITE), (0.94, clear)]); }
    rect.center() - vec2(0.0, 3.0 * unit)
}

/// The silver frame of the game's boxes: light in the middle of every side and
/// dark in the corners. `rect` is its outer edge, `wide` how thick it is (9 looks
/// like the game's). What is inside is left as it is.
pub fn frame(painter: &Painter, rect: Rect, wide: f32) {
    let scale = painter.ctx().pixels_per_point();
    let r = on_pixels(painter.ctx(), rect);
    let lines = (wide * scale).round().clamp(1.0, 64.0);
    let wide = lines / scale;
    if r.width() < wide * 2.0 || r.height() < wide * 2.0 || !r.is_finite() { return; }
    let mut m = Mesh::default();
    for n in 0..lines as usize {
        let p = (n as f32 + 0.5) / lines;
        let light = match p {
            p if p < 0.12 => 0.9,
            p if p < 0.22 => 0.15,
            p if p < 0.78 => 0.45 + 0.35 * ((p - 0.22) / 0.56 * std::f32::consts::PI).sin(),
            p if p < 0.88 => 0.12,
            _ => 1.0,
        };
        let c = |share: f32| { let v = light * (60.0 + 190.0 * share); rgb((v * 0.97) as u32 * 0x1_0100 + v as u32) };
        let q = r.shrink(n as f32 / scale);
        let thick = 1.0 / scale;
        for (long, across) in [(true, q.min.y), (true, q.max.y - thick), (false, q.min.x), (false, q.max.x - thick)] {
            let (from, to) = if long { (q.min.x, q.max.x) } else { (q.min.y + thick, q.max.y - thick) };
            let (outer, length) = if long { (r.min.x, r.width()) } else { (r.min.y, r.height()) };
            // Bright from a little beyond the corner on.
            let bright = (wide * 1.1 + (length - wide * 2.0).max(0.0) * 0.1).min(length / 2.0);
            let share = |at: f32| ((at - outer).min(outer + length - at) / bright).clamp(0.0, 1.0);
            let first = m.vertices.len() as u32;
            let at = [from, (outer + bright).clamp(from, to), (outer + length - bright).clamp(from, to), to];
            for a in at { for b in [across, across + thick] { m.colored_vertex(if long { pos2(a, b) } else { pos2(b, a) }, c(share(a))); } }
            for k in [0, 2, 4] { m.add_triangle(first + k, first + k + 1, first + k + 2); m.add_triangle(first + k + 1, first + k + 2, first + k + 3); }
        }
    }
    painter.add(m);
}

/// The orb of a switch or a scroll bar, 26 high as in the game.
pub fn orb(painter: &Painter, art: &GameArt, middle: Pos2, high: f32, on: bool) {
    art.show(painter, Rect::from_center_size(middle, vec2(high * 20.0 / 26.0, high)), &Want::new(Of::Orb(on)), Color32::WHITE, false);
}

/// The game's ring of letters, turning once in 12 seconds while one waits. Each
/// step paints the whole window again, so there are only ten in a second, and
/// none while another window is in front.
pub fn ring(painter: &Painter, art: &GameArt, middle: Pos2, side: f32, colour: Color32) -> bool {
    let ctx = painter.ctx();
    let place = Rect::from_center_size(middle, Vec2::splat(side));
    let i = &mut *art.0.borrow_mut();
    i.hear(ctx);
    let (want, size) = (Want::new(Of::Ring), pixels(ctx, place));
    if i.state(ctx, size, &want) != State::Ready { return false; }
    let Some(r) = i.ready.iter().find(|r| r.is(&want, size, ctx.pixels_per_point())) else { return false };
    let Some((_, texture)) = r.parts.first() else { return false };
    let (time, front) = ctx.input(|i| (i.time, i.focused));
    let steps = if i.still { 0.0 } else { (time * 10.0).floor() };
    let mut m = Mesh::with_texture(texture.id());
    m.add_rect_with_uv(place, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), colour);
    m.rotate(egui::emath::Rot2::from_angle((steps % 120.0) as f32 / 120.0 * std::f32::consts::TAU), middle);
    painter.add(m);
    if front && !i.still { ctx.request_repaint_after(std::time::Duration::from_millis(100)); }
    true
}

/// A sheet of parchment; its worn edge and its shadow reach a little beyond
/// `rect`. Until it is made there is an even one.
pub fn sheet(painter: &Painter, art: &GameArt, rect: Rect) {
    if !art.show(painter, rect.expand(super::make::SHEET_EDGE), &Want::new(Of::Sheet), Color32::WHITE, false) { painter.rect_filled(rect, 0.0, rgb(0xe8d9b4)); }
}

// ---- glow ----

/// The soft light behind some words, made once.
pub(super) struct Glow { of: (String, [u32; 4]), at: Vec2, size: Vec2, texture: TextureHandle, used: u64 }

/// A soft light behind words that are painted at `at` afterwards. `soft` is how
/// far it reaches, as in CSS's `text-shadow`.
pub fn glow(painter: &Painter, art: &GameArt, at: Pos2, words: &Arc<Galley>, colour: Color32, soft: f32) {
    let ctx = painter.ctx();
    let scale = ctx.pixels_per_point();
    let of = (words.text().to_string(), [words.size().x, words.size().y, scale, soft].map(f32::to_bits));
    let pass = ctx.cumulative_pass_nr();
    let i = &mut *art.0.borrow_mut();
    i.glows.retain(|g| g.used + 100 > pass);
    let n = match i.glows.iter().position(|g| g.of == of) {
        Some(n) => n,
        None => { let Some(g) = make_glow(ctx, words, of, soft) else { return }; i.glows.push(g); i.glows.len() - 1 }
    };
    let g = &mut i.glows[n];
    g.used = pass;
    // Where egui puts the words, too.
    let from = pos2((at.x * scale).round() / scale, (at.y * scale).round() / scale) + g.at;
    painter.image(g.texture.id(), Rect::from_min_size(from, g.size), Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), colour);
}
fn make_glow(ctx: &Context, words: &Galley, of: (String, [u32; 4]), soft: f32) -> Option<Glow> {
    let scale = ctx.pixels_per_point();
    let around = (soft * scale * 1.5).ceil().clamp(1.0, 200.0) as usize;
    let [w, h] = [words.size().x, words.size().y].map(|v| (v * scale).ceil().clamp(1.0, 4096.0) as usize + 2 * around);
    if w > 4096 || h > 1024 { return None; }
    let letters = ctx.fonts(|f| f.image());
    let [wide, high] = letters.resolution();
    let mut light = vec![0f32; w * h];
    for row in &words.rows {
        let v = &row.row.visuals;
        for quad in v.mesh.vertices.get(v.glyph_vertex_range.clone()).unwrap_or(&[]).chunks_exact(4) {
            let edge = |f: fn(f32, f32) -> f32, of: fn(&egui::epaint::Vertex) -> f32| quad.iter().map(of).fold(of(&quad[0]), f);
            let (x, y) = (edge(f32::min, |v| v.pos.x) + row.pos.x, edge(f32::min, |v| v.pos.y) + row.pos.y);
            let (u0, u1, v0, v1) = (edge(f32::min, |v| v.uv.x), edge(f32::max, |v| v.uv.x), edge(f32::min, |v| v.uv.y), edge(f32::max, |v| v.uv.y));
            let (x, y) = ((x * scale).round() as isize + around as isize, (y * scale).round() as isize + around as isize);
            for (down, v) in (v0 as usize..(v1 as usize).min(high)).enumerate() {
                for (right, u) in (u0 as usize..(u1 as usize).min(wide)).enumerate() {
                    let (x, y) = (x + right as isize, y + down as isize);
                    if x < 0 || y < 0 || x as usize >= w || y as usize >= h { continue; }
                    let to = &mut light[y as usize * w + x as usize];
                    *to = to.max(letters.pixels()[v * wide + u].a() as f32);
                }
            }
        }
    }
    // Three even averages after each other are as good as the round curve.
    let reach = ((soft * scale / 2.0 * 0.94).round() as usize).clamp(1, around / 2 + 1);
    for _ in 0..3 { spread(&mut light, w, h, reach, true); spread(&mut light, w, h, reach, false); }
    let image = ColorImage::new([w, h], light.into_iter().map(|v| Color32::from_white_alpha((v + 0.5) as u8)).collect());
    let texture = ctx.load_texture("glow", image, TextureOptions::LINEAR);
    Some(Glow { of, at: Vec2::splat(-(around as f32) / scale), size: vec2(w as f32, h as f32) / scale, texture, used: 0 })
}
fn spread(d: &mut [f32], w: usize, h: usize, reach: usize, across: bool) {
    let (long, lines, step, next) = if across { (w, h, 1, w) } else { (h, w, w, 1) };
    let mut line = vec![0f32; long];
    for n in 0..lines {
        for (k, v) in line.iter_mut().enumerate() { *v = d[n * next + k * step]; }
        let mut sum: f32 = line.iter().take(reach).sum();
        for k in 0..long {
            if k + reach < long { sum += line[k + reach]; }
            if k > reach { sum -= line[k - reach - 1]; }
            d[n * next + k * step] = (sum / (2 * reach + 1) as f32).max(0.0);
        }
    }
}

// ---- behind the pages ----

/// The picture behind the pages. When another one is wanted, it becomes that one
/// slowly; then nothing moves any more and nothing is painted.
pub struct Backdrop {
    now: Option<Want>,
    before: Option<Want>,
    /// When the change began.
    since: f64,
    next: Option<(Want, f64)>,
    /// How long a change takes, in seconds, and how long the first one after the
    /// plain ground.
    pub change: f32,
    pub first: f32,
}
/// A choice has to stay for so long before the picture follows it.
const SETTLED: f64 = 0.12;
impl Default for Backdrop {
    fn default() -> Self { Backdrop { now: None, before: None, since: 0.0, next: None, change: 0.45, first: 0.9 } }
}
impl Backdrop {
    /// Paints it. While `want` is on its way, what was there before stays; if its
    /// file is missing, the plain ground takes its place.
    pub fn show(&mut self, painter: &Painter, art: &GameArt, rect: Rect, want: &Want) {
        let ctx = painter.ctx();
        let time = ctx.input(|i| i.time);
        let ground = Want::new(Of::Ground);
        let state = art.state(ctx, rect, want);
        let want = if state == State::Missing { &ground } else { want };
        let now = self.now.get_or_insert_with(|| ground.clone());
        if super::like(now, want) {
            // Another size of the window, or a little different: no change to be seen.
            *now = want.clone();
            self.next = None;
        } else {
            if self.next.as_ref().is_none_or(|n| !super::like(&n.0, want)) { self.next = Some((want.clone(), time)); }
            if let Some((next, since)) = &mut self.next {
                *next = want.clone();
                let wait = if now.of == Of::Ground || art.still() { 0.0 } else { *since + SETTLED - time };
                // One change after the other, else it would jump.
                if wait > 0.0 { ctx.request_repaint_after_secs(wait as f32); }
                else if self.before.is_none() && state != State::Coming {
                    self.before = self.now.replace(want.clone());
                    (self.since, self.next) = (time, None);
                }
            }
        }
        let Some(now) = &self.now else { return };
        let mut light = 1.0;
        if let Some(before) = &self.before {
            let time_for_it = if before.of == Of::Ground { self.first } else { self.change };
            let share = if art.still() { 1.0 } else { ((time - self.since) as f32 / time_for_it.max(0.01)).clamp(0.0, 1.0) };
            // Quick at first, then slower and slower.
            light = 1.0 - (1.0 - share).powi(2);
            if share < 1.0 { art.show(painter, rect, before, Color32::WHITE, false); ctx.request_repaint_after(STEP); }
        }
        // Another one may have waited for the end of this change. If it has not come
        // yet, the window is woken when it does; until then nothing is painted.
        if light >= 1.0 && self.before.take().is_some() && self.next.is_some() && state != State::Coming { ctx.request_repaint_after(STEP); }
        if !art.show(painter, rect, now, Color32::from_white_alpha((light * 255.0 + 0.5) as u8), false) { art.show(painter, rect, &ground, Color32::WHITE, false); }
    }
    /// Whether it is changing at the moment.
    pub fn changing(&self) -> bool { self.before.is_some() }
}
