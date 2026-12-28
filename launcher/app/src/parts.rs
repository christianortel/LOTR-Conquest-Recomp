//! Buttons, notices and the other parts every page is made of, as the game's own
//! menus have them: bands and lines that fade at both ends.

use crate::art::Art;
use crate::game_art::{GameArt, Of, Shade, Tone, Want, draw, draw::fading};
use crate::theme::*;
use egui::accesskit::Role;
use egui::text::{LayoutJob, TextFormat};
use egui::{Align, Align2, Color32, Frame, Galley, Id, Key, Layout, Margin, Painter, Pos2, Rangef, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, Vec2, WidgetInfo, pos2, vec2};
use std::cell::RefCell;
use std::sync::Arc;

thread_local! {
    static ART: RefCell<Art> = RefCell::default();
    static GAME: RefCell<Option<GameArt>> = const { RefCell::new(None) };
}
/// Paints one of the launcher's own signs.
pub fn picture(painter: &Painter, name: &str, middle: Pos2, side: f32, colour: Color32) {
    ART.with_borrow_mut(|a| a.paint(painter, name, middle, side, colour));
}
/// The pictures belong to one egui context. Tests have several.
pub fn forget_pictures() {
    ART.with_borrow_mut(|a| *a = Art::default());
    GAME.with_borrow_mut(|g| *g = None);
}
/// From here on the parts take the game's art from this collection.
pub fn use_art(art: &GameArt) { GAME.with_borrow_mut(|g| *g = Some(art.clone())); }
pub fn game_art() -> GameArt { GAME.with_borrow_mut(|g| g.get_or_insert_with(|| GameArt::new(Arc::new(|| ()))).clone()) }

const CLEAR: Color32 = Color32::TRANSPARENT;

// ---- keyboard ----

fn keys_id() -> Id { Id::unique("last used the keyboard") }
/// Whether the player moves with the keyboard. Only then the frame around the
/// chosen part shows, as in web pages.
pub fn keys(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp(keys_id())).unwrap_or(false)
}
pub fn watch_keys(ctx: &egui::Context) {
    let (key, mouse) = ctx.input(|i| {
        let moves = [Key::Tab, Key::ArrowUp, Key::ArrowDown, Key::ArrowLeft, Key::ArrowRight];
        (moves.iter().any(|k| i.key_pressed(*k)), i.pointer.any_pressed())
    });
    if key || mouse { ctx.data_mut(|d| d.insert_temp(keys_id(), key)); }
}
/// Whether this part is the one the keyboard is at, and shows it.
pub fn at_keys(ui: &Ui, r: &Response) -> bool { r.has_focus() && keys(ui.ctx()) }
/// The frame around the chosen part, which is also brought into view.
pub fn focus_frame(ui: &Ui, r: &Response) { ring(ui, r, r.rect); hand(ui, r); }
fn ring(ui: &Ui, r: &Response, rect: Rect) {
    if !at_keys(ui, r) { return; }
    let painter = ui.painter().clone().with_clip_rect(ui.clip_rect().expand(6.0));
    painter.rect_stroke(rect.expand(3.0), 0, Stroke::new(2.0, Color32::WHITE), StrokeKind::Middle);
    if r.gained_focus() { r.scroll_to_me(None); }
}
pub fn hand(ui: &Ui, r: &Response) {
    if r.hovered() { ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand); }
}
/// How far a part has come to look as it does under the pointer, 0 to 1.
fn glide(ui: &Ui, r: &Response, over: bool) -> f32 { ui.ctx().animate_bool_with_time(r.id.with("over"), over, if game_art().still() { 0.0 } else { 0.08 }) }

// ---- places ----

/// Something at a fixed place of the page. The page does not count its room;
/// told is how much it took.
pub fn at<R>(ui: &mut Ui, rect: Rect, content: impl FnOnce(&mut Ui) -> R) -> (R, Rect) { at_with(ui, rect, Layout::top_down(Align::Min), content) }
pub fn at_with<R>(ui: &mut Ui, rect: Rect, layout: Layout, content: impl FnOnce(&mut Ui) -> R) -> (R, Rect) {
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
    let r = content(&mut inner);
    (r, inner.min_rect())
}
/// A height that is only known when something has been laid out. Until then it is
/// `guess`; if it was wrong, the page is laid out once more before it is seen.
pub fn known(ui: &Ui, name: &str, guess: f32) -> f32 { ui.data(|d| d.get_temp(Id::unique(("height", name)))).unwrap_or(guess) }
pub fn learn(ui: &Ui, name: &str, is: f32) {
    let id = Id::unique(("height", name));
    if ui.data(|d| d.get_temp::<f32>(id)).is_none_or(|was| (was - is).abs() > 0.5) {
        ui.data_mut(|d| d.insert_temp(id, is));
        ui.ctx().request_discard("a height was not known yet");
        ui.ctx().request_repaint();
    }
}

// ---- lines and plates ----

/// The thin line under the head and between two things, 1 px.
pub fn thread(painter: &Painter, x: impl Into<Rangef>, y: f32, share: f32) {
    draw::line(painter, x, y, 1.0, &fading(thin(SILVER, share), 0.25, 0.75));
}
/// The silver edge of a plate: 2 px, bright in the middle.
pub fn edge(painter: &Painter, x: impl Into<Rangef>, y: f32, colour: Color32) {
    draw::line(painter, x, y, 2.0, &[(0.0, CLEAR), (0.5, colour), (1.0, CLEAR)]);
}

/// How a plate is made: the share of its dark ground, its margin, and how high it
/// is at least.
#[derive(Clone, Copy)]
pub struct Plate { pub dark: f32, pub margin: Margin, pub least: f32, pub gold: bool }
pub const PLATE: Plate = Plate { dark: 0.80, margin: Margin::symmetric(22, 20), least: 0.0, gold: false };
/// On the map of Middle-earth, whose names would shine through.
pub const ON_MAP: Plate = Plate { dark: 0.88, ..PLATE };
impl Plate {
    pub fn least(self, height: f32) -> Plate { Plate { least: height, ..self } }
    /// As wide as the place it is in. Gets the lower end of the room inside, for
    /// what stands at the bottom.
    pub fn show<R>(self, ui: &mut Ui, content: impl FnOnce(&mut Ui, f32) -> R) -> (R, Rect) {
        let shown = Frame::new().fill(thin(SHADE, self.dark)).inner_margin(self.margin).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let least = self.least - self.margin.sum().y;
            let bottom = ui.min_rect().top() + least;
            let r = content(ui, bottom);
            // Not `set_min_height`: that counts from the cursor.
            if least > 0.0 { ui.expand_to_include_y(bottom); }
            r
        });
        let rect = shown.response.rect;
        if self.gold { ui.painter().rect_stroke(rect, 0, Stroke::new(1.0, GOLD), StrokeKind::Inside); }
        for y in [rect.top(), rect.bottom() - 2.0] { edge(ui.painter(), rect.x_range(), y, SILVER_LIGHT); }
        (shown.inner, rect)
    }
    /// The same at a fixed place of the page.
    pub fn at<R>(self, ui: &mut Ui, rect: Rect, content: impl FnOnce(&mut Ui, f32) -> R) -> (R, Rect) {
        at(ui, rect, |ui| self.least(rect.height()).show(ui, content)).0
    }
}
/// Goes on so far down that something of this height ends at `bottom`.
pub fn down_to(ui: &mut Ui, bottom: f32, height: f32) {
    let left = bottom - height - ui.cursor().top();
    if left > 0.0 { ui.add_space(left); }
}

/// A line between two parts of a plate.
pub fn rule(ui: &mut Ui) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    draw::line(ui.painter(), rect.x_range(), rect.top(), 1.0, &[(0.0, CLEAR), (0.5, thin(SILVER, 0.5)), (1.0, CLEAR)]);
}
/// The line below a row of a list, somewhat stronger.
pub fn row_line(painter: &Painter, rect: Rect) {
    draw::line(painter, rect.x_range(), rect.bottom() - 1.0, 1.0, &fading(Color32::from_white_alpha(120), 0.22, 0.78));
}

/// Some lines that belong together, a little apart from the rest.
pub fn group<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 10.0;
        rule(ui);
        let r = content(ui);
        rule(ui);
        r
    }).inner
}

// ---- text ----

/// Text in which **words** between two pairs of stars stand out by their colour.
pub fn rich(text: &str, size: f32, colour: Color32) -> LayoutJob {
    let mut job = LayoutJob::default();
    let strong = if colour == DIM { TEXT } else { GOLD };
    for (n, part) in text.split("**").enumerate() {
        job.append(part, 0.0, TextFormat { font_id: body(size), color: if n % 2 == 1 { strong } else { colour }, line_height: Some((size * 1.32).round()), ..Default::default() });
    }
    job
}
/// Lines longer than this are tiring to read.
const LONGEST: f32 = 700.0;
pub fn text_sized(ui: &mut Ui, text: &str, size: f32, colour: Color32) -> Response {
    let mut job = rich(text, size, colour);
    job.wrap.max_width = ui.available_width().min(LONGEST);
    let lines = ui.painter().layout_job(job);
    ui.add(egui::Label::new(lines))
}
pub fn text(ui: &mut Ui, s: &str) -> Response { text_sized(ui, s, 16.0, TEXT) }
pub fn dim(ui: &mut Ui, s: &str) -> Response { text_sized(ui, s, 16.0, DIM) }
pub fn small(ui: &mut Ui, s: &str) -> Response { text_sized(ui, s, 14.5, DIM) }
/// What a field or a row is.
pub fn label(ui: &mut Ui, s: &str) -> Response { text_sized(ui, s, 18.0, TEXT) }

/// A title gets a little smaller before it takes a second line.
fn fitting(ui: &Ui, s: &str, font: egui::FontId) -> egui::FontId {
    let width = ui.available_width();
    let wide = ui.painter().layout_no_wrap(s.into(), font.clone(), TEXT).size().x;
    let share = (width - 1.0) / wide.max(1.0);
    if share >= 1.0 || share < 0.72 { return font; }
    egui::FontId::new((font.size * share * 2.0).floor() / 2.0, font.family)
}
fn title(ui: &mut Ui, s: &str, font: egui::FontId, colour: Color32) -> Response {
    let high = (font.size * 1.3).round();
    let mut job = LayoutJob::simple(s.into(), fitting(ui, s, font), colour, ui.available_width());
    job.sections[0].format.line_height = Some(high);
    let lines = ui.painter().layout_job(job);
    let r = ui.add(egui::Label::new(lines));
    r.widget_info(|| WidgetInfo::labeled(Role::Heading, true, s));
    r
}
/// The title of a page.
pub fn h1(ui: &mut Ui, s: &str) -> Response { title(ui, s, head(28.0), TEXT) }
/// How a game stands, above the name of its place.
pub fn title_of_state(ui: &mut Ui, s: &str) { if !s.is_empty() { title(ui, s, head(21.0), TEXT); } }
/// The title of a plate.
pub fn h2(ui: &mut Ui, s: &str) -> Response { title(ui, s, head(20.0), TEXT) }
/// The same close above a text: some of the letters reach far below their line (P, Q, Y).
pub fn h2_over(ui: &mut Ui, s: &str) {
    let lines = ui.painter().layout(s.into(), fitting(ui, s, head(20.0)), TEXT, ui.available_width());
    let deep = lines.rows.last().map_or(0.0, |r| r.row.visuals.mesh_bounds.bottom() + r.pos.y) - lines.rows.len() as f32 * 26.0;
    h2(ui, s);
    ui.add_space((deep + 1.0).clamp(0.0, 14.0));
}
/// A title in the letters of the texts, for instance the name of somebody's game.
pub fn h3(ui: &mut Ui, s: &str) -> Response { title(ui, s, body(18.0), TEXT) }

/// Title and text of a question, line by line in the middle.
pub fn middle_title(ui: &mut Ui, s: &str) { let font = fitting(ui, s, head(24.0)); middle(ui, LayoutJob::simple(s.into(), font, TEXT, f32::INFINITY), Role::Heading, s); }
pub fn middle_text(ui: &mut Ui, s: &str) { middle(ui, rich(s, 17.0, TEXT), Role::Label, &s.replace("**", "")); }
fn middle(ui: &mut Ui, mut job: LayoutJob, role: Role, s: &str) {
    let width = ui.available_width();
    job.wrap.max_width = width;
    job.halign = Align::Center;
    let words = ui.painter().layout_job(job);
    let (rect, r) = ui.allocate_exact_size(vec2(width, words.size().y), Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(role, true, s));
    ui.painter().galley(rect.center_top(), words, TEXT);
}

/// What a player has named a game, in the letters of the texts.
pub fn name_of_game(ui: &mut Ui, s: &str) -> Response { title(ui, s, body(21.0), TEXT) }

/// How high a place's name of this size is, with room for the tall and the deep
/// letters, also if it has none; and how far below its top they begin.
fn place_room(ui: &Ui, size: f32) -> (f32, f32) {
    let one = ui.painter().layout_no_wrap("HDdhpy".into(), head(size), TEXT);
    (one.mesh_bounds.height(), one.mesh_bounds.top())
}
pub fn place_height(ui: &Ui, size: f32) -> f32 { place_room(ui, size).0 }
/// The name of a place in letters as large as fit into one line.
pub fn place_name(ui: &mut Ui, s: &str, most: f32) -> Response {
    let width = ui.available_width();
    let lay = |size: f32| ui.painter().layout_no_wrap(s.into(), head(size), TEXT);
    let mut size = most;
    let mut words = lay(size);
    while words.size().x > width && size > 24.0 { size = (size * (width / words.size().x).min(0.98)).max(24.0); words = lay(size); }
    if words.size().x > width { words = ui.painter().layout(s.into(), head(size), TEXT, width); }
    // As high as with large letters, so that nothing moves when another place is chosen.
    let ((whole, _), (own, above)) = (place_room(ui, most), place_room(ui, size));
    let own = own + words.size().y - words.rows[0].height();
    let (rect, r) = ui.allocate_exact_size(vec2(words.size().x.min(width), whole.max(own)), Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(Role::Heading, true, s));
    let from = pos2(rect.left() - 2.0, rect.bottom() - own - above);
    // Its shadow holds it together where the painting is light.
    ui.painter().add(egui::epaint::TextShape::new(from + vec2(0.0, 2.0), words.clone(), TEXT).with_override_text_color(thin(SHADE, 0.75)));
    ui.painter().galley(from, words, TEXT);
    r
}

/// As much of a text as fits, with dots for the rest. Folders lose their
/// middle, because the end says more.
pub fn short(ui: &Ui, s: &str, font: &egui::FontId, width: f32) -> String {
    let fits = |s: &str| ui.painter().layout_no_wrap(s.into(), font.clone(), TEXT).size().x <= width;
    if fits(s) { return s.into(); }
    let c: Vec<char> = s.chars().collect();
    let cut = |n: usize| -> String { c[..n / 3].iter().chain(&['\u{2026}']).chain(&c[c.len() - (n - n / 3)..]).collect() };
    let (mut low, mut high) = (0, c.len());
    while low + 1 < high { let m = (low + high) / 2; if fits(&cut(m)) { low = m } else { high = m } }
    cut(low)
}

// ---- buttons ----

#[derive(Clone, Copy, PartialEq)]
pub enum Look { Plain, Main, Quiet }

/// The band of a button. `over` from 0 to 1. Tells the colour of its words.
pub fn button_band(p: &Painter, rect: Rect, look: Look, on: bool, over: f32, down: bool) -> Color32 {
    let from = |usual: f32, wide: f32| usual + (wide - usual) * over;
    let (top, bottom) = (rect.top(), rect.bottom());
    let lines = |thick: f32, stops: draw::Stops| for y in [top, bottom - thick] { draw::line(p, rect.x_range(), y, thick, stops); };
    match look {
        Look::Quiet => {
            if on { draw::line(p, rect.x_range(), rect.center().y + 14.0, 1.0, &fading(Color32::from_white_alpha(204), 0.25, 0.75)); }
        }
        _ if !on || look == Look::Plain => {
            let (c, a) = if !on || down { (GREY_LOW, 0.24) } else { (thin(GREY, 0.95 + 0.05 * over), from(0.24, 0.10)) };
            draw::band(p, rect, &fading(c, a, 1.0 - a));
            lines(1.0, &fading(Color32::from_white_alpha(if on { 255 } else { 77 }), 0.24, 0.76));
        }
        _ => {
            let (c, a) = if down { (BAND_LOW, 0.20) } else { (BAND.lerp_to_gamma(BAND_OVER, over), from(0.20, 0.08)) };
            draw::band(p, rect, &fading(c, a, 1.0 - a));
            lines(if over > 0.5 { 3.0 } else { 2.0 }, &[(0.0, CLEAR), (0.2, GOLD), (0.5, GOLD_LIGHT), (0.8, GOLD), (1.0, CLEAR)]);
        }
    }
    match look {
        _ if !on => OFF,
        Look::Main => Color32::WHITE,
        Look::Quiet if down => GOLD_LOW,
        _ => TEXT.lerp_to_gamma(GOLD, over),
    }
}

pub struct Button<'a> {
    text: &'a str,
    look: Look,
    /// Height, size of the letters of a main button and of the others.
    size: (f32, f32, f32),
    on: bool,
    wide: bool,
    least: f32,
    sign: Option<&'a str>,
    /// In the letters of the titles, though it is not the main button.
    titled: bool,
    named: Option<&'a str>,
}
pub fn button(text: &str) -> Button<'_> { Button { text, look: Look::Plain, size: (42.0, 16.0, 17.0), on: true, wide: false, least: 0.0, sign: None, titled: false, named: None } }
pub fn main(text: &str) -> Button<'_> { Button { look: Look::Main, ..button(text) } }
pub fn quiet(text: &str) -> Button<'_> { Button { look: Look::Quiet, size: (42.0, 16.0, 16.0), ..button(text) } }
impl<'a> Button<'a> {
    pub fn big(mut self) -> Self { (self.size, self.titled) = ((58.0, 20.0, 18.0), true); self }
    pub fn tall(mut self) -> Self { self.size = (46.0, 18.0, 18.0); self }
    pub fn titled(mut self) -> Self { self.titled = true; self }
    /// What a screen reader says, if its word alone is not enough.
    pub fn named(mut self, name: &'a str) -> Self { self.named = Some(name); self }
    pub fn on(mut self, on: bool) -> Self { self.on = on; self }
    /// As wide as the place it is in.
    pub fn wide(mut self) -> Self { self.wide = true; self }
    pub fn at_least(mut self, width: f32) -> Self { self.least = width; self }
    /// A small sign before its words.
    pub fn sign(mut self, name: &'a str) -> Self { self.sign = Some(name); self }
}
impl egui::Widget for Button<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let (high, title, plain) = self.size;
        let pad: f32 = match self.look { Look::Quiet => 8.0, Look::Main => 32.0, Look::Plain => 24.0 };
        let sign = if self.sign.is_some() { 23.0 } else { 0.0 };
        let room = ui.available_width();
        // The wide letters of the titles get smaller before they take a second line.
        let titled = self.titled || self.look == Look::Main;
        let mut size: f32 = if titled { title } else { plain };
        let font = |size: f32| if titled { head(size) } else { body(size) };
        let lay = |size: f32| ui.painter().layout_no_wrap(self.text.into(), font(size), Color32::PLACEHOLDER);
        let mut words = lay(size);
        let least = 14.0;
        while words.size().x > room - 2.0 * pad.min(16.0) - sign && size > least { size = (size - 1.0).max(least); words = lay(size); }
        if words.size().x > room - 2.0 * pad.min(16.0) - sign {
            let mut job = LayoutJob::simple(self.text.into(), font(size), Color32::PLACEHOLDER, room - 32.0 - sign);
            job.halign = Align::Min;
            words = ui.painter().layout_job(job);
        }
        let mut want = vec2((words.size().x + 2.0 * pad + sign).max(self.least).min(room), high.max(words.size().y + 16.0));
        if self.wide { want.x = room; }
        let (rect, r) = ui.allocate_exact_size(want, if self.on { Sense::click() } else { Sense::hover() });
        r.widget_info(|| WidgetInfo::labeled(Role::Button, self.on, self.named.unwrap_or(self.text)));
        let down = self.on && r.is_pointer_button_down_on();
        let over = glide(ui, &r, self.on && (r.hovered() || down));
        let ink = button_band(ui.painter(), rect, self.look, self.on, over, down);
        let from = rect.center() - vec2(words.size().x + sign, words.size().y) / 2.0;
        if let Some(name) = self.sign { picture(ui.painter(), name, pos2(from.x + 7.5, rect.center().y), 15.0, ink); }
        ui.painter().galley(from + vec2(sign, 0.0), words, ink);
        ring(ui, &r, if self.look == Look::Quiet { rect.shrink2(vec2(0.0, 4.0)) } else { rect });
        if self.on { hand(ui, &r); }
        r
    }
}

/// Buttons side by side, on more lines if there is no room.
pub fn row<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_wrapped(|ui| { ui.spacing_mut().item_spacing = vec2(12.0, 10.0); content(ui) }).inner
}
/// The same in the middle of its place.
pub fn row_in_middle<R>(ui: &mut Ui, name: &str, content: impl FnOnce(&mut Ui) -> R) -> R {
    let name = format!("width of {name}");
    let whole = ui.available_width();
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 10.0);
        ui.add_space(((whole - known(ui, &name, whole)) / 2.0).max(0.0));
        let from = ui.cursor().left();
        let mut right = from;
        ui.spacing_mut().item_spacing.x = 12.0;
        let r = ui.scope(|ui| { let r = content(ui); right = ui.min_rect().right(); r }).inner;
        learn(ui, &name, right - from);
        r
    }).inner
}

// ---- signs and messages ----

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Ok, Warn, Bad, Wait, Note }
impl Kind {
    pub fn colour(self) -> Color32 { [GOOD, WARN, BAD, SILVER, SILVER][self as usize] }
}

/// The sign for how something stands, or a turning one while it is not known.
pub fn sign(ui: &mut Ui, kind: Kind, side: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    sign_at(ui, kind, rect.center(), side);
}
pub fn sign_at(ui: &Ui, kind: Kind, middle: Pos2, side: f32) {
    let name = match kind { Kind::Ok => "ok", Kind::Warn => "warn", Kind::Bad => "bad", Kind::Note => "note", Kind::Wait => return turning(ui, middle, side) };
    picture(ui.painter(), name, middle, side, kind.colour());
}
fn turning(ui: &Ui, middle: Pos2, side: f32) {
    let (radius, thick) = (side * 0.38, (side * 0.09).clamp(1.5, 3.0));
    ui.painter().circle_stroke(middle, radius, Stroke::new(thick, thin(SILVER, 0.4)));
    let still = game_art().still();
    let from = if still { -1.2 } else { (ui.ctx().time() * 4.0 % std::f64::consts::TAU) as f32 };
    let arc: Vec<Pos2> = (0..=10).map(|i| middle + radius * Vec2::angled(from + i as f32 * 0.16)).collect();
    ui.painter().add(Shape::line(arc, Stroke::new(thick, GOLD)));
    if still { return; }
    // Behind another window, such as the game, it only gives a sign of life.
    let pause = if ui.input(|i| i.focused) { 50 } else { 1000 };
    ui.ctx().request_repaint_after(std::time::Duration::from_millis(pause));
}
/// The game's ring of letters while one waits for something that takes long.
pub fn waiting(ui: &mut Ui, side: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    if !draw::ring(ui.painter(), &game_art(), rect.center(), side, Color32::from_white_alpha(230)) { turning(ui, rect.center(), side * 0.8); }
}

/// A sign with text beside it.
pub fn say<R>(ui: &mut Ui, kind: Kind, content: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (rect, _) = ui.allocate_exact_size(vec2(18.0, 21.0), Sense::hover());
        sign_at(ui, kind, rect.center(), 18.0);
        ui.vertical(|ui| { ui.spacing_mut().item_spacing.y = 3.0; content(ui) }).inner
    }).inner
}

fn message<R>(ui: &mut Ui, kind: Kind, title: &str, about: &str, right: f32, more: impl FnOnce(&mut Ui) -> R) -> (R, Rect) {
    let shown = Frame::new().fill(thin(GROUND, 0.9)).inner_margin(Margin { left: 17, right: 14, top: 10, bottom: 11 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width() - right);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let (rect, _) = ui.allocate_exact_size(vec2(18.0, 23.0), Sense::hover());
                sign_at(ui, kind, rect.center(), 18.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    h3(ui, title);
                    if !about.trim().is_empty() { dim(ui, about); }
                    below(ui, more)
                }).inner
            }).inner
        }).inner
    });
    let rect = shown.response.rect;
    ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0, kind.colour());
    (shown.inner, rect)
}
/// Tells how things stand; `more` is for buttons below the text.
pub fn notice<R>(ui: &mut Ui, kind: Kind, title: &str, about: &str, more: impl FnOnce(&mut Ui) -> R) -> R {
    message(ui, kind, title, about, 0.0, more).0
}
/// The same for something that has happened: a cross at its corner puts it away.
/// Tells whether it was pressed.
pub fn told(ui: &mut Ui, kind: Kind, title: &str, about: &str, more: impl FnOnce(&mut Ui)) -> bool {
    let (_, rect) = message(ui, kind, title, about, 30.0, more);
    cross(ui, rect.right_top() + vec2(-22.0, 22.0), "Close this message", egui::IdSalt::new(title)).clicked()
}
fn cross(ui: &mut Ui, middle: Pos2, name: &str, id: egui::IdSalt) -> Response {
    let at = Rect::from_center_size(middle, Vec2::splat(30.0));
    let r = ui.interact(at, ui.scope_id().with(("cross", id)), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
    let over = glide(ui, &r, r.hovered());
    picture(ui.painter(), "bad", middle, 16.0, TEXT.lerp_to_gamma(GOLD, over));
    focus_frame(ui, &r);
    r
}

/// One quiet line across the page: a sign, words and buttons behind them; below them
/// where it is narrow.
pub fn strip(ui: &mut Ui, kind: Kind, words: &str, more: impl FnOnce(&mut Ui)) {
    const SIGN: f32 = 28.0;
    const GAP: f32 = 18.0;
    const HIGH: f32 = 42.0;
    let whole = ui.available_width();
    let right = known(ui, "buttons of the strip", 165.0);
    let beside = whole >= right + 380.0;
    let mut job = rich(words, 16.0, TEXT);
    job.wrap.max_width = whole - 2.0 * GAP - SIGN - if beside { GAP + right } else { 0.0 };
    let lines = ui.painter().layout_job(job);
    let size = lines.size();
    let high = if beside { size.y.max(HIGH) + 6.0 } else { size.y + HIGH + 12.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(whole, high), Sense::hover());
    draw::band(ui.painter(), rect, &fading(thin(SHADE, 0.80), 0.12, 0.88));
    let left = rect.center().x - (SIGN + size.x + if beside { GAP + right } else { 0.0 }) / 2.0;
    let top = if beside { rect.center().y - size.y / 2.0 } else { rect.top() + 8.0 };
    sign_at(ui, kind, pos2(left + 9.0, top + 10.5), 18.0);
    at(ui, Rect::from_min_size(pos2(left + SIGN, top), size), |ui| ui.add(egui::Label::new(lines)));
    let from = if beside { pos2(left + SIGN + size.x + GAP, rect.center().y - HIGH / 2.0) } else { pos2(rect.center().x - right / 2.0, rect.bottom() - HIGH - 1.0) };
    let (_, took) = at_with(ui, Rect::from_min_size(from, vec2(right + 4.0, HIGH)), Layout::left_to_right(Align::Center), |ui| { ui.spacing_mut().item_spacing.x = 10.0; more(ui) });
    learn(ui, "buttons of the strip", took.width());
}

/// A row that takes no room if nothing is in it.
fn below<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    let room = ui.available_rect_before_wrap();
    let from = Rect::from_min_size(room.min + vec2(0.0, 7.0), vec2(room.width(), 42.0));
    let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(from).layout(Layout::left_to_right(Align::Center).with_main_wrap(true)));
    inner.spacing_mut().item_spacing = vec2(12.0, 10.0);
    let start = inner.cursor().min;
    let r = content(&mut inner);
    if inner.cursor().min != start { ui.allocate_rect(inner.min_rect().union(Rect::from_min_size(room.min, Vec2::ZERO)), Sense::hover()); }
    r
}

/// Two columns, the right one of fixed width; one below the other if it is narrow.
pub fn split(ui: &mut Ui, right: f32, content: &mut dyn FnMut(&mut Ui, bool)) {
    let whole = ui.available_width();
    if whole < right + 460.0 {
        content(ui, false);
        ui.add_space(4.0);
        content(ui, true);
        return;
    }
    let left = whole - right - 20.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 20.0;
        for (width, second) in [(left, false), (right, true)] {
            ui.vertical(|ui| { ui.spacing_mut().item_spacing = vec2(12.0, 12.0); ui.set_width(width); content(ui, second); });
        }
    });
}

/// A setting: what it is on the left, how to change it on the right.
pub fn setting<R>(ui: &mut Ui, title: &str, about: &str, width: f32, control: impl FnOnce(&mut Ui) -> R) -> R {
    let whole = ui.available_width();
    let left = if whole < width + 170.0 { whole } else { whole - width - 8.0 };
    let words = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        label(ui, title);
        if !about.is_empty() { small(ui, about); }
    };
    if left == whole {
        ui.vertical(words);
        return control(ui);
    }
    let high = |text: &str, size: f32| { let mut job = rich(text, size, TEXT); job.wrap.max_width = left; ui.painter().layout_job(job).size().y };
    let own = high(title, 18.0) + if about.is_empty() { 0.0 } else { high(about, 14.5) };
    let (rect, _) = ui.allocate_exact_size(vec2(whole, own.max(42.0)), Sense::hover());
    at(ui, Rect::from_min_size(pos2(rect.left(), rect.center().y - own / 2.0), vec2(left, own)), words);
    at_with(ui, Rect::from_min_max(pos2(rect.right() - width, rect.top()), rect.max), Layout::right_to_left(Align::Center), control).0
}

// ---- controls ----

/// How wide a switch is, with its word.
pub const SWITCH: f32 = 78.0;
/// The drop of the game's scroll bars on a line: grey at the left for off, amber
/// at the right for on. The word is always there.
pub fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(SWITCH, 30.0), Sense::click());
    if r.clicked() { *on = !*on; r.mark_changed(); }
    r.widget_info(|| WidgetInfo::selected(Role::Switch, true, *on, name));
    let over = glide(ui, &r, r.hovered());
    let p = ui.painter();
    let words = p.layout_no_wrap(if *on { "On" } else { "Off" }.into(), body(15.0), Color32::PLACEHOLDER);
    let from = rect.right() - 47.0;
    p.galley(pos2(from - 9.0 - words.size().x, rect.center().y - words.size().y / 2.0), words, if *on { GOLD } else { DIM });
    let line = if *on { GOLD } else { EDGE.lerp_to_gamma(Color32::WHITE, over) };
    p.rect_filled(Rect::from_min_size(pos2(from, rect.center().y - 1.0), vec2(44.0, 2.0)), 0, line);
    draw::orb(p, &game_art(), pos2(from + if *on { 37.0 } else { 7.0 }, rect.center().y), 26.0, *on);
    ring(ui, &r, rect);
    hand(ui, &r);
    r
}

/// Two small buttons around a number.
pub fn stepper(ui: &mut Ui, value: &mut u32, range: std::ops::RangeInclusive<u32>, names: [&str; 2]) {
    let (rect, _) = ui.allocate_exact_size(vec2(124.0, 40.0), Sense::hover());
    ui.painter().rect(rect, 0, WELL, Stroke::new(1.0, EDGE), StrokeKind::Inside);
    for (n, name) in names.into_iter().enumerate() {
        let x = if n == 0 { rect.left() } else { rect.right() - 41.0 };
        let at = Rect::from_min_size(pos2(x, rect.top()), vec2(41.0, 40.0));
        let can = if n == 0 { *value > *range.start() } else { *value < *range.end() };
        let r = ui.interact(at, ui.scope_id().with(name), if can { Sense::click() } else { Sense::hover() });
        r.widget_info(|| WidgetInfo::labeled(Role::Button, can, name));
        if r.clicked() { *value = if n == 0 { *value - 1 } else { *value + 1 }; }
        let over = glide(ui, &r, r.hovered() && can);
        if over > 0.0 { ui.painter().rect_filled(at.shrink(1.0), 0, thin(LIST_OVER, over)); }
        ui.painter().vline(if n == 0 { at.right() } else { at.left() }, at.shrink(1.0).y_range(), Stroke::new(1.0, EDGE_LOW));
        picture(ui.painter(), ["minus", "plus"][n], at.center(), 15.0, if can { TEXT.lerp_to_gamma(GOLD, over) } else { EDGE_LOW });
        ring(ui, &r, at);
        if can { hand(ui, &r); }
    }
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, *value, body(20.0), TEXT);
}

/// A field that shows one of several values and opens a list of them.
pub fn select(ui: &mut Ui, name: &str, now: &mut usize, all: &[String], width: f32) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 42.0), Sense::click());
    let shown = all.get(*now).cloned().unwrap_or_default();
    r.widget_info(|| { let mut i = WidgetInfo::labeled(Role::ComboBox, true, name); i.current_text_value = Some(shown.clone()); i });
    let popup = r.id.with("list");
    let was_open = egui::Popup::is_id_open(ui.ctx(), popup);
    // Tab leaves the field, and an open list would stay behind.
    if was_open && ui.input(|i| i.key_pressed(Key::Tab)) { egui::Popup::close_id(ui.ctx(), popup); }
    // So the arrows work in a list that was opened with the mouse, too.
    if r.clicked() { r.request_focus(); }
    let mut changed = false;
    if r.has_focus() {
        // The arrows change the value here instead of leaving the field.
        ui.memory_mut(|m| m.set_focus_lock_filter(r.id, egui::EventFilter { vertical_arrows: true, ..Default::default() }));
        let step = ui.input(|i| i.key_pressed(Key::ArrowDown) as i32 - i.key_pressed(Key::ArrowUp) as i32);
        let next = (*now as i32 + step).clamp(0, all.len() as i32 - 1) as usize;
        if next != *now { *now = next; changed = true; }
    }
    let line = if was_open { GOLD } else { EDGE.lerp_to_gamma(Color32::WHITE, glide(ui, &r, r.hovered())) };
    ui.painter().rect(rect, 0, WELL, Stroke::new(1.0, line), StrokeKind::Inside);
    let words = short(ui, &shown, &body(17.0), width - 44.0);
    ui.painter().text(rect.left_center() + vec2(13.0, 0.0), Align2::LEFT_CENTER, words, body(17.0), TEXT);
    picture(ui.painter(), "down", rect.right_center() - vec2(20.0, 0.0), 14.0, TEXT);
    ring(ui, &r, rect);
    hand(ui, &r);
    let frame = Frame::new().fill(LIST).stroke(Stroke::new(1.0, EDGE)).inner_margin(1);
    egui::Popup::from_toggle_button_response(&r).id(popup).frame(frame).gap(0.0).width(width - 4.0).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        egui::ScrollArea::vertical().max_height(234.0).show(ui, |ui| for (n, s) in all.iter().enumerate() {
            let (at, item) = ui.allocate_exact_size(vec2(ui.available_width(), 36.0), Sense::click());
            item.widget_info(|| WidgetInfo::selected(Role::ListBoxOption, true, n == *now, s));
            if n == *now {
                draw::band(ui.painter(), at, &fading(ROW, 0.3, 0.7));
                if !was_open { item.scroll_to_me(Some(Align::Center)); }
            } else if item.hovered() || item.has_focus() { ui.painter().rect_filled(at, 0, LIST_OVER); }
            hand(ui, &item);
            ui.painter().text(at.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, short(ui, s, &body(16.0), at.width() - 22.0), body(16.0), if n == *now { Color32::WHITE } else { TEXT });
            if item.clicked() { changed |= *now != n; *now = n; ui.close(); }
        });
    });
    changed
}

/// Some choices of which one holds, side by side.
pub fn segments(ui: &mut Ui, now: &mut usize, all: &[&str]) {
    let words: Vec<Arc<Galley>> = all.iter().map(|s| ui.painter().layout_no_wrap(s.to_string(), body(17.0), Color32::PLACEHOLDER)).collect();
    let own: f32 = words.iter().map(|g| g.size().x + 38.0).sum();
    let whole = ui.available_width();
    // As wide as their words, or in equal parts on more lines.
    let per_line = if own <= whole { all.len() } else if whole > 330.0 { 2 } else { 1 };
    let lines = all.len().div_ceil(per_line);
    let (rect, _) = ui.allocate_exact_size(vec2(if lines == 1 { own } else { whole }, 40.0 * lines as f32), Sense::hover());
    ui.painter().rect_filled(rect, 0, thin(SHADE, 0.78));
    let mut x = rect.left();
    let mut chosen = None;
    for (n, name) in all.iter().enumerate() {
        if n % per_line == 0 { x = rect.left(); }
        let width = if lines == 1 { words[n].size().x + 38.0 } else { whole / per_line as f32 };
        let at = Rect::from_min_size(pos2(x, rect.top() + (n / per_line) as f32 * 40.0), vec2(width, 40.0));
        x += width;
        let r = ui.interact(at, ui.scope_id().with(name), Sense::click());
        r.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, n == *now, name));
        if r.clicked() { *now = n; }
        let over = glide(ui, &r, r.hovered() && n != *now);
        if n == *now {
            let light = thin(ROW, 0.25);
            draw::band(ui.painter(), at, &[(0.0, light), (0.35, ROW), (0.65, ROW), (1.0, light)]);
            chosen = Some(at);
        }
        for side in [at.left(), at.right() - 1.0] { ui.painter().rect_filled(Rect::from_min_size(pos2(side, at.top()), vec2(1.0, 40.0)), 0, rgb_line()); }
        for side in [at.top(), at.bottom() - 1.0] { ui.painter().rect_filled(Rect::from_min_size(pos2(at.left(), side), vec2(at.width(), 1.0)), 0, SILVER_LIGHT); }
        let ink = if n == *now { Color32::WHITE } else { TEXT.lerp_to_gamma(GOLD, over) };
        ui.painter().galley(at.center() - words[n].size() / 2.0, words[n].clone(), ink);
        ring(ui, &r, at);
        hand(ui, &r);
    }
    // Over the lines of its neighbours.
    if let Some(at) = chosen { ui.painter().rect_stroke(at, 0, Stroke::new(2.0, ROW_EDGE), StrokeKind::Inside); }
}
const fn rgb_line() -> Color32 { draw::rgb(0x85888d) }

pub fn field(ui: &mut Ui, id: &str, value: &mut String, name: &str, hint: &str, most: usize, width: f32) -> Response {
    let id = Id::unique(id);
    let over = ui.ctx().read_response(id).is_some_and(|r| r.hovered());
    let line = if ui.memory(|m| m.has_focus(id)) { Stroke::new(2.0, GOLD) } else { Stroke::new(1.0, if over { Color32::WHITE } else { EDGE }) };
    let high = ui.fonts_mut(|f| f.row_height(&body(17.0)));
    // The same room inside, however thick the line is.
    let margin = vec2(13.0, (42.0 - high) / 2.0) - Vec2::splat(line.width);
    let frame = Frame::new().fill(WELL).stroke(line).inner_margin(Margin { left: margin.x as i8, right: margin.x as i8, top: margin.y.round() as i8, bottom: (2.0 * margin.y - margin.y.round()).round() as i8 });
    let r = ui.add(egui::TextEdit::singleline(value).id(id).font(body(17.0)).char_limit(most).desired_width(width).frame(frame)
        .hint_text(egui::RichText::new(hint).color(OFF)));
    r.widget_info(|| { let mut i = WidgetInfo::labeled(Role::TextInput, true, name); i.current_text_value = Some(value.clone()); i });
    if at_keys(ui, &r) && r.gained_focus() { r.scroll_to_me(None); }
    r
}

/// A numbered step of an instruction.
pub fn step<R>(ui: &mut Ui, n: usize, content: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 10.0;
        let (rect, _) = ui.allocate_exact_size(vec2(24.0, 22.0), Sense::hover());
        ui.painter().text(rect.right_center(), Align2::RIGHT_CENTER, n, head(18.0), GOLD);
        ui.vertical(|ui| { ui.spacing_mut().item_spacing = vec2(12.0, 12.0); content(ui) }).inner
    }).inner
}

/// A row of a list that is a button as a whole.
pub fn entry(ui: &mut Ui, title: &str, about: &str) -> Response {
    let width = ui.available_width();
    let mut job = rich(about, 15.0, DIM);
    job.wrap.max_width = width - 36.0;
    let below = ui.painter().layout_job(job);
    let (rect, r) = ui.allocate_exact_size(vec2(width, below.size().y + 45.0), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, title));
    let over = glide(ui, &r, r.hovered());
    if over > 0.0 { draw::band(ui.painter(), rect, &fading(thin(ROW, over), 0.2, 0.7)); }
    row_line(ui.painter(), rect);
    ui.painter().text(rect.min + vec2(18.0, 21.0), Align2::LEFT_CENTER, title, body(18.0), TEXT);
    if over > 0.0 {
        let mut job = rich(about, 15.0, DIM.lerp_to_gamma(Color32::WHITE, over));
        job.wrap.max_width = width - 36.0;
        let below = ui.painter().layout_job(job);
        ui.painter().galley(rect.min + vec2(18.0, 34.0), below, DIM);
    } else { ui.painter().galley(rect.min + vec2(18.0, 34.0), below, DIM); }
    ring(ui, &r, rect.shrink(2.0));
    hand(ui, &r);
    r
}

// ---- battlefields ----

/// Some paintings are darker than a page can bear.
pub fn light_of(level: &str) -> f32 {
    match level {
        "Helm'sDeep" => 1.5, "Moria" => 1.7, "BlackGates" => 1.3, "MinasTirith" => 1.25, "Shire" => 1.2, "Minas_Morgul" => 1.15,
        _ => 1.0,
    }
}
/// The painting of a battlefield in a small place. Without the game's files
/// there is a dark ground. Tells whether it is the painting.
pub fn painting(painter: &Painter, rect: Rect, level: &str, light: f32) -> bool {
    if let Some(of) = Of::painting(level) {
        let want = Want::fill(of, rect.size(), 0.5).tone(Tone::Light(light_of(level)));
        if game_art().paint(painter, rect, &want, Color32::from_white_alpha((light * 255.0) as u8)) { return true; }
    }
    draw::band_down(painter, rect, &[(0.0, thin(draw::rgb(0x2b2e35), light.max(0.6))), (1.0, thin(draw::rgb(0x15161b), light.max(0.6)))]);
    false
}
/// The same for a row of a list: at its right end, coming out of the dark.
pub fn painting_at_end(painter: &Painter, row: Rect, wide: f32, level: &str, on: bool) {
    let Some(of) = Of::painting(level) else { return };
    let rect = Rect::from_min_max(pos2(row.right() - wide, row.top()), row.max);
    let dark = draw::rgb(0x0a0a0e);
    let part = wide / 360.0;
    let want = Want::fill(of, rect.size(), 0.5).tone(Tone::Light(light_of(level)))
        .shade(Shade::across(dark, &[(0.0, 1.0), (6.0 * part, 1.0), (195.0 * part, 0.08), (wide, 0.42)]));
    game_art().paint(painter, rect, &want, Color32::from_white_alpha(if on { 242 } else { 102 }));
}

pub const TILE: Vec2 = vec2(82.0, 64.0);
/// A battlefield as the game itself paints it, with its name below in up to two lines.
pub fn tile(ui: &mut Ui, size: Vec2, name: &str, level: &str, chosen: bool, lacks: Option<&str>) -> Response {
    let on = lacks.is_none();
    let (rect, r) = ui.allocate_exact_size(size + vec2(0.0, 38.0), if on { Sense::click() } else { Sense::hover() });
    r.widget_info(|| WidgetInfo::selected(Role::RadioButton, on, chosen, lacks.map_or(name.to_string(), |why| format!("{name}, {why}"))));
    let shown = Rect::from_min_size(rect.min, size);
    let over = glide(ui, &r, on && r.hovered());
    let p = ui.painter();
    // The words on one that cannot be chosen need a dark ground, whatever is behind the page.
    if !on { p.rect_filled(shown, 0, thin(SHADE, 0.8)); }
    painting(p, shown, level, if on { 1.0 } else { 0.3 });
    // Around the painting, so that it keeps its size.
    if chosen { p.rect_stroke(shown, 0, Stroke::new(3.0, GOLD), StrokeKind::Outside); }
    else if over > 0.5 { p.rect_stroke(shown, 0, Stroke::new(2.0, Color32::WHITE), StrokeKind::Outside); }
    else { p.rect_stroke(shown, 0, Stroke::new(1.0, if on { draw::rgb(0x85888d) } else { draw::rgb(0x54565b) }), StrokeKind::Outside); }
    let lines = |text: &str, size_: f32, ink: Color32, wide: f32| {
        let mut job = LayoutJob::simple(text.into(), body(size_), ink, wide);
        job.halign = Align::Center;
        job.sections[0].format.line_height = Some(16.0);
        job.wrap.max_rows = 3;
        p.layout_job(job)
    };
    let below = lines(name, 14.5, if chosen { GOLD } else if on { TEXT } else { OFF }, size.x + 3.0);
    p.galley(pos2(rect.center().x, shown.bottom() + 6.0), below, TEXT);
    if let Some(why) = lacks {
        let words = lines(why, 14.5, TEXT, size.x - 4.0);
        p.galley(pos2(rect.center().x, shown.center().y - words.size().y / 2.0), words, TEXT);
    }
    ring(ui, &r, if chosen { shown.expand(2.0) } else { shown });
    if on { hand(ui, &r); }
    r
}

/// The map of a battlefield, which opens larger. Tells whether it was pressed;
/// without the game's files there is none.
pub fn map_button(ui: &mut Ui, rect: Rect, level: &str) -> bool {
    let Some(of) = Of::above(level) else { return false };
    let shown = Rect::from_min_size(rect.min + vec2(1.0, 1.0), vec2(rect.width() - 2.0, rect.height() - 28.0));
    if game_art().state(ui.ctx(), shown, &Want::fill(of, shown.size(), 0.5)) == crate::game_art::State::Missing { return false; }
    let name = crate::maps::name_of(level);
    let r = ui.interact(rect, ui.scope_id().with("map"), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Show the map of {name}")));
    let over = glide(ui, &r, r.hovered());
    ui.painter().rect_filled(rect, 0, SHADE);
    game_art().paint(ui.painter(), shown, &Want::fill(of, shown.size(), 0.5), Color32::WHITE);
    ui.painter().text(pos2(rect.center().x, rect.bottom() - 14.0), Align2::CENTER_CENTER, "Map", body(15.0), TEXT.lerp_to_gamma(GOLD, over));
    ui.painter().rect_stroke(rect, 0, Stroke::new(if over > 0.5 { 2.0 } else { 1.0 }, if over > 0.5 { Color32::WHITE } else { SILVER }), StrokeKind::Inside);
    focus_frame(ui, &r);
    r.on_hover_text("Show the map").clicked()
}
/// Whether this copy of the game has a map of it, or may have.
pub fn has_map(ui: &Ui, level: &str) -> bool {
    Of::above(level).is_some_and(|of| game_art().state(ui.ctx(), Rect::from_min_size(Pos2::ZERO, vec2(98.0, 84.0)), &Want::fill(of, vec2(98.0, 84.0), 0.5)) != crate::game_art::State::Missing)
}

// ---- the first page ----

/// One of the three things to do: a title as on the game's own pages, a few
/// words and a band. The whole is one button.
pub fn column(ui: &mut Ui, rect: Rect, title: &str, about: &str, go: &str, lit: bool) -> Response {
    let r = ui.interact(rect, ui.scope_id().with(title), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, title));
    let light = glide(ui, &r, lit);
    let p = ui.painter();
    let x = rect.x_range();
    draw::band(p, rect, &fading(thin(SHADE, 0.85), 0.14, 0.86));
    let top = Rect::from_x_y_ranges(x, rect.top()..=rect.top() + 66.0);
    draw::heading(p, top);
    let mut size = 26.0;
    let lay = |size: f32| p.layout_no_wrap(title.into(), head(size), Color32::PLACEHOLDER);
    while lay(size).size().x > rect.width() - 24.0 && size > 15.0 { size -= 1.0; }
    let words = lay(size);
    let from = pos2(rect.center().x - words.size().x / 2.0, top.center().y - words.size().y / 2.0);
    if light > 0.0 { draw::glow(p, &game_art(), from, &words, thin(draw::rgb(0xe9bc10), 0.45 * light), 12.0); }
    p.galley(from, words, TEXT.lerp_to_gamma(GOLD_HIGH, light));
    let ink = draw::rgb(0xe4e1d8).lerp_to_gamma(Color32::WHITE, light);
    let lines = column_text(p, about, rect.width(), ink);
    p.galley(pos2(rect.center().x, rect.top() + 81.0), lines, ink);
    let wide = (rect.width() - 52.0).min(300.0);
    let band = Rect::from_min_size(pos2(rect.center().x - wide / 2.0, rect.bottom() - 66.0), vec2(wide, 50.0));
    let down = r.is_pointer_button_down_on();
    let ink = button_band(p, band, if lit { Look::Main } else { Look::Plain }, true, if lit && (r.hovered() || at_keys(ui, &r)) { light } else { 0.0 }, down);
    p.text(band.center(), Align2::CENTER_CENTER, go, head(20.0), ink);
    ring(ui, &r, rect.shrink(1.0));
    hand(ui, &r);
    r
}
fn column_text(p: &Painter, about: &str, width: f32, ink: Color32) -> Arc<Galley> {
    let mut job = LayoutJob::simple(about.into(), body(17.0), ink, width - 52.0);
    job.halign = Align::Center;
    job.sections[0].format.line_height = Some(23.0);
    p.layout_job(job)
}
/// How high the columns have to be for their words.
pub fn column_height(ui: &Ui, all: &[&str], width: f32) -> f32 {
    all.iter().map(|t| column_text(ui.painter(), t, width, TEXT).size().y).fold(46.0, f32::max) + 81.0 + 10.0 + 66.0
}
/// The same in a narrow window: title and words, one below the other.
pub fn low_column(ui: &mut Ui, title: &str, about: &str, lit: bool) -> Response {
    let width = ui.available_width();
    let mut job = LayoutJob::simple(about.into(), body(16.0), DIM, width - 40.0);
    job.halign = Align::Center;
    let words = ui.painter().layout_job(job);
    let (rect, r) = ui.allocate_exact_size(vec2(width, words.size().y + 60.0), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(Role::Button, true, title));
    let light = glide(ui, &r, lit);
    let p = ui.painter();
    draw::band(p, rect, &fading(thin(SHADE, 0.85), 0.1, 0.9));
    button_band(p, Rect::from_min_size(rect.min, vec2(width, 44.0)), if lit { Look::Main } else { Look::Plain }, true, light, r.is_pointer_button_down_on());
    p.text(pos2(rect.center().x, rect.top() + 22.0), Align2::CENTER_CENTER, title, head(20.0), if lit { Color32::WHITE } else { TEXT });
    p.galley(pos2(rect.center().x, rect.top() + 51.0), words, DIM);
    ring(ui, &r, rect);
    hand(ui, &r);
    r
}

// ---- lists ----

/// Somebody in the list of players, or a place that is free. With `remove`
/// there is a cross at the end; tells whether it was pressed. `id` tells apart
/// two players who have the same name.
pub fn person(ui: &mut Ui, id: u32, name: &str, about: &str, free: bool, remove: bool) -> bool {
    let (rect, line) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::hover());
    // The words are only painted, so a screen reader has to be told.
    line.widget_info(|| WidgetInfo::labeled(Role::Label, true, if about.is_empty() { name.to_string() } else { format!("{name}, {about}") }));
    draw::line(ui.painter(), rect.x_range(), rect.bottom() - 1.0, 1.0, &[(0.0, CLEAR), (0.5, thin(SILVER, 0.4)), (1.0, CLEAR)]);
    picture(ui.painter(), "shield", rect.left_center() + vec2(8.0, 0.0), 18.0, if free { draw::rgb(0x4a4c51) } else { GOOD });
    // The words of all end in one line, whether somebody can be removed or not.
    let end = rect.right() - 32.0;
    let left = ui.painter().text(pos2(if remove || !about.is_empty() { end } else { rect.right() }, rect.center().y), Align2::RIGHT_CENTER, about, body(15.0), DIM).left();
    let font = body(if free { 17.0 } else { 18.0 });
    let shown = short(ui, name, &font, left - rect.left() - 32.0);
    ui.painter().text(rect.left_center() + vec2(27.0, 0.0), Align2::LEFT_CENTER, shown, font, if free { OFF } else { TEXT });
    if !remove { return false; }
    let r = cross(ui, pos2(rect.right() - 14.0, rect.center().y), &format!("Remove {name}"), egui::IdSalt::new(id));
    r.on_hover_text(format!("Remove {name} from the game")).clicked()
}

/// One of the pages in a list at the side, or above in a narrow window.
pub fn side_tab(ui: &mut Ui, word: &str, on: bool, width: f32) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(width, 46.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, word));
    let over = glide(ui, &r, r.hovered() && !on);
    ui.painter().rect_filled(rect, 0, thin(SHADE, 0.72));
    if on { draw::band(ui.painter(), rect, &fading(ROW, 0.3, 0.7)); }
    row_line(ui.painter(), rect);
    let size = if width < 200.0 { 16.0 } else { 18.0 };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, word, body(size), if on { Color32::WHITE } else { TEXT.lerp_to_gamma(GOLD, over) });
    ring(ui, &r, rect.shrink(2.0));
    hand(ui, &r);
    r
}

// ---- scrolling ----

/// A place that scrolls, `height` high, with the scroll bar of the game: a line,
/// two points and the drop. The bar's middle is `beside` right of the content.
/// `new`: it starts at its top.
pub fn scrolled<R>(ui: &mut Ui, name: &str, height: f32, beside: f32, new: bool, content: impl FnOnce(&mut Ui) -> R) -> R {
    let id = Id::unique(("scroll bar", name));
    let wanted = ui.data_mut(|d| { let w = d.get_temp::<f32>(id); d.remove_temp::<f32>(id); w });
    let mut area = egui::ScrollArea::vertical().id_salt(name).auto_shrink(false).max_height(height).min_scrolled_height(height).scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden);
    if let Some(to) = if new { Some(0.0) } else { wanted } { area = area.vertical_scroll_offset(to); }
    let out = area.show(ui, content);
    let (seen, most) = (out.inner_rect, out.content_size.y - out.inner_rect.height());
    if most < 1.0 { return out.inner; }
    let x = seen.right() + beside;
    let bar = Rect::from_x_y_ranges(x - 9.0..=x + 9.0, seen.top() + 4.0..=seen.bottom() - 4.0);
    let track = bar.top() + 26.0..=bar.bottom() - 26.0;
    let far = (track.end() - track.start()).max(1.0);
    // Not a stop for the Tab key.
    let r = ui.interact(bar, id, Sense::CLICK | Sense::DRAG);
    if let Some(at) = r.interact_pointer_pos().filter(|_| r.is_pointer_button_down_on() || r.dragged()) {
        ui.data_mut(|d| d.insert_temp(id, ((at.y - track.start()) / far).clamp(0.0, 1.0) * most));
        ui.ctx().request_repaint();
    }
    let p = ui.painter();
    p.rect_filled(Rect::from_x_y_ranges(x - 1.0..=x + 1.0, bar.top() + 9.0..=bar.bottom() - 9.0), 0, draw::rgb(0xa9a8ae));
    for (tip, way) in [(bar.top(), 1.0), (bar.bottom(), -1.0)] { p.add(Shape::convex_polygon(vec![pos2(x, tip), pos2(x + 4.0, tip + 9.0 * way), pos2(x - 4.0, tip + 9.0 * way)], SILVER_LIGHT, Stroke::NONE)); }
    let now = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(out.state.clamped_offset().y);
    draw::orb(p, &game_art(), pos2(x, track.start() + (now / most).clamp(0.0, 1.0) * far), 26.0, true);
    out.inner
}
/// Texts have nothing to choose with Tab, so they need keys to be read with.
pub fn read_keys(ui: &mut Ui, page: f32) {
    let ctx = ui.ctx().clone();
    if ctx.text_edit_focused() || egui::Popup::is_any_open(&ctx) || ctx.memory(|m| m.top_modal_layer().is_some()) { return; }
    let way = |k: Key, far: f32| if ctx.input(|i| i.key_pressed(k)) { far } else { 0.0 };
    let by = way(Key::PageUp, 1.0) - way(Key::PageDown, 1.0) + way(Key::Home, 100.0) - way(Key::End, 100.0);
    if by != 0.0 { ui.scroll_with_delta(vec2(0.0, by * (page - 60.0))); }
}
