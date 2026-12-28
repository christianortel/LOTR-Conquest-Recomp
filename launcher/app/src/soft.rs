//! Paints what egui draws with the processor alone.
//!
//! The launcher needs no graphics driver this way and looks the same on every
//! PC, and the test pictures are made by the very code that fills the window.
//! Most of a page is flat colour, which costs next to nothing.

use egui::epaint::{ClippedPrimitive, ImageData, ImageDelta, Primitive, Vertex};
use egui::{Color32, TextureFilter, TextureId, TexturesDelta};
use std::collections::HashMap;

struct Texture {
    w: usize,
    h: usize,
    pixels: Vec<Color32>,
    smooth: bool,
}

#[derive(Default)]
pub struct Painter {
    textures: HashMap<TextureId, Texture>,
}

impl Painter {
    /// To be called before painting; `forget` comes after it.
    pub fn learn(&mut self, delta: &mut TexturesDelta) {
        for (id, changes) in delta.set.drain() { for c in &changes { self.set(id, c); } }
    }
    pub fn forget(&mut self, delta: &mut TexturesDelta) {
        for id in delta.free.drain() { self.textures.remove(&id); }
    }
    fn set(&mut self, id: TextureId, change: &ImageDelta) {
        let ImageData::Color(image) = &change.image;
        let [w, h] = image.resolution();
        match change.pos {
            None => {
                let smooth = change.options.magnification == TextureFilter::Linear;
                self.textures.insert(id, Texture { w, h, pixels: image.pixels().to_vec(), smooth });
            }
            Some([x, y]) => {
                let Some(t) = self.textures.get_mut(&id) else { return };
                for row in 0..h.min(t.h.saturating_sub(y)) {
                    let n = w.min(t.w.saturating_sub(x));
                    t.pixels[(y + row) * t.w + x..][..n].copy_from_slice(&image.pixels()[row * w..][..n]);
                }
            }
        }
    }

    /// Fills `out`, `width` pixels in a row, each 0x00RRGGBB.
    pub fn paint(&self, out: &mut [u32], width: usize, scale: f32, shapes: &[ClippedPrimitive], ground: Color32) {
        let height = out.len() / width.max(1);
        if width == 0 || height == 0 { return; }
        // One thread is quicker for a small window than starting more of them.
        let threads = if out.len() < 400_000 { 1 } else { std::thread::available_parallelism().map_or(1, |n| n.get()).min(4) };
        let rows = height.div_ceil(threads);
        std::thread::scope(|s| {
            for (n, part) in out.chunks_mut(rows * width).enumerate() {
                let mut work = move || self.band(&mut Band { top: n * rows, bottom: n * rows + part.len() / width, width, pixels: part }, scale, shapes, ground);
                if threads == 1 { work() } else { s.spawn(work); }
            }
        });
    }

    fn band(&self, band: &mut Band, scale: f32, shapes: &[ClippedPrimitive], ground: Color32) {
        band.pixels.fill(solid(ground));
        for shape in shapes {
            let r = shape.clip_rect;
            let whole = |v: f32| (v * scale).round().max(0.0) as usize;
            let clip = Clip {
                left: whole(r.min.x).min(band.width), right: whole(r.max.x).min(band.width),
                top: whole(r.min.y).max(band.top), bottom: whole(r.max.y).min(band.bottom),
            };
            if clip.left >= clip.right || clip.top >= clip.bottom { continue; }
            let Primitive::Mesh(mesh) = &shape.primitive else { continue };
            let Some(texture) = self.textures.get(&mesh.texture_id) else { continue };
            for t in mesh.indices.chunks_exact(3) {
                triangle(band, &clip, texture, scale, [t[0], t[1], t[2]].map(|i| &mesh.vertices[i as usize]));
            }
        }
    }
}

/// Some rows of the picture.
struct Band<'a> {
    top: usize,
    bottom: usize,
    width: usize,
    pixels: &'a mut [u32],
}
struct Clip {
    left: usize,
    right: usize,
    top: usize,
    bottom: usize,
}

fn solid(c: Color32) -> u32 {
    (c.r() as u32) << 16 | (c.g() as u32) << 8 | c.b() as u32
}
/// `c` is multiplied by its own opacity already, as all of egui's colours.
fn over(under: u32, c: [u32; 4]) -> u32 {
    let rest = 255 - c[3];
    let mix = |shift: u32, top: u32| {
        let v = (under >> shift & 255) * rest + 127;
        // Exact division by 255 for this range.
        (top + ((v + (v >> 8) + 1) >> 8)).min(255) << shift
    };
    mix(16, c[0]) | mix(8, c[1]) | mix(0, c[2])
}

/// Where the edge from `a` to `b` crosses the middle of a row. Both triangles
/// at an edge get the same number, so no pixel is painted twice or left out.
fn crossing(a: (f32, f32), b: (f32, f32), y: f32) -> f32 {
    let (a, b) = if (a.1, a.0) <= (b.1, b.0) { (a, b) } else { (b, a) };
    a.0 + (b.0 - a.0) * ((y - a.1) / (b.1 - a.1))
}

fn triangle(band: &mut Band, clip: &Clip, texture: &Texture, scale: f32, v: [&Vertex; 3]) {
    let p = v.map(|v| (v.pos.x * scale, v.pos.y * scale));
    let (low, high) = (p[0].1.min(p[1].1).min(p[2].1), p[0].1.max(p[1].1).max(p[2].1));
    // Rows and columns count if their middle is inside.
    let first = ((low - 0.5).ceil().max(0.0) as usize).max(clip.top);
    let last = ((high - 0.5).ceil().max(0.0) as usize).min(clip.bottom);
    if first >= last { return; }
    let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
    if area == 0.0 || !area.is_finite() { return; }

    let one_colour = v[0].color == v[1].color && v[1].color == v[2].color;
    let one_texel = v[0].uv == v[1].uv && v[1].uv == v[2].uv;
    let tint = |v: &Vertex| [v.color.r(), v.color.g(), v.color.b(), v.color.a()].map(|c| c as f32);
    let flat = (one_colour && one_texel).then(|| {
        let t = texture.at(v[0].uv.x, v[0].uv.y);
        std::array::from_fn::<u32, 4, _>(|i| (t[i] * tint(v[0])[i] / 255.0 + 0.5) as u32)
    });
    if flat.is_some_and(|c| c == [0; 4]) { return; }

    // Every value changes evenly over the triangle: colour, then the place in the texture.
    let values = v.map(|v| { let c = tint(v); [c[0], c[1], c[2], c[3], v.uv.x, v.uv.y] });
    let along = |i: usize| {
        let (a, b, c) = (values[0][i], values[1][i], values[2][i]);
        let dx = ((b - a) * (p[2].1 - p[0].1) - (c - a) * (p[1].1 - p[0].1)) / area;
        let dy = ((c - a) * (p[1].0 - p[0].0) - (b - a) * (p[2].0 - p[0].0)) / area;
        (dx, dy)
    };
    let slopes: [(f32, f32); 6] = if flat.is_some() { [(0.0, 0.0); 6] } else { std::array::from_fn(along) };

    // Letters and pictures of the battlefields: one texel for each pixel, in one colour.
    let exact = one_colour && !one_texel && (slopes[4].0 * texture.w as f32 - 1.0).abs() < 1e-4 && (slopes[5].0 * texture.h as f32).abs() < 1e-5;
    let whole = tint(v[0]).map(|c| c as u32);
    let white = whole == [255; 4];

    for y in first..last {
        let middle = y as f32 + 0.5;
        let (mut left, mut right) = (f32::INFINITY, f32::NEG_INFINITY);
        for (a, b) in [(p[0], p[1]), (p[1], p[2]), (p[2], p[0])] {
            if (a.1 <= middle) == (b.1 <= middle) { continue; }
            let x = crossing(a, b, middle);
            left = left.min(x);
            right = right.max(x);
        }
        let from = ((left - 0.5).ceil().max(0.0) as usize).max(clip.left);
        let to = ((right - 0.5).ceil().max(0.0) as usize).min(clip.right);
        if from >= to { continue; }
        let row = &mut band.pixels[(y - band.top) * band.width..][from..to];
        if let Some(c) = flat {
            if c[3] == 255 { row.fill(c[0] << 16 | c[1] << 8 | c[2]) } else { for d in row { *d = over(*d, c); } }
            continue;
        }
        let start = (from as f32 + 0.5 - p[0].0, middle - p[0].1);
        let mut now: [f32; 6] = std::array::from_fn(|i| values[0][i] + slopes[i].0 * start.0 + slopes[i].1 * start.1);
        if let Some(texels) = exact.then(|| texture.straight(now[4], now[5], row.len())).flatten() {
            for (d, t) in row.iter_mut().zip(texels) {
                if t.a() == 255 && white { *d = solid(*t); }
                else if t.a() > 0 || t.r() > 0 { *d = over(*d, std::array::from_fn(|i| (t[i] as u32 * whole[i] + 127) / 255)); }
            }
            continue;
        }
        for d in row {
            let t = if one_texel { [255.0; 4] } else { texture.at(now[4], now[5]) };
            if t[3] > 0.0 || t[0] > 0.0 {
                let c = std::array::from_fn(|i| (t[i] * now[i].clamp(0.0, 255.0) / 255.0 + 0.5) as u32);
                *d = over(*d, c);
            }
            for i in 0..6 { now[i] += slopes[i].0; }
        }
    }
}

impl Texture {
    /// The texels from here to the right, if this is the middle of one of them.
    fn straight(&self, u: f32, v: f32, many: usize) -> Option<&[Color32]> {
        let (x, y) = (u * self.w as f32 - 0.5, v * self.h as f32 - 0.5);
        let (left, top) = (x.round(), y.round());
        if (x - left).abs() > 0.02 || (y - top).abs() > 0.02 || left < 0.0 || top < 0.0 || top as usize >= self.h || left as usize + many > self.w { return None; }
        self.pixels.get(top as usize * self.w + left as usize..)?.get(..many)
    }
    fn at(&self, u: f32, v: f32) -> [f32; 4] {
        let get = |x: isize, y: isize| {
            let c = self.pixels[y.clamp(0, self.h as isize - 1) as usize * self.w + x.clamp(0, self.w as isize - 1) as usize];
            [c.r(), c.g(), c.b(), c.a()].map(|c| c as f32)
        };
        let (x, y) = (u * self.w as f32, v * self.h as f32);
        if !self.smooth { return get(x.floor() as isize, y.floor() as isize); }
        let (x, y) = (x - 0.5, y - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = (x - left, y - top);
        // Letters lie exactly on the pixels.
        if fx < 0.004 && fy < 0.004 { return get(left as isize, top as isize); }
        let (l, t) = (left as isize, top as isize);
        let (a, b, c, d) = (get(l, t), get(l + 1, t), get(l, t + 1), get(l + 1, t + 1));
        std::array::from_fn(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mixes_like_the_exact_sum() {
        for under in 0..256u32 {
            for a in 0..256u32 {
                let exact = (a as f64 + under as f64 * (255 - a) as f64 / 255.0).round() as i64;
                let got = over(under, [0, 0, a, a]) as i64;
                assert!((got - exact).abs() <= 1, "{under} under {a}: {got}, exactly {exact}");
            }
        }
    }

    /// A picture in its own size comes out as it is, and a tinted one darker.
    #[test]
    fn a_picture_in_its_own_size() {
        let mut p = Painter::default();
        let pixels: Vec<Color32> = (0..40 * 30).map(|i| Color32::from_rgb((i % 40 * 6) as u8, (i / 40 * 8) as u8, 77)).collect();
        p.textures.insert(TextureId::default(), Texture { w: 40, h: 30, pixels: pixels.clone(), smooth: true });
        for (tint, part) in [(255, 1), (128, 2)] {
            let mut mesh = egui::Mesh::default();
            mesh.add_rect_with_uv(egui::Rect::from_min_size(egui::pos2(5.0, 7.0), egui::vec2(40.0, 30.0)), egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), Color32::from_gray(tint));
            let shapes = [ClippedPrimitive { clip_rect: egui::Rect::EVERYTHING, primitive: Primitive::Mesh(mesh) }];
            let mut out = vec![0; 64 * 64];
            p.paint(&mut out, 64, 1.0, &shapes, Color32::BLACK);
            for (i, c) in pixels.iter().enumerate() {
                let got = out[(7 + i / 40) * 64 + 5 + i % 40];
                for (shift, v) in [(16, c.r()), (8, c.g()), (0, c.b())] { assert!((got >> shift & 255).abs_diff(v as u32 / part) <= 1, "{i}"); }
            }
            assert_eq!(out.iter().filter(|&&c| c != 0).count(), 1200);
        }
    }

    /// A fan of half transparent triangles must not show its inner edges.
    #[test]
    fn no_seams_between_triangles() {
        let mut p = Painter::default();
        p.textures.insert(TextureId::default(), Texture { w: 1, h: 1, pixels: vec![Color32::WHITE], smooth: true });
        let mut mesh = egui::Mesh::default();
        let around = [(3.3, 2.1), (40.7, 5.9), (57.2, 33.3), (29.9, 58.8), (4.4, 41.0)];
        mesh.colored_vertex(egui::pos2(27.1, 28.3), Color32::from_rgba_premultiplied(100, 0, 0, 128));
        for (x, y) in around { mesh.colored_vertex(egui::pos2(x, y), Color32::from_rgba_premultiplied(100, 0, 0, 128)); }
        for i in 0..5 { mesh.add_triangle(0, 1 + i, 1 + (i + 1) % 5); }
        let shapes = [ClippedPrimitive { clip_rect: egui::Rect::EVERYTHING, primitive: Primitive::Mesh(mesh) }];
        let mut out = vec![0; 64 * 64];
        p.paint(&mut out, 64, 1.0, &shapes, Color32::BLACK);
        let mut seen: Vec<u32> = out.clone();
        seen.sort();
        seen.dedup();
        assert_eq!(seen, [0, 100 << 16], "only the ground and one layer");
        assert!(out.iter().filter(|&&c| c != 0).count() > 1500);
    }
}
