//! The launcher's own signs, all drawn for it: thin lines on a square of 22
//! units (the tower: 26), in white, coloured when they are painted. Paintings,
//! maps and letters are the game's and come from `game_art`.

use egui::{Color32, ColorImage, Context, Pos2, Rect, TextureHandle, Vec2};
use std::collections::HashMap;
use vello_cpu::kurbo::{Affine, BezPath, Stroke};
use vello_cpu::{Pixmap, RenderContext, Resources};

/// Side of the square, filled outline, drawn lines with their width.
struct Picture(f64, &'static str, &'static [(f64, &'static str)]);

const TOWER: &str = "M3 1h5v4h3V1h4v4h3V1h5v9l-3 2v13h-4v-5q0-3-3-3t-3 3v5H6V12L3 10z";

fn picture(name: &str) -> Picture {
    match name {
        "tower" => Picture(26.0, TOWER, &[]),
        "shield" => Picture(22.0, "M3 2h16v10q0 6-8 8.500q-8-2.500-8-8.500z", &[]),
        "ok" => Picture(22.0, "", &[(2.2, "M3 12l5.500 5.500L19.500 5")]),
        "warn" => Picture(22.0, "", &[(1.9, "M11 2.500L20.500 19h-19zM11 8.500v5M11 15.600v1.300")]),
        "bad" => Picture(22.0, "", &[(2.2, "M4.500 4.500l13 13M17.500 4.500l-13 13")]),
        "note" => Picture(22.0, "", &[(1.9, "M2 11a9 9 0 1 0 18 0a9 9 0 1 0-18 0zM11 10v6M11 6v1.700")]),
        "pen" => Picture(14.0, "", &[(1.4, "M2 12l1-3.500L9.500 2 12 4.500 5.500 11z")]),
        "copy" => Picture(22.0, "", &[(1.9, "M7 7h12v13H7zM4 15.500V2.500h11.500")]),
        "down" => Picture(14.0, "", &[(1.8, "M2.500 4.800L7 9.300l4.500-4.500")]),
        "minus" => Picture(14.0, "", &[(1.8, "M1.500 7h11")]),
        "plus" => Picture(14.0, "", &[(1.8, "M1.500 7h11M7 1.500v11")]),
        _ => Picture(22.0, "", &[]),
    }
}

/// Opacity of each pixel of a picture, `side` pixels wide and high.
pub fn outline(name: &str, side: u16) -> Vec<u8> {
    let Picture(units, fill, lines) = picture(name);
    let mut c = RenderContext::new(side, side);
    let scale = side as f64 / units;
    c.set_transform(Affine::scale(scale));
    c.set_paint(vello_cpu::color::palette::css::WHITE);
    let path = |d: &str| BezPath::from_svg(d).unwrap_or_default();
    if !fill.is_empty() { c.fill_path(&path(fill)); }
    for (width, line) in lines {
        c.set_stroke(Stroke::new(*width));
        c.stroke_path(&path(line));
    }
    c.flush();
    let mut target = Pixmap::new(side, side);
    c.render(&mut target, &mut Resources::new());
    target.data().iter().map(|p| p.a).collect()
}

/// The golden tower on the dark ground with a thin golden edge, as red, green,
/// blue and opacity of each pixel.
pub fn icon(side: u32) -> Vec<u8> {
    let tower = outline("tower", side as u16);
    let edge = (side / 32).max(1);
    (0..side * side).flat_map(|n| {
        let (x, y) = (n % side, n / side);
        let near = x.min(y).min(side - 1 - x).min(side - 1 - y);
        let down = y as f32 / side as f32;
        let ground = if near < edge { crate::theme::ROW_EDGE } else { Color32::from_rgb(0x2b, 0x2e, 0x35).lerp_to_gamma(crate::theme::GROUND, down) };
        let gold = crate::theme::GOLD_LIGHT.lerp_to_gamma(crate::theme::ROW_EDGE, (down * 1.3 - 0.1).clamp(0.0, 1.0));
        let c = ground.lerp_to_gamma(gold, inner(&tower, side, x as f32 + 0.5, y as f32 + 0.5));
        [c.r(), c.g(), c.b(), 255]
    }).collect()
}
/// Opacity of a picture made a little smaller, at a pixel's middle.
fn inner(all: &[u8], side: u32, x: f32, y: f32) -> f32 {
    let half = side as f32 / 2.0;
    let at = |v: f32| (v - half) * 1.12 + half;
    let one = |x: f32, y: f32| if x < 0.0 || y < 0.0 || x >= side as f32 || y >= side as f32 { 0.0 } else { all[(y as u32 * side + x as u32) as usize] as f32 / 255.0 };
    let (x, y) = (at(x), at(y));
    [(-0.3, -0.3), (0.3, -0.3), (-0.3, 0.3), (0.3, 0.3)].into_iter().map(|d| one(x + d.0, y + d.1)).sum::<f32>() / 4.0
}

/// Every picture in every size shown so far.
#[derive(Default)]
pub struct Art(HashMap<(String, u16), TextureHandle>);

impl Art {
    /// `side` in points; the picture always has the screen's own pixels.
    pub fn paint(&mut self, painter: &egui::Painter, name: &str, middle: Pos2, side: f32, colour: Color32) {
        let ctx: &Context = painter.ctx();
        let scale = ctx.pixels_per_point();
        let pixels = (side * scale).round().clamp(1.0, 2000.0) as u16;
        let texture = self.0.entry((name.to_string(), pixels)).or_insert_with(|| {
            let image = ColorImage::new([pixels as usize; 2], outline(name, pixels).into_iter().map(Color32::from_white_alpha).collect());
            ctx.load_texture(name, image, egui::TextureOptions::LINEAR)
        });
        // On whole pixels, else it gets blurry.
        let corner = (middle - Vec2::splat(side / 2.0)).to_vec2() * scale;
        let corner = (corner.round() / scale).to_pos2();
        let at = Rect::from_min_size(corner, Vec2::splat(pixels as f32 / scale));
        painter.image(texture.id(), at, Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)), colour);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_sign_has_a_picture() {
        for name in ["tower", "shield", "ok", "warn", "bad", "note", "pen", "copy", "down", "minus", "plus"] {
            let filled = super::outline(name, 48).iter().filter(|&&a| a > 128).count();
            assert!(filled > 100, "{name}: {filled} pixels");
        }
    }
}
