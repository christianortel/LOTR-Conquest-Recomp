//! Settings, help and the report.

use super::{TWO, end};
use crate::app::{App, Looked, Page, Section};
use crate::net::Topic;
use crate::parts::*;
use crate::settings::{BUTTONS, File, PADS, pads, set_pad};
use crate::theme::*;
use conquest_overlay::Mod;
use egui::{Margin, Rect, Ui, pos2, vec2};

// ---- settings ----

/// Width of the fields at the right.
const WIDE: f32 = 290.0;

pub fn settings(app: &mut App, ui: &mut Ui, section: Section, new: bool, place: Rect) {
    let all = [(Section::Display, "Display"), (Section::Controls, "Controls"), (Section::Sound, "Sound and language"), (Section::Network, "Playing together"), (Section::Mods, "Mods"), (Section::Files, "Game files")];
    let tabs = |app: &mut App, ui: &mut Ui, width: f32| for (s, word) in all { if side_tab(ui, word, s == section, width).clicked() { app.go(Page::Settings(s)); } };
    let plate = Plate { margin: Margin { left: 26, right: 40, top: 16, bottom: 16 }, ..ON_MAP };
    if place.width() < TWO {
        ui.add_space(16.0);
        h1(ui, "Settings");
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            // As many beside each other as have room, all of the same width.
            let n = ((place.width() + 6.0) / 166.0).floor().clamp(1.0, 5.0);
            let width = ((place.width() + 6.0) / n - 6.0).floor();
            for line in all.chunks(n as usize) { ui.horizontal(|ui| for (s, word) in line { if side_tab(ui, word, *s == section, width).clicked() { app.go(Page::Settings(*s)); } }); }
        });
        Plate { margin: Margin::symmetric(20, 16), ..plate }.show(ui, |ui, _| section_page(app, ui, section));
        ui.add_space(16.0);
        return;
    }
    at(ui, Rect::from_min_max(place.min + vec2(0.0, 16.0), place.max), |ui| h1(ui, "Settings"));
    at(ui, Rect::from_min_size(place.min + vec2(0.0, 70.0), vec2(270.0, 300.0)), |ui| { ui.spacing_mut().item_spacing.y = 0.0; tabs(app, ui, 270.0) });
    // The plate stays where it is, and what is in it scrolls.
    let rect = Rect::from_min_max(pos2(place.left() + 290.0, place.top() + 66.0), pos2(place.right(), place.bottom() - 22.0));
    plate.at(ui, rect, |ui, bottom| {
        let high = bottom - ui.cursor().top();
        scrolled(ui, "settings", high.max(200.0), 27.0, new, |ui| { read_keys(ui, high); section_page(app, ui, section) });
    });
    end(ui, place, rect.bottom());
}

fn section_page(app: &mut App, ui: &mut Ui, section: Section) {
    ui.spacing_mut().item_spacing.y = 10.0;
    match section {
        Section::Display => display(app, ui),
        Section::Controls => controls(app, ui),
        Section::Sound => sound(app, ui),
        Section::Network => network(app, ui),
        Section::Mods => mods(app, ui),
        Section::Files => return files(app, ui),
    }
    if app.not_saved { say(ui, Kind::Warn, |ui| text(ui, "This could not be saved. Conquest Rust needs a folder it may write to.")); }
    else if section == Section::Network { small(ui, "Saved at once."); }
    else { small(ui, if app.started.is_some() { "Saved at once. The game is running: changes take effect when it starts the next time." } else { "Saved at once. Changes take effect the next time the game starts." }); }
}

/// Which file a setting is in.
#[derive(Clone, Copy)]
enum In { Port, Game }
fn file(app: &mut App, f: In) -> &mut File { match f { In::Port => &mut app.settings.port, In::Game => &mut app.settings.game } }

/// Two values that mean the same: "1" and "1.0", "Yes" and "yes".
fn same(a: &str, b: &str) -> bool {
    match (a.parse::<f64>(), b.parse::<f64>()) { (Ok(x), Ok(y)) => (x - y).abs() < 1e-6, _ => a.eq_ignore_ascii_case(b) }
}
/// A setting with some values to choose from. A value somebody wrote into the
/// file by hand is offered as well.
fn choice(app: &mut App, ui: &mut Ui, place: In, key: &str, title: &str, about: &str, values: &[(&str, &str)]) {
    let is = file(app, place).get(key).to_string();
    let mut words: Vec<String> = values.iter().map(|v| v.1.to_string()).collect();
    let mut now = values.iter().position(|v| same(v.0, &is)).unwrap_or(if is.is_empty() { 0 } else { values.len() });
    if now == values.len() { words.push(format!("Your own value ({is})")); }
    rule(ui);
    if setting(ui, title, about, WIDE, |ui| select(ui, title, &mut now, &words, ui.available_width())) && let Some(v) = values.get(now) {
        app.not_saved = !file(app, place).set(key, v.0);
    }
}
fn flip(app: &mut App, ui: &mut Ui, place: In, key: &str, title: &str, about: &str, default: bool, words: [&str; 2]) {
    let mut on = file(app, place).yes(key, default);
    rule(ui);
    if setting(ui, title, about, SWITCH, |ui| switch(ui, &mut on, title).changed()) { app.not_saved = !file(app, place).set(key, words[on as usize]); }
}

fn display(app: &mut App, ui: &mut Ui) {
    h2(ui, "Display");
    dim(ui, "You find textures, shadows and effects in the game: Options, Display.");
    let ((sw, sh, rate), sizes) = app.screen.clone();
    let game = &app.settings.game;
    let is = (game.number("Width").unwrap_or(sw as f64) as u32, game.number("Height").unwrap_or(sh as f64) as u32);
    let mut all = sizes.clone();
    if !all.contains(&is) { all.insert(0, is); }
    let words: Vec<String> = all.iter().map(|s| format!("{} \u{d7} {}{}", s.0, s.1, if *s == (sw, sh) { " (your screen)" } else { "" })).collect();
    let mut now = all.iter().position(|s| *s == is).unwrap_or(0);
    rule(ui);
    if setting(ui, "Resolution", "Size of the picture. Best is the size of your screen.", WIDE, |ui| select(ui, "Resolution", &mut now, &words, ui.available_width())) {
        let (w, h) = all[now];
        let f = &mut app.settings.game;
        // The game goes back to 800 x 600 if the rate does not suit it.
        let ok = f.set("Width", &w.to_string()) && f.set("Height", &h.to_string()) && f.set("Refresh", &rate.max(60).to_string());
        app.not_saved = !ok;
    }
    flip(app, ui, In::Game, "Fullscreen", "Exclusive full screen", "Best left off. Then you can switch to other programs quickly.", false, ["0", "1"]);
    flip(app, ui, In::Game, "Vsync", "Vertical sync", "Stops the picture from tearing. Best left on.", true, ["0", "1"]);
    choice(app, ui, In::Port, "fps_limit", "Highest frame rate", "Pictures per second. \u{201c}Automatic\u{201d} suits your screen.", &[("0", "Automatic"), ("60", "60"), ("120", "120"), ("144", "144"), ("240", "240")]);
    choice(app, ui, In::Port, "match_rate", "Frame rate of matches you host", "For everyone in the match. If it stutters, choose 25.", &[("0", "Automatic"), ("25", "25, as in 2009")]);
    // The game makes them only then (`picture` in its settings).
    let can = is == (sw, sh) && !app.settings.game.yes("Fullscreen", false);
    let about = if can || same(app.settings.port.get("picture"), "full") || app.settings.port.get("picture").is_empty() { "For very wide screens. The picture stays in the middle." } else { "Only at your screen's resolution and with exclusive full screen off." };
    choice(app, ui, In::Port, "picture", "Black borders at the sides", about, &[("full", "None"), ("21:9", "Picture in 21:9"), ("16:9", "Picture in 16:9")]);
    choice(app, ui, In::Port, "field_of_view", "Field of view", "How much you see at the sides.", &[("1", "Original"), ("1.1", "A little wider"), ("1.2", "Wider"), ("1.3", "Widest"), ("0.9", "Narrower")]);
    choice(app, ui, In::Port, "hud", "Health and map", "Where they are on very wide screens.", &[("centre", "Near the middle"), ("edges", "At the edges")]);
    choice(app, ui, In::Port, "detail", "Detail in the distance", "Lower it if the game is slow.", &[("2", "Twice the original"), ("1", "Original"), ("4", "Four times the original")]);
    choice(app, ui, In::Port, "anisotropy", "Sharpness of the ground", "Lower it if the game is slow.", &[("16", "16 times (best)"), ("8", "8 times"), ("4", "4 times"), ("2", "2 times"), ("1", "Original")]);
    choice(app, ui, In::Port, "antialiasing", "Smooth edges (anti-aliasing)", "The 2009 game has none. Lower it if the game is slow.", &[("off", "Off, as in 2009"), ("fast", "Fast, for every PC"), ("better", "Better, 1.5 times the size"), ("best", "Best, twice the size")]);
    choice(app, ui, In::Port, "shadows", "Sharpness of the shadows", "Sharper ones need more of the graphics card's memory.", &[("2048", "Normal"), ("3072", "Sharper"), ("4096", "Sharpest")]);
}

fn controls(app: &mut App, ui: &mut Ui) {
    h2(ui, "Controls");
    dim(ui, "You change keys and mouse buttons in the game: Options, Controls.");
    flip(app, ui, In::Port, "lock_pointer", "Keep the mouse in the game", "So that you do not click into another window by accident.", true, ["no", "yes"]);
    rule(ui);
    h2(ui, "Controller buttons");
    dim(ui, "The names are those of an Xbox controller. Other controllers work only if Windows treats them as one.");
    choice(app, ui, In::Port, "button_pictures", "Button pictures in the game", "If the game shows those of another controller, choose yours.", &[("auto", "As your controller"), ("xbox", "Xbox"), ("playstation", "PlayStation")]);
    let value = app.settings.port.get("controller").to_string();
    let now = pads(&value);
    let mut new = None;
    if let Some(b) = (0..BUTTONS.len()).find(|b| now.iter().filter(|n| *n == b).count() > 1) {
        say(ui, Kind::Warn, |ui| text(ui, &format!("{} is used for two actions.", BUTTONS[b])));
    }
    let words = BUTTONS.map(String::from);
    let two = ui.available_width() > 640.0;
    let width = if two { (ui.available_width() - 44.0) / 2.0 } else { ui.available_width() };
    let half = PADS.len().div_ceil(2);
    let mut one = |ui: &mut Ui, n: usize| {
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(width - 122.0, 40.0), egui::Sense::hover());
            ui.painter().text(rect.left_center(), egui::Align2::LEFT_CENTER, PADS[n].0, body(16.0), TEXT);
            let mut b = now[n];
            if select(ui, PADS[n].0, &mut b, &words, 110.0) { new = Some(set_pad(&value, n, b)); }
        });
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 8.0;
        if two {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 44.0;
                for side in [0..half, half..PADS.len()] { ui.vertical(|ui| { ui.set_width(width); ui.spacing_mut().item_spacing.x = 12.0; for n in side { one(ui, n); } }); }
            });
        } else { for n in 0..PADS.len() { one(ui, n); } }
    });
    if row(ui, |ui| ui.add(button("Original buttons").on(now != pads("")))).clicked() {
        // What the launcher does not know stays.
        new = Some((0..PADS.len()).fold(value.clone(), |v, n| set_pad(&v, n, BUTTONS.iter().position(|b| *b == PADS[n].1).unwrap_or(0))));
    }
    if let Some(v) = new { app.not_saved = !app.settings.port.set("controller", &v); }
}

fn sound(app: &mut App, ui: &mut Ui) {
    h2(ui, "Sound and language");
    let mut now = crate::music::LOUDNESS.iter().position(|l| l.0.parse() == Ok(app.loudness())).unwrap_or(2);
    let words = crate::music::LOUDNESS.map(|l| l.1.to_string());
    rule(ui);
    if setting(ui, "Music in the launcher", "From your own copy of the game. It stops when you play.", WIDE, |ui| select(ui, "Music in the launcher", &mut now, &words, ui.available_width())) { app.keep("music", crate::music::LOUDNESS[now].0); }
    flip(app, ui, In::Port, "sound", "Sound in the game", "You set the volume in the game: Options, Audio.", true, ["no", "yes"]);
    flip(app, ui, In::Port, "background_sound", "Sound in the background", "Goes on when you switch to another window.", false, ["no", "yes"]);
    choice(app, ui, In::Port, "language", "Language", "Menus, subtitles and speech.", &[
        ("English", "English"), ("French", "French"), ("German", "German"), ("Italian", "Italian"), ("Russian", "Russian"), ("Spanish", "Spanish"),
        ("Norwegian", "Norwegian (speech in English)"), ("Polish", "Polish (speech in English)"), ("Swedish", "Swedish (speech in English)"),
    ]);
}

fn network(app: &mut App, ui: &mut Ui) {
    h2(ui, "Playing together");
    rule(ui);
    let name = app.name();
    if setting(ui, "Your name", &name, WIDE, |ui| ui.add(button("Change it")).clicked()) { app.go(Page::Name); }
    ui.add_space(14.0);
    let line = |app: &mut App, ui: &mut Ui, key: &str, title: &str, about: &str, hint: &str, good: fn(&str) -> bool| {
        let id = egui::Id::unique(("being typed", key));
        let mut value = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| app.settings.own.get(key).to_string());
        rule(ui);
        let r = setting(ui, title, about, WIDE, |ui| { let w = ui.available_width(); field(ui, key, &mut value, title, hint, 60, w) });
        let fine = value.trim().is_empty() || good(value.trim());
        if r.changed() {
            ui.data_mut(|d| d.insert_temp(id, value.clone()));
            if fine { app.keep(key, value.trim()); }
        }
        if !r.has_focus() && fine { ui.data_mut(|d| d.remove_temp::<String>(id)); }
        if !fine {
            let why = text_sized(ui, if value.trim().parse::<std::net::IpAddr>().is_ok() { "This address only works inside your home. It is not used." } else { "This cannot be right. It is not used." }, 14.5, BAD);
            // It may stand below what can be seen of the page.
            if r.changed() { why.scroll_to_me(None); }
        }
    };
    h2(ui, "Meeting server");
    // Nobody must believe that there is one as long as there is none.
    let has = app.net.has_server();
    let mut wanted = !app.settings.own.get("use_server").eq_ignore_ascii_case("no");
    let known = !tunnel::SERVER.is_empty();
    dim(ui, if known { "It leads players to each other, so that nobody has to set up a router, and it keeps the list of public games. Whoever runs it can see the internet addresses of those who use it, but not what you play or write." } else if has { "It leads players to each other, so that nobody has to set up a router, and it keeps the list of public games." } else { "Such a server leads players to each other, so that nobody has to set up a router, and keeps a list of public games. Conquest Rust has none of its own. If you know one, type its address here." });
    if known {
        rule(ui);
        if setting(ui, "Use the meeting server", "Without it there are no public games, and some friends may not reach you. An invite can still name its host\u{2019}s server.", SWITCH, |ui| switch(ui, &mut wanted, "Use the meeting server").changed()) { app.keep("use_server", if wanted { "yes" } else { "no" }); }
    }
    if wanted || !known { line(app, ui, "server", "Address of the server", "Ask whoever runs the server. You do not need it to join with an invite.", if tunnel::SERVER.is_empty() { "None" } else { "The usual one" }, |v| tunnel::server_name(v).is_some()); }
    if has {
        let mut all = app.form.show_all;
        rule(ui);
        if setting(ui, "Show my games to everyone", "Only battles that you host here: from here you can remove a player. Strangers can join and can find out your internet address.", SWITCH, |ui| switch(ui, &mut all, "Show my games to everyone").changed()) { app.show_all(all); }
        let mut hide = app.settings.own.yes("hide_address", false);
        rule(ui);
        if setting(ui, "Hide my address from guests", "When you host, everything goes through the server. This can be a little slower. It takes effect with the next game you open.", SWITCH, |ui| switch(ui, &mut hide, "Hide my address from guests").changed()) { app.keep("hide_address", if hide { "yes" } else { "no" }); }
    }
    ui.add_space(14.0);
    h2(ui, "If you opened your router by hand");
    dim(ui, "Most people leave these two empty. They are only needed when you host and your router does not open the way by itself. Help tells you how.");
    line(app, ui, "port", "Port", "A number from 1024 to 65535.", "2350", |v| v.parse::<u16>().is_ok_and(|p| p >= 1024));
    line(app, ui, "address", "Your internet address", "Web pages that show your IP address tell you. It goes into your invites.", "Found by itself", |v| v.parse().is_ok_and(crate::net::from_outside));
}

fn files(app: &mut App, ui: &mut Ui) {
    use crate::files::Verdict;
    h2(ui, "Game files");
    let (kind, words) = match app.files.as_ref().map(|r| (r.verdict(), r)) {
        _ if app.look.is_some() => (Kind::Wait, "Checking\u{2026}".to_string()),
        None => (Kind::Bad, "The game was not found on this PC.".into()),
        // The same words as on the page that explains it.
        Some((Verdict::NotHere, _)) => (Kind::Bad, "The game is not in this folder.".into()),
        Some((Verdict::Locked, _)) => (Kind::Bad, "Windows does not let us read your game.".into()),
        Some((Verdict::Unusable, r)) => (Kind::Bad, r.misfit().map_or(String::new(), |m| format!("{} {}.", m.file, m.title()))),
        Some((Verdict::Complete, _)) => (Kind::Ok, "All files are there and have the right size.".into()),
        Some((_, r)) => { let n = r.needed.len() + r.levels.len() + r.rest.len() + r.directx.len(); (Kind::Warn, format!("{n} {} missing or damaged.", if n == 1 { "file is" } else { "files are" })) }
    };
    say(ui, kind, |ui| text(ui, &words));
    let folder = app.files.as_ref().map_or("not found".into(), |r| r.folder.display().to_string());
    const BUTTON: f32 = 200.0;
    rule(ui);
    if setting(ui, "Folder of the game", &folder, BUTTON, |ui| ui.add(button("Choose another folder")).clicked()) { app.choose_folder(); }
    rule(ui);
    if setting(ui, "Check all files", "Compares names and sizes. This takes a second.", BUTTON, |ui| ui.add(button("Check now")).clicked()) { app.check_again(); }
    if app.files.as_ref().is_some_and(|r| r.verdict() != Verdict::Complete) && app.look.is_none() {
        rule(ui);
        if setting(ui, "What is wrong", "Shows what it is and what you can do.", BUTTON, |ui| ui.add(button("Show it")).clicked()) { app.go(Page::Files); }
    }
    let user = app.out.home().join("user").display().to_string();
    rule(ui);
    if setting(ui, "Saved games and settings", &user, BUTTON, |ui| ui.add(button("Open the folder")).clicked()) { app.out.open(&user); }
}

/// "levels and sounds"
fn brings(m: &Mod) -> String {
    let words: Vec<&str> = m.parts().iter().zip(["levels", "menu pictures", "sounds", "films"]).filter(|p| *p.0 > 0).map(|p| p.1).collect();
    match &words[..] { [] => String::new(), [one] => one.to_string(), [first @ .., last] => format!("{} and {last}", first.join(", ")) }
}
fn mods(app: &mut App, ui: &mut Ui) {
    h2(ui, "Mods");
    dim(ui, "Changes that other players have made for the game. Your own copy of the game stays as it is. Only use mods from people you trust.");
    const BUTTON: f32 = 200.0;
    rule(ui);
    if setting(ui, "Add a mod", "Unpack it and put its folder in there. Then look again.", BUTTON, |ui| ui.add(button("Open the folder")).clicked()) { app.open_mods(); }
    if row(ui, |ui| ui.add(button("Look again"))).clicked() { app.look_at_mods(); }
    let on = app.mods_on();
    let place = |m: &Mod| on.iter().position(|n| n.to_lowercase() == m.folder.to_lowercase());
    if app.mods.is_empty() { say(ui, Kind::Note, |ui| text(ui, "You have no mods yet.")); }
    let mut change = None;
    for m in &app.mods {
        rule(ui);
        let mut about = m.about.clone();
        let mut add = |s: String| { if !about.is_empty() { about += if about.ends_with(['.', '!', '?']) { " " } else { ". " }; } about += &s; };
        if m.is_empty() {
            add("There is nothing in this folder that the game can read.".into());
            setting(ui, &m.name, &about, SWITCH, |_| ());
            continue;
        }
        add(format!("Changes {}.", brings(m)));
        if !m.author.is_empty() { add(format!("By {}.", m.author)); }
        if m.decides() { add("In a match everybody needs it.".into()); }
        let title = if m.version.is_empty() { m.name.clone() } else { format!("{} {}", m.name, m.version) };
        let now = place(m);
        let mut is = now.is_some();
        ui.push_id(&m.folder, |ui| if setting(ui, &title, &about, SWITCH, |ui| switch(ui, &mut is, &title).changed()) { change = Some((m.folder.clone(), is)); });
        // The one that was switched on last counts.
        if let Some(by) = app.mods.iter().filter(|o| place(o) > now && now.is_some()).find(|o| o.shared(m) > 0) {
            say(ui, Kind::Warn, |ui| text(ui, &format!("{} changes some of the same files, and there it counts. To change that, switch this one off and on again.", by.name)));
        }
    }
    if let Some((folder, on)) = change { app.switch_mod(&folder, on); }
}

// ---- help ----

const TOPICS: [(Topic, &str, &str); 7] = [
    (Topic::Together, "How do we play together?", "One of you hosts, the others join."),
    (Topic::InGame, "The campaign for two", "You host it in the game itself, and battles too."),
    (Topic::Router, "My friends cannot join", "Your router or Windows may keep them out."),
    (Topic::Joining, "I cannot join a friend", "Wrong invite, different versions, no answer."),
    (Topic::Firewall, "Windows blocks the game", "How to allow it afterwards."),
    (Topic::Start, "The game does not start", "Missing files, drivers, other programs."),
    (Topic::Lag, "It stutters or players jump", "Usually the host\u{2019}s connection."),
];

pub fn help(app: &mut App, ui: &mut Ui) {
    ui.add_space(16.0);
    h1(ui, "Help");
    split(ui, 344.0, &mut |ui, second| {
        if !second {
            Plate { margin: Margin::symmetric(8, 8), ..ON_MAP }.show(ui, |ui, _| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for (topic, title, about) in TOPICS { if entry(ui, title, about).clicked() { app.go(Page::HelpWith(topic)); } }
            });
            return;
        }
        ON_MAP.show(ui, |ui, _| {
            h2(ui, "Get help from others");
            text(ui, "A report collects what others need to find the cause. It stays on this PC until you send it to someone.");
            if ui.add(button("Save a report")).clicked() { app.go(Page::Report); }
            let log = app.out.home().join("user").join("conquest.log");
            if log.is_file() && ui.add(quiet("Open the log of the last game")).clicked() { app.out.open(&log.display().to_string()); }
            rule(ui);
            dim(ui, &format!("You have version {}.", crate::VERSION));
            if app.may_look() { newer(app, ui); }
        });
    });
    ui.add_space(16.0);
}

/// Whether there is a newer version: what is known, and how it is found out.
fn newer(app: &mut App, ui: &mut Ui) {
    let line = app.known_newer().map(|n| n.line());
    match app.newest.looked {
        Some(Looked::Asking) => { say(ui, Kind::Wait, |ui| text(ui, "Looking\u{2026}")); }
        Some(Looked::Silent) => { say(ui, Kind::Warn, |ui| text(ui, "The page did not answer. Look again later.")); }
        Some(Looked::Answered) if line.is_none() => { say(ui, Kind::Ok, |ui| text(ui, "There is no newer one.")); }
        _ => {}
    }
    if let Some(line) = &line { say(ui, Kind::Note, |ui| text(ui, line)); }
    row(ui, |ui| {
        if line.is_some() {
            if app.can_update() { if ui.add(main("Update")).clicked() { app.update(); } } else if ui.add(main("Get it")).clicked() { app.get_it(); }
        }
        if ui.add(button("Look now").on(!app.busy() && app.newest.looked != Some(Looked::Asking))).clicked() { app.look_now(); }
    });
    if app.busy() { small(ui, "Not while a game is open."); }
    rule(ui);
    let mut on = app.looks();
    if setting(ui, "Look for new versions", "Asks a web page once a day. It sees the internet address of this PC and nothing else about you.", SWITCH, |ui| switch(ui, &mut on, "Look for new versions").changed()) { app.keep("look_for_new", if on { "yes" } else { "no" }); }
}

/// A page to read: its title, and one plate over the map.
fn read(ui: &mut Ui, title: &str, content: impl FnOnce(&mut Ui)) {
    ui.add_space(16.0);
    h1(ui, title);
    ui.scope(|ui| { ui.set_max_width(ui.available_width().min(834.0)); ON_MAP.show(ui, |ui, _| content(ui)) });
    ui.add_space(16.0);
}

pub fn help_with(app: &mut App, ui: &mut Ui, topic: Topic) {
    let port = match app.settings.own.get("port") { "" => "2350", p => p }.to_string();
    let (title, steps): (&str, Vec<String>) = match topic {
        Topic::Together => ("How do we play together?", vec![
            "Everybody needs Conquest Rust in the same version, and the game for Windows installed on their own PC.".into(),
            "One of you presses **Host a game**, chooses the battle, copies the invite and sends it to the others, for example in a chat.".into(),
            "The others copy the whole message, press **Join a game** and then **Paste**.".into(),
            "The host presses **Start playing**. The games of the others start by themselves.".into(),
            "First everybody chooses a side, in a campaign a class. Esc opens the menu of the game.".into(),
            "**The campaign for two** is hosted in the game itself. The page \u{201c}The campaign for two\u{201d} in Help shows how.".into(),
            "Everybody leaves this window open while playing, because it connects you. If the host closes it, the game ends for all.".into(),
            "**Friends in other homes:** the host\u{2019}s router has to let them in. The launcher asks the router for it, and the host sees above the invite whether that worked. If not, let somebody else host, or open the way by hand: \u{201c}My friends cannot join\u{201d} tells you how.".into(),
            "**In the same home** the router does not matter. If the host switches on **Show it in my home**, the others find the game under **Join a game** and can ask to join. The host lets each of them in.".into(),
        ]),
        Topic::InGame => ("The campaign for two", vec![
            "Press **Play alone** on the first page. The game starts with its own menus. If it asks for a profile, type a name.".into(),
            "In the game choose **Multiplayer**, **Online Game**, **Create Game** and then **War of the Ring**. For a battle choose **Instant Action** instead.".into(),
            "The game copies the invite for you. Paste it into a chat with your friends. **F5** copies it again.".into(),
            "Your friend pastes it in their launcher under **Join a game**. When the game says that they are here, choose **Start Game**.".into(),
            "The same one of you should host every time: the progress is kept there. The invite of a campaign works for three hours after you last played, also if you close the game and open it again.".into(),
            "If Windows asks, allow **Conquest Rust**. Otherwise nobody can join you.".into(),
        ]),
        Topic::Joining => ("I cannot join a friend", vec![
            "Copy your friend\u{2019}s whole message again. The invite in it is one long word that starts with CONQUEST.".into(),
            "Swap: let someone else host, for example you. That often works.".into(),
            "Ask the host whether the game is still open. When it was closed and opened again, you need the new invite. A campaign invite keeps working for three hours.".into(),
            "Ask what the host\u{2019}s launcher says about friends joining. If it says that friends in other homes cannot join, the host finds help there.".into(),
            "If it says that you have different versions, both of you need the same download of Conquest Rust: the launcher and the game program.".into(),
        ]),
        Topic::Router => ("Friends outside your home cannot join", vec![
            "Playing over the internet needs one host whose router lets the others in. Some do it when the launcher asks, some do not. For those who only join, any router will do.".into(),
            "So let someone else host first. That is the quickest way to find out whose connection works.".into(),
            "Look whether Windows blocks the launcher on this PC. The button below shows how.".into(),
            if tunnel::SERVER.is_empty() { "Or use a **meeting server**, if you know one: enter its address in Settings, \u{201c}Playing together\u{201d}. Then nobody has to change a router." } else { "Look in Settings, \u{201c}Playing together\u{201d}, whether **Use the meeting server** is on. With it hardly anybody has to change a router." }.into(),
            "If there are two routers in your home, connect this PC to the one from your internet provider.".into(),
            "If you know the settings page of your router: turn on **UPnP** there, a switch that lets games open the way by themselves. Then press \u{201c}Check again\u{201d} beside your invite.".into(),
            format!("Or forward a port there: **UDP {port}** to this PC. Then type your internet address in Settings, \u{201c}Playing together\u{201d}."),
            "Some internet connections, mostly mobile ones, share one address among many customers. There no setting helps, only another host or a meeting server.".into(),
        ]),
        Topic::Firewall => ("Allow the game in Windows", vec![
            "Open the Start menu, type **Allow an app through Windows Firewall** and press Enter.".into(),
            "Press \u{201c}Change settings\u{201d}. Windows may ask for an administrator.".into(),
            "Find **Conquest Launcher** and **Conquest Rust** in the list and tick both: the first is for battles that you host here, the second for hosting in the game. Tick them with \u{201c}Private\u{201d}. Tick \u{201c}Public\u{201d} only if Windows calls your home network public.".into(),
            "Come back here, close your game and open it again.".into(),
        ]),
        Topic::Start => ("The game does not start", vec![
            "Check the game files in Settings, \u{201c}Game files\u{201d}.".into(),
            "Install the newest driver of your graphics card.".into(),
            "Close programs that draw over games, for example recording programs.".into(),
            format!("Save a report and tell about it at **{}**.", crate::PROJECT),
        ]),
        Topic::Lag => ("It stutters or players jump", vec![
            "The host\u{2019}s PC does most of the work. Let the one with the fastest connection host.".into(),
            "Use a network cable instead of Wi-Fi, above all at the host.".into(),
            "Pause downloads and video streams in the same home.".into(),
            "Play with fewer players.".into(),
            "The host can choose 25 in Settings, \u{201c}Display\u{201d}, **Frame rate of matches you host**.".into(),
        ]),
    };
    let mut steps = steps;
    if topic == Topic::InGame && app.net.has_server() { steps.push("The game\u{2019}s own list, **Join Game**, also shows the public games of the meeting server. To open one yourself, use **Host a game** here in the launcher.".into()); }
    read(ui, title, |ui| {
    for (n, s) in steps.iter().enumerate() { step(ui, n + 1, |ui| text(ui, s)); }
    ui.add_space(4.0);
    row(ui, |ui| {
        if topic == Topic::Router && ui.add(button("Does Windows block it?")).clicked() { app.go(Page::HelpWith(Topic::Firewall)); }
        if topic == Topic::Firewall && ui.add(button("Open these Windows settings")).clicked() { app.out.open_firewall(); }
        if topic == Topic::Start && ui.add(button("Check the game files")).clicked() { app.check_again(); app.go(Page::Settings(Section::Files)); }
        if topic == Topic::Start && ui.add(button("Save a report")).clicked() { app.go(Page::Report); }
        let inside = app.hosted.is_some() || app.visited.as_ref().is_some_and(|v| v.entered);
        if inside && ui.add(main("Back to your game")).clicked() { app.go_home(); }
        if topic == Topic::Joining && !inside && ui.add(main("Back to joining")).clicked() { app.go(Page::Join); }
        if ui.add(quiet("Back to Help")).clicked() { app.go(Page::Help); }
    });
    });
}

pub fn report(app: &mut App, ui: &mut Ui) { read(ui, "Save a report", |ui| about_report(app, ui)); }
fn about_report(app: &mut App, ui: &mut Ui) {
    match app.saved.clone() {
        None => {
            text(ui, "The report is one text file. You can read it before you send it.");
            group(ui, |ui| {
                say(ui, Kind::Ok, |ui| text(ui, "In it: versions, sizes of the game files, Windows version, graphics card, settings, and the log of the last game."));
                say(ui, Kind::Ok, |ui| text(ui, "Taken out: your names in Windows and in the game, the name of this PC, internet addresses and invites."));
            });
            row(ui, |ui| {
                if ui.add(main("Save it on the desktop")).clicked() { app.saved = Some(crate::report::write(app).map_err(|e| e.to_string())); }
                if ui.add(quiet("Back")).clicked() { leave_report(app); }
            });
        }
        Some(Ok(path)) => {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            notice(ui, Kind::Ok, "The report is on your desktop", &name, |ui| {
                if ui.add(button("Read it")).clicked() { app.out.open(&path.display().to_string()); }
                if ui.add(quiet("Done")).clicked() { leave_report(app); }
            });
            dim(ui, &format!("Send it to whoever helps you, or tell about the fault at {}.", crate::PROJECT));
        }
        Some(Err(why)) => notice(ui, Kind::Bad, "The report could not be saved", &why, |ui| if ui.add(button("Try again")).clicked() { app.saved = None; }),
    }
}
pub fn leave_report(app: &mut App) {
    // Reached before the first start is finished, there is no Help to go back to.
    let page = if app.first || app.files.as_ref().is_none_or(|r| !r.playable()) { Page::Files } else { Page::Help };
    app.go(page);
}
