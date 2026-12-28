//! The launcher's window, drawn into memory: its words and its picture.

use egui::{Rect, Shape, vec2};
use launcher::app::App;
use launcher::{pages, soft, theme};
use std::path::Path;
use std::time::Instant;

const SIZE: egui::Vec2 = vec2(1160.0, 744.0);

pub struct Screen { ctx: egui::Context, painter: soft::Painter, start: Instant }
impl Screen {
    pub fn new() -> Self {
        let ctx = egui::Context::default();
        theme::set(&ctx);
        Self { ctx, painter: soft::Painter::default(), start: Instant::now() }
    }
    pub fn show(&mut self, app: &mut App) -> egui::FullOutput {
        let mut input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Default::default(), SIZE)),
            time: Some(self.start.elapsed().as_secs_f64()),
            focused: true,
            max_texture_side: Some(4096),
            ..Default::default()
        };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(1.0);
        let mut out = self.ctx.run_ui(input, |ui| pages::show(app, ui));
        self.painter.learn(&mut out.textures_delta);
        out
    }
    /// Each output of `show` ends here or in `picture`.
    pub fn forget(&mut self, mut out: egui::FullOutput) { self.painter.forget(&mut out.textures_delta); }
    pub fn picture(&mut self, mut out: egui::FullOutput, file: &Path) {
        let (w, h) = (SIZE.x as usize, SIZE.y as usize);
        let mut pixels = vec![0u32; w * h];
        let shapes = self.ctx.tessellate(std::mem::take(&mut out.shapes), out.pixels_per_point);
        self.painter.paint(&mut pixels, w, out.pixels_per_point, &shapes, theme::GROUND);
        self.forget(out);
        let Ok(file) = std::fs::File::create(file) else { return };
        let mut png = png::Encoder::new(std::io::BufWriter::new(file), w as u32, h as u32);
        png.set_color(png::ColorType::Rgb);
        png.set_depth(png::BitDepth::Eight);
        let bytes: Vec<u8> = pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        let _ = png.write_header().and_then(|mut w| w.write_image_data(&bytes));
    }
}

/// All texts between the window's head and foot, from top to bottom.
pub fn words(out: &egui::FullOutput) -> String {
    fn texts(shape: &Shape, all: &mut Vec<(i32, i32, String)>) {
        match shape {
            Shape::Text(t) if !t.galley.text().trim().is_empty() => all.push((t.pos.y as i32, t.pos.x as i32, t.galley.text().replace('\n', " "))),
            Shape::Vec(v) => v.iter().for_each(|s| texts(s, all)),
            _ => {}
        }
    }
    let mut all = vec![];
    for s in &out.shapes { texts(&s.shape, &mut all); }
    all.retain(|t| t.0 > 64 && t.0 < SIZE.y as i32 - 42);
    all.sort();
    all.into_iter().map(|t| t.2).collect::<Vec<_>>().join(" | ")
}
