//! The game's art with files that these tests write themselves: right ones,
//! damaged ones and hundreds of thousands of changed ones. Nothing of the game is
//! in here. With CONQUEST_GAME=<folder of the game> the real files are read, too;
//! GAME_ART_FUZZ=<number> sets how many changed files each part gets.

use egui::{Color32, FontFamily, FontId, Rect, Vec2, pos2, vec2};
use launcher::game_art::draw::Backdrop;
use launcher::game_art::font::{self, Fonts};
use launcher::game_art::make::{Maker, Of, Shade, Tone, Want};
use launcher::game_art::read::{self, Picture};
use launcher::game_art::{GameArt, State, store};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

// ---- how much memory a thread has ----

struct Counted;
thread_local! { static NOW: Cell<isize> = const { Cell::new(0) }; static MOST: Cell<isize> = const { Cell::new(0) }; }
fn count(n: isize) { let _ = NOW.try_with(|now| { now.set(now.get() + n); let _ = MOST.try_with(|m| m.set(m.get().max(now.get()))); }); }
unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 { count(l.size() as isize); unsafe { System.alloc(l) } }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) { count(-(l.size() as isize)); unsafe { System.dealloc(p, l) } }
}
#[global_allocator]
static MEMORY: Counted = Counted;
/// How many bytes this thread had more at the highest point of `f`.
fn memory<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let before = NOW.get();
    MOST.set(before);
    let r = f();
    (r, (MOST.get() - before).max(0) as usize)
}

// ---- files like the game's ----

fn chance(n: &mut u64) -> u64 { *n ^= *n << 13; *n ^= *n >> 7; *n ^= *n << 17; *n }

fn dds(kind: &[u8; 4], w: u32, h: u32, blocks: &[u8]) -> Vec<u8> {
    let mut d = vec![0; 128];
    d[..4].copy_from_slice(b"DDS ");
    d[12..16].copy_from_slice(&h.to_le_bytes());
    d[16..20].copy_from_slice(&w.to_le_bytes());
    d[84..88].copy_from_slice(kind);
    d.extend(blocks);
    d
}
/// Red above and blue below, in blocks of 8 bytes.
fn two_colours(w: usize, h: usize) -> Vec<u8> {
    let (red, blue) = ([0x00, 0xf8, 0, 0, 0, 0, 0, 0], [0x1f, 0, 0, 0, 0, 0, 0, 0]);
    (0..h.div_ceil(4)).flat_map(|y| std::iter::repeat_n(if y < h.div_ceil(8) { red } else { blue }, w.div_ceil(4))).flatten().collect()
}
fn packed(d: &[u8]) -> Vec<u8> { miniz_oxide::deflate::compress_to_vec_zlib(d, 6) }

/// A level with these textures, each as (name, width, height, pixels, packed).
fn level(textures: &[(&str, u16, u16, Vec<u8>, bool)]) -> (Vec<u8>, Vec<u8>) {
    let put = |d: &mut Vec<u8>, at: usize, v: usize| d[at..at + 4].copy_from_slice(&(v as u32).to_le_bytes());
    let mut list = vec![7; 96];
    let (mut bin, mut table) = (vec![0; 0xac], Vec::new());
    for (n, (name, w, h, pixels, pack)) in textures.iter().enumerate() {
        // The place in the file is also what connects both entries.
        let (key, place) = (1000 + n, bin.len().next_multiple_of(256));
        let mut e = vec![0; 0x48];
        put(&mut e, 0, read::hash(name));
        put(&mut e, 8, key);
        e[0x30..0x32].copy_from_slice(&w.to_le_bytes());
        e[0x32..0x34].copy_from_slice(&h.to_le_bytes());
        list.extend(e);
        let stored = if *pack { packed(pixels) } else { pixels.clone() };
        for (key, length, size) in [(key, 0, 0), (77_000 + n, pixels.len(), if *pack { stored.len() } else { 0 })] {
            for v in [key, place, length, size, 9] { table.extend((v as u32).to_le_bytes()); }
        }
        bin.resize(place, 0);
        bin.extend(stored);
    }
    let at = bin.len();
    put(&mut bin, 0x14, table.len() / 20);
    put(&mut bin, 0x18, at);
    bin.extend(table);
    let small = packed(&list);
    let mut pak = vec![0; 0x1d8];
    for (at, v) in [(0x1c, 0x1d8), (0x20, list.len()), (0x24, small.len()), (0x148, 96), (0xe4, textures.len())] { put(&mut pak, at, v); }
    pak.extend(small);
    (pak, bin)
}

#[derive(Default)]
struct Bits { d: Vec<u8>, n: usize }
impl Bits {
    fn put(&mut self, v: i32, many: u32) -> &mut Self {
        for i in (0..many).rev() { if self.n.is_multiple_of(8) { self.d.push(0); } *self.d.last_mut().unwrap() |= ((v >> i & 1) as u8) << (7 - self.n % 8); self.n += 1; }
        self
    }
}
/// A letter's shape in the film: a box from `x`, `up` with this size, one of its
/// sides bent. In 1/1024 of the size of the font, upwards.
fn shape(x: i32, up: i32, w: i32, h: i32) -> Vec<u8> {
    let [x, up, w, h] = [x, up, w, h].map(|v| v * 20);
    let mut b = Bits::default();
    b.put(1, 4).put(0, 4);
    b.put(0, 1).put(1 | 2, 5).put(18, 5).put(x, 18).put(-up, 18).put(1, 1);
    b.put(3, 2).put(15, 4).put(0, 1).put(1, 1).put(-h, 17);
    b.put(3, 2).put(15, 4).put(0, 1).put(0, 1).put(w, 17);
    // Down again as a curve that bulges to the right.
    b.put(2, 2).put(15, 4).put(200, 17).put(h / 2, 17).put(-200, 17).put(h - h / 2, 17);
    b.put(3, 2).put(15, 4).put(0, 1).put(0, 1).put(-w, 17);
    b.put(0, 6);
    b.d
}
/// Both fonts of the game with simple letters: the capitals reach from `foot` up.
fn film(foot: i32) -> Vec<u8> {
    let mut d = b"GFX\x08\0\0\0\0".to_vec();
    d.extend([0; 5]);
    for name in ["SachaWynterTight", "Albertus MT"] {
        let mut letters: Vec<(u16, Vec<u8>, i32)> = vec![(0x20, vec![0], 300)];
        // Õ has far too little width, as in the game's heading font.
        for c in ('A'..='Z').chain('a'..='z').chain(['"', '\'', '1', 'é', 'Ł', 'Ô', 'Õ']) { letters.push((c as u16, shape(50, foot, 400 + c as i32 % 30, if c.is_lowercase() { 500 } else { 760 }), if c == 'Õ' { 220 } else { 520 })); }
        // The game has the same box for all letters that the font does not know.
        for c in 0x400..0x420 { letters.push((c, shape(10, 0, 300, 300), 310)); }
        letters.sort_by_key(|l| l.0);
        let mut tag = vec![1, 0, 0x8c, 0, name.len() as u8];
        tag.extend(name.as_bytes());
        tag.extend((letters.len() as u16).to_le_bytes());
        let mut at = (letters.len() as u32 + 1) * 4;
        for l in &letters { tag.extend(at.to_le_bytes()); at += l.1.len() as u32; }
        tag.extend(at.to_le_bytes());
        for l in &letters { tag.extend(&l.1); }
        for l in &letters { tag.extend(l.0.to_le_bytes()); }
        for v in [0.95f32, 0.25, 0.0] { tag.extend(((v * 20480.0) as i16).to_le_bytes()); }
        for l in &letters { tag.extend(((l.2 * 20) as i16).to_le_bytes()); }
        d.extend((75u16 << 6 | 63).to_le_bytes());
        d.extend((tag.len() as u32).to_le_bytes());
        d.extend(tag);
    }
    d.extend([0, 0]);
    let n = d.len() as u32;
    d[4..8].copy_from_slice(&n.to_le_bytes());
    d
}

/// An empty folder of its own for a test.
fn folder(name: &str) -> PathBuf {
    let f = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("game-art-{name}"));
    let _ = std::fs::remove_dir_all(&f);
    std::fs::create_dir_all(&f).unwrap();
    f
}
fn game(name: &str) -> PathBuf {
    let g = folder(name);
    for f in ["Flash", "Levels"] { std::fs::create_dir_all(g.join(f)).unwrap(); }
    std::fs::write(g.join("Flash/fonts_en.gfx"), film(0)).unwrap();
    for n in ["default", "Moria"] { std::fs::write(g.join(format!("Flash/loadscreen_{n}.dds")), dds(b"DXT1", 256, 128, &two_colours(256, 128))).unwrap(); }
    let grey: Vec<u8> = (0..32 * 32u32).flat_map(|n| if n.is_multiple_of(7) { [0, 0, 0, 0, 0, 0, 0, 0] } else { [0x10, 0x84, 0, 0, 0, 0, 0, 0] }).collect();
    let (pak, bin) = level(&[("lotr_map_blue_nonames", 128, 128, grey, true), ("Conquest_Logo_Horizontal", 64, 32, vec![255; 64 * 32], false)]);
    // The line of letters is white everywhere.
    std::fs::write(g.join("Flash/scrollingtext2.tga.dds"), dds(b"DXT5", 1024, 256, &[255, 255, 0, 0, 0, 0, 0, 0, 255, 255, 255, 255, 0, 0, 0, 0].repeat(256 * 64))).unwrap();
    std::fs::write(g.join("Levels/shell.PAK"), pak).unwrap();
    std::fs::write(g.join("Levels/shell.BIN"), bin).unwrap();
    g
}

// ---- pictures ----

#[test]
fn a_texture_has_its_colours() {
    let p = read::dds(Cursor::new(dds(b"DXT1", 16, 16, &two_colours(16, 16))), false).unwrap().all().unwrap();
    assert_eq!((p.size, p.pixels[0], p.pixels[255]), ([16, 16], Color32::from_rgb(255, 0, 0), Color32::from_rgb(0, 0, 255)));
    // Two colours and two between them.
    let p = read::dds(Cursor::new(dds(b"DXT1", 4, 4, &[0xff, 0xff, 0, 0, 0b11_10_01_00, 0, 0, 0])), false).unwrap().all().unwrap();
    assert_eq!(p.pixels[..4].iter().map(|c| c.r()).collect::<Vec<_>>(), [255, 0, 170, 85]);
    // Opacity in steps between two values; the colours are multiplied by it.
    let block = [255, 0, 0b10_001_000, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0, 0, 0, 0];
    let p = read::dds(Cursor::new(dds(b"DXT5", 4, 4, &block)), false).unwrap().all().unwrap();
    assert_eq!([p.pixels[0], p.pixels[1], p.pixels[2]], [Color32::WHITE, Color32::TRANSPARENT, Color32::from_rgba_premultiplied(218, 218, 218, 218)]);
    assert!(!p.solid());
    // A loading picture is only a part of its file.
    assert_eq!(read::dds(Cursor::new(dds(b"DXT1", 2048, 1024, &[])), true).unwrap().size(), [1280, 768]);
}

/// Half the size and a part of it is the same, whichever way it is reached.
#[test]
fn a_part_in_another_size() {
    let file = dds(b"DXT1", 64, 64, &two_colours(64, 64));
    let mut r = read::dds(Cursor::new(&file), false).unwrap();
    r.halve();
    let p = r.all().unwrap();
    assert_eq!((p.size, p.pixels[0], p.pixels[1023]), ([32, 32], Color32::from_rgb(255, 0, 0), Color32::from_rgb(0, 0, 255)));
    let mut r = read::dds(Cursor::new(&file), false).unwrap();
    r.only(37, 60..64).unwrap();
    assert_eq!(r.row().unwrap()[60], Color32::from_rgb(0, 0, 255));

    let g = game("sizes");
    let mut m = Maker::new(g.clone(), g.join("own"));
    let below = Want { part: Rect::from_min_max(pos2(0.2, 0.7), pos2(0.6, 0.9)), ..Want::new(Of::painting("moria").unwrap()) };
    for size in [[1, 1], [7, 3], [30, 200], [333, 111]] {
        let p = m.make(&below, size, 1.0).unwrap();
        assert!(p.size == size && p.pixels.iter().all(|c| c.r() == 0 && c.b() >= 254 && c.a() == 255), "{size:?} {:?}", p.pixels[0]);
    }
    // A dark layer from above, half as strong in the middle.
    let shaded = below.shade(Shade::down(Color32::BLACK, &[(0.0, 1.0), (100.0, 0.0)]));
    let p = m.make(&shaded, [10, 100], 1.0).unwrap();
    assert!(p.pixels[0].b() < 5 && p.pixels[505].b().abs_diff(128) < 5 && p.pixels[995].b() > 250);
}

/// A painting shown much larger than it is gets softer edges, but not one shown up
/// to twice as large, and nothing else does. No light is lost by it.
#[test]
fn a_large_painting_is_softer() {
    let g = game("softer");
    let mut m = Maker::new(g.clone(), g.join("own"));
    // The colour changes at two thirds of the height. How many rows have some of both?
    let mut edge = |times: f32| {
        let size = [160.0, 96.0].map(|n: f32| (n * times).round() as usize);
        let p = m.make(&Want::new(Of::painting("default").unwrap()), size, 1.0).unwrap();
        assert_eq!(p.size, size);
        let column: Vec<Color32> = (0..size[1]).map(|y| p.pixels[y * size[0] + size[0] / 2]).collect();
        assert!(column.iter().all(|c| (c.r() as i32 + c.b() as i32 - 255).abs() <= 2 && c.a() == 255), "{times}");
        assert!(column.windows(2).all(|c| c[0].r() as i32 + 1 >= c[1].r() as i32), "{times}");
        assert_eq!((column[0], column[size[1] - 1]), (Color32::from_rgb(255, 0, 0), Color32::from_rgb(0, 0, 255)));
        // What it is without any softness: a straight way from one pixel to the next.
        let plain = column.iter().enumerate().all(|(y, c)| (c.b() as f32 - 255.0 * ((y as f32 + 0.5) / times - 63.5).clamp(0.0, 1.0)).abs() <= 1.5);
        assert_eq!(plain, times <= 2.0, "{times}");
        // How wide the edge is, in pixels of the painting.
        column.iter().filter(|c| c.r() > 3 && c.b() > 3).count() as f32 / times
    };
    for times in [1.0, 1.25, 1.5, 1.75, 2.0] { edge(times); }
    let (a, b, c, d) = (edge(2.5), edge(3.0), edge(3.5), edge(6.0));
    assert!(a > 1.2 && a < b && b > 2.2 && c > 2.2 && d > 2.2 && b.max(c).max(d) < 3.6, "{a} {b} {c} {d}");
    // A map has no such softness.
    let p = m.make(&Want { part: Rect::from_min_max(pos2(0.0, 0.0), pos2(0.25, 0.25)), ..Want::new(Of::Map) }, [96, 96], 1.0).unwrap();
    assert!(p.pixels.windows(2).any(|c| c[0].r().abs_diff(c[1].r()) > 35));
}

#[test]
fn finds_the_textures_of_a_level() {
    let (pak, bin) = level(&[("first", 8, 8, two_colours(8, 8), false), ("Map", 16, 16, two_colours(16, 16), true)]);
    let places = read::look_up(Cursor::new(&pak), Cursor::new(&bin), [read::hash("map"), read::hash("none"), read::hash("FIRST")]).unwrap();
    assert!(places[1].is_none());
    for (n, side) in [(0, 16), (2, 8)] {
        let p = read::texture(Cursor::new(&bin), places[n].unwrap()).unwrap().all().unwrap();
        assert_eq!((p.size, p.pixels[0], p.pixels[side * side - 1]), ([side; 2], Color32::from_rgb(255, 0, 0), Color32::from_rgb(0, 0, 255)));
    }
}

/// Whatever a page's numbers are: the part lies within the picture and is drawn out
/// in no direction.
#[test]
fn a_part_keeps_its_shape() {
    let of = Of::painting("default").unwrap();
    let straight = |w: &Want, place: Vec2| {
        let (p, shape) = (w.part, w.of.shape().unwrap());
        let (across, down) = (place.x / (p.width() * shape), place.y / p.height());
        assert!((across / down - 1.0).abs() < 1e-3, "{:?} in {place:?}: {across} across, {down} down", w.of);
        assert!(p.min.x > -1e-5 && p.min.y > -1e-5 && p.max.x < 1.0 + 1e-5 && p.max.y < 1.0 + 1e-5, "{p:?} in {place:?}");
    };
    for place in [(1180.0, 760.0), (1920.0, 1080.0), (2560.0, 1440.0), (3440.0, 1440.0), (3840.0, 2160.0), (700.0, 1600.0), (480.0, 360.0), (90.0, 90.0)] {
        let place = Vec2::from(place);
        // The numbers of the drafts "place" and "map", and some that leave the map.
        for (side, corner) in [(1870.0, vec2(330.0, 330.0)), (942.0, vec2(133.4, 213.9)), (1870.0, vec2(1900.0, 5000.0)), (1870.0, vec2(-50.0, 0.0)), (5.0, Vec2::ZERO)] {
            for map in [Of::Map, Of::PaperMap] { straight(&Want::cut(map, place, side, corner), place); }
        }
        for at in [-1.0, 0.0, 0.35, 1.0, 7.0] { for wider in [0.5, 1.0, 1.176] { straight(&Want::fill(of, place, at), place); straight(&Want::behind(of, place, wider, at), place); } }
    }
    // Where the map is large enough, it is exactly where the page wants it.
    let w = Want::cut(Of::Map, vec2(1180.0, 760.0), 1870.0, vec2(330.0, 330.0));
    assert_eq!(w.part, Rect::from_min_size(pos2(330.0 / 1870.0, 330.0 / 1870.0), vec2(1180.0 / 1870.0, 760.0 / 1870.0)));
}

/// A place that is a pixel wider than high, as many are at 125 %.
#[test]
fn a_circle_is_in_the_middle_of_its_place() {
    let g = game("circle");
    let mut m = Maker::new(g.clone(), g.join("own"));
    for [w, h] in [[104, 104], [104, 105], [105, 104], [288, 287], [60, 200]] {
        let p = m.make(&Want::new(Of::Circle), [w, h], 1.0).unwrap();
        assert_eq!((p.size, p.pixels.len()), ([w, h], w * h));
        let there = |x: usize, y: usize| p.pixels[y * w + x].a() > 100;
        let (across, down): (Vec<_>, Vec<_>) = ((0..w).filter(|&x| (0..h).any(|y| there(x, y))).collect(), (0..h).filter(|&y| (0..w).any(|x| there(x, y))).collect());
        let (left, right, top, foot) = (across[0], w - 1 - across[across.len() - 1], down[0], h - 1 - down[down.len() - 1]);
        assert!(left.abs_diff(right) <= 1 && top.abs_diff(foot) <= 1 && left.min(top) <= 1, "{w} x {h}: {left} {right} {top} {foot}");
        assert!(across.len().abs_diff(down.len()) <= 1 && !there(w / 2, h / 2), "{w} x {h}: {} x {}", across.len(), down.len());
    }
}

/// The game's makers have left a joke among the paintings.
#[test]
fn only_paintings_that_belong_to_a_page() {
    assert!(Of::painting("coricelesti").is_none() && Of::painting("CoriCelesti").is_none() && Of::painting("..\\x").is_none());
    assert!(Of::painting("default").is_some() && Of::painting("training").is_some());
    for m in launcher::maps::MAPS { assert!(Of::painting(m.id).is_some() && Of::above(m.id).is_some()); }
    // Not by its own name either, even if no other painting is there.
    let g = game("joke");
    for n in ["default", "Moria"] { std::fs::rename(g.join(format!("Flash/loadscreen_{n}.dds")), g.join("Flash/loadscreen_coricelesti.dds")).unwrap(); }
    let mut m = Maker::new(g, PathBuf::new());
    for n in ["coricelesti", "Coricelesti", "", "../Flash/loadscreen_coricelesti", "moria", "default"] { assert!(m.make(&Want::new(Of::Painting(n)), [9, 9], 1.0).is_none(), "{n}"); }
}

// ---- letters ----

fn stage(fonts: Option<&Fonts>) -> egui::Context {
    let ctx = egui::Context::default();
    ctx.set_fonts(font::definitions(fonts));
    ctx.run_ui(egui::RawInput::default(), |_| {}).textures_delta.clear();
    ctx
}
fn head(size: f32) -> FontId { FontId::new(size, FontFamily::Name("head".into())) }

#[test]
fn egui_takes_the_letters() {
    for foot in [0, -200] {
        let l = read::letters(&film(foot), "SachaWynterTight").unwrap();
        // Letters that share one box are those that the font does not have.
        assert!(!l.all.iter().any(|l| (0x400..0x420).contains(&l.code)));
        let a = l.all.iter().find(|l| l.code == 'A' as u16).unwrap();
        assert_eq!((a.width, a.lines.len(), a.lines[0][0]), (2600, 1, (250, foot as i16 * 5, true)));
        // Curved quotes come from the straight ones.
        assert!(l.all.iter().any(|l| l.code == 0x201c && !l.lines.is_empty()));
        // The next letter does not lie over this one.
        assert_eq!(l.all.iter().find(|l| l.code == 'Õ' as u16).unwrap().width, 2600);

        let fonts = Fonts::from(&film(foot)).unwrap();
        let ctx = stage(Some(&fonts));
        ctx.fonts_mut(|f| {
            let g = f.layout_no_wrap("AB".into(), head(100.0), Color32::WHITE);
            assert!((g.size().x - 101.6).abs() < 1.5, "{:?}", g.size());
            // The letters are 74 high and in the middle of their row, even if the film has them lower.
            let ink = g.mesh_bounds;
            assert!((ink.height() - 74.2).abs() < 3.0, "{ink:?}");
            if foot != 0 { assert!((ink.center().y - g.size().y / 2.0).abs() < 4.0, "{ink:?} in {:?}", g.size()); }
        });
    }
}

/// Names from other countries are readable in every font, with the game or without.
#[test]
fn missing_letters_come_from_windows() {
    if !Path::new("C:/Windows/Fonts/segoeui.ttf").is_file() { return; }
    let fonts = Fonts::from(&film(0)).unwrap();
    for game in [None, Some(&fonts)] {
        let ctx = stage(game);
        ctx.fonts_mut(|f| for font in [head(20.0), FontId::proportional(15.0), FontId::new(15.0, FontFamily::Name("bold".into())), FontId::monospace(13.0)] {
            for c in "ŁukaszĐorđeŽižkaИванΑλέξης“”‘’–…".chars() { assert!(f.has_glyph(&font, c), "{c} in {font:?}"); }
        });
    }
}

// ---- what is kept ----

#[test]
fn the_paper_map_is_kept() {
    let (g, own) = (game("kept"), folder("kept-own").join("pictures"));
    let want = Want::new(Of::PaperMap);
    let mut m = Maker::new(g.clone(), own.clone());
    let new = m.make(&want, [90, 90], 1.0).unwrap();
    m.keep();
    let file = own.join("paper map.picture");
    let kept = std::fs::read(&file).unwrap();
    assert_eq!(std::fs::read_dir(&own).unwrap().count(), 1);
    // Paper is brighter and more yellow than the grey map was.
    let c = new.pixels[45 * 90 + 45];
    assert!(c.r() > 180 && c.r() > c.b() + 30, "{c:?}");
    assert_eq!(Maker::new(g.clone(), own.clone()).make(&want, [90, 90], 1.0).unwrap(), new);

    // Damaged in any way, it is made anew.
    for bad in [&kept[..0], &kept[..20], &kept[..kept.len() / 2], b"something else entirely, but long enough for a head"] {
        std::fs::write(&file, bad).unwrap();
        let mut m = Maker::new(g.clone(), own.clone());
        assert_eq!(m.make(&want, [90, 90], 1.0).unwrap(), new);
        m.keep();
        assert_eq!(std::fs::read(&file).unwrap(), kept);
    }
    // Another game has another map.
    let stamp = store::stamp(&[g.join("Levels/shell.PAK"), g.join("Levels/shell.BIN")]).unwrap();
    assert!(store::open(&file, stamp).is_some());
    std::fs::write(g.join("Levels/shell.BIN"), [std::fs::read(g.join("Levels/shell.BIN")).unwrap(), vec![0; 9]].concat()).unwrap();
    let other = store::stamp(&[g.join("Levels/shell.PAK"), g.join("Levels/shell.BIN")]).unwrap();
    assert!(other != stamp && store::open(&file, other).is_none());
}

/// The page shows only the upper part of the map; the damage lies anywhere. The
/// picture is right all the same, and the file is repaired.
#[test]
fn a_damaged_paper_map_is_not_shown() {
    let (g, own) = (game("damaged"), folder("damaged-own"));
    let file = own.join("paper map.picture");
    for (part, size) in [(Rect::from_min_max(pos2(0.1, 0.0), pos2(0.9, 0.2)), [70, 20]), (Rect::from_min_max(pos2(0.0, 0.4), pos2(1.0, 1.0)), [90, 60])] {
        let want = Want { part, ..Want::new(Of::PaperMap) };
        let mut m = Maker::new(g.clone(), own.clone());
        let right = m.make(&want, size, 1.0).unwrap();
        m.keep();
        let kept = std::fs::read(&file).unwrap();
        let stamp = u64::from_le_bytes(kept[8..16].try_into().unwrap());
        let whole = |d: &[u8]| store::rows(Cursor::new(d.to_vec()), stamp).and_then(|r| r.all());
        let (mut repaired, mut same) = (0, 0);
        let step = kept.len() / 150 + 1;
        for (n, at) in (0..kept.len()).step_by(step).chain(kept.len() - 8..kept.len()).enumerate() {
            let mut bad = kept.clone();
            // One bit, a piece of zeros as a dying disk leaves it, or the end is missing.
            match n % 3 { 0 => bad[at] ^= 1 << (n % 8), 1 => { let end = (at + 64).min(bad.len()); bad[at..end].fill(0); } _ => bad.truncate(at) }
            std::fs::write(&file, &bad).unwrap();
            let mut m = Maker::new(g.clone(), own.clone());
            assert!(m.make(&want, size, 1.0).unwrap() == right, "damage {n} at {at} of {} is shown", kept.len());
            m.keep();
            // What is left as it is gives the very same map: a few bits mean nothing.
            if std::fs::read(&file).unwrap() == kept { repaired += 1; } else { same += 1; assert!(whole(&bad) == whole(&kept), "damage {n} at {at} stays"); }
            std::fs::write(&file, &kept).unwrap();
        }
        assert!(repaired > 100 && same < 5, "{repaired} repaired, {same} the same");
    }
}

// ---- in the window ----

/// The launcher's window without a window. Its clock goes as the test wants.
struct Stage { ctx: egui::Context, time: f64 }
impl Stage {
    fn new() -> Stage { Stage { ctx: egui::Context::default(), time: 0.0 } }
    /// Tells when egui wants the next picture.
    fn frame(&mut self, later: f64, page: impl FnMut(&mut egui::Ui)) -> Duration {
        self.time += later;
        let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0, 200.0))), time: Some(self.time), max_texture_side: Some(4096), focused: true, ..Default::default() };
        let mut out = self.ctx.run_ui(input, page);
        out.textures_delta.clear();
        out.viewport_output[&egui::ViewportId::ROOT].repaint_delay
    }
}
fn quiet() -> GameArt { GameArt::new(Arc::new(|| {})) }
fn await_it(art: &GameArt, s: &mut Stage, want: &Want) -> State {
    let end = Instant::now() + Duration::from_secs(30);
    loop {
        let mut state = State::Coming;
        s.frame(0.01, |ui| state = art.state(ui.ctx(), ui.max_rect(), want));
        if state != State::Coming { return state; }
        assert!(Instant::now() < end, "never came");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_change_ends_and_then_nothing_moves() {
    let (art, g) = (quiet(), game("fade"));
    art.set_still(false);
    art.open(&g, &g.join("own"));
    let mut s = Stage::new();
    let [one, two] = ["default", "Moria"].map(|n| Want::new(Of::painting(n).unwrap()));
    for w in [&one, &two] { assert_eq!(await_it(&art, &mut s, w), State::Ready); }
    let mut b = Backdrop::default();
    // Warm up: egui itself asks for some pictures at the start.
    let ground = Want::new(Of::Ground);
    for _ in 0..5 { s.frame(0.1, |ui| b.show(ui.painter(), &art, ui.max_rect(), &ground)); }
    let mut go = |s: &mut Stage, want: &Want| {
        let begun = s.time;
        let (mut next, mut pictures) = (Duration::ZERO, 0);
        while next < Duration::from_secs(60) {
            next = s.frame(next.as_secs_f64().max(0.015), |ui| b.show(ui.painter(), &art, ui.max_rect(), want));
            pictures += 1;
            assert!(pictures < 100, "it never ends");
        }
        (s.time - begun, pictures, b.changing())
    };
    let (time, pictures, still_on) = go(&mut s, &one);
    assert!((0.8..1.2).contains(&time) && pictures < 40 && !still_on, "{time} s, {pictures} pictures");
    let (time, pictures, still_on) = go(&mut s, &two);
    assert!((0.5..0.8).contains(&time) && pictures < 22 && !still_on, "{time} s, {pictures} pictures");
    let (_, pictures, _) = go(&mut s, &two);
    assert_eq!(pictures, 1);
    // Whoever has switched off animations in Windows sees none.
    art.set_still(true);
    let (_, pictures, _) = go(&mut s, &one);
    assert!(pictures <= 2, "{pictures}");
}

/// Files that open and then give nothing, as on a disk that sleeps or a network
/// folder that is gone. `data` of others comes at once.
fn hanging(name: &str, data: Option<Vec<u8>>) {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateNamedPipeW(name: *const u16, open: u32, mode: u32, most: u32, out: u32, inn: u32, time: u32, who: *const u8) -> isize;
        fn ConnectNamedPipe(pipe: isize, over: *mut u8) -> i32;
        fn WriteFile(pipe: isize, d: *const u8, n: u32, written: *mut u32, over: *mut u8) -> i32;
    }
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let pipe = unsafe { CreateNamedPipeW(wide.as_ptr(), 2, 0, 1, 1 << 16, 1 << 16, 0, std::ptr::null()) };
    assert!(pipe != -1, "{name}");
    // Never closed: the test's end does that.
    std::thread::spawn(move || unsafe {
        ConnectNamedPipe(pipe, std::ptr::null_mut());
        if let Some(d) = data { let mut n = 0; WriteFile(pipe, d.as_ptr(), d.len() as u32, &mut n, std::ptr::null_mut()); }
    });
}
#[test]
fn nothing_is_painted_while_a_file_hangs() {
    let [one, two] = ["default", "Moria"].map(|n| Want::new(Of::painting(n).unwrap()));
    for from_a_painting in [false, true] {
        let g = format!(r"\\.\pipe\game-art-{}-{from_a_painting}", std::process::id());
        hanging(&format!(r"{g}\Flash\loadscreen_default.dds"), Some(dds(b"DXT1", 256, 128, &two_colours(256, 128))));
        hanging(&format!(r"{g}\Flash\loadscreen_Moria.dds"), None);
        let (art, mut s, mut b) = (quiet(), Stage::new(), Backdrop::default());
        art.set_still(false);
        art.open(Path::new(&g), Path::new(""));
        // How many pictures egui wants within ten seconds.
        let mut ten = |s: &mut Stage, want: &Want| {
            let end = s.time + 10.0;
            let (mut next, mut pictures) = (Duration::ZERO, 0);
            while s.time + next.as_secs_f64() < end { next = s.frame(next.as_secs_f64().max(0.015), |ui| b.show(ui.painter(), &art, ui.max_rect(), want)); pictures += 1; }
            pictures
        };
        let before = if from_a_painting { assert_eq!(await_it(&art, &mut s, &one), State::Ready); &one } else { &Want::new(Of::Ground) };
        ten(&mut s, before);
        assert_eq!(ten(&mut s, before), 1);
        // One of them is for the moment when the choice has settled.
        let pictures = ten(&mut s, &two);
        assert!(pictures <= 3, "{pictures} pictures while {} is there", if from_a_painting { "a painting" } else { "the ground" });
        s.frame(0.1, |ui| assert_eq!(art.state(ui.ctx(), ui.max_rect(), &two), State::Coming));
        // Another choice while it hangs is no reason to paint again and again either.
        assert!(ten(&mut s, before) <= 3 && ten(&mut s, &two) <= 3);
    }
}

/// What a screen of 600 x 400 pixels shows when the page says that all is there.
fn screen(ctx: &egui::Context, painter: &mut launcher::soft::Painter, scale: f32, mut page: impl FnMut(&mut egui::Ui) -> bool) -> Vec<u32> {
    let (mut out, begun) = (vec![0u32; 600 * 400], Instant::now());
    let mut there = 0;
    while there < 2 {
        assert!(begun.elapsed() < Duration::from_secs(20), "never came");
        let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(600.0, 400.0) / scale)), max_texture_side: Some(4096), ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(scale);
        let mut all = false;
        let mut o = ctx.run_ui(input, |ui| all = page(ui));
        assert_eq!(o.pixels_per_point, scale);
        painter.learn(&mut o.textures_delta);
        painter.paint(&mut out, 600, scale, &ctx.tessellate(o.shapes, scale), Color32::BLACK);
        painter.forget(&mut o.textures_delta);
        there = if all { there + 1 } else { 0 };
        std::thread::sleep(Duration::from_millis(3));
    }
    out
}
/// Another scale and the same pixels: layers and the edge of the parchment are as
/// large as in a window that had this scale from the start.
#[test]
fn another_scale_makes_another_picture() {
    let g = game("scale");
    let art = || { let a = quiet(); a.set_still(true); a.open(&g, &g.join("own")); a };
    let shaded = Want::new(Of::painting("default").unwrap()).shade(Shade::down(Color32::BLACK, &[(0.0, 1.0), (40.0, 1.0), (40.1, 0.0)]));
    let sheet = Want::new(Of::Sheet);
    for (want, rows) in [(&shaded, true), (&sheet, false)] {
        let page = |art: &GameArt, ui: &mut egui::Ui| { let r = ui.max_rect(); art.paint(ui.painter(), r, want, Color32::WHITE); art.state(ui.ctx(), r, want) == State::Ready };
        let (a, ctx, mut painter) = (art(), egui::Context::default(), launcher::soft::Painter::default());
        for scale in [1.0, 1.5, 1.25] {
            let after = screen(&ctx, &mut painter, scale, |ui| page(&a, ui));
            let b = art();
            let fresh = screen(&egui::Context::default(), &mut launcher::soft::Painter::default(), scale, |ui| page(&b, ui));
            assert!(after == fresh, "{:?} at {scale}", want.of);
            if rows { assert_eq!((0..400).take_while(|y| after[y * 600 + 300] == 0).count(), (40.0 * scale) as usize); }
        }
    }
}

/// Places of one map beside each other: none shows another's for a moment.
#[test]
fn tiles_show_their_own_place() {
    let (art, g) = (quiet(), game("tiles"));
    art.set_still(true);
    art.open(&g, &g.join("own"));
    let mut s = Stage::new();
    let tiles: Vec<(Rect, Want)> = (0..9).map(|n| {
        let at = vec2((n % 3) as f32 * 100.0, (n / 3) as f32 * 65.0);
        (Rect::from_min_size(at.to_pos2(), vec2(90.0, 60.0)), Want::cut(Of::Map, vec2(90.0, 60.0), 900.0, at * 2.5))
    }).collect();
    let begun = Instant::now();
    let mut ready = 0;
    while ready < 9 {
        assert!(begun.elapsed() < Duration::from_secs(20), "never came");
        s.frame(0.016, |ui| {
            ready = 0;
            for (n, (r, w)) in tiles.iter().enumerate() {
                let shown = art.paint(ui.painter(), *r, w, Color32::WHITE);
                let own = art.state(ui.ctx(), *r, w) == State::Ready;
                assert!(own || !shown, "tile {n} shows another place");
                ready += own as usize;
            }
        });
        std::thread::sleep(Duration::from_millis(1));
    }
    // Two places far from each other behind a page: a slow change, no jump.
    art.set_still(false);
    let mut b = Backdrop::default();
    (b.change, b.first) = (0.2, 0.2);
    let mut changes = |s: &mut Stage, want: &Want, size: Vec2| (0..60).filter(|_| { s.frame(0.02, |ui| b.show(ui.painter(), &art, Rect::from_min_size(pos2(0.0, 0.0), size), want)); std::thread::sleep(Duration::from_millis(1)); b.changing() }).count();
    assert!(changes(&mut s, &tiles[0].1, vec2(90.0, 60.0)) > 4);
    assert!(changes(&mut s, &tiles[8].1, vec2(90.0, 60.0)) > 4);
    // The same place in a wider window is no change.
    let wide = vec2(150.0, 80.0);
    assert_eq!(changes(&mut s, &Want::cut(Of::Map, wide, 900.0, vec2(500.0, 325.0)), wide), 0);
}

/// When the size of the window changes at once, the old picture stands in for the
/// new one, whichever way its part was chosen.
#[test]
fn an_old_part_stands_in() {
    let g = game("stands-in");
    let part: [fn(Vec2) -> Want; 4] = [
        |s| Want::cut(Of::Map, s, 470.0, vec2(83.0, 83.0)),
        |s| Want::cut(Of::Map, s, 235.0, vec2(33.0, 53.0)),
        |s| Want::behind(Of::painting("default").unwrap(), s, 1.176, 0.5),
        |s| Want::fill(Of::painting("default").unwrap(), s, 0.35),
    ];
    for (n, part) in part.iter().enumerate() {
        for (a, b) in [((295.0, 190.0), (480.0, 270.0)), ((480.0, 270.0), (295.0, 190.0)), ((300.0, 150.0), (200.0, 290.0)), ((200.0, 290.0), (390.0, 160.0))] {
            let (a, b) = (Vec2::from(a), Vec2::from(b));
            let (art, mut s) = (quiet(), Stage::new());
            art.set_still(true);
            art.open(&g, &g.join("own"));
            let mut show = |size: Vec2| { let mut there = false; s.frame(0.01, |ui| there = art.paint(ui.painter(), Rect::from_min_size(pos2(0.0, 0.0), size), &part(size), Color32::WHITE)); there };
            let begun = Instant::now();
            while !show(a) { assert!(begun.elapsed() < Duration::from_secs(20)); std::thread::sleep(Duration::from_millis(2)); }
            assert!(show(b), "part {n}, {a:?} to {b:?}: nothing for a moment");
        }
    }
}

/// Every wish has one answer that stays, however odd its place and its numbers
/// are: nothing is made again and again, and none spoils the next.
#[test]
fn every_wish_comes_to_rest() {
    let (made, g) = (Arc::new(std::sync::atomic::AtomicUsize::new(0)), game("rest"));
    let m = made.clone();
    let art = GameArt::new(Arc::new(move || { m.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }));
    art.open(&g, &g.join("own"));
    let mut s = Stage::new();
    let mut all: Vec<(Vec2, Want)> = vec![];
    for of in [Of::painting("default").unwrap(), Of::Map, Of::PaperMap, Of::Logo, Of::Circle, Of::Strip, Of::Ground, Of::Orb(true), Of::Sheet] {
        for place in [(104.0, 105.0), (105.0, 104.0), (1.0, 1.0), (1.0, 900.0), (900.0, 1.0), (37.0, 60.0)] {
            let place = Vec2::from(place);
            all.extend([Want::new(of), Want::fill(of, place, 0.5), Want::cut(of, place, 1870.0, vec2(330.0, 330.0)), Want::behind(of, place, 1.176, 0.5)].map(|w| (place, w)));
        }
        for n in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 0.0, 1e30] {
            let (w, odd, dark) = (Want::new(of), vec2(n, 40.0), Shade::down(Color32::BLACK, &[(n, 0.5), (9.0, n)]));
            all.extend([Want::fill(of, odd, n), Want::cut(of, odd, n, vec2(n, n)), Want::cut(of, odd, 90.0, vec2(n, 3.0)), Want::behind(of, odd, n, n), w.clone().tone(Tone::Light(n)), w.clone().round(n), w.shade(dark)].map(|w| (vec2(40.0, 30.0), w)));
        }
    }
    let mut refused = 0;
    for (place, want) in &all {
        let r = Rect::from_min_size(pos2(0.0, 0.0), *place);
        let state = |s: &mut Stage| { let mut now = State::Coming; s.frame(0.01, |ui| now = art.state(ui.ctx(), r, want)); now };
        let begun = Instant::now();
        let first = loop {
            let now = state(&mut s);
            if now != State::Coming { break now; }
            assert!(begun.elapsed() < Duration::from_secs(10), "never comes: {want:?} in {place:?}");
            std::thread::sleep(Duration::from_micros(300));
        };
        for _ in 0..3 { assert_eq!(state(&mut s), first, "{want:?} in {place:?}"); }
        // Only what is no number gets nothing, and only itself.
        let number = want.real();
        assert_eq!(first, if number { State::Ready } else { State::Missing }, "{want:?} in {place:?}");
        refused += !number as usize;
    }
    let made = made.load(std::sync::atomic::Ordering::Relaxed);
    assert!(refused > 20 && refused < all.len() / 4 && made <= all.len() + 1, "{refused} refused and {made} made of {}", all.len());
}

#[test]
fn without_the_game_there_is_the_plain_look() {
    let art = quiet();
    let mut s = Stage::new();
    let mut b = Backdrop::default();
    let logo = Want::new(Of::Logo);
    let mut look = |s: &mut Stage, art: &GameArt| {
        let mut shown = true;
        s.frame(0.1, |ui| {
            art.letters(ui.ctx());
            b.show(ui.painter(), art, ui.max_rect(), &Want::new(Of::painting("default").unwrap()));
            shown = art.paint(ui.painter(), Rect::from_min_size(pos2(5.0, 5.0), vec2(120.0, 40.0)), &logo, Color32::WHITE);
        });
        shown
    };
    assert!(!look(&mut s, &art) && !art.has_letters(&s.ctx));
    // An empty folder, and one with the right names but nonsense in them.
    let empty = folder("empty");
    let bad = game("nonsense");
    for f in ["Flash/fonts_en.gfx", "Flash/loadscreen_default.dds", "Levels/shell.PAK", "Levels/shell.BIN"] { std::fs::write(bad.join(f), vec![0xa5; 5000]).unwrap(); }
    for g in [&empty, &bad] {
        art.open(g, &g.join("own"));
        art.wait_for_letters(Duration::from_secs(10));
        for w in [&logo, &Want::new(Of::painting("default").unwrap()), &Want::new(Of::PaperMap)] { assert_eq!(await_it(&art, &mut s, w), State::Missing); }
        assert!(!look(&mut s, &art) && !art.has_letters(&s.ctx));
    }
    // Then the right one, and away again.
    let g = game("come-and-go");
    art.open(&g, &g.join("own"));
    art.wait_for_letters(Duration::from_secs(10));
    look(&mut s, &art);
    assert!(art.has_letters(&s.ctx));
    art.close();
    assert!(!look(&mut s, &art) && !art.has_letters(&s.ctx));
}

/// What `soft.rs` shows is the very picture that was made, on whole pixels, also
/// when it has to be cut into several textures.
#[test]
fn comes_to_the_screen_as_it_was_made() {
    let (art, g) = (quiet(), game("exact"));
    art.set_still(true);
    art.open(&g, &g.join("own"));
    let want = Want::behind(Of::painting("default").unwrap(), vec2(1300.0, 150.0), 1.2, 0.5);
    let made = Maker::new(g.clone(), g.join("own")).make(&want, [1300, 150], 1.0).unwrap();
    for side in [4096, 1024] {
        let (ctx, mut painter) = (egui::Context::default(), launcher::soft::Painter::default());
        let mut out = vec![0u32; 1400 * 200];
        for n in 0.. {
            assert!(n < 1000, "never came");
            let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 200.0))), max_texture_side: Some(side), time: Some(n as f64), ..Default::default() };
            let mut there = false;
            let mut o = ctx.run_ui(input, |ui| there = art.paint(ui.painter(), Rect::from_min_size(pos2(10.3, 19.8), vec2(1300.0, 150.0)), &want, Color32::WHITE));
            painter.learn(&mut o.textures_delta);
            painter.paint(&mut out, 1400, 1.0, &ctx.tessellate(o.shapes, 1.0), Color32::BLACK);
            painter.forget(&mut o.textures_delta);
            if there { break; }
            std::thread::sleep(Duration::from_millis(5));
        }
        for (n, c) in made.pixels.iter().enumerate() {
            let got = out[(20 + n / 1300) * 1400 + 10 + n % 1300];
            assert_eq!(got, (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32, "pixel {n}, textures of {side}");
        }
        // The next window gets it anew.
        art.close();
        art.open(&g, &g.join("own"));
    }
}

/// While the picture for a new size of the window is being made, the old one fills
/// all of the place, whether it is a little larger, much larger or smaller.
#[test]
fn an_old_picture_fills_the_new_place() {
    let g = game("fills");
    let want = Want::new(Of::painting("default").unwrap());
    for side in [4096, 1024] {
        for (w, h) in [(1230, 240), (1201, 200), (1150, 190), (1300, 280), (700, 150)] {
            let art = quiet();
            art.set_still(true);
            art.open(&g, &g.join("own"));
            let (ctx, mut painter) = (egui::Context::default(), launcher::soft::Painter::default());
            let mut out = vec![0u32; 1400 * 300];
            let mut picture = |size: Vec2| {
                let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(1400.0, 300.0))), max_texture_side: Some(side), ..Default::default() };
                let mut there = false;
                let mut o = ctx.run_ui(input, |ui| there = art.paint(ui.painter(), Rect::from_min_size(pos2(3.0, 5.0), size), &want, Color32::WHITE));
                painter.learn(&mut o.textures_delta);
                painter.paint(&mut out, 1400, 1.0, &ctx.tessellate(o.shapes, 1.0), Color32::BLACK);
                painter.forget(&mut o.textures_delta);
                (there, out.iter().filter(|c| **c != 0).count(), out[5 * 1400 + 3], out[(4 + size.y as usize) * 1400 + 2 + size.x as usize])
            };
            while !picture(vec2(1200.0, 200.0)).0 { std::thread::sleep(Duration::from_millis(3)); }
            // At once, before the thread can have answered, or with its answer: full either way.
            let (there, filled, first, last) = picture(vec2(w as f32, h as f32));
            assert!(there && filled == w * h && first == 0xff_0000 && last == 0xff, "{w} x {h} with textures of {side}: {filled} instead of {}, {first:x}, {last:x}", w * h);
        }
    }
}

/// Asking for more than fits does not make the same pictures again and again.
#[test]
fn wanting_much_comes_to_rest() {
    let (woken, g) = (Arc::new(std::sync::atomic::AtomicUsize::new(0)), game("much"));
    let w = woken.clone();
    let art = GameArt::new(Arc::new(move || { w.fetch_add(1, std::sync::atomic::Ordering::Relaxed); }));
    art.open(&g, &g.join("own"));
    let mut s = Stage::new();
    // 24 pictures of 3 MB; 48 MB are the limit for what nobody wants.
    let all: Vec<Want> = (0..24).map(|n| Want::new(Of::painting("default").unwrap()).tone(Tone::Light(1.0 + n as f32 / 10.0))).collect();
    let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 750.0));
    let end = Instant::now() + Duration::from_secs(60);
    loop {
        let mut ready = 0;
        s.frame(0.02, |ui| ready = all.iter().filter(|w| art.state(ui.ctx(), r, w) == State::Ready).count());
        if ready == all.len() { break; }
        assert!(Instant::now() < end, "never at rest");
        std::thread::sleep(Duration::from_millis(5));
    }
    let bytes = |s: &Stage| s.ctx.tex_manager().read().allocated().map(|t| t.1.bytes_used()).sum::<usize>();
    assert!(woken.load(std::sync::atomic::Ordering::Relaxed) <= 25 && bytes(&s) > 60 << 20);
    // Then a page that does not want them: the next picture throws the oldest out.
    for _ in 0..3 { s.frame(0.02, |_| {}); }
    assert_eq!(await_it(&art, &mut s, &Want::new(Of::painting("Moria").unwrap())), State::Ready);
    assert!(bytes(&s) < 52 << 20, "{}", bytes(&s));
}

/// A window that is being dragged wider does not collect a picture for each size.
#[test]
fn many_sizes_do_not_pile_up() {
    let (art, g) = (quiet(), game("drag"));
    art.open(&g, &g.join("own"));
    let mut s = Stage::new();
    let of = Of::painting("default").unwrap();
    assert_eq!(await_it(&art, &mut s, &Want::new(of)), State::Ready);
    let mut gaps = 0;
    for n in 0..200 {
        let r = Rect::from_min_size(pos2(0.0, 0.0), vec2(300.0 - (n % 90) as f32, 200.0));
        s.frame(0.016, |ui| if !art.paint(ui.painter(), r, &Want::behind(of, r.size(), 1.1, 0.5), Color32::WHITE) { gaps += 1; });
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(gaps <= 1, "{gaps} pictures without the painting");
    assert!(s.ctx.tex_manager().read().num_allocated() < 100);
}

/// Numbers that no page should ask for.
#[test]
fn odd_wishes() {
    let g = game("odd");
    let mut m = Maker::new(g.clone(), g.join("own"));
    let of = [Of::painting("default").unwrap(), Of::Map, Of::Logo, Of::Circle, Of::Ground, Of::Sheet, Of::Orb(true), Of::Sign(99), Of::Above(99)];
    let bad = [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -1.0, 0.0, 1e-30, 1e30];
    let mut made = 0;
    for (n, of) in of.into_iter().enumerate() {
        for (k, a) in bad.into_iter().enumerate() {
            // Not every pair with every picture; the sheet takes its time.
            for b in [bad[(n + k) % 7], bad[(n * 3 + k * 2 + 1) % 7]] {
                let mut all = vec![Want::fill(of, vec2(a, b), a), Want::behind(of, vec2(b, a), a, b), Want::cut(of, vec2(a, 9.0), b, vec2(b, a))];
                all.push(Want::new(of).tone(Tone::Light(a)).round(b));
                all.push(Want::new(of).tone(Tone::Grey(a)).shade(Shade::down(Color32::BLACK, &[(a, b), (b, a), (5.0, 0.5)])).shade(Shade::across(Color32::WHITE, &[])));
                for w in all { for size in [[1, 1], [40, 3]] { made += m.make(&w, size, if a > 0.0 { a } else { 1.0 }).is_some() as usize; } }
            }
        }
    }
    assert!(made > 300, "{made}");
    // And in the window.
    let (art, mut s) = (quiet(), Stage::new());
    s.frame(0.1, |ui| {
        art.letters(ui.ctx());
        let p = ui.painter().clone();
        use launcher::game_art::draw::*;
        for a in bad { for b in bad {
            let r = Rect::from_min_size(pos2(a, b), Vec2::new(b, a));
            art.paint(&p, r, &Want::new(Of::Ground), Color32::WHITE);
            band(&p, r, &fading(SILVER, a, b));
            line(&p, a..=b, b, a, &[]);
            heading(&p, r);
            frame(&p, r, a);
            frame(&p, Rect::from_min_size(pos2(1.0, 1.0), vec2(30.0, 30.0)), b);
            orb(&p, &art, pos2(a, b), a, true);
            ring(&p, &art, pos2(a, b), b, SILVER);
            sheet(&p, &art, r);
        } }
        let words = p.layout_no_wrap("Host".into(), head(20.0), SILVER);
        for soft in bad { glow(&p, &art, pos2(9.0, 9.0), &words, SILVER, soft); }
    });
}

// ---- changed files ----

/// The game's file with some bytes in place of others.
#[derive(Clone)]
struct Changed<'a> { d: &'a [u8], other: Vec<(usize, u8)>, end: usize, at: usize }
impl Read for Changed<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        let n = out.len().min(self.end.saturating_sub(self.at));
        if n == 0 { return Ok(0); }
        out[..n].copy_from_slice(&self.d[self.at..self.at + n]);
        for (at, v) in &self.other { if (self.at..self.at + n).contains(at) { out[at - self.at] = *v; } }
        self.at += n;
        Ok(n)
    }
}
impl Seek for Changed<'_> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> { if let SeekFrom::Start(n) = to { self.at = n as usize; } Ok(self.at as u64) }
}
/// Some bytes other than they were, mostly among the first `head`, often with
/// numbers that hurt; sometimes the file ends too early.
fn change<'a>(d: &'a [u8], head: usize, seed: &mut u64) -> Changed<'a> {
    let mut c = Changed { d, other: vec![], end: d.len(), at: 0 };
    if d.is_empty() { return c; }
    for _ in 0..1 + chance(seed) % 6 {
        let within = if chance(seed).is_multiple_of(4) { d.len() } else { head.min(d.len()) };
        let at = (chance(seed) % within as u64) as usize;
        const HARD: [u32; 12] = [0, 1, 0x7f, 0xff, 0x100, 0x7fff, 0xffff, 0x1_0000, 0x7fff_ffff, 0x8000_0000, 0xffff_fff0, 0xffff_ffff];
        match chance(seed) % 5 {
            0 | 1 => c.other.push((at, chance(seed) as u8)),
            2 => { let at = at / 4 * 4; for (i, v) in HARD[(chance(seed) % 12) as usize].to_le_bytes().into_iter().enumerate() { c.other.push((at + i, v)); } }
            3 => { let at = at / 2 * 2; for (i, v) in (chance(seed) as u16).to_le_bytes().into_iter().enumerate() { c.other.push((at + i, v)); } }
            _ => c.other.push((at, d[at] ^ 1 << (chance(seed) % 8))),
        }
    }
    if chance(seed).is_multiple_of(5) { c.end = (chance(seed) % d.len() as u64) as usize; }
    c
}
impl Changed<'_> {
    fn bytes(mut self) -> Vec<u8> { let mut d = vec![]; self.at = 0; self.read_to_end(&mut d).unwrap(); d }
}

/// Runs a reader with many changed files, on three threads. None may take long or
/// much memory; one that ends the test is named by its number.
fn many(name: &str, times: u64, most: usize, f: impl Fn(&mut u64) -> bool + Sync) {
    let begun = Instant::now();
    let results: Vec<(u64, Duration, usize)> = std::thread::scope(|s| {
        let all: Vec<_> = (0..3u64).map(|t| { let f = &f; s.spawn(move || {
            let (mut fine, mut slowest, mut memory_most) = (0, Duration::ZERO, 0);
            for n in 0..times.div_ceil(3) {
                let mut seed = (n * 3 + t + 1).wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
                for _ in 0..3 { chance(&mut seed); }
                let begun = Instant::now();
                let (r, bytes) = memory(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&mut seed))));
                let Ok(r) = r else { panic!("{name}: number {} of thread {t}", n) };
                fine += r as u64;
                slowest = slowest.max(begun.elapsed());
                memory_most = memory_most.max(bytes);
            }
            (fine, slowest, memory_most)
        }) }).collect();
        all.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let fine: u64 = results.iter().map(|r| r.0).sum();
    let slowest = results.iter().map(|r| r.1).max().unwrap();
    let bytes = results.iter().map(|r| r.2).max().unwrap();
    println!("{name}: {times} changed files in {:.0?}, {fine} still give something, slowest {slowest:.1?}, most memory {:.1} MB", begun.elapsed(), bytes as f64 / 1048576.0);
    assert!(bytes < most, "{name}: {bytes} bytes");
    assert!(slowest < Duration::from_secs(5), "{name}: {slowest:?}");
}
fn times() -> u64 { std::env::var("GAME_ART_FUZZ").ok().and_then(|n| n.parse().ok()).unwrap_or(3000) }

#[test]
fn changed_pictures() {
    let files: Vec<(Vec<u8>, bool)> = vec![(dds(b"DXT1", 32, 32, &two_colours(32, 32)), false), (dds(b"DXT5", 16, 24, &[0x5a; 16 * 24]), false), (dds(b"DXT3", 20, 12, &[0x33; 20 * 12]), true), (dds(b"DXT1", 64, 32, &two_colours(64, 32)), true)];
    many("dds", times() * 4, 4 << 20, |seed| {
        let (file, loading) = &files[(chance(seed) % 4) as usize];
        let Some(mut r) = read::dds(change(file, 128, seed), *loading) else { return false };
        if chance(seed).is_multiple_of(2) { r.halve(); }
        r.only((chance(seed) % 20) as usize, 0..(chance(seed) % 40) as usize);
        let mut rows = 0;
        while r.row().is_some() { rows += 1; }
        rows > 0
    });
}
#[test]
fn changed_levels() {
    let (pak, bin) = level(&[("one", 32, 32, two_colours(32, 32), true), ("two", 16, 16, vec![0x77; 256], false), ("three", 8, 8, two_colours(8, 8), true)]);
    many("level", times() * 3, 8 << 20, |seed| {
        let (p, b) = if chance(seed).is_multiple_of(2) { (change(&pak, 0x1d8, seed), change(&bin, 0xac, seed)) } else { (change(&pak, pak.len(), seed), change(&bin, bin.len(), seed)) };
        let Some(places) = read::look_up(p, b.clone(), ["one", "two", "three"].map(read::hash)) else { return false };
        places.into_iter().flatten().filter_map(|p| { let mut r = read::texture(b.clone(), p)?; while r.row().is_some() {} Some(()) }).count() > 0
    });
    // What is packed is changed before it is packed, so that the list is reached.
    let list = miniz_oxide::inflate::decompress_to_vec_zlib(&pak[0x1d8..]).unwrap();
    many("list of a level", times() * 2, 8 << 20, |seed| {
        let small = packed(&change(&list, list.len(), seed).bytes());
        let mut p = pak[..0x1d8].to_vec();
        p[0x24..0x28].copy_from_slice(&(small.len() as u32).to_le_bytes());
        p.extend(small);
        let Some(places) = read::look_up(Cursor::new(&p), Cursor::new(&bin), ["one", "two", "three"].map(read::hash)) else { return false };
        places.into_iter().flatten().filter_map(|p| { let mut r = read::texture(Cursor::new(&bin), p)?; while r.row().is_some() {} Some(()) }).count() > 0
    });
}
#[test]
fn changed_letters() {
    let films = [film(0), film(-200)];
    many("letters", times() * 3, 16 << 20, |seed| {
        let f = &films[(chance(seed) % 2) as usize];
        let f = change(f, f.len(), seed).bytes();
        ["SachaWynterTight", "Albertus MT"].iter().filter_map(|n| font::write(read::letters(&f, n)?)).count() > 0
    });
    // egui ends the program at a font that it cannot read.
    many("letters in egui", times() / 4, 64 << 20, |seed| {
        let f = &films[(chance(seed) % 2) as usize];
        let f = change(f, f.len(), seed).bytes();
        let Some(font) = read::letters(&f, "SachaWynterTight").and_then(font::write) else { return false };
        in_egui(font);
        true
    });
}
fn in_egui(font: Vec<u8>) {
    use egui::epaint::text::{FontData, FontDefinitions, Fonts, TextOptions};
    let mut d = FontDefinitions::empty();
    d.font_data.insert("game".into(), Arc::new(FontData::from_owned(font)));
    for f in [FontFamily::Proportional, FontFamily::Monospace] { d.families.insert(f, vec!["game".into()]); }
    let mut fonts = Fonts::new(TextOptions::default(), d);
    let mut f = fonts.with_pixels_per_point(1.0);
    for size in [14.0, 26.0] { let g = f.layout("Host a game, “Łé1”\n?".into(), FontId::proportional(size), Color32::WHITE, 200.0); assert!(g.size().x.is_finite()); }
}
#[test]
fn changed_kept_pictures() {
    let own = folder("kept-fuzz");
    let files: Vec<Vec<u8>> = [false, true].into_iter().map(|opacity| {
        let file = own.join("x.picture");
        let mut k = store::Keep::new(&file, 42, [64, 48], opacity);
        let mut seed = 5;
        for y in 0..48u8 { k.row(&(0..64u8).map(|x| Color32::from_rgba_unmultiplied(x * 3, y * 5, chance(&mut seed) as u8 & 31, if opacity { 255 - x } else { 255 })).collect::<Vec<_>>()); }
        k.end(true);
        std::fs::read(&file).unwrap()
    }).collect();
    let right: Vec<Picture> = files.iter().map(|f| store::rows(Cursor::new(f), 42).unwrap().all().unwrap()).collect();
    assert!(right[0].solid() && !right[1].solid() && right[0].pixels[64 * 48 - 1].r() == 63 * 3 && right[0].pixels[64 * 47].g() == 47 * 5);
    many("kept", times() * 2, 4 << 20, |seed| {
        let f = &files[(chance(seed) % 2) as usize];
        store::rows(change(f, if chance(seed).is_multiple_of(4) { 40 } else { f.len() }, seed), 42).and_then(|r| r.all()).is_some()
    });
}

// ---- the real files ----

fn real() -> Option<PathBuf> { std::env::var_os("CONQUEST_GAME").map(PathBuf::from) }

#[test]
fn the_real_game() {
    let Some(g) = real() else { return };
    let own = folder("real");
    let fonts = Fonts::read(&g).expect("fonts");
    let ctx = stage(Some(&fonts));
    ctx.fonts_mut(|f| for font in [head(26.0), FontId::proportional(17.0)] {
        for c in "Play alone, Host a game! ŁukaszĐorđeИванΑλέξης“”‘’–…".chars() { assert!(c == ' ' || f.has_glyph(&font, c), "{c}"); }
        let g = f.layout_no_wrap("HELM".into(), font.clone(), Color32::WHITE);
        assert!((g.mesh_bounds.center().y - g.size().y / 2.0).abs() < font.size * 0.12, "{font:?}: {:?} in {:?}", g.mesh_bounds, g.size());
    });
    let mut m = Maker::new(g, own);
    let mut all = vec![Of::Map, Of::SmallMap, Of::PaperMap, Of::Logo, Of::Ring, Of::Strip, Of::Circle, Of::Mist, Of::painting("default").unwrap(), Of::painting("training").unwrap()];
    for m in launcher::maps::MAPS { all.extend([Of::painting(m.id).unwrap(), Of::above(m.id).unwrap()]); }
    all.extend((0..20).map(Of::Sign));
    for of in all {
        let (p, bytes) = memory(|| m.make(&Want::new(of), [160, 100], 1.0));
        let p = p.unwrap_or_else(|| panic!("{of:?}"));
        // Something is to be seen, and it is not one even colour.
        assert!(p.pixels.iter().any(|c| *c != p.pixels[0]), "{of:?}");
        assert!(bytes < 12 << 20, "{of:?}: {bytes}");
    }
}
#[test]
fn the_real_game_changed() {
    let Some(g) = real() else { return };
    let film = std::fs::read(g.join("Flash/fonts_en.gfx")).unwrap();
    many("real letters", times() / 20, 40 << 20, |seed| {
        let f = change(&film, film.len(), seed).bytes();
        let mut fine = false;
        for n in ["SachaWynterTight", "Albertus MT"] { if let Some(font) = read::letters(&f, n).and_then(font::write) { fine = true; if chance(seed).is_multiple_of(8) { in_egui(font); } } }
        fine
    });
    let [pak, bin] = ["PAK", "BIN"].map(|e| std::fs::read(g.join(format!("Levels/shell.{e}"))).unwrap());
    let table = u32::from_le_bytes(bin[0x18..0x1c].try_into().unwrap()) as usize;
    many("real level", times() / 10, 40 << 20, |seed| {
        let (mut p, mut b) = (change(&pak, 0x1d8, seed), change(&bin, 0xac, seed));
        // Half of them in the table of what is where.
        if chance(seed).is_multiple_of(2) { p.other.clear(); for o in &mut b.other { o.0 += table; } b.other.retain(|o| o.0 < bin.len()); }
        let Some(places) = read::look_up(p, b.clone(), ["map_blue_small", "wavyclouds", "skills"].map(read::hash)) else { return false };
        places.into_iter().flatten().filter_map(|p| { let mut r = read::texture(b.clone(), p)?; r.only(0, 0..64)?; while r.row().is_some() {} Some(()) }).count() > 0
    });
    let painting = std::fs::read(g.join("Flash/loadscreen_default.dds")).unwrap();
    many("real painting", times() / 40, 8 << 20, |seed| { let Some(mut r) = read::dds(change(&painting, 128, seed), true) else { return false }; let mut n = 0; while r.row().is_some() { n += 1; } n == 768 });
}
