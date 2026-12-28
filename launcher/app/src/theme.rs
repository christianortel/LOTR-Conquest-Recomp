//! Colours, letters and egui's own parts in the launcher's look: that of the
//! game's menus. Dark plates between silver lines, gold for what is chosen, and
//! no round corner and no bold letter anywhere.

use crate::game_art::{draw::rgb, font};
use egui::epaint::text::FontData;
use egui::{Color32, Context, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
use std::sync::Arc;

/// Behind everything.
pub const GROUND: Color32 = rgb(0x0c0c10);
/// Every dark layer over a painting, and the plates.
pub const SHADE: Color32 = rgb(0x08080b);
/// Fields and the box of the invite.
pub const WELL: Color32 = rgb(0x050507);
/// An open list, and what is under the pointer in it.
pub const LIST: Color32 = rgb(0x0e0e12);
pub const LIST_OVER: Color32 = rgb(0x303138);
/// The band of a button: usual, and pressed or not to be used.
pub const GREY: Color32 = rgb(0x44454b);
pub const GREY_LOW: Color32 = rgb(0x1c1d21);
/// The band of the one main button: usual, under the pointer, pressed.
pub const BAND: Color32 = rgb(0x84702f);
pub const BAND_OVER: Color32 = rgb(0x887230);
pub const BAND_LOW: Color32 = rgb(0x54481f);
/// The band behind what is chosen among several, and the frame of a chosen mode.
pub const ROW: Color32 = rgb(0x7c6b33);
pub const ROW_EDGE: Color32 = rgb(0xb8973c);
pub const GOLD: Color32 = rgb(0xecc344);
/// The middle of a gold line.
pub const GOLD_LIGHT: Color32 = rgb(0xfff3bd);
/// Large words that glow.
pub const GOLD_HIGH: Color32 = rgb(0xffd84a);
/// Gold words that are pressed.
pub const GOLD_LOW: Color32 = rgb(0xcdac50);
/// Lines and frames.
pub const SILVER: Color32 = rgb(0xb9bcc0);
pub const SILVER_LIGHT: Color32 = rgb(0xd8dadc);
pub const EDGE: Color32 = rgb(0x9a9da2);
pub const EDGE_LOW: Color32 = rgb(0x6c6f74);
pub const TEXT: Color32 = rgb(0xf4f1e8);
pub const DIM: Color32 = rgb(0xcfcabd);
pub const OFF: Color32 = rgb(0xaeaaa0);
/// How things stand; always with a sign beside it.
pub const GOOD: Color32 = rgb(0x8fd0b8);
pub const WARN: Color32 = rgb(0xf0d27a);
pub const BAD: Color32 = rgb(0xf0a093);

/// A colour that lets through what is behind it; a `share` of 1 is opaque.
pub fn thin(c: Color32, share: f32) -> Color32 { c.gamma_multiply(share) }

/// For all texts.
pub fn body(size: f32) -> FontId { FontId::new(size, FontFamily::Proportional) }
/// Only for titles and main buttons: its letters are very wide.
pub fn head(size: f32) -> FontId { FontId::new(size, FontFamily::Name("head".into())) }
pub fn mono(size: f32) -> FontId { FontId::new(size, FontFamily::Monospace) }

pub fn set(ctx: &Context) {
    // The game's own letters come later, see `game_art`.
    ctx.set_fonts(font::definitions(None));
    ctx.set_theme(egui::Theme::Dark);
    // A page is laid out again before it is seen if a height was not known before.
    ctx.options_mut(|o| o.max_passes = std::num::NonZeroUsize::new(3).unwrap_or(o.max_passes));
    ctx.global_style_mut(|s| {
        s.text_styles = [(TextStyle::Body, body(16.0)), (TextStyle::Button, body(17.0)), (TextStyle::Heading, head(28.0)), (TextStyle::Small, body(14.5)), (TextStyle::Monospace, mono(15.0))].into();
        s.spacing.item_spacing = egui::vec2(12.0, 12.0);
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.override_text_color = Some(TEXT);
        v.panel_fill = GROUND;
        v.window_fill = GROUND;
        v.window_stroke = Stroke::new(1.0, EDGE);
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        v.popup_shadow = egui::Shadow::NONE;
        v.text_edit_bg_color = Some(WELL);
        v.extreme_bg_color = WELL;
        v.selection.bg_fill = BAND_LOW;
        v.selection.stroke = Stroke::new(2.0, GOLD);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::ZERO;
            w.bg_stroke = Stroke::new(1.0, EDGE);
            w.fg_stroke = Stroke::new(1.0, TEXT);
            w.bg_fill = GREY;
            w.weak_bg_fill = GROUND;
            w.expansion = 0.0;
        }
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, Color32::WHITE);
    });
}

/// Finds a font of Windows for letters the others lack, such as those of a
/// Japanese folder name. The files are big, so only when one is needed.
pub fn other_letters(ctx: &Context, text: &str) {
    let known = egui::Id::unique("other letters");
    if text.chars().all(|c| (c as u32) < 0x1100) || ctx.data(|d| d.get_temp::<bool>(known)).is_some() { return; }
    ctx.data_mut(|d| d.insert_temp(known, true));
    use egui::epaint::text::{FallbackRequest, FontInsert};
    ctx.add_font_provider(Arc::new(|r: &FallbackRequest<'_>| -> Option<FontInsert> {
        let c = r.cluster.chars().next()? as u32;
        let file = match c {
            0x1100..=0x11ff | 0xac00..=0xd7af => "malgun.ttf",
            0x3040..=0x30ff => "YuGothM.ttc",
            0x2e80..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef | 0x20000..=0x3ffff => "msyh.ttc",
            _ => return None,
        };
        let folder = std::env::var_os("WINDIR").map(std::path::PathBuf::from)?.join("Fonts");
        let bytes = std::fs::read(folder.join(file)).ok()?;
        Some(FontInsert::new(file, FontData::from_owned(bytes), vec![]))
    }));
}
