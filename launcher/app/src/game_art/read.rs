//! Reads the game's own files: textures (`.dds`, and those inside a level's
//! `.PAK` and `.BIN`) and films with letters (`.gfx`).
//!
//! These files come from strangers' PCs. They may be cut off, damaged, of
//! another edition or something else altogether. So no number in them is
//! believed: every place is looked up with `get`, every count has a limit, and
//! whatever is wrong ends in `None`, which means "do without". Pictures are read
//! row by row, so that the largest one (64 MB) never lies in memory as a whole.

use egui::Color32;
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};
use std::io::{self, BufReader, Read, Seek, SeekFrom};

/// The game's widest and highest texture.
pub const LARGEST: usize = 4096;
/// No part that is read here is longer, packed or not; the game's have 16 MB at
/// most, and its films with letters 0.2 MB.
const LONGEST: usize = 32 << 20;
pub const LONGEST_FILM: u64 = 2 << 20;

pub fn word(d: &[u8], at: usize) -> Option<usize> { Some(u32::from_le_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize) }
pub fn half(d: &[u8], at: usize) -> Option<usize> { Some(u16::from_le_bytes(d.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize) }

// ---- packed parts ----

/// Unpacks while it is read, with 80 KB of memory.
pub struct Unpacked<R> {
    from: R,
    state: Box<InflateState>,
    waiting: Vec<u8>,
    at: usize,
    ended: bool,
}
impl<R: Read> Unpacked<R> {
    pub fn new(from: R) -> Self { Unpacked { from, state: InflateState::new_boxed(DataFormat::Zlib), waiting: Vec::new(), at: 0, ended: false } }
}
impl<R: Read> Read for Unpacked<R> {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if out.is_empty() { return Ok(0); }
        while !self.ended {
            if self.at >= self.waiting.len() {
                self.waiting.resize(32 << 10, 0);
                let n = self.from.read(&mut self.waiting)?;
                self.waiting.truncate(n);
                self.at = 0;
            }
            let r = inflate(&mut self.state, &self.waiting[self.at..], out, MZFlush::None);
            self.at += r.bytes_consumed;
            match r.status {
                Ok(MZStatus::StreamEnd) => self.ended = true,
                Ok(_) | Err(MZError::Buf) => {}
                Err(_) => { self.ended = true; return Err(io::ErrorKind::InvalidData.into()); }
            }
            if r.bytes_written > 0 { return Ok(r.bytes_written); }
            // Every round takes something from the file or gives something; one
            // that does neither would be repeated for ever. Then the file is over
            // before its end, where the sum of everything is.
            if r.bytes_consumed == 0 { self.ended = true; return Err(io::ErrorKind::UnexpectedEof.into()); }
        }
        Ok(0)
    }
}
/// A part of a file, unpacked if it is packed.
fn part<'a, R: Read + Seek + 'a>(mut f: R, at: usize, length: usize, packed: usize) -> Option<Box<dyn Read + 'a>> {
    if length > LONGEST || packed > LONGEST { return None; }
    f.seek(SeekFrom::Start(at as u64)).ok()?;
    Some(if packed > 0 { Box::new(Unpacked::new(f.take(packed as u64)).take(length as u64)) } else { Box::new(BufReader::with_capacity(64 << 10, f.take(length as u64))) })
}
fn skip(from: &mut dyn Read, many: usize) -> Option<()> { (io::copy(&mut from.take(many as u64), &mut io::sink()).ok()? == many as u64).then_some(()) }
/// Exactly this many bytes. They are only asked for as they come, so that a
/// file which promises much and holds little costs nothing.
fn take(from: &mut dyn Read, many: usize) -> Option<Vec<u8>> {
    let mut d = Vec::new();
    from.take(many as u64).read_to_end(&mut d).ok()?;
    (d.len() == many).then_some(d)
}

// ---- textures ----

/// The packed kinds of graphics cards, and rows of plain bytes as the store keeps them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind { Dxt1, Dxt3, Dxt5, Kept { opacity: bool } }

/// A picture that is read from the top, row by row.
pub struct Rows<'a> {
    from: Box<dyn Read + 'a>,
    kind: Kind,
    /// Of the file. Of it, the upper left part counts.
    whole: [usize; 2],
    size: [usize; 2],
    next: usize,
    packed: Vec<u8>,
    /// Four rows, or one that was kept.
    ready: Vec<Color32>,
    /// Every four pixels are made one, which is quick.
    halved: bool,
    sums: Vec<[u32; 2]>,
    given: Vec<Color32>,
    /// The columns that are needed; the others may hold anything.
    columns: std::ops::Range<usize>,
    /// Changes each row before it is given out.
    pub change: Option<Change<'a>>,
}
/// Gets the row, the first column that is needed, and the pixels from there on.
type Change<'a> = Box<dyn Fn(usize, usize, &mut [Color32]) + 'a>;
impl<'a> Rows<'a> {
    pub fn new(from: Box<dyn Read + 'a>, kind: Kind, whole: [usize; 2], size: [usize; 2]) -> Option<Rows<'a>> {
        let fine = |n: usize| (1..=LARGEST).contains(&n);
        if !whole.into_iter().chain(size).all(fine) || size[0] > whole[0] || size[1] > whole[1] { return None; }
        let (row, rows) = match kind {
            Kind::Dxt1 => (whole[0].div_ceil(4) * 8, 4),
            Kind::Dxt3 | Kind::Dxt5 => (whole[0].div_ceil(4) * 16, 4),
            Kind::Kept { opacity } => (whole[0] * if opacity { 4 } else { 3 }, 1),
        };
        let ready = vec![Color32::TRANSPARENT; size[0].next_multiple_of(4) * rows];
        Some(Rows { from, kind, whole, size, next: 0, packed: vec![0; row], ready, halved: false, sums: vec![], given: vec![], columns: 0..size[0], change: None })
    }
    /// Of the texture in the file.
    pub fn whole(&self) -> [usize; 2] { self.whole }
    pub fn size(&self) -> [usize; 2] { if self.halved { self.size.map(|n| n / 2) } else { self.size } }
    /// Half as wide and high from now on; for the large ones of the game.
    pub fn halve(&mut self) { if self.size[0] > 1 && self.size[1] > 1 && !self.halved && !matches!(self.kind, Kind::Kept { .. }) { self.halved = true; self.columns = 0..self.size[0]; } }
    /// Goes on `down` rows further below and gives only these columns.
    pub fn only(&mut self, down: usize, columns: std::ops::Range<usize>) -> Option<()> {
        let times = if self.halved { 2 } else { 1 };
        self.columns = columns.start * times..columns.end * times;
        let to = self.next.saturating_add(down * times).min(self.size[1]);
        let step = if let Kind::Kept { .. } = self.kind { 1 } else { 4 };
        while self.next < to {
            if self.next.is_multiple_of(step) && self.next + step <= to { self.from.read_exact(&mut self.packed).ok()?; self.next += step; } else { self.one()?; }
        }
        Some(())
    }
    /// The next row, or nothing if the file ends too early or this was the last.
    /// The colours are multiplied by their opacity, as all of egui's.
    pub fn row(&mut self) -> Option<&[Color32]> {
        let y = self.next / if self.halved { 2 } else { 1 };
        let at = self.one()?;
        if !self.halved && self.change.is_none() { return self.ready.get(at..at + self.size[0]); }
        let mut given = std::mem::take(&mut self.given);
        given.clear();
        if self.halved {
            // The sum of two, in every second byte of a number.
            let two = |r: &[Color32]| { let [a, b] = [r[0], r[1]].map(|c| u32::from_le_bytes(c.to_array())); [(a & 0xff_00ff) + (b & 0xff_00ff), (a >> 8 & 0xff_00ff) + (b >> 8 & 0xff_00ff)] };
            let mut sums = std::mem::take(&mut self.sums);
            sums.clear();
            sums.extend(self.ready.get(at..at + self.size[0])?.chunks_exact(2).map(two));
            let at = self.one()?;
            given.extend(self.ready.get(at..at + self.size[0])?.chunks_exact(2).map(two).zip(&sums).map(|(a, b)| {
                let [low, high] = [0, 1].map(|i| (a[i] + b[i] + 0x2_0002) >> 2 & 0xff_00ff);
                let [r, g, b, a] = (low | high << 8).to_le_bytes();
                Color32::from_rgba_premultiplied(r, g, b, a)
            }));
            self.sums = sums;
        } else { given.extend_from_slice(self.ready.get(at..at + self.size[0])?); }
        if let Some(change) = &self.change {
            let times = if self.halved { 2 } else { 1 };
            let (from, to) = (self.columns.start / times, (self.columns.end / times).min(given.len()));
            change(y, from, given.get_mut(from..to)?);
        }
        self.given = given;
        Some(&self.given)
    }
    /// Unpacks the file's next row; tells where it is in `ready`.
    fn one(&mut self) -> Option<usize> {
        if self.next >= self.size[1] { return None; }
        let y = self.next;
        self.next += 1;
        if let Kind::Kept { opacity } = self.kind {
            self.from.read_exact(&mut self.packed).ok()?;
            unstep(&mut self.packed, opacity);
            if opacity { for (c, p) in self.ready.iter_mut().zip(self.packed.chunks_exact(4)) { *c = Color32::from_rgba_premultiplied(p[0], p[1], p[2], p[3]); } }
            else { for (c, p) in self.ready.iter_mut().zip(self.packed.chunks_exact(3)) { *c = Color32::from_rgb(p[0], p[1], p[2]); } }
            return Some(0);
        }
        let wide = self.ready.len() / 4;
        if y.is_multiple_of(4) {
            self.from.read_exact(&mut self.packed).ok()?;
            let step = if self.kind == Kind::Dxt1 { 8 } else { 16 };
            let (from, to) = (self.columns.start / 4, self.columns.end.div_ceil(4).min(wide / 4));
            for (n, block) in self.packed.chunks_exact(step).enumerate().take(to).skip(from) {
                let pixels = open(self.kind, block);
                for (y, four) in pixels.chunks_exact(4).enumerate() { self.ready[y * wide + n * 4..][..4].copy_from_slice(four); }
            }
        }
        Some(y % 4 * wide)
    }
    /// Whether a picture that was kept is as it was written: reads the rest of it,
    /// as only its end has the sum of everything.
    pub fn sound(&mut self) -> bool {
        let rest = (self.size[1] - self.next) * self.packed.len();
        skip(&mut self.from, rest).is_some() && matches!(self.from.read(&mut [0]), Ok(0))
    }
    /// All of it. For small ones only.
    pub fn all(mut self) -> Option<Picture> {
        let size = self.size();
        let mut pixels = Vec::new();
        for _ in 0..size[1] { pixels.extend_from_slice(self.row()?); }
        Some(Picture { size, pixels })
    }
}
/// Four times four pixels: two colours, and for each pixel a mixture of them.
/// `block` has 8 bytes (DXT1) or 16, of which the first 8 are the opacity.
fn open(kind: Kind, block: &[u8]) -> [Color32; 16] {
    let b = &block[block.len() - 8..];
    let (one, two) = (u16::from_le_bytes([b[0], b[1]]), u16::from_le_bytes([b[2], b[3]]));
    let open = |c: u16| [(c >> 11) as u32 * 255 / 31, (c >> 5 & 63) as u32 * 255 / 63, (c & 31) as u32 * 255 / 31];
    let (a, c) = (open(one), open(two));
    let mix = |x: u32, y: u32| -> [u32; 3] { std::array::from_fn(|i| (a[i] * x + c[i] * y) / (x + y)) };
    let four = kind != Kind::Dxt1 || one > two;
    let colours = [mix(1, 0), mix(0, 1), if four { mix(2, 1) } else { mix(1, 1) }, if four { mix(1, 2) } else { [0; 3] }];
    let which = u32::from_le_bytes([b[4], b[5], b[6], b[7]]);
    // The game has nothing transparent in the first kind, and little in the others.
    if kind == Kind::Dxt1 || kind == Kind::Dxt5 && block[..8] == [255, 255, 0, 0, 0, 0, 0, 0] || kind == Kind::Dxt3 && block[..8] == [255; 8] {
        let colours = colours.map(|c| Color32::from_rgb(c[0] as u8, c[1] as u8, c[2] as u8));
        return std::array::from_fn(|i| colours[(which >> (2 * i) & 3) as usize]);
    }
    let shades: [u32; 8] = {
        let (a, c) = (block[0] as u32, block[1] as u32);
        std::array::from_fn(|i| match i as u32 {
            0 => a,
            1 => c,
            i if a > c => ((8 - i) * a + (i - 1) * c) / 7,
            i if i < 6 => ((6 - i) * a + (i - 1) * c) / 5,
            i => (i - 6) * 255,
        })
    };
    let bits = u64::from_le_bytes(std::array::from_fn(|i| block[i]));
    std::array::from_fn(|i| {
        let c = colours[(which >> (2 * i) & 3) as usize];
        let a = match kind {
            Kind::Dxt5 => shades[(bits >> (16 + 3 * i) & 7) as usize],
            _ => (bits >> (4 * i) & 15) as u32 * 17,
        };
        let c = c.map(|v| ((v * a + 127) / 255) as u8);
        Color32::from_rgba_premultiplied(c[0], c[1], c[2], a as u8)
    })
}

/// A whole picture in memory.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Picture {
    pub size: [usize; 2],
    pub pixels: Vec<Color32>,
}
impl Picture {
    /// Whether every pixel hides what is below it.
    pub fn solid(&self) -> bool { self.pixels.iter().all(|c| c.a() == 255) }
}
/// In each row, every value becomes the difference to the pixel before, which packs better.
pub fn step(row: &mut [u8], opacity: bool) {
    let n = if opacity { 4 } else { 3 };
    for i in (n..row.len()).rev() { row[i] = row[i].wrapping_sub(row[i - n]); }
}
fn unstep(row: &mut [u8], opacity: bool) {
    let n = if opacity { 4 } else { 3 };
    for i in n..row.len() { row[i] = row[i].wrapping_add(row[i - n]); }
}

/// A `.dds` file. Of the game's large ones, only the upper left part is used:
/// a loading picture is 2048 x 1024, and the screen gets 1280 x 768 of it.
pub fn dds<'a>(mut from: impl Read + 'a, loading: bool) -> Option<Rows<'a>> {
    let mut head = [0; 128];
    from.read_exact(&mut head).ok()?;
    if head[..4] != *b"DDS " { return None; }
    let (h, w) = (word(&head, 12)?, word(&head, 16)?);
    let kind = match &head[84..88] { b"DXT1" => Kind::Dxt1, b"DXT3" => Kind::Dxt3, b"DXT5" => Kind::Dxt5, _ => return None };
    if w > LARGEST || h > LARGEST { return None; }
    let size = if loading && w == 2 * h { [w * 5 / 8, h * 3 / 4] } else { [w, h] };
    Rows::new(Box::new(BufReader::with_capacity(64 << 10, from)), kind, [w, h], size)
}

/// How the game shortens a texture's name.
pub const fn hash(name: &str) -> usize {
    let (name, mut c, mut n) = (name.as_bytes(), !0u32, 0);
    while n < name.len() {
        c ^= (name[n].to_ascii_lowercase() as u32) << 24;
        let mut k = 0;
        while k < 8 { c = if c & 1 << 31 != 0 { c << 1 ^ 0x04c1_1db7 } else { c << 1 }; k += 1; }
        n += 1;
    }
    !c as usize
}
/// Where the pixels of a texture are in a level's `.BIN`.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Place { size: [usize; 2], at: usize, length: usize, packed: usize }

/// Looks up textures of a level by the `hash` of their names. The `.PAK` lists
/// them, the `.BIN` has a table of what is where.
pub fn look_up<const N: usize>(mut pak: impl Read + Seek, mut bin: impl Read + Seek, names: [usize; N]) -> Option<[Option<Place>; N]> {
    let head = take(&mut pak, 0x1d8)?;
    let part_of = |n| word(&head, n);
    let (first, many) = (part_of(0x148)?, part_of(0xe4)?);
    let list = {
        let mut from = part(&mut pak, part_of(0x1c)?, part_of(0x20)?, part_of(0x24)?)?;
        skip(&mut from, first)?;
        take(&mut from, many.min(0x1000) * 0x48)?
    };
    let head = take(&mut bin, 0xac)?;
    let (many, at) = (word(&head, 0x14)?, word(&head, 0x18)?);
    let table = take(&mut part(&mut bin, at, many.min(0x1_0000) * 0x14, 0)?, many.min(0x1_0000) * 0x14)?;
    let rows = || table.chunks_exact(0x14).filter_map(|r| Some([word(r, 0)?, word(r, 4)?, word(r, 8)?, word(r, 12)? & 0xfff_ffff]));
    Some(names.map(|name| {
        let entry = list.chunks_exact(0x48).find(|e| word(e, 0) == Some(name))?;
        let (key, size) = (word(entry, 8)?, [half(entry, 0x30)?, half(entry, 0x32)?]);
        let place = rows().find(|r| r[0] == key)?[1];
        // The entry with that name is empty; its pixels are in another one at the same place.
        let [_, at, length, packed] = rows().find(|r| r[1] == place && r[2] > 0)?;
        Some(Place { size, at, length, packed })
    }))
}
pub fn texture<'a>(bin: impl Read + Seek + 'a, p: Place) -> Option<Rows<'a>> {
    let [w, h] = p.size;
    if w > LARGEST || h > LARGEST { return None; }
    let kind = if p.length >= w * h { Kind::Dxt5 } else { Kind::Dxt1 };
    Rows::new(part(bin, p.at, p.length, p.packed)?, kind, p.size, p.size)
}

// ---- letters ----

/// The letters of a font, in units of which `EM` make the font's size. Each has
/// closed lines of points (across, up, on the line or pulling it).
pub struct Letters {
    pub all: Vec<Letter>,
    /// How far the font itself wants to reach above and below the line.
    pub above: f32,
    pub below: f32,
}
pub struct Letter { pub code: u16, pub width: u16, pub lines: Vec<Vec<(i16, i16, bool)>> }
pub const EM: u16 = 5120;
/// The film's units for one of ours.
const FINER: i32 = 4;
/// No letter is larger: 3.2 times the size of the font. The differences between
/// two points then always fit into a TrueType font, too.
const REACH: i32 = 16383;

/// A font in a film of the game's menus (`.gfx`, a kind of Flash).
pub fn letters(file: &[u8], name: &str) -> Option<Letters> {
    let film: std::borrow::Cow<[u8]> = match file.get(..3)? {
        b"GFX" | b"FWS" => file.into(),
        b"CFX" | b"CWS" => { let mut d = file.get(..8)?.to_vec(); Unpacked::new(file.get(8..)?).take(LONGEST_FILM).read_to_end(&mut d).ok()?; d.into() }
        _ => return None,
    };
    // After the head comes a rectangle, as many bits as its first five say.
    let mut at = 8 + (5 + 4 * (*film.get(8)? as usize >> 3)).div_ceil(8) + 4;
    loop {
        let head = half(&film, at)?;
        let (mut from, mut length) = (at + 2, head & 63);
        if length == 63 { length = word(&film, from)?; from += 4; }
        let end = from.checked_add(length)?;
        const FONT: usize = 75;
        if head >> 6 == FONT && let Some(tag) = film.get(from..end) && font_name(tag).is_some_and(|n| n == name.as_bytes()) { return font(tag); }
        if head >> 6 == 0 { return None; }
        at = end;
    }
}
fn font_name(tag: &[u8]) -> Option<&[u8]> { tag.get(5..5 + *tag.get(4)? as usize).map(|n| n.split(|&c| c == 0).next().unwrap_or(n)) }

fn font(tag: &[u8]) -> Option<Letters> {
    let flags = *tag.get(2)?;
    let start = 5 + *tag.get(4)? as usize;
    let many = half(tag, start)?;
    let (table, wide) = (start + 2, flags & 8 != 0);
    let place = |n: usize| if wide { word(tag, table + n * 4) } else { half(tag, table + n * 2) };
    let codes = table.checked_add(place(many)?)?;
    let extra = codes + many * 2;
    let measured = flags & 128 != 0;
    let far = |at| half(tag, at).filter(|_| measured).map_or(0.0, |v| v as f32 / (EM as i32 * FINER) as f32);
    // Where letters share a place, a small file could ask for work without end.
    let mut left = 4 * tag.len();
    let mut shapes = Vec::new();
    for n in 0..many {
        let (Some(from), Some(to)) = (place(n), place(n + 1)) else { break };
        let shape = tag.get(table + from..table.checked_add(to)?).unwrap_or(&[]);
        left = left.checked_sub(shape.len())?;
        shapes.push(shape);
    }
    // All letters that the font lacks have the same empty box, or no lines at all.
    let mut boxes: std::collections::HashMap<&[u8], usize> = Default::default();
    for s in &shapes { *boxes.entry(s).or_default() += 1; }
    let lacks = |s: &[u8]| boxes.get(s).is_some_and(|&n| n > 20);
    let mut all: Vec<Letter> = shapes.iter().enumerate().filter_map(|(n, shape)| {
        let code = half(tag, codes + n * 2)? as u16;
        let width = if measured { half(tag, extra + 6 + n * 2)? as i32 / FINER } else { EM as i32 / 2 };
        let space = matches!(code, 0x20 | 0xa0 | 0x2000..=0x200a | 0x3000);
        if code < 0x20 || width > REACH || lacks(shape) && !space { return None; }
        let lines = outline(shape)?;
        (space == lines.is_empty()).then_some(Letter { code, width: width as u16, lines })
    }).collect();
    // The curved quotes that the launcher writes are often among those that are missing.
    for (curved, straight) in [(0x2018, 0x27), (0x2019, 0x27), (0x201c, 0x22), (0x201d, 0x22)] {
        if all.iter().any(|l| l.code == curved) { continue; }
        if let Some(l) = all.iter().find(|l| l.code == straight) { all.push(Letter { code: curved, width: l.width, lines: l.lines.clone() }); }
    }
    all.sort_by_key(|l| l.code);
    all.dedup_by_key(|l| l.code);
    // After Õ the heading font moves on by less than half of the letter, so that
    // the next one would lie over it. Its sister Ô has the right width.
    if let Some(right) = all.iter().find(|l| l.code == 0xd4).map(|l| l.width) && let Some(l) = all.iter_mut().find(|l| l.code == 0xd5) { l.width = l.width.max(right); }
    // Less than this is not the font that was meant.
    if !('a'..='z').chain('A'..='Z').all(|c| all.binary_search_by_key(&(c as u16), |l| l.code).is_ok()) { return None; }
    Some(Letters { all, above: far(extra), below: far(extra + 2) })
}

/// Single bits, the highest first. After the end come zeros.
struct Bits<'a> { d: &'a [u8], at: usize }
impl Bits<'_> {
    fn take(&mut self, many: u32) -> i32 {
        (0..many).fold(0, |v, _| { let b = self.d.get(self.at / 8).map_or(0, |b| b >> (7 - self.at % 8) & 1); self.at += 1; v << 1 | b as i32 })
    }
    /// The first of the bits is the sign.
    fn signed(&mut self, many: u32) -> i32 { if many == 0 { 0 } else { self.take(many) << (32 - many) >> (32 - many) } }
}
/// The lines round a letter: straight ones and curves with one point that pulls,
/// the very same kind as in a TrueType font.
fn outline(d: &[u8]) -> Option<Vec<Vec<(i16, i16, bool)>>> {
    let mut b = Bits { d, at: 0 };
    let (one, two) = (b.take(4) as u32, b.take(4) as u32);
    let mut lines: Vec<Vec<(i16, i16, bool)>> = vec![];
    let (mut x, mut y) = (0i32, 0i32);
    // The film counts downwards.
    let point = |x: i32, y: i32, on| {
        let (x, y) = ((x + FINER / 2).div_euclid(FINER), (-y + FINER / 2).div_euclid(FINER));
        (x.abs() <= REACH && y.abs() <= REACH).then_some((x as i16, y as i16, on))
    };
    // Every round uses at least one bit.
    while b.at < d.len() * 8 {
        if b.take(1) == 0 {
            let what = b.take(5);
            if what == 0 { break; }
            if what & 1 != 0 {
                let n = b.take(5) as u32;
                (x, y) = (b.signed(n), b.signed(n));
                lines.push(vec![point(x, y, true)?]);
            }
            for (bit, n) in [(2, one), (4, one), (8, two)] { if what & bit != 0 { b.take(n); } }
            // New colours do not occur in letters.
            if what & 16 != 0 { return None; }
            continue;
        }
        let line = lines.last_mut()?;
        let straight = b.take(1) == 1;
        let n = b.take(4) as u32 + 2;
        // At most 17 bits each and always checked against REACH: no overflow.
        if straight {
            let (both, down) = if b.take(1) == 1 { (true, false) } else { (false, b.take(1) == 1) };
            if both || !down { x += b.signed(n); }
            if both || down { y += b.signed(n); }
            line.push(point(x, y, true)?);
        } else {
            (x, y) = (x + b.signed(n), y + b.signed(n));
            line.push(point(x, y, false)?);
            (x, y) = (x + b.signed(n), y + b.signed(n));
            line.push(point(x, y, true)?);
        }
    }
    for l in &mut lines { if l.len() > 1 && l.first() == l.last() { l.pop(); } }
    lines.retain(|l| l.len() > 2);
    Some(lines)
}
