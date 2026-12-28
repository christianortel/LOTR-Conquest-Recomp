//! Makes the pictures: takes a part of one of the game's, or draws one by
//! numbers, in exactly the size in which it is shown, with everything that
//! never changes already on it (light, dark layers, soft edges). The window
//! then only has to copy it, which is all that is cheap in software.

use super::{read::{self, Picture, Place, Rows, hash}, store};
use crate::maps::MAPS;
use egui::{Color32, Pos2, Rect, Vec2, pos2, vec2};
use std::fs::File;
use std::path::PathBuf;
use std::rc::Rc;

/// What can be shown. Everything up to `Sign` belongs to the game and is read
/// from the player's files; the rest is drawn here.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Of {
    /// What the game shows while it loads a battlefield, by the name that `painting`
    /// gives. Any other name shows nothing.
    Painting(&'static str),
    /// A battlefield from above, by its place in `MAPS`.
    Above(usize),
    /// Middle-earth, grey, with names (4096 pixels).
    Map,
    /// The same without names, blue, 1024 pixels.
    SmallMap,
    /// `Map` as ink on parchment.
    PaperMap,
    /// The gold name of the game, cut out close to its edges.
    Logo,
    /// A ring of small tengwar letters, white: turns while one waits.
    Ring,
    /// A line of tengwar, white.
    Strip,
    /// `Strip` four times round a circle, for the edge of a round picture.
    Circle,
    /// Soft mist.
    Mist,
    /// One of the 20 signs; see `SIGNS`.
    Sign(usize),
    /// The even dark ground before the game is found.
    Ground,
    /// The orb of the game's scroll bars; amber or grey.
    Orb(bool),
    /// A sheet of parchment with a worn edge and a soft shadow around it.
    Sheet,
}
/// Where each sign lies in the game's row, in its pixels.
const SIGNS: [(&str, usize, usize); 20] = [
    ("helmet", 47, 81), ("health", 98, 128), ("fire", 146, 173), ("fire sword", 180, 238), ("lightning", 239, 264),
    ("dagger", 289, 307), ("shine", 328, 360), ("ring of light", 367, 411), ("bottle", 423, 449), ("fire axe", 450, 508),
    ("bomb", 511, 548), ("wind", 556, 592), ("arrows", 607, 633), ("poison arrows", 652, 682), ("fire arrows", 696, 726),
    ("sword", 741, 779), ("ice sword", 784, 829), ("skull", 839, 862), ("eye", 876, 923), ("tree", 942, 982),
];
impl Of {
    /// For a battlefield's name in the game's files, or "default" (the general
    /// one) or "training". Others cannot be asked for, whatever the folder holds:
    /// one of them is a joke of the game's makers.
    pub fn painting(level: &str) -> Option<Of> { paintings().find(|n| n.eq_ignore_ascii_case(level)).map(Of::Painting) }
    pub fn above(level: &str) -> Option<Of> { MAPS.iter().position(|m| m.id.eq_ignore_ascii_case(level)).map(Of::Above) }
    pub fn sign(name: &str) -> Option<Of> { SIGNS.iter().position(|s| s.0 == name).map(Of::Sign) }
    /// Drawn by numbers, so it is always there.
    pub fn ours(self) -> bool { matches!(self, Of::Ground | Of::Orb(_) | Of::Sheet) }
    /// Width for one of height, or nothing if it has any shape.
    pub fn shape(self) -> Option<f32> {
        Some(match self {
            Of::Painting(_) => 1280.0 / 768.0,
            Of::Above(_) | Of::Map | Of::SmallMap | Of::PaperMap | Of::Ring | Of::Circle => 1.0,
            Of::Logo => LOGO[2] as f32 / LOGO[3] as f32,
            Of::Strip => STRIP[2] as f32 / STRIP[3] as f32,
            Of::Mist => 2.0,
            Of::Sign(n) => { let s = SIGNS.get(n)?; (s.2 - s.1 + 3) as f32 / 64.0 }
            Of::Orb(_) => 20.0 / 26.0,
            Of::Ground | Of::Sheet => return None,
        })
    }
}
fn paintings() -> impl Iterator<Item = &'static str> { MAPS.iter().map(|m| m.id).chain(["default", "training"]) }
/// The part of the texture with something on it: left, top, width, height.
const LOGO: [usize; 4] = [35, 199, 1971, 605];
const STRIP: [usize; 4] = [252, 150, 766, 46];

/// How the light of a picture is changed.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Tone {
    #[default]
    Plain,
    /// So many times as bright.
    Light(f32),
    /// Nearly without colour, soft and dark towards the edges, like the films
    /// behind the game's own menus; the number is how bright.
    Grey(f32),
}
/// A layer of one colour, thinner and thicker from the top down or from the left
/// to the right: at each distance in points (below zero: from the other end) its
/// opacity.
#[derive(Clone, PartialEq, Debug)]
pub struct Shade { pub across: bool, pub colour: Color32, pub stops: Vec<(f32, f32)> }
impl Shade {
    pub fn down(colour: Color32, stops: &[(f32, f32)]) -> Shade { Shade { across: false, colour, stops: stops.to_vec() } }
    pub fn across(colour: Color32, stops: &[(f32, f32)]) -> Shade { Shade { across: true, ..Shade::down(colour, stops) } }
}

/// A picture as a page wants it. The size comes when it is painted.
#[derive(Clone, PartialEq, Debug)]
pub struct Want {
    pub of: Of,
    /// The part that is shown; the whole picture is from 0, 0 to 1, 1.
    pub part: Rect,
    pub tone: Tone,
    pub shades: Vec<Shade>,
    /// Shown as a circle, fully up to this share of its radius and then softer
    /// and softer.
    pub round: Option<f32>,
}
/// A painting is black at the sides and below, where the game writes.
const LIT: Rect = Rect { min: pos2(0.075, 0.01), max: pos2(0.925, 0.807) };

impl Want {
    pub fn new(of: Of) -> Want { Want { of, part: Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), tone: Tone::Plain, shades: vec![], round: None } }
    /// For a small place: fills it, without the painting's black edges. `at` says
    /// what stays if the shapes differ: 0 the left or upper end, 1 the other.
    pub fn fill(of: Of, place: Vec2, at: f32) -> Want {
        let lit = if let Of::Painting(_) = of { LIT } else { Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)) };
        let (shape, wanted) = (of.shape().unwrap_or(1.0) * lit.width() / lit.height(), place.x / place.y.max(1e-3));
        let share = if shape > wanted { vec2(wanted / shape, 1.0) } else { vec2(1.0, shape / wanted) };
        let size = lit.size() * share;
        Want { part: Rect::from_min_size(lit.min + (lit.size() - size) * at.clamp(0.0, 1.0), size), ..Want::new(of) }
    }
    /// Behind a whole page: a painting `wider` times as wide as the window, its
    /// upper edge at the top, so that its black sides fall outside. `at` is 0 for
    /// its left end at the window's, 0.5 for the middle, 1 for the right end.
    pub fn behind(of: Of, window: Vec2, wider: f32, at: f32) -> Want {
        let shape = of.shape().unwrap_or(1.0);
        let width = (window.x * wider.max(1.0)).max(window.y * shape).max(1.0);
        let size = vec2(window.x / width, window.y * shape / width);
        Want { part: Rect::from_min_size(pos2((1.0 - size.x) * at.clamp(0.0, 1.0), 0.0), size), ..Want::new(of) }
    }
    /// A part of a square map: the whole of it would be `side` points wide, and
    /// the window begins `corner` points from its upper left end. If the window
    /// reaches beyond the map's edge, the map is moved, and if the window is larger
    /// than the map, it grows; it is never drawn out in one direction.
    pub fn cut(of: Of, window: Vec2, side: f32, corner: Vec2) -> Want {
        let side = side.max(window.x).max(window.y).max(1.0);
        let corner = corner.min(Vec2::splat(side) - window).max(Vec2::ZERO);
        Want { part: Rect::from_min_size((corner / side).to_pos2(), window / side), ..Want::new(of) }
    }
    /// Whether all its numbers are numbers. What is none is not even equal to
    /// itself, so that no picture would ever be the right one.
    pub fn real(&self) -> bool {
        let (p, tone) = (self.part, match self.tone { Tone::Plain => 0.0, Tone::Light(v) | Tone::Grey(v) => v });
        let layers = self.shades.iter().flat_map(|s| s.stops.iter().flat_map(|s| [s.0, s.1]));
        ![p.min.x, p.min.y, p.max.x, p.max.y, tone, self.round.unwrap_or(0.0)].into_iter().chain(layers).any(f32::is_nan)
    }
    pub fn tone(self, tone: Tone) -> Want { Want { tone, ..self } }
    pub fn shade(mut self, s: Shade) -> Want { self.shades.push(s); self }
    pub fn round(self, sharp: f32) -> Want { Want { round: Some(sharp), ..self } }
}

// ---- a new size ----

/// For each new pixel: the first old one that counts, and how much each does.
/// None outside of the part counts; there may be another picture beside it.
fn shares(from: f32, length: f32, old: usize, new: usize, soft: f32) -> Vec<(usize, Vec<f32>)> {
    let step = length / new as f32;
    let reach = step.max(1.0).max(soft);
    let begin = from.floor().clamp(0.0, old as f32 - 1.0);
    let end = ((from + length).ceil() - 1.0).clamp(begin, old as f32 - 1.0);
    (0..new).map(|n| {
        let at = from + (n as f32 + 0.5) * step - 0.5;
        let first = (at - reach).ceil().clamp(begin, end) as usize;
        let last = (at + reach).floor().clamp(first as f32, end) as usize;
        let mut all: Vec<f32> = (first..=last).map(|o| (1.0 - (o as f32 - at).abs() / reach).max(0.0)).collect();
        let sum: f32 = all.iter().sum();
        if sum > 0.0 { all.iter_mut().for_each(|v| *v /= sum); } else { all[0] = 1.0; }
        (first, all)
    }).collect()
}
/// How far around a new pixel the old ones count when a painting is shown so many
/// times as large as it is. Up to twice nothing changes; beyond that the little
/// squares in which the game packed it would be seen, so it becomes softer.
fn gentle(times: f32) -> f32 { (times - 1.0).clamp(0.0, 2.0) }
/// One pixel while it is worked on: red, green, blue and opacity, 0 to 255.
type Fine = [f32; 4];

/// From where to where a part goes on one axis of a picture with so many pixels.
/// It is always inside and never smaller than a pixel: for a place of 1 x 900 the
/// part has less, and that is no fault of the file.
fn span(from: f32, to: f32, most: usize) -> (f32, f32) {
    let most = most as f32;
    // In this order, what is no number becomes 0.
    let [from, to] = [from, to].map(|v| (v * most).max(0.0).min(most));
    if to - from >= 1.0 { return (from, to); }
    let one = ((from + to) / 2.0).floor().min(most - 1.0);
    (one, one + 1.0)
}

/// A part of a picture in a new size, row by row, so that neither the old nor a
/// larger version of it has to be in memory. `finish` gets every new row. Nothing
/// comes back only if the file is not what it should be.
fn scale(rows: &mut Rows, part: Rect, size: [usize; 2], soft: f32, mut finish: impl FnMut(usize, &mut [Fine])) -> Option<()> {
    let [w, h] = size;
    let place = |old: [usize; 2]| (span(part.min.x, part.max.x, old[0]), span(part.min.y, part.max.y, old[1]));
    let ((x0, x1), (y0, y1)) = place(rows.size());
    if x1 - x0 >= w as f32 * 2.0 && y1 - y0 >= h as f32 * 2.0 && soft == 0.0 { rows.halve(); }
    let old = rows.size();
    let ((x0, x1), (y0, y1)) = place(old);
    let across = shares(x0, x1 - x0, old[0], w, soft);
    let down = shares(y0, y1 - y0, old[1], h, soft);
    // The new rows that are not finished yet.
    let mut open: std::collections::VecDeque<Vec<Fine>> = Default::default();
    let mut spare: Vec<Vec<Fine>> = vec![];
    let (mut first, mut line) = (0, vec![[0f32; 4]; w]);
    let end = |all: &[(usize, Vec<f32>)]| all.last().map_or(0, |d| d.0 + d.1.len());
    rows.only(down[0].0, across[0].0..end(&across))?;
    for y in down[0].0..end(&down) {
        let row = rows.row()?;
        if y < down[first].0 { continue; }
        for (to, (at, parts)) in line.iter_mut().zip(&across) {
            let mut sum = [0f32; 4];
            for (c, part) in row[*at..].iter().zip(parts) { for (s, v) in sum.iter_mut().zip(c.to_array()) { *s += v as f32 * part; } }
            *to = sum;
        }
        let mut n = first;
        while n < h && down[n].0 <= y {
            if n - first == open.len() { let mut r = spare.pop().unwrap_or_default(); r.clear(); r.resize(w, [0.0; 4]); open.push_back(r); }
            if let Some(part) = down[n].1.get(y - down[n].0) {
                for (to, v) in open[n - first].iter_mut().zip(&line) { for (s, v) in to.iter_mut().zip(v) { *s += v * part; } }
            }
            n += 1;
        }
        while first < h && down[first].0 + down[first].1.len() <= y + 1 {
            let Some(mut done) = open.pop_front() else { break };
            finish(first, &mut done);
            spare.push(done);
            first += 1;
        }
    }
    (first == h).then_some(())
}

/// The last step to whole numbers. Large even areas would show bands; a fine
/// pattern of less than one step hides them.
struct Finish<'a> { want: &'a Want, size: [usize; 2], columns: Vec<Vec<f32>>, rows: Vec<Vec<f32>>, pixels: Vec<Color32> }
impl<'a> Finish<'a> {
    fn new(want: &'a Want, size: [usize; 2], scale: f32) -> Self {
        let layer = |s: &Shade, across: bool| -> Vec<f32> {
            if s.across != across { return vec![]; }
            let long = size[if across { 0 } else { 1 }];
            let stops: Vec<(f32, f32)> = s.stops.iter().map(|&(at, a)| (if at < 0.0 { long as f32 + at * scale } else { at * scale }, a.clamp(0.0, 1.0))).collect();
            (0..long).map(|n| along(&stops, n as f32 + 0.5)).collect()
        };
        let (columns, rows) = (want.shades.iter().map(|s| layer(s, true)).collect(), want.shades.iter().map(|s| layer(s, false)).collect());
        Finish { want, size, columns, rows, pixels: Vec::with_capacity(size[0] * size[1]) }
    }
    fn row(&mut self, y: usize, row: &mut [Fine]) {
        let [w, h] = self.size.map(|n| n as f32);
        let up = (y as f32 + 0.5) / h * 2.0 - 1.0;
        match self.want.tone {
            Tone::Plain => {}
            Tone::Light(times) => for c in &mut *row { let most = c[3]; for v in &mut c[..3] { *v = (*v * times).clamp(0.0, most); } },
            Tone::Grey(bright) => for (x, c) in row.iter_mut().enumerate() {
                let side = (x as f32 + 0.5) / w * 2.0 - 1.0;
                let light = (1.0 - 0.55 * side.abs().powi(3)) * (1.0 - 0.6 * up.abs().powi(3)) * bright;
                let grey = 0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2];
                for (v, (tint, ground)) in c[..3].iter_mut().zip([(0.92, 10.0), (1.0, 8.0), (1.1, 12.0)]) { *v = ((grey * 0.8 + *v * 0.2) * tint * light + ground * (1.0 - light * 0.5)).clamp(0.0, 255.0); }
            },
        }
        for (n, s) in self.want.shades.iter().enumerate() {
            let colour = s.colour.to_array().map(|v| v as f32);
            for (x, c) in row.iter_mut().enumerate() {
                let a = if s.across { self.columns[n][x] } else { self.rows[n][y] };
                if a > 0.0 { for (v, over) in c.iter_mut().zip(colour) { *v += (over - *v) * a; } }
            }
        }
        if let Some(sharp) = self.want.round {
            for (x, c) in row.iter_mut().enumerate() {
                let far = up.hypot((x as f32 + 0.5) / w * 2.0 - 1.0);
                let a = ((1.0 - far) / (1.0 - sharp).max(2.0 / w)).clamp(0.0, 1.0);
                for v in c { *v *= a; }
            }
        }
        for (x, c) in row.iter().enumerate() { self.pixels.push(whole(*c, x, y)); }
    }
}
/// The value at a place between stops that rise.
fn along(stops: &[(f32, f32)], at: f32) -> f32 {
    let Some(next) = stops.iter().position(|s| s.0 > at) else { return stops.last().map_or(0.0, |s| s.1) };
    let Some((from, to)) = next.checked_sub(1).map(|n| (stops[n], stops[next])) else { return stops[next].1 };
    from.1 + (to.1 - from.1) * (at - from.0) / (to.0 - from.0).max(1e-3)
}
fn whole(c: Fine, x: usize, y: usize) -> Color32 {
    const PATTERN: [[f32; 4]; 4] = [[0.0, 8.0, 2.0, 10.0], [12.0, 4.0, 14.0, 6.0], [3.0, 11.0, 1.0, 9.0], [15.0, 7.0, 13.0, 5.0]];
    let add = (PATTERN[y % 4][x % 4] + 0.5) / 16.0;
    let a = (c[3] + 0.5) as u8;
    let [r, g, b] = [c[0], c[1], c[2]].map(|v| ((v + add) as u8).min(a));
    Color32::from_rgba_premultiplied(r, g, b, a)
}

// ---- where they come from ----

/// The player's game and the launcher's own folder for made pictures.
pub struct Maker {
    game: PathBuf,
    own: PathBuf,
    shell: Option<[Option<Place>; 4]>,
    ink: Option<Rc<Ink>>,
    /// The paper map was made just now and is not kept yet.
    keep: bool,
}
const SHELL: [usize; 4] = [hash("lotr_map_blue_nonames"), hash("map_blue_small"), hash("Conquest_Logo_Horizontal"), hash("wavyclouds")];
const SKILLS: [usize; 1] = [hash("skills")];
/// More than any screen has: 8192 x 4608.
pub fn possible([w, h]: [usize; 2]) -> bool { (1..=8192).contains(&w) && (1..=8192).contains(&h) && w * h <= 8192 * 4608 }
/// What is kept of the player's game in the launcher's folder.
const PAPER: &str = "paper map.picture";

impl Maker {
    pub fn new(game: PathBuf, own: PathBuf) -> Maker { Maker { game, own, shell: None, ink: None, keep: false } }

    /// The picture, or nothing if the game's file for it is missing or not what
    /// it should be. `scale` is how many pixels a point has.
    pub fn make(&mut self, want: &Want, size: [usize; 2], scale: f32) -> Option<Picture> {
        if !possible(size) { return None; }
        let mut to = Finish::new(want, size, scale);
        let soft: f32 = if let Tone::Grey(_) = want.tone { 3.0 } else { 0.0 };
        match want.of {
            Of::Ground | Of::Orb(_) | Of::Sheet => return Some(ours(want, size, scale)),
            Of::Circle => circle(&self.strip()?, size, &mut |y, row| to.row(y, row)),
            // One that was kept may have been damaged since. Only its end tells.
            Of::PaperMap if let Some(mut rows) = self.kept() && self::scale(&mut rows, want.part, size, 0.0, |y, row| to.row(y, row)).is_some() && rows.sound() => {}
            _ => {
                to.pixels.clear();
                let mut rows = self.rows(want.of)?;
                let [part, old] = [self.within(want, rows.size()), Rect::from_min_size(Pos2::ZERO, Vec2::from(rows.size().map(|n| n as f32)))];
                let times = (size[0] as f32 / (part.width() * old.width())).min(size[1] as f32 / (part.height() * old.height()));
                let soft = if let Of::Painting(_) = want.of { soft.max(gentle(times)) } else { soft };
                self::scale(&mut rows, part, size, soft, |y, row| to.row(y, row))?;
                self.keep |= want.of == Of::PaperMap;
            }
        }
        let pixels = to.pixels;
        (pixels.len() == size[0] * size[1]).then_some(Picture { size, pixels })
    }
    /// Keeps what took long to make, for the next start. To be called when nothing
    /// else is waited for. Only the paper map is worth it: everything else comes
    /// from the game's files as quickly as it would from ours.
    pub fn keep(&mut self) {
        if !std::mem::take(&mut self.keep) || self.own.as_os_str().is_empty() { return; }
        let (Some(stamp), Some(mut rows)) = (self.stamp(), self.rows(Of::PaperMap)) else { return };
        let mut to = store::Keep::new(&self.own.join(PAPER), stamp, rows.size(), false);
        let whole = (0..rows.size()[1]).all(|_| rows.row().map(|r| to.row(r)).is_some());
        to.end(whole);
    }
    fn kept(&self) -> Option<Rows<'static>> { store::open(&self.own.join(PAPER), self.stamp()?) }
    fn stamp(&self) -> Option<u64> { store::stamp(&["PAK", "BIN"].map(|end| self.game.join(format!("Levels/shell.{end}")))) }
    /// The wanted part, in shares of the texture that holds it.
    fn within(&self, want: &Want, size: [usize; 2]) -> Rect {
        let [x, y, w, h] = match want.of {
            Of::Logo if size == [2048, 1024] => LOGO,
            Of::Strip if size == [1024, 256] => STRIP,
            // One pixel more on each side, so that nothing is cut.
            Of::Sign(n) if size == [1024, 64] => SIGNS.get(n).map_or([0, 0, 1, 1], |s| [s.1 - 1, 0, s.2 - s.1 + 3, 64]),
            _ => return want.part,
        }.map(|v| v as f32);
        let p = want.part;
        let at = |a: Pos2| pos2((x + a.x * w) / size[0] as f32, (y + a.y * h) / size[1] as f32);
        Rect::from_min_max(at(p.min), at(p.max))
    }
    fn level(&self, name: &str) -> Option<[File; 2]> {
        let file = |end| File::open(self.game.join("Levels").join(format!("{name}.{end}"))).ok();
        Some([file("PAK")?, file("BIN")?])
    }
    fn rows(&mut self, of: Of) -> Option<Rows<'static>> {
        let flash = |name: &str| File::open(self.game.join("Flash").join(name)).ok();
        let shell = match of { Of::Map => 0, Of::SmallMap => 1, Of::Logo => 2, Of::Mist => 3, _ => 4 };
        match of {
            Of::Painting(n) => read::dds(flash(&format!("loadscreen_{}.dds", paintings().find(|p| *p == n)?))?, true),
            Of::Ring => read::dds(flash("circle_scrolling_128x128.tga.dds")?, false),
            // The game has these letters in black.
            Of::Strip => read::dds(flash("scrollingtext2.tga.dds")?, false).map(|mut r| { r.change = Some(Box::new(|_, _, row| for c in row { *c = Color32::from_white_alpha(c.a()); })); r }),
            _ if shell < 4 => {
                let [pak, bin] = self.level("shell")?;
                if self.shell.is_none() { self.shell = Some(read::look_up(pak, &bin, SHELL)?); }
                read::texture(bin, self.shell?[shell]?)
            }
            Of::PaperMap => {
                if self.ink.is_none() { self.ink = Some(Rc::new(Ink::of(&mut self.grey()?)?)); }
                let (ink, mut rows) = (self.ink.clone()?, self.grey()?);
                let size = rows.size();
                rows.change = Some(Box::new(move |y, x, row| ink.draw(size, y, x, row)));
                Some(rows)
            }
            Of::Sign(_) => { let [pak, bin] = self.level("shell")?; let [place] = read::look_up(pak, &bin, SKILLS)?; read::texture(bin, place?) }
            Of::Above(n) => { let [pak, bin] = self.level(MAPS.get(n)?.id)?; let [place] = read::look_up(pak, &bin, [hash("map")])?; read::texture(bin, place?) }
            _ => None,
        }
    }
    /// The large map in half its size.
    fn grey(&mut self) -> Option<Rows<'static>> {
        let mut rows = self.rows(Of::Map)?;
        if rows.size()[0] > 2048 { rows.halve(); }
        Some(rows)
    }
    fn strip(&mut self) -> Option<Picture> {
        let mut rows = self.rows(Of::Strip)?;
        let part = self.within(&Want::new(Of::Strip), rows.size());
        let want = Want::new(Of::Strip);
        let size = [STRIP[2], STRIP[3]];
        let mut to = Finish::new(&want, size, 1.0);
        scale(&mut rows, part, size, 0.0, |y, row| to.row(y, row))?;
        Some(Picture { size, pixels: to.pixels })
    }
}
/// Turns the grey map into ink on parchment: what is darker than the paper around
/// it is ink, and what is reddish is red ink.
struct Ink { paper: Vec<f32> }
/// How bright the paper is around each point is known for so many squares.
const SQUARES: usize = 64;
fn light(c: Color32) -> f32 { 0.3 * c.r() as f32 + 0.59 * c.g() as f32 + 0.11 * c.b() as f32 }
impl Ink {
    fn of(rows: &mut Rows) -> Option<Ink> {
        let [w, h] = rows.size();
        if w < SQUARES || h < SQUARES { return None; }
        let mut paper = Vec::new();
        let mut counts = vec![[0u32; 256]; SQUARES];
        for y in 0..h {
            let row = rows.row()?;
            if y % 2 == 0 { for (x, c) in row.iter().enumerate().step_by(2) { counts[x * SQUARES / w][light(*c) as usize & 255] += 1; } }
            if (y + 1) * SQUARES / h == y * SQUARES / h { continue; }
            for square in &mut counts {
                // Brighter than most of what is there: not the ink.
                let mut left = square.iter().sum::<u32>() * 72 / 100;
                paper.push(square.iter().position(|n| { let here = left < *n; left = left.saturating_sub(*n); here }).unwrap_or(0) as f32);
                *square = [0; 256];
            }
        }
        for _ in 0..3 {
            paper = (0..SQUARES * SQUARES).map(|n| {
                let (x, y) = (n % SQUARES, n / SQUARES);
                let near = |v: usize| v.saturating_sub(1)..(v + 2).min(SQUARES);
                let all = near(y).flat_map(|b| near(x).map(move |a| b * SQUARES + a));
                let (sum, many) = all.fold((0.0, 0.0), |(s, m), n| (s + paper[n], m + 1.0));
                sum / many
            }).collect();
        }
        Some(Ink { paper })
    }
    fn draw(&self, [w, h]: [usize; 2], y: usize, from: usize, row: &mut [Color32]) {
        let square = |at: usize, long: usize| { let v = ((at as f32 + 0.5) * SQUARES as f32 / long as f32 - 0.5).clamp(0.0, SQUARES as f32 - 1.001); (v as usize, v.fract()) };
        let (up, part) = square(y, h);
        let line: Vec<f32> = (0..SQUARES).map(|x| self.paper[up * SQUARES + x] * (1.0 - part) + self.paper[(up + 1) * SQUARES + x] * part).collect();
        for (x, c) in row.iter_mut().enumerate() {
            let (n, part) = square(from + x, w);
            let paper = (line[n] * (1.0 - part) + line[n + 1] * part).max(1.0);
            let share = light(*c) / paper;
            let red = ((c.r() as f32 - c.b() as f32 + 6.0) / 26.0).clamp(0.0, 1.0);
            let ink = ((0.86 - share) * 1.75).clamp(0.0, 1.0).max(if red > 0.3 { red * 0.95 } else { 0.0 });
            let shade = 0.93 + 0.1 * (paper / 110.0).min(1.2) + (share - 1.0) * 0.1;
            let mix = |paper: f32, black: f32, rubric: f32| (paper * shade * (1.0 - ink) + (black * (1.0 - red) + rubric * red) * ink).clamp(0.0, 255.0) as u8;
            *c = Color32::from_rgb(mix(232.0, 42.0, 128.0), mix(215.0, 27.0, 34.0), mix(170.7, 14.0, 26.0));
        }
    }
}
/// The line of letters four times round a circle, their feet inwards. The circle
/// is in the middle of its place: a square one in points is often a pixel wider
/// than high.
fn circle(strip: &Picture, [wide, tall]: [usize; 2], finish: &mut dyn FnMut(usize, &mut [Fine])) {
    let half = wide.min(tall) as f32 / 2.0;
    let (across, down) = (wide as f32 / 2.0, tall as f32 / 2.0);
    let (outer, high) = (half * 0.993, half * 0.1667);
    let [w, h] = strip.size;
    let mut row = vec![[0f32; 4]; wide];
    for y in 0..tall {
        for (x, c) in row.iter_mut().enumerate() {
            let mut sum = 0.0;
            for (dx, dy) in [(0.17, 0.33), (0.5, 0.83), (0.83, 0.17), (0.33, 0.67), (0.67, 0.5), (0.95, 0.95)] {
                let (x, y) = (x as f32 + dx - across, y as f32 + dy - down);
                let down = (outer - x.hypot(y)) / high;
                if !(0.0..1.0).contains(&down) { continue; }
                let turn = (x.atan2(-y) / std::f32::consts::TAU + 1.0) * 4.0 % 1.0;
                sum += strip.pixels[((down * h as f32) as usize).min(h - 1) * w + ((turn * w as f32) as usize).min(w - 1)].a() as f32;
            }
            *c = [sum / 6.0; 4];
        }
        finish(y, &mut row);
    }
}

// ---- drawn by numbers ----

/// `Ground`, `Orb` and `Sheet`, which need none of the game's files.
pub fn ours(want: &Want, size: [usize; 2], scale: f32) -> Picture {
    let size = if possible(size) { size } else { [1, 1] };
    let mut to = Finish::new(want, size, scale);
    let mut row = vec![[0f32; 4]; size[0]];
    let sheet = if want.of == Of::Sheet { Some(Paper::new()) } else { None };
    for y in 0..size[1] {
        match want.of {
            Of::Orb(on) => orb(on, y, size, &mut row),
            Of::Sheet => if let Some(p) = &sheet { p.row(y, size, scale, &mut row); },
            _ => {
                let at = (y as f32 + 0.5) / size[1] as f32;
                let part = |i: usize| along(&[(0.0, [35.0, 38.0, 44.0][i]), (0.6, [16.0, 17.0, 22.0][i]), (1.0, [10.0, 10.0, 13.0][i])], at);
                row.fill([part(0), part(1), part(2), 255.0]);
            }
        }
        to.row(y, &mut row);
    }
    Picture { size, pixels: to.pixels }
}
/// An upright drop in a dark silver rim, on 20 x 26 units.
fn orb(on: bool, y: usize, [w, h]: [usize; 2], row: &mut [Fine]) {
    let stops: [[f32; 3]; 3] = if on { [[255.0, 224.0, 138.0], [233.0, 160.0, 16.0], [90.0, 54.0, 0.0]] } else { [[163.0, 162.0, 168.0], [91.0, 90.0, 96.0], [24.0, 23.0, 26.0]] };
    let at = |x: f32, y: f32| -> Fine {
        let (x, y) = (x * 20.0 / w as f32 - 10.0, y * 26.0 / h as f32 - 13.0);
        let within = |a: f32, b: f32| (x / a).hypot(y / b) < 1.0;
        let c = if within(4.8, 7.8) {
            // The light comes from a little above the middle.
            let far = (x / 9.6).hypot((y + 1.872) / 15.6) / 0.6;
            std::array::from_fn(|i| along(&[(0.0, stops[0][i]), (0.5, stops[1][i]), (1.0, stops[2][i])], far))
        } else if within(7.2, 10.7) { [26.0, 25.0, 28.0] } else if within(8.8, 12.3) { [201.0, 200.0, 206.0] } else { return [0.0; 4] };
        [c[0], c[1], c[2], 255.0]
    };
    for (x, c) in row.iter_mut().enumerate() {
        let mut sum = [0.0; 4];
        for n in 0..16 { for (s, v) in sum.iter_mut().zip(at(x as f32 + (n % 4) as f32 / 4.0 + 0.125, y as f32 + (n / 4) as f32 / 4.0 + 0.125)) { *s += v / 16.0; } }
        *c = sum;
    }
}

/// Parchment. All of it comes from these numbers; it is copied from nothing.
struct Paper { grain: Vec<f32> }
/// The sheet is this much smaller than its picture, for the worn edge and the shadow.
pub const SHEET_EDGE: f32 = 9.0;
const GRAIN: usize = 256;
impl Paper {
    fn new() -> Paper {
        let at = |n: usize| { let (x, y) = (n % GRAIN, n / GRAIN); (cloud(x as f32 / 32.0, y as f32 / 32.0, 8) - 0.5) * 2.0 + (chance(x as i32, y as i32) - 0.5) * 0.5 };
        Paper { grain: (0..GRAIN * GRAIN).map(at).collect() }
    }
    fn row(&self, y: usize, [w, h]: [usize; 2], scale: f32, row: &mut [Fine]) {
        let (width, height) = (w as f32 / scale, h as f32 / scale);
        let py = (y as f32 + 0.5) / scale;
        for (x, c) in row.iter_mut().enumerate() {
            let px = (x as f32 + 0.5) / scale;
            let near = px.min(width - px).min(py).min(height - py);
            // Only the edge needs the slow part.
            let (mut far, mut spots) = (near - SHEET_EDGE, 0.0);
            if near < 60.0 {
                let wave = (cloud(px / 14.0, py / 14.0, 0) - 0.5) * 9.0 + (cloud(px / 4.0, py / 4.0, 0) - 0.5) * 3.0;
                far -= wave * 0.6;
                spots = (cloud(px / 20.0, py / 20.0, 0) - 0.5) * 8.0 * ((60.0 - near) / 20.0).min(1.0);
            }
            if far < 0.0 { let a = (1.0 + far / SHEET_EDGE).clamp(0.0, 1.0); *c = [0.0, 0.0, 0.0, a * a * 150.0]; continue; }
            let inside = (far / 44.0).clamp(0.0, 1.0).powf(0.55);
            let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
            let g = self.grain[(py as usize % GRAIN) * GRAIN + px as usize % GRAIN];
            let (light, much) = (if g > 0.0 { [255.0, 248.0, 224.0] } else { [96.0, 66.0, 26.0] }, g.abs() * 0.09);
            for (i, (rim, (paper, burnt))) in [176.0, 143.0, 88.0].into_iter().zip([232.0, 217.0, 180.0].into_iter().zip([110.0, 80.0, 42.0])).enumerate() {
                let mut v = mix(rim, paper, inside);
                if far < 1.3 { v = mix(burnt, v, far / 1.3 * 0.6); }
                c[i] = mix(v + spots, light[i], much).clamp(0.0, 255.0);
            }
            c[3] = 255.0;
        }
    }
}
/// A number from 0 to 1 that looks like chance and is always the same.
fn chance(x: i32, y: i32) -> f32 {
    let n = x.wrapping_mul(374_761_393).wrapping_add(y.wrapping_mul(668_265_263)) as u32;
    let n = (n ^ n >> 13).wrapping_mul(1_274_126_177);
    (n ^ n >> 16) as f32 / u32::MAX as f32
}
/// Soft spots of many sizes; repeats after `again` units, if that is not 0.
fn cloud(mut x: f32, mut y: f32, mut again: i32) -> f32 {
    let (mut sum, mut weight) = (0.0, 0.5);
    for _ in 0..5 {
        let (i, j) = (x.floor(), y.floor());
        let ease = |f: f32| f * f * (3.0 - 2.0 * f);
        let (f, g) = (ease(x - i), ease(y - j));
        let at = |a: i32, b: i32| { let w = |v: i32| if again > 0 { v.rem_euclid(again) } else { v }; chance(w(i as i32 + a), w(j as i32 + b)) };
        sum += weight * ((at(0, 0) * (1.0 - f) + at(1, 0) * f) * (1.0 - g) + (at(0, 1) * (1.0 - f) + at(1, 1) * f) * g);
        (x, y, again, weight) = (x * 2.0, y * 2.0, again * 2, weight / 2.0);
    }
    sum
}
