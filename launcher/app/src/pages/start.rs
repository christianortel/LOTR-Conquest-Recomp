//! Finding the game, the player's name, and the first page.

use crate::app::{App, Page, Section};
use crate::files::{Fault, Faults, PROGRAM, Report, Verdict, known_time, megabytes};
use crate::game::{Cause, End, Said};
use crate::game_art::{Of, State, Want};
use crate::net::Visiting;
use crate::parts::*;
use crate::settings::NAME;
use crate::theme::{BAD, TEXT, head, thin};
use conquest_pe::{Misfit, Why};
use egui::accesskit::Role;
use egui::{Color32, Key, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use super::{TWO, beside};

/// What the game says at the end of a battle (`online.rs` there).
pub const MATCH_OVER: &str = "The match is over.";
const HOST_ENDED: &str = "The host has ended the game.";
const DIRECTX_PAGE: &str = "https://www.microsoft.com/download/details.aspx?id=8109";

pub fn files(app: &mut App, ui: &mut Ui, place: Rect) { beside(ui, place, "files", |ui| about_files(app, ui)); }
fn about_files(app: &mut App, ui: &mut Ui) {
    lost(app, ui);
    if let Some(look) = &app.look {
        let place = look.place.lock().unwrap().display().to_string();
        h1(ui, "Looking for your game");
        dim(ui, "Conquest Rust brings the 2009 game back to life. It needs the files of The Lord of the Rings: Conquest for Windows, and it never changes them.");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            waiting(ui, 84.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(18.0);
                label(ui, "Looking in the usual places\u{2026}");
                // The line is there from the beginning, so that nothing jumps.
                let place = short(ui, &place, &crate::theme::body(16.0), ui.available_width() - 10.0);
                dim(ui, if place.is_empty() { " " } else { &place });
            });
        });
        if row(ui, |ui| ui.add(button("Choose the folder myself"))).clicked() { app.choose_folder(); }
        return;
    }
    let Some(r) = app.files.clone() else { return not_found(app, ui) };
    match r.verdict() {
        Verdict::NotHere => not_found(app, ui),
        Verdict::Unusable => unusable(app, ui, &r),
        Verdict::Locked => locked(app, ui, &r),
        Verdict::DirectX => directx(app, ui),
        Verdict::Complete => {
            h1(ui, "Your game is ready");
            dim(ui, &format!("Found in {}", r.folder.display()));
            group(ui, |ui| {
                say(ui, Kind::Ok, |ui| { text(ui, "Game program"); small(ui, "It has everything that Conquest Rust needs"); });
                say(ui, Kind::Ok, |ui| text(ui, "All battlefields, menus, films, sound and graphics files"));
                say(ui, Kind::Ok, |ui| text(ui, "DirectX 9 files from Microsoft"));
            });
            row(ui, |ui| {
                let go = ui.add(main("Continue").big());
                once(ui, &go);
                if go.clicked() { app.files_done(); }
                if ui.add(quiet("Use another folder")).clicked() { app.choose_folder(); }
            });
        }
        v => {
            // Everything is there, only other: a half-copied file looks the same, so both are said.
            let other = r.needed.iter().chain(&r.levels).all(|f| matches!(f.1, Fault::Size { is: 1.., .. })) && !(r.needed.is_empty() && r.levels.is_empty());
            h1(ui, if other { "Some game files are different" } else { "Some game files are missing" });
            dim(ui, &format!("In {}", r.folder.display()));
            group(ui, |ui| {
                say(ui, Kind::Ok, |ui| text(ui, "Game program"));
                list(ui, &r.needed, Kind::Bad, "Files the game cannot do without", "Menus and graphics files");
                list(ui, &r.levels, Kind::Bad, "Battlefields", "All battlefields");
                list(ui, &r.rest, Kind::Warn, "Films, sound and pictures", "Films, sound and pictures");
                let lacks = r.directx.join(", ");
                say(ui, if lacks.is_empty() { Kind::Ok } else { Kind::Bad }, |ui| { text(ui, "DirectX 9 files from Microsoft"); if !lacks.is_empty() { small(ui, &format!("{lacks} is not on this PC")); } });
            });
            if other { text(ui, &format!("Either this is another edition or language of the game, which nobody has tried yet, or the installation was interrupted. If installing again does not help, save a report and tell about it at **{}**.", crate::PROJECT)); }
            else { text(ui, "Usually the installation was interrupted or the drive was full. Install the game again, then press \u{201c}Check again\u{201d}."); }
            row(ui, |ui| {
                if ui.add(main("Check again")).clicked() { app.check_again(); }
                if other && ui.add(button("Save a report")).clicked() { app.go(Page::Report); }
                if ui.add(button("Open the folder")).clicked() { app.out.open(&r.folder.display().to_string()); }
                if ui.add(button("Choose another folder")).clicked() { app.choose_folder(); }
                if v == Verdict::Incomplete && app.accepted(&r) { if ui.add(quiet("Back")).clicked() { app.go(Page::Settings(Section::Files)); } }
                else if v == Verdict::Incomplete && ui.add(quiet("Play without these files")).clicked() { app.accept(); }
            });
        }
    }
}
/// Gives a page's main button the keyboard when the page is new.
fn once(ui: &Ui, r: &egui::Response) {
    if ui.memory(|m| m.focused().is_none()) && r.enabled() && !ui.memory(|m| m.had_focus_last_frame(r.id)) { r.request_focus(); }
}

fn list(ui: &mut Ui, faults: &Faults, kind: Kind, title: &str, fine: &str) {
    if faults.is_empty() { say(ui, Kind::Ok, |ui| text(ui, fine)); return; }
    say(ui, kind, |ui| {
        text(ui, &format!("{title}: {} {}", faults.len(), if faults.len() == 1 { "file is missing or damaged" } else { "files are missing or damaged" }));
        for (name, fault) in faults.iter().take(6) {
            let name = name.replace('/', "\\");
            small(ui, &match fault {
                Fault::Missing => format!("{name} is missing"),
                Fault::Size { is: 0, .. } => format!("{name} is empty"),
                Fault::Size { is, should } => format!("{name} is too {}: {} instead of {}", if is < should { "small" } else { "big" }, megabytes(*is), megabytes(*should)),
                Fault::Locked => format!("{name} may not be opened"),
                Fault::Program(m) => format!("{name} {}", m.title()),
            });
        }
        if faults.len() > 6 { small(ui, &format!("and {} more", faults.len() - 6)); }
    });
}

fn not_found(app: &mut App, ui: &mut Ui) {
    h1(ui, "Where is your game?");
    let chosen = app.files.as_ref().map(|r| r.folder.display().to_string());
    match chosen {
        Some(folder) => text(ui, &format!("There is no **{PROGRAM}** in {folder}. The right folder has **{PROGRAM}** in it, next to the folders **Levels**, **Audio**, **Flash** and **Video**.")),
        None => text(ui, "We could not find The Lord of the Rings: Conquest on this PC. If it is installed, choose its folder. It is the one with **Conquest.exe** in it, next to the folders **Levels**, **Audio**, **Flash** and **Video**."),
    };
    row(ui, |ui| {
        let go = ui.add(main("Choose the folder").big());
        once(ui, &go);
        if go.clicked() { app.choose_folder(); }
        if ui.add(button("Look again")).clicked() { app.search(); }
    });
    notice(ui, Kind::Note, "Not installed yet?", "You need The Lord of the Rings: Conquest for Windows PCs. The Xbox 360, PlayStation 3 and Nintendo DS versions do not work. Install your own copy, then press \u{201c}Look again\u{201d}.", |_| ());
}

/// One of the two programs is there, but cannot be used. The game itself says the same.
fn unusable(app: &mut App, ui: &mut Ui, r: &Report) {
    let Some(m) = r.misfit() else { return };
    let fine = matches!(m.why, Why::Protected | Why::OtherBuild { .. });
    h1(ui, match m.why {
        Why::Protected | Why::OtherBuild { .. } => "This copy cannot be used yet",
        Why::Changed => "This copy is changed or damaged",
        Why::Blocked | Why::Unreadable => "A file of your game cannot be read",
        _ => "A file of your game is damaged",
    });
    text(ui, &m.found(&r.folder.display().to_string(), known_time(&m.file)));
    text(ui, m.meaning());
    if fine {
        text(ui, &format!("If you like, save a report and tell about it at **{}**. It may help to support your copy later.", crate::PROJECT));
        // Checking the same file again would never help here.
        return row(ui, |ui| {
            if ui.add(main("Save a report")).clicked() { app.go(Page::Report); }
            if ui.add(button("Choose another folder")).clicked() { app.choose_folder(); }
            if ui.add(quiet("Check again")).clicked() { app.check_again(); }
        });
    }
    row(ui, |ui| {
        if ui.add(main("Check again")).clicked() { app.check_again(); }
        if ui.add(button("Choose another folder")).clicked() { app.choose_folder(); }
        if ui.add(quiet("Save a report")).clicked() { app.go(Page::Report); }
    });
}
fn locked(app: &mut App, ui: &mut Ui, r: &Report) {
    h1(ui, "Windows does not let us read your game");
    let file = r.needed.iter().find(|f| f.1 == Fault::Locked).map_or(PROGRAM, |f| f.0);
    let m = Misfit { file: file.into(), why: Why::Locked, facts: String::new() };
    text(ui, &m.found(&r.folder.display().to_string(), 0));
    text(ui, m.meaning());
    row(ui, |ui| {
        if ui.add(main("Choose the folder")).clicked() { app.choose_folder(); }
        if ui.add(button("Check again")).clicked() { app.check_again(); }
    });
}

fn directx(app: &mut App, ui: &mut Ui) {
    let lacks = app.files.as_ref().map_or(String::new(), |r| r.directx.join(" and "));
    h1(ui, "One thing from Microsoft is missing");
    text(ui, "The game needs a few files that Windows does not include. Microsoft offers them for free.");
    group(ui, |ui| {
        say(ui, Kind::Ok, |ui| text(ui, "Game files"));
        say(ui, Kind::Bad, |ui| { text(ui, "DirectX 9 files"); small(ui, &format!("{lacks} not found on this PC")); });
    });
    // The download only unpacks files; whoever stops there still lacks them.
    for (n, s) in ["Press the button below. Microsoft\u{2019}s page opens in your browser.",
        "Press \u{201c}Download\u{201d} there and open the file. It asks for a folder: choose a new, empty one.",
        "Open that folder, start **DXSETUP** and follow it to the end. Then come back and press \u{201c}Check again\u{201d}."].into_iter().enumerate() { step(ui, n + 1, |ui| text(ui, s)); }
    row(ui, |ui| {
        if ui.add(main("Open Microsoft\u{2019}s download page")).clicked() { app.out.open(DIRECTX_PAGE); }
        if ui.add(button("Check again")).clicked() { app.check_again(); }
    });
    small(ui, "Conquest Rust downloads nothing by itself.");
}

pub fn name(app: &mut App, ui: &mut Ui, new: bool, place: Rect) { beside(ui, place, "name", |ui| about_name(app, ui, new)); }
fn about_name(app: &mut App, ui: &mut Ui, new: bool) {
    h1(ui, if app.first { "What should the others call you?" } else { "Change your name" });
    ui.spacing_mut().item_spacing.y = 8.0;
    label(ui, "Your name");
    let width = ui.available_width().min(460.0);
    let r = field(ui, "name", &mut app.name_form, "Your name", "", 60, width);
    if new { r.request_focus(); }
    if r.changed() {
        let count = |s: &str| s.trim_start().chars().count();
        app.name_odd = count(&app.name_form) > count(&crate::settings::clean_name(&app.name_form, usize::MAX));
        app.name_form = crate::settings::clean_name(&app.name_form, NAME);
        app.name_missing = false;
    }
    if app.name_odd { text_sized(ui, "The game can only show the letters A to Z, numbers, spaces and - _ '.", 14.5, BAD); }
    else if app.name_missing { text_sized(ui, "Type a name first. Any name will do.", 14.5, BAD); }
    else { small(ui, "Up to 15 letters and numbers. Other players see it, so better not your full name."); }
    if app.hosted.is_some() || app.visited.is_some() { small(ui, "The others see your new name the next time you open or join a game."); }
    ui.add_space(8.0);
    let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    row(ui, |ui| {
        if ui.add(main(if app.first { "Continue" } else { "Save" }).big()).clicked() || enter {
            app.save_name();
            // Nothing was typed: the next key goes into the field again.
            if app.name_missing { r.request_focus(); }
        }
        if !app.first && ui.add(quiet("Back")).clicked() { app.go_home(); }
    });
}

/// What one can do on the first page: under which word the last choice is kept,
/// title, about it, word of the band.
fn choices(app: &App) -> [(&'static str, &'static str, &'static str, &'static str); 3] {
    // Without a meeting server there are no public games, and nothing is said of them.
    let join = if app.net.has_server() { "A friend sent you an invite, or you pick a public game." } else { "A friend sent you an invite. Or someone in your home is playing." };
    [
        ("alone", "Play alone", "Campaign, training and battles against the computer.", "Play"),
        ("host", "Host a game", "You choose the battle and send your friends an invite. One of you does this.", "Host"),
        ("join", "Join a game", join, "Join"),
    ]
}

pub fn home(app: &mut App, ui: &mut Ui, place: Rect) {
    let all = choices(app);
    // One is always lit: the one under the pointer or at the keyboard, else the last one used.
    let last = all.iter().position(|c| c.0 == app.settings.own.get("last_choice")).unwrap_or(1);
    let lit = all.iter().position(|c| ui.ctx().read_response(ui.scope_id().with(c.1)).is_some_and(|r| r.hovered() || at_keys(ui, &r))).unwrap_or(last);
    let mut pressed = None;
    let help = quiet("First time? How to play together");
    let to_help = if place.width() < 660.0 {
        ui.add_space(14.0);
        let above = ui.cursor().top();
        newer(app, ui);
        let above = ui.cursor().top() - above;
        messages(app, ui);
        // As large as the rest leaves room for.
        let high = (place.height() - known(ui, "home without logo", 340.0) - 12.0 - above).min(129.0);
        if high > 60.0 {
            let width = (place.width() * 0.8).min(high * LOGO);
            let (rect, _) = ui.allocate_exact_size(vec2(place.width(), width / LOGO), Sense::hover());
            logo(app, ui, Rect::from_center_size(rect.center(), vec2(width, width / LOGO)));
            ui.add_space(6.0);
        }
        let from = ui.cursor().top();
        for (n, c) in all.iter().enumerate() { if low_column(ui, c.1, c.2, n == lit).clicked() { pressed = Some(n); } }
        let r = row_in_middle(ui, "first time", |ui| ui.add(help)).clicked();
        ui.add_space(16.0);
        learn(ui, "home without logo", ui.cursor().top() - from + 14.0 + 14.0);
        r
    } else {
        let gap = if place.width() > 1000.0 { 24.0 } else { 12.0 };
        let width = ((place.width() - 2.0 * gap) / 3.0).min(352.0).floor();
        let own = column_height(ui, &all.map(|c| c.2), width);
        let high = if place.height() > 560.0 { own.max(226.0) } else { own };
        // At the right, beside Sauron: how the game stands, then the name of the game.
        let half = Rect::from_min_max(pos2(place.left() + place.width() * if place.width() >= TWO { 0.48 } else { 0.0 }, place.top()), place.max);
        let line = known(ui, "newer", 0.0);
        let told = line + known(ui, "messages", 0.0);
        let top = (place.bottom() - 22.0 - high).max(place.top() + told + 62.0);
        let (_, took) = at(ui, place.translate(vec2(0.0, 14.0)), |ui| newer(app, ui));
        learn(ui, "newer", if took.height() > 4.0 { took.height() + 8.0 } else { 0.0 });
        let (_, took) = at(ui, half.translate(vec2(0.0, 14.0 + line)), |ui| { ui.spacing_mut().item_spacing.y = 10.0; messages(app, ui); });
        learn(ui, "messages", if took.height() > 4.0 { took.height() + 14.0 } else { 0.0 });
        let left = place.center().x - (3.0 * width + 2.0 * gap) / 2.0;
        for (n, c) in all.iter().enumerate() {
            let rect = Rect::from_min_size(pos2(left + n as f32 * (width + gap), top), vec2(width, high));
            if column(ui, rect, c.1, c.2, c.3, n == lit).clicked() { pressed = Some(n); }
        }
        let free = top - place.top() - told;
        let middle = if place.width() >= TWO { place.left() + place.width() * 0.735 } else { place.center().x };
        // Logo, a gap and the line below it: 252 high in the window that opens.
        let large = (540.0 * (free / 410.0).clamp(1.0, 1.35)).min(place.width() * 0.55).min((free - 76.0) * LOGO);
        let above = if large > 200.0 { large / LOGO + 46.0 * (free / 410.0).clamp(0.3, 1.2) } else { 0.0 };
        let from = top - free + ((free - above - 40.0) * 0.367).max(6.0);
        if above > 0.0 { logo(app, ui, Rect::from_min_size(pos2(middle - large / 2.0, from), vec2(large, large / LOGO))); }
        let line = Rect::from_min_size(pos2(middle - 230.0, from + above), vec2(460.0, 42.0));
        crate::game_art::draw::band(ui.painter(), line, &crate::game_art::draw::fading(thin(crate::theme::SHADE, 0.69), 0.25, 0.75));
        let r = at(ui, line, |ui| row_in_middle(ui, "first time", |ui| ui.add(help))).0.clicked();
        super::end(ui, place, top + high + 22.0);
        r
    };
    if to_help { app.go(Page::HelpWith(crate::net::Topic::Together)); }
    let Some(n) = pressed else { return };
    // Nobody has to know if it cannot be kept.
    app.settings.own.set("last_choice", all[n].0);
    match n { 0 => app.play_alone(), 1 => app.go(Page::Host), _ => app.go(Page::Join) }
}

/// Width of the game's name for one of height.
const LOGO: f32 = 1971.0 / 605.0;
/// The name of the game in its golden letters; without its files that of the launcher.
fn logo(app: &App, ui: &mut Ui, rect: Rect) {
    let r = ui.interact(rect, ui.scope_id().with("logo"), Sense::hover());
    r.widget_info(|| WidgetInfo::labeled(Role::Image, true, "The Lord of the Rings: Conquest"));
    let want = Want::new(Of::Logo);
    if app.art.paint(ui.painter(), rect, &want, Color32::WHITE) || app.art.state(ui.ctx(), rect, &want) == State::Coming { return; }
    let lay = |size: f32| ui.painter().layout_no_wrap("Conquest Launcher".into(), head(size), TEXT);
    let size = (56.0 * rect.width() / lay(56.0).size().x).min(60.0);
    let words = lay(size);
    ui.painter().galley(rect.center() - words.size() / 2.0, words, TEXT);
}

/// The launcher lies alone in its folder: most often it was opened inside a ZIP file.
fn lost(app: &App, ui: &mut Ui) {
    if app.out.program_there() { return; }
    notice(ui, Kind::Bad, "\u{201c}Conquest Rust.exe\u{201d} is missing", "It has to be in the same folder as this launcher. If you opened the launcher inside a ZIP file, close it, unpack the whole file into a folder and start it there.", |_| ());
}

/// A newer version is there: one line that nobody has to answer.
fn newer(app: &mut App, ui: &mut Ui) {
    let Some((needed, line)) = app.newer().map(|n| (n.needed(), n.line())) else { return };
    strip(ui, if needed { Kind::Warn } else { Kind::Note }, &line, |ui| {
        if app.can_update() { if ui.add(button("Update")).clicked() { app.update(); } } else if ui.add(button("Get it")).clicked() { app.get_it(); }
        if ui.add(quiet("Later")).clicked() { app.later(); }
    });
}

/// How the game stands, above the choices.
fn messages(app: &mut App, ui: &mut Ui) {
    lost(app, ui);
    if app.not_saved {
        notice(ui, Kind::Warn, "Your settings could not be saved", "Conquest Rust needs a folder it may write to. Move it to one of your own folders, for example your documents.", |_| ());
    }
    if app.started.is_some() {
        let what = match &app.said {
            None | Some(Said::Starting) => "It is starting. This can take a little.".into(),
            Some(Said::Loading(map)) => format!("Loading {}.", crate::maps::name_of(map)),
            Some(Said::Error(e)) => format!("It says: {e}"),
            Some(_) => "You can leave this window open or close it.".into(),
        };
        notice(ui, Kind::Ok, "The game is running", &what, |ui| {
            if ui.add(button("Show the game")).clicked() { app.show_game(); }
            if ui.add(quiet("Close the game")).clicked() { app.games.close(); }
        });
    }
    troubles(app, ui);
}

/// The player wants to play with others, but the game runs already for this player alone.
pub fn alone(app: &mut App, ui: &mut Ui) {
    if !app.plays_alone() { return; }
    notice(ui, Kind::Warn, "The game is still open from playing alone", "Close it first. Then you can play with the others.", |ui| {
        if ui.add(main("Close the game")).clicked() { app.games.close(); }
        if ui.add(button("Show the game")).clicked() { app.show_game(); }
    });
}

/// What went wrong with the game.
pub fn troubles(app: &mut App, ui: &mut Ui) {
    if app.late() {
        notice(ui, Kind::Warn, "The game takes longer than usual", "Look at the game: it may show a message. If it only shows its own menu, it is older than this launcher. Then get the newest Conquest Rust.", |ui| {
            // The first page has these buttons already.
            if app.page == Page::Home { return; }
            if ui.add(button("Look at the game")).clicked() { app.show_game(); }
            if ui.add(quiet("Close the game")).clicked() { app.games.close(); }
        });
    }
    if let Some(why) = app.start_trouble.clone() {
        if told(ui, Kind::Bad, "The game could not be started", &why, |_| ()) { app.start_trouble = None; }
    }
    // Among others the page itself has the button that leads back into the battle.
    let by_itself = app.hosted.is_none() && !app.visited.as_ref().is_some_and(|v| v.entered);
    match app.last_end.clone() {
        Some(End::Crashed(cause)) => {
            let why = match cause {
                Cause::Unknown if !app.mods_on().is_empty() => "You have mods on. Switch them off and try again. Your saved games are safe.".into(),
                Cause::Unknown => format!("Your saved games are safe. If it happens again, save a report and tell about it at {}.", crate::PROJECT),
                Cause::Graphics => "The graphics card stopped drawing. Often a newer driver for it helps. Your saved games are safe.".into(),
                Cause::Files(ref f) => format!("A file of the game is damaged: {}. Install the game again. Your saved games are safe.", f.replace('/', "\\")),
            };
            if told(ui, Kind::Bad, "The game stopped because of an error", &why, |ui| {
                if by_itself && ui.add(button("Play again")).clicked() { app.play_alone(); }
                if matches!(cause, Cause::Files(_)) && ui.add(button("Check my game files")).clicked() { app.check_again(); app.go(Page::Settings(Section::Files)); }
                if cause == Cause::Unknown && !app.mods_on().is_empty() && ui.add(button("Look at my mods")).clicked() { app.last_end = None; app.go(Page::Settings(Section::Mods)); }
                if ui.add(button("Save a report")).clicked() { app.last_end = None; app.go(Page::Report); }
            }) { app.last_end = None; }
        }
        Some(End::NotStarted) => if told(ui, Kind::Bad, "The game did not start", "It has shown a message that says why.", |ui| {
            if by_itself && ui.add(button("Try again")).clicked() { app.play_alone(); }
            if ui.add(button("What can I do?")).clicked() { app.last_end = None; app.go(Page::HelpWith(crate::net::Topic::Start)); }
        }) { app.last_end = None; },
        // The page of the own game says it in a line below its heading.
        Some(End::Over(why)) if app.hosted.is_some() && why == MATCH_OVER => {}
        Some(End::Over(why)) => {
            // The host may only have gone back to the launcher: nobody has to find a new game.
            let host = app.visited.as_ref().filter(|v| v.entered && v.link.state() == Visiting::In).map(|v| v.found.as_ref().map(|f| f.host.clone()).filter(|h| !h.is_empty()).unwrap_or("the host".into()));
            let (title, next) = match host {
                Some(host) if why == MATCH_OVER => ("The match is over", format!("You are still connected to {host}. The next battle starts by itself.")),
                Some(host) if why == HOST_ENDED => ("This battle is over", format!("You are still connected to {host}. The next battle starts by itself.")),
                Some(host) => ("The battle has ended for you", format!("{why} You are still connected to {host}. Go back into the battle, or wait here for the next one.")),
                None => ("The game has closed", why),
            };
            if told(ui, Kind::Note, title, &next, |_| ()) { app.last_end = None; }
        }
        Some(End::Closed) | None => {}
    }
}
