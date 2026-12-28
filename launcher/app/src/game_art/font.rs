//! The game's two fonts for egui: the letters that `read.rs` found, written as
//! TrueType files in memory, and the fonts of Windows behind them.
//!
//! egui stops the program at a font that it cannot read. So a font is only ever
//! written from numbers that were checked, never passed on from the file.

use super::read::{self, EM, Letter, Letters};
use egui::FontFamily;
use egui::epaint::text::{FontData, FontDefinitions, FontTweak};
use std::path::Path;
use std::sync::Arc;

/// Both fonts of the game, ready for egui.
#[derive(Clone)]
pub struct Fonts { head: Arc<Vec<u8>>, text: Arc<Vec<u8>> }

/// Letters of Windows' fonts among those of the heading font: its capitals are
/// 1.0 times the font's size high, those of the others 0.7.
const BESIDE_HEAD: f32 = 1.4;
/// Palatino has all its empty space below its letters. In place of the heading
/// font it is moved down so far that its capitals are in the middle of the row.
const PALATINO: f32 = 0.3;

impl Fonts {
    /// Out of the player's files. The menus' small copy of the fonts serves as
    /// well, if the large one is missing.
    pub fn read(game: &Path) -> Option<Fonts> {
        ["fonts_en.gfx", "gfxfontlib.gfx"].iter().find_map(|f| {
            let mut d = Vec::new();
            std::io::Read::read_to_end(&mut std::io::Read::take(std::fs::File::open(game.join("Flash").join(f)).ok()?, read::LONGEST_FILM), &mut d).ok()?;
            Fonts::from(&d)
        })
    }
    pub fn from(film: &[u8]) -> Option<Fonts> {
        let font = |name| Some(Arc::new(write(read::letters(film, name)?)?));
        Some(Fonts { head: font("SachaWynterTight")?, text: font("Albertus MT")? })
    }
}

/// All font families of the launcher, by the names that `theme.rs` has given
/// them. "bold" is the usual text: the game has no bold letters.
///
/// | family | with the game's files | without |
/// |---|---|---|
/// | "head" | Sacha Wynter Tight | Palatino Linotype, else Georgia |
/// | Proportional, "bold" | Albertus MT | Segoe UI |
/// | Monospace | Consolas | the same |
///
/// A letter that the first one lacks comes from the next: Segoe UI, then egui's
/// own, then what `theme::other_letters` finds for Chinese, Japanese and Korean.
pub fn definitions(game: Option<&Fonts>) -> FontDefinitions {
    let mut f = FontDefinitions::default();
    let folder = std::env::var_os("WINDIR").map_or_else(|| "C:\\Windows".into(), std::path::PathBuf::from).join("Fonts");
    let windows = |file: &str| std::fs::read(folder.join(file)).ok().filter(|d| usable(d)).map(Arc::new);
    let own: Vec<String> = f.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    let mut add = |name: &str, bytes: &Arc<Vec<u8>>, scale: f32, y_offset_factor: f32| {
        f.font_data.insert(name.into(), Arc::new(FontData::from_blob(bytes.clone(), 0).tweak(FontTweak { scale, y_offset_factor, ..Default::default() })));
        name.to_string()
    };
    let (mut head, mut text, mut mono) = (vec![], vec![], vec![]);
    let segoe = windows("segoeui.ttf");
    let serif = windows("pala.ttf").map(|b| (b, PALATINO)).or_else(|| Some((windows("georgia.ttf")?, 0.0)));
    if let Some(g) = game {
        head.push(add("game head", &g.head, 1.0, 0.0));
        text.push(add("game text", &g.text, 1.0, 0.0));
    }
    // Beside the game's letters they stand on the same line as those.
    let (scale, down) = if game.is_some() { (BESIDE_HEAD, 0.0) } else { (1.0, serif.as_ref().map_or(0.0, |s| s.1)) };
    if let Some((b, _)) = &serif { head.push(add("serif beside head", b, scale, down)); }
    if let Some(b) = &segoe { head.push(add("segoeui beside head", b, scale, down)); text.push(add("segoeui", b, 1.0, 0.0)); }
    if let Some(b) = &windows("consola.ttf") { mono.push(add("consola", b, 1.0, 0.0)); }
    for list in [&mut head, &mut text] { list.extend(own.iter().cloned()); }
    f.families.entry(FontFamily::Monospace).or_default().splice(0..0, mono);
    f.families.insert(FontFamily::Name("head".into()), head);
    f.families.insert(FontFamily::Name("bold".into()), text.clone());
    f.families.insert(FontFamily::Proportional, text);
    f
}
/// Anything else under the name of a font would stop the program.
fn usable(d: &[u8]) -> bool { matches!(d.get(..4), Some([0, 1, 0, 0] | b"true" | b"OTTO" | b"ttcf")) }

// ---- TrueType ----

/// Numbers with the highest byte first, as the whole format has them.
#[derive(Default)]
struct Out(Vec<u8>);
impl Out {
    fn two(&mut self, all: &[i32]) -> &mut Self { for v in all { self.0.extend((*v as u16).to_be_bytes()); } self }
    fn four(&mut self, all: &[u32]) -> &mut Self { for v in all { self.0.extend(v.to_be_bytes()); } self }
    fn pad(&mut self) { self.0.resize(self.0.len().next_multiple_of(4), 0); }
}

fn middle(mut v: Vec<i32>) -> i32 { v.sort(); v.get(v.len() / 2).copied().unwrap_or(0) }

/// A TrueType file with these letters. They stand on the line and in the middle
/// of their row, however the film had them.
pub fn write(l: Letters) -> Option<Vec<u8>> {
    let em = EM as i32;
    let heights = |of: &str| -> (i32, i32) {
        let (mut low, mut high) = (vec![], vec![]);
        for l in l.all.iter().filter(|l| of.contains(l.code as u8 as char) && l.code < 0x80) {
            let up = || l.lines.iter().flatten().map(|p| p.1 as i32);
            low.push(up().min().unwrap_or(0));
            high.push(up().max().unwrap_or(0));
        }
        (middle(low), middle(high))
    };
    // The heading font hangs a fifth of its size below the line.
    let (foot, top) = heights("BDEHIKLMNPRTXZ");
    let up = if foot.abs() > em / 20 { -foot } else { 0 }.clamp(-em / 2, em / 2);
    let capital = (top - foot).clamp(em / 4, em * 2);
    // Its own rows are far too high for their letters: 2.35 times its size.
    let (above, below) = ((l.above * em as f32) as i32, (l.below * em as f32) as i32);
    let fine = above > capital && above + below <= em * 3 / 2 && above + below >= em;
    let row = em * 14 / 10;
    let (above, below) = if fine { (above, below) } else { ((capital + row) / 2, (row - capital) / 2) };

    // Letter 0 is shown for one that no font has: an empty box.
    let (w, h, line) = (em * 45 / 100, capital, em / 16);
    let corners = |x0: i32, y0: i32, x1: i32, y1: i32| [(x0, y0), (x0, y1), (x1, y1), (x1, y0)].map(|(x, y)| (x as i16, y as i16, true)).to_vec();
    let mut inner = corners(line * 3, line * 2, w - line, h - line);
    inner.reverse();
    let none = Letter { code: 0, width: (w + line * 2) as u16, lines: vec![corners(line * 2, line, w, h), inner] };

    let count = l.all.len() + 1;
    let (mut shapes, mut places, mut widths) = (Out::default(), Out::default(), Out::default());
    let (mut most_points, mut most_lines, mut widest) = (0, 0, 0);
    let mut bounds = [i32::MAX, i32::MAX, i32::MIN, i32::MIN];
    for (n, letter) in std::iter::once(&none).chain(&l.all).enumerate() {
        let up = if n == 0 { 0 } else { up };
        places.four(&[shapes.0.len() as u32]);
        let points: Vec<(i32, i32, bool)> = letter.lines.iter().flatten().map(|p| (p.0 as i32, (p.1 as i32 + up).clamp(-16383, 16383), p.2)).collect();
        // More than the format can count: a letter without lines.
        let few = !points.is_empty() && points.len() < 0x8000;
        let around = |f: fn(&(i32, i32, bool)) -> i32| (points.iter().map(f).min().unwrap_or(0), points.iter().map(f).max().unwrap_or(0));
        let ((left, right), (low, high)) = (around(|p| p.0), around(|p| p.1));
        widths.two(&[letter.width as i32, if few { left } else { 0 }]);
        widest = widest.max(letter.width as i32);
        if !few { continue; }
        shapes.two(&[letter.lines.len() as i32, left, low, right, high]);
        let mut last = -1;
        for l in &letter.lines { last += l.len() as i32; shapes.two(&[last]); }
        shapes.two(&[0]);
        shapes.0.extend(points.iter().map(|p| p.2 as u8));
        for of in [(|p: &(i32, i32, bool)| p.0) as fn(&(i32, i32, bool)) -> i32, |p| p.1] {
            let mut before = 0;
            for p in &points { shapes.two(&[of(p) - before]); before = of(p); }
        }
        shapes.pad();
        most_points = most_points.max(points.len() as i32);
        most_lines = most_lines.max(letter.lines.len() as i32);
        bounds = [bounds[0].min(left), bounds[1].min(low), bounds[2].max(right), bounds[3].max(high)];
    }
    places.four(&[shapes.0.len() as u32]);
    // Offsets in a map of letters have two bytes, and so have these counts.
    if count > 0xfff0 || shapes.0.len() > 64 << 20 { return None; }

    // Runs of codes that follow each other, as their letters do.
    let mut runs: Vec<[i32; 3]> = vec![];
    for (n, letter) in l.all.iter().enumerate().filter(|l| l.1.code < 0xffff) {
        let (code, n) = (letter.code as i32, n as i32 + 1);
        match runs.last_mut() { Some(r) if r[1] + 1 == code => r[1] = code, _ => runs.push([code, code, n]) }
    }
    runs.push([0xffff, 0xffff, 0]);
    // The length of this table has only two bytes.
    if runs.len() > 8000 { return None; }
    let many = runs.len() as i32;
    let power = 1 << many.ilog2();
    let mut map = Out::default();
    map.two(&[0, 1, 3, 1, 0, 12]);
    map.two(&[4, 16 + many * 8, 0, many * 2, power * 2, power.ilog2() as i32, (many - power) * 2]);
    for r in &runs { map.two(&[r[1]]); }
    map.two(&[0]);
    for r in &runs { map.two(&[r[0]]); }
    for r in &runs { map.two(&[r[2] - r[0]]); }
    for _ in &runs { map.two(&[0]); }

    let mut head = Out::default();
    head.four(&[0x1_0000, 0x1_0000, 0, 0x5f0f_3cf5]).two(&[3, em]).four(&[0; 4]).two(&bounds).two(&[0, 8, 2, 1, 0]);
    let mut across = Out::default();
    across.four(&[0x1_0000]).two(&[above, -below, 0, widest, bounds[0], 0, bounds[2], 1, 0, 0, 0, 0, 0, 0, 0, count as i32]);
    let mut most = Out::default();
    most.four(&[0x1_0000]).two(&[count as i32, most_points, most_lines, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0]);
    let mut windows = Out::default();
    let (first, last) = (l.all.first()?.code as i32, l.all.last()?.code as i32);
    windows.two(&[3, em / 2, 400, 5, 0]).two(&[em / 10; 10]).two(&[0; 6]).four(&[1, 0, 0, 0, 0x2020_2020]).two(&[0x40, first, last, above, -below, 0, above, below]).four(&[1, 0]).two(&[capital / 2, capital, 0, 32, 1]);
    let mut post = Out::default();
    post.four(&[0x3_0000, 0]).two(&[-em / 10, em / 20]).four(&[0; 5]);

    let tables: [(&[u8; 4], Out); 9] = [(b"OS/2", windows), (b"cmap", map), (b"glyf", shapes), (b"head", head), (b"hhea", across), (b"hmtx", widths), (b"loca", places), (b"maxp", most), (b"post", post)];
    let mut file = Out::default();
    file.four(&[0x1_0000]).two(&[tables.len() as i32, 128, 3, 16]);
    let mut at = 12 + tables.len() * 16;
    for (name, t) in &tables {
        file.0.extend(*name);
        file.four(&[0, at as u32, t.0.len() as u32]);
        at += t.0.len().next_multiple_of(4);
    }
    for (_, t) in tables { file.0.extend(t.0); file.pad(); }
    Some(file.0)
}
