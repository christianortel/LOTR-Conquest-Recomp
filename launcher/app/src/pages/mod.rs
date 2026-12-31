//! The pages. `show` draws the frame around them: the picture behind, name, tabs
//! and the last line.

mod more;
mod play;
mod start;

use crate::app::{App, Dialog, Page, Section};
use crate::files::Verdict;
use crate::game_art::{Of, Shade, Tone, Want, draw};
use crate::parts::*;
use crate::theme::*;
use crate::update::Step;
use egui::accesskit::Role;
use egui::{Align, Color32, Frame, Id, Key, Layout, Margin, Rect, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};

/// Wider than this a page gets no better, only longer lines.
const WIDEST: f32 = 1124.0;
/// Wide enough for two plates beside each other.
const TWO: f32 = 940.0;
const HEAD: f32 = 64.0;
const FOOT: f32 = 38.0;

pub fn show(app: &mut App, ui: &mut Ui) {
    let ctx = ui.ctx().clone();
    watch_keys(&ctx);
    use_art(&app.art);
    // Each page starts at its top and with nothing chosen.
    let here = format!("{:?}", app.page);
    let id = Id::unique("page shown before");
    let new = ctx.data(|d| d.get_temp::<String>(id).as_deref() != Some(&here));
    // The game's letters come with a page, not while somebody reads one. Only where
    // the game has just been found they come at once.
    if (new || app.page == Page::Files) && app.art.letters(&ctx) { ctx.request_discard("other letters"); return; }
    if new { ctx.data_mut(|d| d.insert_temp(id, here.clone())); }
    // An open list takes Esc for itself, and is closed when the page has been drawn.
    let list_open = egui::Popup::is_any_open(&ctx);
    if let Some(r) = &app.files { other_letters(&ctx, &r.folder.to_string_lossy()); }
    if let Some(l) = &app.look { other_letters(&ctx, &l.place.lock().unwrap().to_string_lossy()); }
    let framed = !app.first;
    let screen = ui.max_rect();
    behind(app, ui, screen);
    let side = ((screen.width() - WIDEST) / 2.0).max(if screen.width() < 700.0 { 18.0 } else { 28.0 });

    let head = Rect::from_min_max(screen.min, pos2(screen.right(), screen.top() + HEAD));
    thread(ui.painter(), head.x_range(), head.bottom() - 1.0, 0.6);
    ui.scope_builder(egui::UiBuilder::new().max_rect(head.shrink2(vec2(side, 0.0))), |ui| header(app, ui, framed));

    let last = if framed && screen.height() > 480.0 { FOOT } else { 0.0 };
    if last > 0.0 {
        let foot = Rect::from_min_max(pos2(screen.left(), screen.bottom() - last), screen.max);
        ui.painter().rect_filled(foot, 0, thin(SHADE, 0.69));
        thread(ui.painter(), foot.x_range(), foot.top(), 0.6);
        ui.scope_builder(egui::UiBuilder::new().max_rect(foot.shrink2(vec2(side, 0.0))), |ui| footer(app, ui));
    }

    let page = Rect::from_min_max(pos2(screen.left(), head.bottom()), pos2(screen.right(), screen.bottom() - last));
    // The parts of the settings count as one page here, so that the keyboard stays at the one it has chosen.
    let same = if matches!(app.page, Page::Settings(_)) { "Settings" } else { here.as_str() };
    ui.scope_builder(egui::UiBuilder::new().max_rect(page).id_salt(same), |ui| {
        // Inside its margin, so that the page has the same width with and without it.
        scrolled(ui, "page", page.height(), -side / 2.0, new, |ui| {
            read_keys(ui, page.height());
            let place = Rect::from_min_size(ui.cursor().min + vec2(side, 0.0), vec2(page.width() - 2.0 * side, page.height()));
            ui.scope_builder(egui::UiBuilder::new().max_rect(place), |ui| {
                ui.spacing_mut().item_spacing = vec2(12.0, 14.0);
                content(app, ui, new, place);
            });
        });
    });
    dialog(app, &ctx);
    if ctx.input(|i| i.key_pressed(Key::Escape)) && app.dialog.is_none() && !list_open && !egui::Popup::is_any_open(&ctx) && !ctx.text_edit_focused() { back(app); }
}

// ---- the picture behind ----

/// The painting of the battle, Sauron or the map of Middle-earth, over the whole
/// window. What makes it dark enough for the words is already in the picture.
fn behind(app: &mut App, ui: &Ui, screen: Rect) {
    ui.painter().rect_filled(screen, 0, GROUND);
    let (want, art) = (picture_behind(app, screen.size()), app.art.clone());
    app.backdrop.show(ui.painter(), &art, screen, &want);
}
/// A painting from edge to edge. A very wide window shows only a strip of it:
/// there `eye` tells its height, 0 for the upper end and 1 for the lower.
fn over_all(of: Of, size: Vec2, at: f32, eye: f32) -> Want {
    if size.x > size.y * 2.3 { Want::fill(of, size, eye) } else { Want::behind(of, size, 1.176, at) }
}
/// Where the eye goes first in the painting of a battlefield.
fn eye_of(level: &str) -> f32 {
    match level { "Helm'sDeep" => 0.18, "Minas_Morgul" => 0.2, "Weathertop" => 0.2, "Shire" => 0.62, "MinasTirith_Top" => 0.5, _ => 0.4 }
}
/// In a large window less of the painting lies under dark layers. What was right
/// in the small one is too bright there, and a white sky blinds.
fn light_behind(level: &str, size: Vec2) -> f32 {
    // Close to the tower less light is enough, or its stones become one flat grey.
    let small = if level == "Helm'sDeep" { 1.25 } else { light_of(level) };
    let large = match level { "Helm'sDeep" => 1.15, "Moria" => 1.5, "Shire" => 1.0, "Rivendell" => 0.75, "Isengard" | "PelennorFields" | "Weathertop" => 0.82, "Osgiliath" => 0.92, _ => small };
    egui::lerp(small..=large, ((size.y - 760.0) / 280.0).clamp(0.0, 1.0))
}
/// How dark the painting is behind the words at the top of a game's page: three lines
/// below the name of the place are still readable over a white tower.
const GAME_TOP: [(f32, f32); 4] = [(0.0, 0.94), (120.0, 0.78), (300.0, 0.76), (384.0, 0.0)];
fn picture_behind(app: &App, size: Vec2) -> Want {
    let bottom = |w: Want| w.shade(Shade::down(SHADE, &[(-340.0, 0.0), (-230.0, 0.72), (-160.0, 0.91), (-60.0, 0.98)]));
    // Where the page scrolls, words can stand anywhere.
    let low = size.x < TWO + 56.0 || size.y < 560.0;
    let all_dark = |w: Want| w.shade(Shade::down(SHADE, &[(0.0, 0.94), (64.0, 0.80), (120.0, 0.76)]));
    let battle = match app.page {
        Page::Host => Some(app.map().id),
        Page::Hosted => app.hosted.as_ref().map(|h| h.battle.map.as_str()),
        Page::Visit => app.visited.as_ref().map(|v| v.found.as_ref().map_or("", |f| f.battle.map.as_str())),
        _ => None,
    };
    if let Some(level) = battle && let Some(of) = Of::painting(level) {
        // In the window that opens the part to the right of the middle lies under the
        // plate. A wider one shows it, and the painting's right end is black.
        let at = egui::lerp(1.0..=0.5, ((size.x - 1240.0) / 300.0).clamp(0.0, 1.0));
        let w = over_all(of, size, at, eye_of(level)).tone(Tone::Light(light_behind(level, size)));
        if low { return all_dark(w); }
        // Dark as far down as the words go, and then softer the more room there is.
        let soft = (size.y - 760.0).max(0.0) * 0.6;
        // Below this width the kinds of battle take two rows, and the words stand lower.
        let more = if size.x < 1070.0 { 82.0 } else { 0.0 };
        let top = if app.page == Page::Host { [(0.0, 0.94), (120.0, 0.77), (232.0 + more, 0.74), (310.0 + more + soft, 0.0)] } else { GAME_TOP.map(|(y, a)| (if a == 0.0 { y + soft } else { y }, a)) };
        return bottom(w.shade(Shade::down(SHADE, &top)));
    }
    if battle.is_some() || matches!(app.page, Page::Home | Page::Files | Page::Name) {
        let w = over_all(Of::Painting("default"), size, 0.5, 0.35);
        if low && app.page != Page::Home { return all_dark(w); }
        // The host has not chosen a battle yet: the words stand as on the page of a battle.
        if battle.is_some() { return bottom(w.shade(Shade::down(SHADE, &GAME_TOP))); }
        return bottom(w.shade(Shade::down(SHADE, &[(0.0, 0.93), (64.0, 0.69), (210.0, 0.0)])));
    }
    let large = (size.x / 1180.0).max(size.y / 760.0).max(1.0);
    let w = Want::cut(Of::Map, size, 1870.0 * large, vec2(330.0, 330.0) * large);
    if low { return all_dark(w).shade(Shade::down(SHADE, &[(0.0, 0.35)])); }
    w.shade(Shade::down(SHADE, &[(0.0, 0.96), (64.0, 0.88), (112.0, 0.72), (200.0, 0.28), (-200.0, 0.28), (-40.0, 0.88)]))
}

/// Esc leads one page back.
fn back(app: &mut App) {
    match app.page {
        Page::Host if app.form.see_rules => app.form.see_rules = false,
        Page::HelpWith(_) => app.go(Page::Help),
        Page::Report => more::leave_report(app),
        Page::Host | Page::Join | Page::Settings(_) | Page::Help => app.go_home(),
        Page::Name if !app.first => app.go_home(),
        _ => {}
    }
}

/// `place` is the room between head and foot; a page may be higher.
fn content(app: &mut App, ui: &mut Ui, new: bool, place: Rect) {
    match app.page {
        Page::Files => start::files(app, ui, place),
        Page::Name => start::name(app, ui, new, place),
        Page::Home => start::home(app, ui, place),
        Page::Host => play::host(app, ui, place),
        Page::Hosted => play::hosted(app, ui, place),
        Page::Join => play::join(app, ui, new, place),
        Page::Visit => play::visit(app, ui, place),
        Page::Settings(s) => more::settings(app, ui, s, new, place),
        Page::Help => more::help(app, ui),
        Page::HelpWith(t) => more::help_with(app, ui, t),
        Page::Report => more::report(app, ui),
    }
}

/// A page that is one plate of text. It lies beside Sauron, in the middle of its
/// room if it is low.
fn beside(ui: &mut Ui, place: Rect, name: &str, content: impl FnOnce(&mut Ui)) {
    let two = place.width() >= TWO;
    let width = if two { 640.0 } else { place.width() };
    let high = known(ui, name, 400.0);
    let least = if two { 20.0 } else { 12.0 };
    let top = place.top() + ((place.height() - high) * 0.42).max(least);
    let (_, plate) = PLATE.at(ui, Rect::from_min_size(pos2(place.right() - width, top), vec2(width, 0.0)), |ui, _| content(ui));
    learn(ui, name, plate.height());
    end(ui, place, plate.bottom() + least);
}
/// The page reaches at least down to here.
fn end(ui: &mut Ui, place: Rect, bottom: f32) {
    ui.allocate_rect(Rect::from_min_max(place.min, pos2(place.right(), bottom.max(place.bottom()))), Sense::hover());
}

// ---- head and foot ----

fn header(app: &mut App, ui: &mut Ui, framed: bool) {
    ui.spacing_mut().item_spacing.x = 0.0;
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        let whole = ui.available_width();
        // In the smallest window only the sign is left of the name.
        // Beside the long tab of a running game the name of the player needs the room.
        let word = if framed && whole < if app.home_page() == Page::Home { 700.0 } else { 860.0 } { "" } else { "Conquest Rust" };
        let galley = ui.painter().layout_no_wrap(word.into(), head(20.0), TEXT);
        let (rect, _) = ui.allocate_exact_size(vec2(42.0 + galley.size().x, 40.0), Sense::hover());
        picture(ui.painter(), "tower", rect.left_center() + vec2(12.0, 0.0), 26.0, GOLD);
        ui.painter().galley(pos2(rect.left() + 42.0, rect.center().y - galley.size().y / 2.0), galley, TEXT);
        if !framed { return; }
        let narrow = whole < 900.0;
        let name = app.name();
        let first = match app.home_page() { Page::Hosted => "Your game", Page::Visit => "Current game", _ => "Home" };
        let all = [
            (first, Page::Home, matches!(app.page, Page::Home | Page::Files | Page::Hosted | Page::Visit)),
            ("Settings", Page::Settings(Section::Display), matches!(app.page, Page::Settings(_))),
            ("Help", Page::Help, matches!(app.page, Page::Help | Page::HelpWith(_) | Page::Report)),
        ];
        // A very wide name gives way to the tabs, and they get smaller in a narrow window.
        let left = ui.available_width();
        let lay = |size: f32| all.map(|t| ui.painter().layout_no_wrap(t.0.into(), head(size), Color32::PLACEHOLDER));
        let sizes = [(16.5, 20.0), (16.5, 15.0), (16.5, 11.0), (15.0, 9.0), (14.0, 6.0)];
        let wide = |s: &(f32, f32)| lay(s.0).iter().map(|g| g.size().x + 2.0 * s.1).sum::<f32>();
        let (size, pad) = sizes.into_iter().find(|s| wide(s) + if narrow { 100.0 } else { 220.0 } <= left).unwrap_or(sizes[4]);
        let tabs = lay(size);
        let beside = wide(&(size, pad));
        let own = if narrow { 47.0 } else { 58.0 };
        let shown = short(ui, &name, &body(16.0), left - beside - own - if narrow { 4.0 } else { 92.0 });
        let words = ui.painter().layout_job(rich(&if narrow { format!("**{shown}**") } else { format!("You play as **{shown}**") }, 16.0, DIM));
        // At the right end, but in reading order: so the Tab key goes through them.
        let own = words.size().x + own;
        ui.add_space(left - own - beside);
        for ((word, page, on), galley) in all.into_iter().zip(tabs) {
            if tab(ui, word, on, galley, pad).clicked() { if page == Page::Home { app.go_home() } else { app.go(page) } }
        }
        let (rect, r) = ui.allocate_exact_size(vec2(own, 40.0), Sense::click());
        r.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Your name: {name}. Change it")));
        let from = own - words.size().x - 24.0;
        ui.painter().rect_filled(Rect::from_min_size(pos2(rect.left() + from - 20.0, rect.center().y - 14.0), vec2(1.0, 28.0)), 0, draw::rgb(0x7d7f84));
        ui.painter().galley(pos2(rect.left() + from, rect.center().y - words.size().y / 2.0), words, TEXT);
        picture(ui.painter(), "pen", rect.right_center() - vec2(8.0, 0.0), 14.0, if r.hovered() { GOLD } else { TEXT });
        focus_frame(ui, &r);
        if r.clicked() { app.go(Page::Name); }
    });
}

fn tab(ui: &mut Ui, word: &str, on: bool, galley: std::sync::Arc<egui::Galley>, pad: f32) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(galley.size().x + 2.0 * pad, 40.0), Sense::click());
    r.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, word));
    let gold = on || r.hovered();
    if on { draw::line(ui.painter(), rect.x_range(), rect.bottom() - 1.0, 2.0, &draw::fading(GOLD, 0.3, 0.7)); }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, if gold { GOLD } else { TEXT });
    focus_frame(ui, &r);
    r
}

fn footer(app: &mut App, ui: &mut Ui) {
    let foot = body(14.0);
    ui.spacing_mut().item_spacing.x = 8.0;
    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
        let (kind, words) = match &app.files {
            _ if app.look.is_some() => (Kind::Wait, "Checking the game files".to_string()),
            None => (Kind::Bad, "Game files not found".into()),
            Some(r) => match r.verdict() {
                Verdict::Complete => (Kind::Ok, format!("Game files complete: {}", r.folder.display())),
                Verdict::Incomplete => (Kind::Warn, format!("Some game files are missing: {}", r.folder.display())),
                _ => (Kind::Bad, "The game files cannot be used".into()),
            },
        };
        let about = format!("Version {}. A fan project, not connected with the makers of the game or the films.", crate::VERSION);
        let about = ui.painter().layout_no_wrap(about, foot.clone(), DIM);
        let whole = ui.available_width();
        // The line about the project gives way in a narrow window.
        let both = whole > about.size().x + 330.0;
        sign(ui, kind, 15.0);
        let room = whole - 40.0 - if both { about.size().x + 30.0 } else { 0.0 };
        let words = short(ui, &words, &foot, room);
        ui.add(egui::Label::new(egui::RichText::new(words).font(foot).color(DIM)).extend());
        if both { ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let (rect, _) = ui.allocate_exact_size(about.size(), Sense::hover());
            ui.painter().galley(rect.min, about, DIM);
        }); }
    });
}

// ---- questions ----

/// A band over the whole window between two silver lines, like the questions of the game.
fn dialog(app: &mut App, ctx: &egui::Context) {
    let Some(d) = app.dialog.clone() else { return };
    const ABOVE: i8 = 28;
    let whole = ctx.content_rect().width();
    let frame = Frame::new().fill(thin(GROUND, 0.95)).inner_margin(Margin::symmetric(0, ABOVE));
    let modal = egui::Modal::new(Id::unique("dialog")).backdrop_color(thin(SHADE, 0.75)).frame(frame).show(ctx, |ui| {
        ui.set_width(whole);
        let width = (whole - 60.0).clamp(240.0, 640.0);
        let from = ui.cursor().min + vec2((whole - width) / 2.0, 0.0);
        let shown = ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_size(from, vec2(width, 0.0))), |ui| question(app, ui, &d, width)).response.rect;
        for y in [shown.top() - ABOVE as f32, shown.bottom() + ABOVE as f32 - 2.0] { edge(ui.painter(), from.x - (whole - width) / 2.0..=from.x + (whole + width) / 2.0, y, SILVER_LIGHT); }
    });
    if modal.should_close() { if d == Dialog::Update { app.stop_update(); } else { app.dialog = None; } }
    if app.dialog.is_none() { ctx.data_mut(|m| m.remove_temp::<String>(Id::unique("dialog seen"))); }
}

fn question(app: &mut App, ui: &mut Ui, d: &Dialog, width: f32) {
    ui.spacing_mut().item_spacing = vec2(12.0, 14.0);
    let ctx = ui.ctx().clone();
    let ask = |ui: &mut Ui, title: &str, texts: &[&str], yes: &str, no: &str| {
        middle_title(ui, title);
        for t in texts { middle_text(ui, t); }
        ui.add_space(4.0);
        row_in_middle(ui, title, |ui| {
            // One button of a new dialog is chosen, so that Enter and Tab start there:
            // the one that does no harm if somebody presses Enter without reading.
            // It is also the one that draws the eye.
            let harm = matches!(d, Dialog::EndForAll | Dialog::Remove(..) | Dialog::NewInvite);
            let (y, n) = if harm { (ui.add(button(yes)), ui.add(main(no))) } else { (ui.add(main(yes)), ui.add(quiet(no))) };
            let id = Id::unique("dialog seen");
            let shown = format!("{d:?}");
            if ctx.data(|m| m.get_temp::<String>(id)).as_deref() != Some(&shown) {
                ctx.data_mut(|m| m.insert_temp(id, shown));
                if harm { n.request_focus() } else { y.request_focus() }
            }
            (y.clicked(), n.clicked())
        })
    };
    match d {
        Dialog::Firewall => {
            let (yes, no) = ask(ui, "Windows may ask you a question", &[
                "To let your friends in, this PC has to accept connections. Windows asks once whether you allow that for **Conquest Launcher**.",
                "Choose **Allow** or **Allow access**. If you choose \u{201c}Cancel\u{201d}, nobody can join you.",
                "If your Windows account has no administrator rights, someone who has them must allow it.",
            ], "Go on", "Back");
            if yes { app.dialog = None; app.keep("firewall_told", "yes"); app.create(); }
            if no { app.dialog = None; }
        }
        Dialog::EndForAll => {
            let (yes, no) = ask(ui, "End the game for everybody?", &["All players leave the game, and the invite stops working."], "End the game", "Go on playing");
            if yes { app.dialog = None; app.end_for_all(); }
            if no { app.dialog = None; }
        }
        Dialog::Quit => {
            let text = if app.hosted.is_some() { "Your friends play through this window. If you close it, the game ends for everybody." } else { "Your connection to the host runs through this window. If you close it, you leave the game." };
            let (stay, close) = ask(ui, "Close the launcher?", &[text], "Keep it open", if app.hosted.is_some() { "End the game and close" } else { "Leave the game and close" });
            if stay { app.dialog = None; }
            if close { app.dialog = None; app.quit(); }
        }
        Dialog::Map(level) => {
            middle_title(ui, &crate::maps::name_of(level));
            let side = width.min(ctx.content_rect().height() - 240.0).clamp(160.0, 560.0);
            let (rect, r) = ui.allocate_exact_size(vec2(width, side), Sense::hover());
            r.widget_info(|| WidgetInfo::labeled(Role::Image, true, format!("The map of {}", crate::maps::name_of(level))));
            let shown = Rect::from_center_size(rect.center(), Vec2::splat(side));
            if let Some(of) = Of::above(level) { app.art.paint(ui.painter(), shown, &Want::new(of), Color32::WHITE); }
            let close = row_in_middle(ui, "close", |ui| ui.add(main("Close")));
            if !close.has_focus() { close.request_focus(); }
            if close.clicked() { app.dialog = None; }
        }
        Dialog::Update => {
            let Some(job) = app.newest.updating.clone() else { app.dialog = None; return };
            let step = job.step();
            if let Step::Failed(why) = step {
                let (page, back) = ask(ui, "The update did not work", &[why.text(), "Your version is as it was before."], "Open the page", "Back");
                if page { app.get_it(); }
                if page || back { app.stop_update(); }
                return;
            }
            middle_title(ui, "Updating");
            let (words, part) = match step {
                Step::Loading(n, all) => (format!("{:.1} of {:.1} MB", n as f32 / 1e6, all as f32 / 1e6), n as f32 / all.max(1) as f32),
                Step::Asking => ("Looking for the download\u{2026}".into(), 0.0),
                Step::Placing => ("Putting the new version in place\u{2026}".into(), 1.0),
                _ => ("Starting the new version\u{2026}".into(), 1.0),
            };
            let (rect, r) = ui.allocate_exact_size(vec2(width, 10.0), Sense::hover());
            r.widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, format!("{:.0} percent", part * 100.0)));
            ui.painter().rect_filled(rect, 0, SHADE);
            ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(width * part.clamp(0.0, 1.0), rect.height())), 0, GOLD);
            middle_text(ui, &words);
            middle_text(ui, "Your saved games and settings stay as they are. The launcher starts again by itself.");
            let on = matches!(step, Step::Asking | Step::Loading(..));
            if row_in_middle(ui, "stop", |ui| ui.add(quiet("Cancel").on(on))).clicked() { app.stop_update(); }
        }
        Dialog::Remove(id, name) => {
            let (yes, no) = ask(ui, &format!("Remove {name}?"), &[&format!("{name} leaves the game at once and cannot come back with the old invite."), "You get a new invite. Friends who are still to come need that one."], "Remove", "Back");
            if yes { if let Some(h) = &mut app.hosted { h.link.remove(*id); } }
            if yes || no { app.dialog = None; }
        }
        Dialog::NewInvite => {
            let (yes, no) = ask(ui, "Make a new invite?", &["The old invite stops working. Players who are in the game stay."], "Make a new one", "Back");
            if yes { if let Some(h) = &mut app.hosted { h.link.new_invite(); } }
            if yes || no { app.dialog = None; }
        }
    }
}
