//! Opening a game for others, and joining somebody else's.

use super::{TWO, end};
use crate::app::{App, Dialog, Page, Section, Visited};
use crate::game::{End, Said};
use crate::maps::{MAPS, Mode};
use crate::net::{Doing, List, Near, Person, Topic, Visiting};
use crate::parts::*;
use crate::rules::{RULES, USUAL};
use crate::theme::*;
use egui::{Align, Frame, Key, Layout, Margin, Rect, Sense, Stroke, Ui, pos2, vec2};

/// For the third friend.
const FOR_TWO: &str = "The campaign is for two players, and both places are taken. You get in only if one of them leaves.";
/// Width of the plate beside the painting.
const SIDE: f32 = 344.0;

/// Left and right part of a page with a plate at its side.
fn two_parts(place: Rect, gap: f32) -> (Rect, Rect) {
    let x = place.right() - SIDE;
    (Rect::from_min_max(place.min, pos2(x - gap, place.bottom())), Rect::from_min_max(pos2(x, place.top() + 20.0), place.max))
}

// ---- choosing a battle ----

pub fn host(app: &mut App, ui: &mut Ui, place: Rect) {
    app.fit_map();
    let next = app.hosted.is_some();
    let title = if next { "Choose the next battle" } else { "Choose your battle" };
    let mode = |app: &mut App, ui: &mut Ui| {
        segments(ui, &mut app.form.mode, &Mode::ALL.map(Mode::name));
        ui.add_space(6.0);
        text_sized(ui, app.mode().say(), 18.0, TEXT);
        if !next { small(ui, "Campaign for two: press Play alone, then Multiplayer, Online Game, Create Game, War of the Ring."); }
        if app.mods_decide { say(ui, Kind::Note, |ui| text(ui, "You have mods on that change levels. Everybody who joins needs the same ones.")); }
        if let Some(t) = app.form.trouble.clone() {
            ui.add_space(4.0);
            if told(ui, Kind::Bad, &t.title, &t.text, |_| ()) { app.form.trouble = None; }
        }
    };
    if place.width() < TWO {
        ui.add_space(16.0);
        h1(ui, title);
        mode(app, ui);
        ui.add_space(8.0);
        low_name(app, ui);
        maps(app, ui);
        PLATE.show(ui, |ui, _| if next { next_box(app, ui) } else { battle_box(app, ui, None); });
        ui.add_space(16.0);
        return;
    }
    // The battlefields stand at the lower edge and the plate above them; between them
    // is as much of the painting as the window has room for.
    let (left, right) = two_parts(place, 20.0);
    let need = known(ui, "side plate", 492.0);
    // Open rules push the battlefields down where they need more room.
    let rules_need = if app.form.see_rules { left.top() + 60.0 + known(ui, "rules plate", 400.0) } else { 0.0 };
    let tiles = (place.bottom() - 22.0 - (TILE.y + 38.0)).max(right.top() + need + 22.0).max(rules_need + 22.0);
    let low = tiles - 22.0;
    let upper = Rect::from_min_max(left.min + vec2(0.0, 14.0), pos2(left.right(), low));
    if app.form.see_rules {
        at(ui, upper, |ui| h1(ui, title));
        let plate = Rect::from_min_max(pos2(left.left(), left.top() + 60.0), pos2(left.right() - 20.0, low));
        let mut own = 0.0;
        Plate { dark: 0.92, ..PLATE }.at(ui, plate, |ui, _| { rules(app, ui); own = ui.min_rect().height() + 44.0; });
        learn(ui, "rules plate", own);
    } else {
        at(ui, upper, |ui| { ui.spacing_mut().item_spacing.y = 8.0; h1(ui, title); mode(app, ui) });
        let map = Rect::from_min_size(pos2(left.right() - 114.0, low - 112.0), vec2(100.0, 112.0));
        let level = app.map().id;
        let room = if has_map(ui, level) { map.left() - 14.0 } else { left.right() };
        at_with(ui, Rect::from_min_max(pos2(left.left(), low - 90.0), pos2(room, low + 4.0)), Layout::bottom_up(Align::Min), |ui| place_name(ui, app.map().name, 58.0));
        if map_button(ui, map, level) { app.dialog = Some(Dialog::Map(level.into())); }
    }
    let (_, row) = at(ui, Rect::from_min_max(pos2(place.left(), tiles), place.max), |ui| maps(app, ui));
    let least = (low - right.top()).min(492.0);
    let (_, side) = if next {
        PLATE.at(ui, Rect::from_min_size(right.min, vec2(SIDE, 0.0)), |ui, _| next_box(app, ui))
    } else {
        let mut pushed = 0.0;
        let shown = Plate { margin: Margin::symmetric(20, 17), ..PLATE }.at(ui, Rect::from_min_size(right.min, vec2(SIDE, least)), |ui, bottom| pushed = battle_box(app, ui, Some(bottom)));
        learn(ui, "side plate", shown.1.height() - pushed);
        shown
    };
    end(ui, place, row.bottom().max(side.bottom()) + 16.0);
}

/// Name and map of the chosen place where there is only one column.
fn low_name(app: &mut App, ui: &mut Ui) {
    let level = app.map().id;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 88.0), Sense::hover());
    let map = Rect::from_min_size(pos2(rect.right() - 76.0, rect.top()), vec2(76.0, 88.0));
    let room = if has_map(ui, level) { map.left() - 12.0 } else { rect.right() };
    at_with(ui, Rect::from_min_max(rect.min, pos2(room, rect.bottom())), Layout::left_to_right(Align::Max), |ui| place_name(ui, app.map().name, 40.0));
    if map_button(ui, map, level) { app.dialog = Some(Dialog::Map(level.into())); }
}

/// The game's own choices for a battle, in as many columns as there is room for.
fn rules(app: &mut App, ui: &mut Ui) {
    let mode = app.mode();
    let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
    at_with(ui, head.with_max_x(head.right() - 146.0), Layout::left_to_right(Align::Center), |ui| h2(ui, &format!("Rules for {}", mode.name())));
    let done = at_with(ui, head, Layout::right_to_left(Align::Center), |ui| ui.add(button("Done").titled().at_least(136.0))).0;
    if done.clicked() { app.form.see_rules = false; }
    rule(ui);
    rules_fields(app, ui);
}
fn rules_fields(app: &mut App, ui: &mut Ui) {
    let mode = app.mode();
    let whole = ui.available_width();
    let columns: f32 = if whole >= 560.0 { 2.0 } else { 1.0 };
    let gap = 40.0;
    let width = ((whole + gap) / columns - gap).floor().min(320.0).min(whole);
    let open: Vec<usize> = (0..RULES.len()).filter(|n| RULES[*n].open(mode, &app.form.rules)).collect();
    for line in open.chunks(columns as usize) {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for &n in line {
                let r = &RULES[n];
                ui.vertical(|ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 5.0;
                    label(ui, r.title);
                    let words: Vec<String> = r.values.iter().map(|v| v.1.to_string()).collect();
                    select(ui, r.title, &mut app.form.rules[n], &words, width);
                });
            }
        });
    }
    small(ui, "If all of you want to fight on the same side, let everybody choose freely.");
    if changed(app) > 0 && ui.add(quiet("Back to the game\u{2019}s own rules")).clicked() { app.form.rules = USUAL; }
}
/// How many rules are not the game's own. Those that do not count now are left out.
fn changed(app: &App) -> usize {
    RULES.iter().enumerate().filter(|(n, r)| r.open(app.mode(), &app.form.rules) && app.form.rules[*n] != USUAL[*n]).count()
}
/// How the rules stand. They open over the painting, or in one column right here.
fn rules_line(app: &mut App, ui: &mut Ui, low: bool) {
    let about = match changed(app) { 0 => "The game\u{2019}s own".to_string(), n => format!("{n} changed") };
    let open = app.form.see_rules;
    if setting(ui, "Rules", &about, 124.0, |ui| ui.add(button(if open && low { "Done" } else { "See them" }).wide())).clicked() { app.form.see_rules = !open; }
    if open && low { rules_fields(app, ui); }
}

/// All battlefields in one row, or on more lines if the window is narrow.
fn maps(app: &mut App, ui: &mut Ui) {
    let whole = ui.available_width();
    let mode = app.mode();
    // Those that fit come first, so that nobody has to look for them.
    let (fit, rest): (Vec<_>, Vec<_>) = MAPS.iter().enumerate().partition(|m| m.1.has(mode));
    let all: Vec<_> = fit.into_iter().chain(rest).collect();
    let one_row = whole >= all.len() as f32 * (TILE.x + 3.0);
    let (columns, size, gap) = if one_row { (all.len(), TILE, (whole - all.len() as f32 * TILE.x) / (all.len() - 1) as f32) } else {
        let n = ((whole + 10.0) / 108.0).floor().clamp(3.0, 7.0);
        let width = ((whole + 10.0) / n - 10.0).floor().min(120.0);
        (n as usize, (vec2(width, (width * TILE.y / TILE.x).round())), 10.0)
    };
    ui.spacing_mut().item_spacing = vec2(gap, 10.0);
    for line in all.chunks(columns) {
        ui.horizontal_top(|ui| for (n, m) in line {
            let lacks = if !m.has(mode) { Some("not in this mode") } else if app.lacks_level(m.id) { Some("files are missing") } else { None };
            if tile(ui, size, m.name, m.id, *n == app.form.map, lacks).clicked() { app.form.map = *n; }
        });
    }
}

/// `bottom` is where the plate ends, if its button is to stand there. Tells how far
/// the button was pushed down for it.
fn battle_box(app: &mut App, ui: &mut Ui, bottom: Option<f32>) -> f32 {
    // As high as the window that opens: the button at its end has to be in sight.
    let room = bottom.map_or(f32::INFINITY, |b| b - ui.cursor().top());
    // Without the public games there is more of it for each.
    ui.spacing_mut().item_spacing.y = if room < 455.0 { 8.0 } else if app.net.has_server() || bottom.is_none() { 11.0 } else { 17.0 };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 5.0;
        label(ui, "Name of the game");
        let width = ui.available_width();
        if field(ui, "game name", &mut app.form.name, "Name of the game", "", 60, width).changed() { app.form.name = crate::settings::clean_name(&app.form.name, 24); }
    });
    rule(ui);
    let friends = app.form.players - 1;
    setting(ui, "Players", &format!("You and up to {friends} {}. This number is final.", if friends == 1 { "friend" } else { "friends" }), 124.0, |ui| stepper(ui, &mut app.form.players, 2..=16, ["Fewer players", "More players"]));
    rule(ui);
    rules_line(app, ui, bottom.is_none());
    rule(ui);
    setting(ui, "Show it in my home", "People on the same Wi-Fi see it and can ask to be let in.", SWITCH, |ui| switch(ui, &mut app.form.show_home, "Show it in my home"));
    if app.net.has_server() {
        rule(ui);
        let about = if app.settings.own.yes("hide_address", false) { "Everybody sees it and its name in the list. Strangers can join." } else { "Strangers can join and can find out your internet address." };
        let mut all = app.form.show_all;
        if setting(ui, "Show my game to everyone", about, SWITCH, |ui| switch(ui, &mut all, "Show my game to everyone").changed()) { app.show_all(all); }
        if all {
            let mut hide = app.settings.own.yes("hide_address", false);
            rule(ui);
            if setting(ui, "Hide my address from guests", "Everything goes through the server. This can be a little slower.", SWITCH, |ui| switch(ui, &mut hide, "Hide my address from guests").changed()) { app.keep("hide_address", if hide { "yes" } else { "no" }); }
        }
    }
    let from = ui.cursor().top();
    if let Some(b) = bottom { down_to(ui, b, 58.0); }
    let pushed = ui.cursor().top() - from;
    if ui.add(main("Create the game").big().wide()).clicked() { app.create(); }
    pushed
}

/// Everything but the battle stays as it is.
fn next_box(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 12.0;
    let low = place_is_low(ui);
    h2(ui, app.map().name);
    dim(ui, app.mode().name());
    rule(ui);
    rules_line(app, ui, low);
    rule(ui);
    text(ui, "Your friends stay connected, and your invite stays the same.");
    if ui.add(main("Choose this battle").big().wide()).clicked() { app.change(); }
    if ui.add(button("Back").wide()).clicked() { app.go(Page::Hosted); }
}
fn place_is_low(ui: &Ui) -> bool { ui.ctx().content_rect().width() < TWO + 56.0 }

// ---- the own game ----

/// What is true of a page about one battle: how it stands, the name of the place,
/// and a line about it.
fn battle_title(ui: &mut Ui, title: &str, place: &str, line: &str, low: bool) {
    ui.spacing_mut().item_spacing.y = 2.0;
    title_of_state(ui, title);
    if !place.is_empty() { ui.add_space(12.0); place_name(ui, place, if low { 40.0 } else { 58.0 }); }
    if !line.is_empty() { if place.is_empty() { ui.add_space(12.0); } text_sized(ui, line, 19.0, TEXT); }
    ui.spacing_mut().item_spacing.y = 10.0;
}

pub fn hosted(app: &mut App, ui: &mut Ui, place: Rect) {
    let two = place.width() >= TWO;
    if app.hosted.is_none() { return app.go(Page::Home); }
    if !two {
        ui.add_space(14.0);
        hosted_head(app, ui, true);
        for n in 1..=2 { PLATE.show(ui, |ui, _| hosted_step(app, ui, n)); }
        PLATE.show(ui, |ui, _| hosted_people(app, ui, None));
        ui.add_space(16.0);
        return;
    }
    let (left, right) = two_parts(place, 16.0);
    // The name of the place gets smaller if the rest would not fit otherwise.
    let small = known(ui, "small name", 0.0) > 0.0;
    let saves = place_height(ui, 58.0) - place_height(ui, 40.0);
    let (_, upper) = at(ui, Rect::from_min_max(left.min + vec2(0.0, 7.0), left.max), |ui| hosted_head(app, ui, small));
    // Both steps are as high as the higher one, and stand at the lower edge.
    let need = [known(ui, "step 1", 312.0), known(ui, "step 2", 312.0)];
    let whole = upper.bottom() + 14.0 + need[0].max(need[1]) + if small { saves } else { 0.0 };
    learn(ui, "small name", if whole > place.bottom() - 26.0 { 1.0 } else { 0.0 });
    let high = need[0].max(need[1]).max(312.0_f32.min(place.bottom() - 26.0 - upper.bottom() - 14.0));
    let from = (place.bottom() - 26.0 - high).max(upper.bottom() + 14.0);
    let first = ((left.width() - 16.0) * 0.54).round();
    let played = app.hosted.as_ref().is_some_and(|h| h.played);
    let mut x = left.left();
    for n in 1..=2 {
        let width = if (n == 1) != played { first } else { left.width() - 16.0 - first };
        let mut own = 0.0;
        Plate { margin: Margin::symmetric(20, 20), ..PLATE }.at(ui, Rect::from_min_size(pos2(x, from), vec2(width, high)), |ui, _| { hosted_step(app, ui, n); own = ui.min_rect().height() + 40.0; });
        learn(ui, ["step 1", "step 2"][n - 1], own);
        x += width + 16.0;
    }
    let bottom = from + high;
    PLATE.at(ui, Rect::from_min_max(right.min, pos2(right.right(), bottom)), |ui, b| hosted_people(app, ui, Some(b)));
    end(ui, place, bottom + 26.0);
}

fn hosted_head(app: &mut App, ui: &mut Ui, low: bool) {
    let running = app.started.is_some() && !app.plays_alone();
    let Some(h) = &app.hosted else { return };
    // One line for the newest is enough; the others have mostly the same trouble.
    let refused = h.link.refused();
    let (battle, reach, invite, guests) = (h.battle.clone(), h.link.reach(), h.link.invite(), h.link.guests());
    let copied = h.copied.is_some() && h.copied == invite;
    let (asking, full) = (h.link.asking(), guests.len() as u32 + 1 >= battle.most);
    battle_title(ui, if running { "Your game is running" } else { "Your game is open" }, &battle.place(), &format!("{}, {}", battle.name, battle.kind()), low);
    // Once it is known and the invite is on its way, the room is needed for the rest.
    let short = reach.kind == Kind::Ok && (copied || running || !guests.is_empty() || !asking.is_empty());
    if short { say(ui, reach.kind, |ui| text(ui, &reach.title)); }
    if matches!(&app.last_end, Some(End::Over(why)) if why == super::start::MATCH_OVER) {
        dim(ui, if guests.is_empty() { "The match is over." } else { "The match is over. Your friends are still connected." });
    }
    super::start::troubles(app, ui);
    super::start::alone(app, ui);
    // Whoever stands at the door is waiting: a longer message comes after them.
    ask_host(app, ui, &asking, full);
    if !short { notice(ui, reach.kind, &reach.title, &reach.text, |ui| {
        // An invite helps nobody outside the home then, but this page does.
        if let Some(t) = reach.help && ui.add(if reach.home_only && asking.is_empty() { main("What can I do?") } else { button("What can I do?") }).clicked() { app.go(Page::HelpWith(t)); }
        if reach.kind != Kind::Ok && reach.kind != Kind::Wait && ui.add(quiet("Check again")).clicked() && let Some(h) = &mut app.hosted { h.link.check_again(); }
    }); }
    if let Some(t) = refused.last() {
        let more = match refused.len() { 1 => String::new(), 2 => " One more could not join either.".into(), n => format!(" {} more could not join either.", n - 1) };
        if told(ui, Kind::Warn, &t.title, &format!("{}{more}", t.text), |_| ()) && let Some(h) = &mut app.hosted { h.link.forget_refused(); }
    }
}

/// After the first battle the next one matters more than the invite. Not as soon as
/// a friend comes in: the buttons would change places under the mouse.
fn hosted_step(app: &mut App, ui: &mut Ui, n: usize) {
    let alone = app.plays_alone();
    let running = app.started.is_some() && !alone;
    let Some(h) = &app.hosted else { return };
    let (not_copied, played, hidden) = (h.not_copied, h.played, h.hidden);
    let (reach, invite, guests, listed) = (h.link.reach(), h.link.invite(), h.link.guests(), h.link.listed());
    let (copied, changed) = (h.copied.is_some() && h.copied == invite, h.copied.is_some() && h.copied != invite && invite.is_some());
    // While somebody stands at the door, that question has the only golden button.
    let asked = !h.link.asking().is_empty();
    let gold = |text: &'static str, yes: bool| if yes && !asked { main(text) } else { button(text) };
    ui.spacing_mut().item_spacing.y = 11.0;
    if (n == 1) != played {
        h2(ui, &format!("{n}. {}", if reach.home_only { "Send this invite to people in your home" } else { "Send this invite" }));
        match &invite {
            None => { say(ui, Kind::Wait, |ui| dim(ui, "The invite is being made. This takes a few seconds.")); }
            Some(code) => {
                code_box(ui, code);
                row(ui, |ui| {
                    let b = if copied { button("Copy it again").sign("copy") } else { gold("Copy the invite", !((running || played) && !changed || reach.home_only)).sign("copy") };
                    if ui.add(b).clicked() {
                        ui.ctx().copy_text(message(code));
                        app.wishes.copied = Some(code.clone());
                    }
                    if ui.add(quiet("Make a new invite")).clicked() { app.dialog = Some(Dialog::NewInvite); }
                });
                let line = |ui: &mut Ui, kind: Kind, words| { say(ui, kind, |ui| text_sized(ui, words, 16.0, kind.colour())); };
                if not_copied { line(ui, Kind::Warn, "Windows did not copy it. Please press the button again."); }
                else if copied { text_sized(ui, "Copied. Paste it into a chat with your friends. It tells them what to do.", 16.0, GOOD); }
                if changed && !not_copied { line(ui, Kind::Warn, "The invite has changed. Send the new one."); }
            }
        }
        small(ui, &format!("Send it only to friends: whoever has it can join{}. It works until you close this game. Next time you send a new one.", if hidden { "" } else { " and can find out your internet address" }));
        match listed {
            Some(true) => { say(ui, Kind::Ok, |ui| small(ui, "Your game is in the list of public games. Anybody can join from there.")); }
            Some(false) => { say(ui, Kind::Warn, |ui| small(ui, "Your game is not in the list of public games at the moment. Friends can still join with your invite.")); }
            None => {}
        }
        return;
    }
    let line = match &app.said {
        _ if !running => "You can start right away. Friends can join before and after.".to_string(),
        None | Some(Said::Starting | Said::Menu | Said::Hosting) => "The game is starting. This can take a little.".into(),
        Some(Said::Loading(map)) if guests.is_empty() => format!("Loading {}.", crate::maps::name_of(map)),
        Some(Said::Loading(map)) => format!("Loading {}. Your friends\u{2019} games start now by themselves.", crate::maps::name_of(map)),
        Some(Said::Error(e) | Said::Left(e)) => format!("{e} The game closes in a moment."),
        _ => "The battle is on. Friends can still join with the same invite.".into(),
    };
    h2(ui, &format!("{n}. {}", if running { "Play" } else { "Start playing" }));
    text(ui, &line);
    let first = if running { "Show the game" } else { "Start playing" };
    if ui.add(gold(first, copied || running || played || !guests.is_empty()).big().wide().on(!alone)).clicked() { app.start_hosted(); }
    row(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if !running && ui.add(button("Change the battle")).clicked() { app.go(Page::Host); }
        if ui.add(quiet(if running { "End the game for everybody" } else { "Close this game" })).clicked() {
            if running || !guests.is_empty() { app.dialog = Some(Dialog::EndForAll) } else { app.end_for_all() }
        }
    });
    small(ui, "Keep this window open while you play. You can minimize it. If you close it, the game ends for everybody.");
}

fn hosted_people(app: &mut App, ui: &mut Ui, bottom: Option<f32>) {
    let Some(h) = &app.hosted else { return };
    let (battle, guests) = (h.battle.clone(), h.link.guests());
    let mut list = vec![Person { id: 0, you: true, name: app.name(), doing: app.doing(), delay: None, loss: 0.0, silent: 0, by_server: false }];
    list.extend(guests);
    if let Some((id, name)) = people(app, ui, &list, battle.most, true, bottom, &battle.map, &battle.kind()) { app.dialog = Some(Dialog::Remove(id, name)); }
}

/// What goes into the chat: a friend who never saw an invite must know what to do with it.
fn message(code: &str) -> String {
    format!("Play The Lord of the Rings: Conquest with me!\n1. Start Conquest Launcher. You need the game for Windows on your PC.\n2. Press \"Join a game\".\n3. Copy this whole message and press \"Paste\".\n\n{code}")
}

/// Those in the home network who have no invite: nobody of them gets in by themselves.
fn ask_host(app: &mut App, ui: &mut Ui, asking: &[(u32, String)], full: bool) {
    for (id, name) in asking {
        let about = if full { "Somebody in your home network. All places are taken: whoever you let in waits for the next free one." } else { "Somebody in your home network. Let in only people you know." };
        ui.push_id(id, |ui| Plate { margin: Margin { left: 22, right: 14, top: 10, bottom: 12 }, gold: true, ..PLATE }.show(ui, |ui, _| {
            let wide = ui.available_width() > 560.0;
            let words = |ui: &mut Ui| { ui.spacing_mut().item_spacing.y = 1.0; h2_over(ui, &format!("{name} wants to join")); text(ui, about); };
            let answer = |app: &mut App, ui: &mut Ui| {
                let (yes, no) = (ui.add(main("Let in").at_least(140.0)).clicked(), ui.add(button("No").at_least(90.0)).clicked());
                let Some(h) = &mut app.hosted else { return };
                if yes { h.link.let_in(*id); }
                if no { h.link.decline(*id); }
            };
            if !wide { words(ui); row(ui, |ui| answer(app, ui)); return; }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let width = ui.available_width() - 246.0;
                ui.vertical(|ui| { ui.set_width(width); words(ui); });
                answer(app, ui);
            });
        }));
    }
}

/// The invite, to be read and checked but not changed.
fn code_box(ui: &mut Ui, code: &str) {
    Frame::new().fill(WELL).stroke(Stroke::new(1.0, EDGE)).inner_margin(Margin::symmetric(13, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let mut job = egui::text::LayoutJob::simple(code.into(), mono(15.0), GOLD, ui.available_width());
        job.wrap.break_anywhere = true;
        let lines = ui.painter().layout_job(job);
        let r = ui.add(egui::Label::new(lines).selectable(true));
        r.widget_info(|| { let mut i = egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, "Invite"); i.current_text_value = Some(code.into()); i });
    });
}

/// Who is in the game, and at the lower end of the plate the map of the place.
/// Tells who is to be removed.
#[allow(clippy::too_many_arguments)]
fn people(app: &mut App, ui: &mut Ui, all: &[Person], most: u32, remove: bool, bottom: Option<f32>, level: &str, kind: &str) -> Option<(u32, String)> {
    let mut gone = None;
    ui.spacing_mut().item_spacing.y = 0.0;
    h2(ui, &format!("{} of {most} players", all.len()));
    ui.add_space(14.0);
    rule(ui);
    let mut list = |ui: &mut Ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        for p in all {
            let mut about = match (p.id, p.you) {
                (0, true) => "You, host".to_string(),
                (_, true) => "You".into(),
                (0, _) if p.silent == 0 => "Host".into(),
                _ if p.silent > 0 => format!("silent for {} s", p.silent),
                _ => match p.doing { Doing::Waiting | Doing::Stopped => "Ready", Doing::Loading | Doing::Open => "Loading", Doing::Playing => "Playing", Doing::NoFiles => "Lacks the files", Doing::OtherFiles => "Has other files" }.into(),
            };
            // A number tells most players nothing; trouble is told in words.
            if !p.you && p.silent == 0 && p.loss >= 5.0 { about += ", shaky connection"; }
            else if !p.you && p.silent == 0 && p.delay.is_some_and(|d| d >= 160) { about += ", slow connection"; }
            if person(ui, p.id, &p.name, &about, false, remove && !p.you) { gone = Some((p.id, p.name.clone())); }
        }
        let free = most.saturating_sub(all.len() as u32);
        // One row for each, as in the lobby of the game; in one column that is too long.
        if bottom.is_some() { for _ in 0..free { person(ui, 0, "Free place", "", true, false); } }
        else if free > 0 { person(ui, 0, &format!("{free} {} free", if free == 1 { "place" } else { "places" }), "", true, false); }
        let far = all.iter().filter(|p| p.by_server && !p.you).count();
        if remove && far > 0 { ui.add_space(8.0); small(ui, &format!("{} through the meeting server. That can be a little slower.", if far == 1 { "One player comes".to_string() } else { format!("{far} players come") })); }
    };
    let map = has_map(ui, level);
    // The map gives way before the players do.
    let side = bottom.map_or(158.0, |b| (b - ui.cursor().top() - 5.0 * 38.0 - 14.0).clamp(0.0, 158.0));
    let map = map && side >= 90.0;
    match bottom {
        None => list(ui),
        Some(b) => { let high = b - ui.cursor().top() - if map { side + 14.0 } else { 0.0 }; scrolled(ui, "players", high.max(114.0), 11.0, false, list); }
    }
    if map {
        if let Some(b) = bottom { down_to(ui, b, side); } else { ui.add_space(14.0); }
        let name = crate::maps::name_of(level);
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), side), Sense::hover());
        let shown = Rect::from_min_size(rect.min, vec2(side, side));
        let seen = ui.interact(shown, ui.scope_id().with("map picture"), Sense::CLICK);
        let of = crate::game_art::Of::above(level).unwrap_or(crate::game_art::Of::Ground);
        app.art.paint(ui.painter(), shown, &crate::game_art::Want::new(of), egui::Color32::WHITE);
        ui.painter().rect_stroke(shown, 0, Stroke::new(if seen.hovered() { 2.0 } else { 1.0 }, if seen.hovered() { egui::Color32::WHITE } else { crate::game_art::draw::rgb(0x85888d) }), egui::StrokeKind::Inside);
        hand(ui, &seen);
        let words = Rect::from_min_max(pos2(shown.right() + 16.0, shown.center().y - 50.0), pos2(rect.right(), shown.bottom()));
        let r = at(ui, words, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            h3(ui, &name);
            dim(ui, kind);
            ui.add_space(8.0);
            ui.add(button("Map").wide().named(&format!("Show the map of {name}")))
        }).0;
        if r.clicked() || seen.clicked() { app.dialog = Some(Dialog::Map(level.into())); }
    }
    gone
}

// ---- joining ----

pub fn join(app: &mut App, ui: &mut Ui, new: bool, place: Rect) {
    // Without a meeting server there are no public games, and their place is free
    // for those at home.
    let public = app.net.public() != List::None;
    if place.width() < TWO {
        ui.add_space(16.0);
        h1(ui, "Join a game");
        ON_MAP.show(ui, |ui, _| with_invite(app, ui, new, 138.0));
        ON_MAP.show(ui, |ui, _| near(app, ui, None));
        if public { ON_MAP.show(ui, |ui, _| public_games(app, ui, None)); }
        ui.add_space(16.0);
        return;
    }
    at(ui, Rect::from_min_max(place.min + vec2(0.0, 16.0), place.max), |ui| h1(ui, "Join a game"));
    let (top, high) = (place.top() + 66.0, place.height() - 66.0 - 32.0);
    // The plates reach down to the foot only if there is a list or a game in them.
    let busy = app.visited.is_some() || app.join_trouble.is_some();
    let full = if public { matches!(app.net.public(), List::Games(g) if !g.is_empty()) } else { !app.net.near().is_empty() };
    let least = if public || full || busy { high } else { 0.0 };
    let (_, left) = ON_MAP.at(ui, Rect::from_min_size(pos2(place.left(), top), vec2(392.0, least)), |ui, _| {
        // The painting of the found game gives way to the words below it.
        let painting = (high - 40.0 - known(ui, "invite without painting", 380.0)).clamp(80.0, 138.0).floor();
        let from = ui.cursor().top();
        with_invite(app, ui, new, painting);
        learn(ui, "invite without painting", ui.min_rect().bottom() - from - painting);
        // What was found takes the room, unless there is something at home, too.
        if public && (!busy || !app.net.near().is_empty()) {
            ui.add_space(4.0);
            rule(ui);
            near(app, ui, None);
        }
    });
    let rect = Rect::from_min_max(pos2(place.left() + 408.0, top), pos2(place.right(), top));
    let rect = if full { rect.with_max_y(top + high) } else { rect };
    let (_, right) = ON_MAP.at(ui, rect, |ui, bottom| if public { public_games(app, ui, Some(bottom)) } else { near(app, ui, Some(bottom)) });
    end(ui, place, left.bottom().max(right.bottom()) + 32.0);
}

fn with_invite(app: &mut App, ui: &mut Ui, new: bool, painting_high: f32) {
    ui.spacing_mut().item_spacing.y = 12.0;
    h2(ui, "With an invite");
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        label(ui, "The invite you got");
        let empty = app.typed.is_empty();
        let width = ui.available_width();
        let r = field(ui, "invite", &mut app.typed, "The invite you got", "CONQUEST\u{2026}", 4000, width);
        if r.changed() { app.join_trouble = None; app.visited = None; }
        let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        // Ctrl+V puts it into the field; nobody should have to press anything after that.
        let pasted = r.has_focus() && ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Paste(_))));
        if (enter || pasted) && !app.typed.trim().is_empty() { app.typed(); }
        ui.add_space(6.0);
        let b = ui.add(if empty { main("Paste") } else { button("Paste").titled() }.tall().wide());
        if new { b.request_focus(); }
        if b.clicked() { app.wishes.paste = true; }
    });
    if let Some(t) = app.join_trouble.clone() {
        notice(ui, Kind::Bad, &t.title, &t.text, |ui| if t.again && ui.add(button("Try again")).clicked() { app.typed(); });
        return;
    }
    let Some(v) = &app.visited else {
        dim(ui, "Copy your friend\u{2019}s message, then press \u{201c}Paste\u{201d}. You see first what game it is, before you join.");
        return;
    };
    match v.link.state() {
        Visiting::Looking => long_wait(ui, "Looking for the game\u{2026}", "This can take up to half a minute."),
        Visiting::Failed(t) => notice(ui, Kind::Bad, &t.title, &t.text, |ui| {
            if t.again && ui.add(button("Try again")).clicked() { app.typed(); }
            if t.swap && ui.add(button("Host a game myself")).clicked() { app.leave(); app.go(Page::Host); }
            if ui.add(button("What can I do?")).clicked() { app.go(Page::HelpWith(Topic::Joining)); }
        }),
        Visiting::Closed => notice(ui, Kind::Bad, "The host has closed the game", "When there is a new game, you need a new invite. A campaign invite keeps working for three hours.", |_| ()),
        Visiting::Removed => notice(ui, Kind::Bad, "The host removed you from the game", "You can join other games, or open your own.", |_| ()),
        _ => found(app, ui, painting_high),
    }
}

/// The ring of letters with words beside it.
fn long_wait(ui: &mut Ui, title: &str, about: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        waiting(ui, 64.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_space(8.0);
            h3(ui, title);
            if !about.is_empty() { dim(ui, about); }
        });
    });
}

fn found(app: &mut App, ui: &mut Ui, painting_high: f32) {
    let Some(f) = app.visited.as_ref().and_then(|v| v.found.clone()) else { return };
    let full = f.players >= f.battle.most;
    let lacks = app.lacks_next();
    ui.add_space(3.0);
    rule(ui);
    ui.add_space(3.0);
    if crate::maps::map(&f.battle.map).is_some() {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), painting_high), Sense::hover());
        painting(ui.painter(), rect, &f.battle.map, 1.0);
    }
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        name_of_game(ui, &f.battle.name);
        text_sized(ui, &f.battle.line(), 17.0, TEXT);
        dim(ui, &format!("{} is the host. {} of {} players", f.host, f.players, f.battle.most));
        if !lacks && !app.other_files() && !full { let (kind, words) = connection(f.delay, 0.0); ui.add_space(2.0); say(ui, kind, |ui| text(ui, &words)); }
    });
    if lacks {
        say(ui, Kind::Bad, |ui| { text(ui, "Your copy lacks this battlefield"); small(ui, &format!("Your copy of the game has no files for {}.", f.battle.place())); });
        if ui.add(button("Check my game files")).clicked() { app.check_again(); app.go(Page::Settings(Section::Files)); }
        return;
    }
    if app.other_files() {
        say(ui, Kind::Bad, |ui| { text(ui, "Your game files are different"); small(ui, &other_files(&f.battle.place(), &f.host, app.may_try(), app.mods_decide)); });
        if app.mods_decide && ui.add(button("Look at my mods")).clicked() { app.go(Page::Settings(Section::Mods)); }
        if app.may_try() {
            let b = ui.add(main("Play anyway"));
            if let Some(v) = &mut app.visited && !std::mem::replace(&mut v.offered, true) { b.scroll_to_me(None); }
            if b.clicked() { app.try_anyway(); app.enter(); }
        }
        return;
    }
    if full { say(ui, Kind::Warn, |ui| text(ui, if f.battle.is_campaign() { FOR_TWO } else { "All places are taken. You can wait: you get in by yourself as soon as somebody leaves." })); }
    let b = ui.add(main(if full { "Wait for a place" } else { "Join" }).big().wide());
    // It is what the player waited for: Enter presses it, and it is in view.
    if let Some(v) = &mut app.visited && !std::mem::replace(&mut v.offered, true) { b.request_focus(); b.scroll_to_me(None); }
    if b.clicked() { app.enter(); }
}

/// `try_it`: with a friend it may be tried, see `App::may_try`.
fn other_files(place: &str, host: &str, try_it: bool, mods: bool) -> String {
    if mods { return format!("Your files for {place} are not the same as {host}\u{2019}s. You have mods on that change levels: everybody needs the same ones.{}", if try_it { " You can still try it, but you may see different things." } else { " Switch them off to join." }); }
    let what = if try_it { "You can still try it. If you see different things or a game stops, both of you need the game\u{2019}s original files." } else { "Everybody needs the game\u{2019}s original files. If one of you has changed them or uses mods, go back to the original ones." };
    format!("Your files for {place} are not the same as {host}\u{2019}s. {what}")
}

fn connection(delay: Option<u32>, loss: f32) -> (Kind, String) {
    let Some(d) = delay else { return (Kind::Ok, "The connection works".into()) };
    if loss >= 5.0 { return (Kind::Warn, format!("Shaky connection ({d} ms, {loss:.0} percent gets lost)")); }
    match d {
        0..80 => (Kind::Ok, format!("Good connection ({d} ms)")),
        80..160 => (Kind::Ok, format!("Fair connection ({d} ms)")),
        _ => (Kind::Warn, format!("Slow connection ({d} ms). Others may seem to jump.")),
    }
}

/// A list of games in a plate that ends at `bottom`: what does not fit scrolls.
/// `after` stands below it.
fn games(app: &mut App, ui: &mut Ui, name: &str, all: &[Near], ask: bool, bottom: Option<f32>, after: &[String]) {
    let below = |ui: &mut Ui| for t in after { small(ui, t); };
    let Some(b) = bottom else {
        ui.scope(|ui| { ui.spacing_mut().item_spacing.y = 0.0; for (n, g) in all.iter().enumerate() { offered(app, ui, g, ask, n); } });
        return below(ui);
    };
    let high = known(ui, "below the list", 20.0);
    let room = b - ui.cursor().top() - high - 12.0;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let own = all.len() as f32 * if ui.available_width() > 610.0 { ROW } else { LOW_ROW };
        scrolled(ui, name, own.min(room.max(ROW)), 11.0, false, |ui| for (n, g) in all.iter().enumerate() { offered(app, ui, g, ask, n); });
    });
    let took = ui.scope(|ui| { ui.spacing_mut().item_spacing.y = 4.0; below(ui) }).response.rect.height();
    learn(ui, "below the list", took);
}
const ROW: f32 = 84.0;
const LOW_ROW: f32 = 104.0;

fn public_games(app: &mut App, ui: &mut Ui, bottom: Option<f32>) {
    ui.spacing_mut().item_spacing.y = 12.0;
    let list = app.net.public();
    let r = h2(ui, "Public games");
    if let List::Games(games) = &list && !games.is_empty() {
        let words = if games.len() == 1 { "1 game".to_string() } else { format!("{} games", games.len()) };
        let at_end = Rect::from_min_max(pos2(r.rect.right(), r.rect.top()), pos2(ui.max_rect().right(), r.rect.bottom()));
        at_with(ui, at_end, Layout::right_to_left(Align::Center), |ui| dim(ui, &words));
    }
    match list {
        List::None => {}
        List::Looking => long_wait(ui, "Getting the list\u{2026}", ""),
        List::Silent => notice(ui, Kind::Warn, "The meeting server does not answer", "The list comes back by itself. You can still join with an invite.", |_| ()),
        List::OtherVersion => notice(ui, Kind::Warn, "The meeting server needs another version", "Get the newest version of Conquest Rust to see the list. You can still join with an invite.", |_| ()),
        List::Games(games) if games.is_empty() => {
            rule(ui);
            name_of_game(ui, "No public games right now");
            text_sized(ui, "Open one yourself: press \u{201c}Host a game\u{201d} and switch on \u{201c}Show my game to everyone\u{201d}.", 17.0, DIM);
            if ui.add(button("Host a game").titled()).clicked() { app.go(Page::Host); }
        }
        List::Games(all) => {
            const MOST: usize = 40;
            let mut after = vec![];
            if all.len() > MOST { after.push(format!("And {} more, with fewer players or no free places.", all.len() - MOST)); }
            after.push("You do not know these players. The host can find out your internet address, and the network code of the game is from 2009: we closed the holes we found, but somebody malicious may still crash your game, and we cannot rule out worse. If that worries you, play by invite with people you know.".into());
            games(app, ui, "public", &all[..all.len().min(MOST)], false, bottom, &after);
        }
    }
}

fn near(app: &mut App, ui: &mut Ui, bottom: Option<f32>) {
    ui.spacing_mut().item_spacing.y = 10.0;
    h2(ui, "In your home");
    let all = app.net.near();
    if app.net.offline() {
        h3(ui, &tunnel::Problem::NoNetwork.title());
        dim(ui, &tunnel::Problem::NoNetwork.text());
        return;
    }
    if all.is_empty() {
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            h3(ui, "No games in your home yet");
            dim(ui, "This is only for people on the same network as you. For a friend somewhere else you need an invite.");
        });
        small(ui, "Someone here is hosting and you do not see it? The host must switch on \u{201c}Show it in my home\u{201d}. If Windows asks about Conquest Launcher, choose \u{201c}Allow\u{201d} or \u{201c}Allow access\u{201d}.");
        return;
    }
    games(app, ui, "home", &all, true, bottom, &[]);
}

/// A game to join with one click. At home the host is asked first.
fn offered(app: &mut App, ui: &mut Ui, g: &Near, ask: bool, n: usize) {
    let f = &g.found;
    let lacks = app.lacks_level(&f.battle.map);
    let full = f.players >= f.battle.most;
    let on = !lacks && !g.other_version;
    let whole = ui.available_width();
    // Name, number of players and button beside each other need this much.
    let wide = whole > 610.0;
    let (rect, _) = ui.allocate_exact_size(vec2(whole, if wide { ROW } else { LOW_ROW }), Sense::hover());
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    p.rect_filled(rect, 0, thin(crate::game_art::draw::rgb(0x0a0a0e), 0.5));
    painting_at_end(&p, rect, if wide { 360.0 } else { (whole * 0.62).round() }, &f.battle.map, on);
    let players = format!("{} of {} players", f.players, f.battle.most);
    let host = if f.host.is_empty() { String::new() } else { format!("{} is the host", f.host) };
    // Words that reach over the painting get a dark ground as wide as they are.
    let wide_as = |s: &str, size: f32| p.layout_no_wrap(s.into(), body(size), TEXT).size().x;
    let (from, words_wide, start) = if wide { (317.0, wide_as(&host, 17.0).max(wide_as(&players, 17.0)).min(whole - 317.0 - 178.0), 0.0) } else { (12.0, wide_as(&f.battle.name, 18.0).max(wide_as(&f.battle.line(), 16.0)).min(whole - 24.0), whole * 0.45) };
    if words_wide > start {
        let dark = Rect::from_min_max(pos2(rect.left() + from - 30.0, rect.top()), pos2(rect.left() + from + words_wide + 50.0, rect.bottom()));
        let (a, b) = (30.0 / dark.width(), 1.0 - 46.0 / dark.width());
        crate::game_art::draw::band(&p, dark, &crate::game_art::draw::fading(thin(crate::game_art::draw::rgb(0x0a0a0e), 0.62), a, b));
    }
    // The band comes with the pointer on its button.
    let lit = ui.scope_id().with(("lit", ask, n));
    let light = ui.data(|d| d.get_temp::<f32>(lit)).unwrap_or(0.0);
    if light > 0.0 { let c = thin(ROW_BAND, light); crate::game_art::draw::band(&p, rect, &[(0.0, egui::Color32::TRANSPARENT), (0.18, c), (0.48, c), (0.82, egui::Color32::TRANSPARENT)]); }
    row_line(&p, rect);
    let (ink, quiet) = if !on { (OFF, OFF) } else { (TEXT, DIM.lerp_to_gamma(egui::Color32::WHITE, light)) };
    let word = if g.other_version { "Other version" } else if lacks { "No files" } else if full { "Full: wait" } else if ask { "Ask to join" } else { "Join" };
    // Told in one piece to a screen reader; on the page they are three.
    let left = rect.min + vec2(if wide { 18.0 } else { 12.0 }, if wide { 16.0 } else { 9.0 });
    let words = |ui: &mut Ui, from: egui::Pos2, width: f32, s: &str, size: f32, ink| { let s = short(ui, s, &body(size), width); at(ui, Rect::from_min_size(from, vec2(width + 2.0, 30.0)), |ui| { text_sized(ui, &s.replace("**", ""), size, ink); }); };
    let button_place;
    if wide {
        words(ui, left, 285.0, &f.battle.name, 20.0, ink);
        words(ui, left + vec2(0.0, 28.0), 285.0, &f.battle.line(), 16.0, quiet);
        let room = whole - 317.0 - 178.0;
        if host.is_empty() { words(ui, pos2(rect.left() + 317.0, rect.center().y - 11.0), room, &players, 17.0, ink); }
        else {
            words(ui, pos2(rect.left() + 317.0, rect.top() + 20.0), room, &host, 17.0, ink);
            words(ui, pos2(rect.left() + 317.0, rect.top() + 44.0), room, &players, 16.0, quiet);
        }
        button_place = Rect::from_min_max(pos2(rect.right() - 180.0, rect.top()), rect.max - vec2(8.0, 0.0));
    } else {
        words(ui, left, whole - 24.0, &f.battle.name, 18.0, ink);
        words(ui, left + vec2(0.0, 24.0), whole - 24.0, &f.battle.line(), 16.0, quiet);
        let room = whole - 24.0 - 158.0;
        words(ui, left + vec2(0.0, 45.0), room, &if host.is_empty() { players.clone() } else { host.clone() }, 14.5, quiet);
        if !host.is_empty() { words(ui, left + vec2(0.0, 64.0), room, &players, 14.5, quiet); }
        button_place = Rect::from_min_max(pos2(rect.right() - 160.0, rect.bottom() - 50.0), rect.max - vec2(6.0, 4.0));
    }
    let r = at_with(ui, button_place, Layout::right_to_left(Align::Center), |ui| {
        ui.push_id(("offered", ask, n), |ui| if on { let b = button(word).at_least(150.0); ui.add(if wide || word.len() < 11 { b.titled() } else { b }) } else { cannot(ui, word) }).inner
    }).0;
    let light = if on { ui.ctx().animate_bool_with_time(lit, r.hovered() || at_keys(ui, &r), if app.art.still() { 0.0 } else { 0.08 }) } else { 0.0 };
    ui.data_mut(|d| d.insert_temp(lit, light));
    if r.clicked() { app.visit_near(g, !ask); }
}
use crate::theme::ROW as ROW_BAND;
/// In the place of the button: why there is none.
fn cannot(ui: &mut Ui, word: &str) -> egui::Response {
    let (rect, r) = ui.allocate_exact_size(vec2(150.0, 42.0), Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Button, false, word));
    crate::game_art::draw::band(ui.painter(), rect, &crate::game_art::draw::fading(thin(SHADE, 0.85), 0.2, 0.8));
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, word, body(16.0), TEXT);
    r
}

// ---- in somebody else's game ----

/// What the plate at the lower end of a visit says.
struct State { kind: Kind, title: String, text: String }
fn state(kind: Kind, title: impl Into<String>, text: impl Into<String>) -> State { State { kind, title: title.into(), text: text.into() } }

/// The plate of a visit: a turning ring or a sign, what is going on, and buttons.
fn visit_plate(app: &mut App, ui: &mut Ui, s: &State, more: &mut dyn FnMut(&mut App, &mut Ui)) {
    let ring = s.kind == Kind::Wait && ui.available_width() > 460.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = if ring { 20.0 } else { 14.0 };
        if ring { waiting(ui, 84.0); } else {
            let (rect, _) = ui.allocate_exact_size(vec2(26.0, 38.0), Sense::hover());
            sign_at(ui, s.kind, rect.center(), 24.0);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 6.0;
            h1(ui, &s.title);
            ui.add_space(12.0);
            for t in s.text.split('\n').filter(|t| !t.is_empty()) { text_sized(ui, t, 17.0, TEXT); }
            ui.add_space(6.0);
            row(ui, |ui| more(app, ui));
        });
    });
}

/// The page of a visit: at the top what game it is, at the lower edge how it stands
/// and what can be done, at the side who is there.
fn visit_page(app: &mut App, ui: &mut Ui, place: Rect, head: &mut dyn FnMut(&mut App, &mut Ui, bool), s: &State, more: &mut dyn FnMut(&mut App, &mut Ui)) {
    // After the end nobody is in it any more.
    let (f, all) = app.visited.as_ref().map_or((None, vec![]), |v| (v.found.clone(), if v.goes_on() { v.link.people() } else { vec![] }));
    let side = f.filter(|_| !all.is_empty());
    if place.width() < TWO {
        ui.add_space(14.0);
        head(app, ui, true);
        PLATE.show(ui, |ui, _| visit_plate(app, ui, s, more));
        if let Some(f) = side { PLATE.show(ui, |ui, _| people(app, ui, &all, f.battle.most, false, None, &f.battle.map, &f.battle.kind())); }
        ui.add_space(16.0);
        return;
    }
    let (left, right) = two_parts(place, 16.0);
    let (_, upper) = at(ui, Rect::from_min_max(left.min + vec2(0.0, 7.0), left.max), |ui| head(app, ui, false));
    let need = known(ui, "visit plate", 190.0);
    let from = (place.bottom() - 26.0 - need).max(upper.bottom() + 14.0);
    let (_, plate) = PLATE.at(ui, Rect::from_min_size(pos2(left.left(), from), vec2(left.width(), 0.0)), |ui, _| visit_plate(app, ui, s, more));
    learn(ui, "visit plate", plate.height());
    let bottom = plate.bottom();
    if let Some(f) = side { PLATE.at(ui, Rect::from_min_max(right.min, pos2(right.right(), bottom)), |ui, b| people(app, ui, &all, f.battle.most, false, Some(b), &f.battle.map, &f.battle.kind())); }
    end(ui, place, bottom + 26.0);
}

pub fn visit(app: &mut App, ui: &mut Ui, place: Rect) {
    let Some(v) = &app.visited else { return app.go(Page::Home) };
    let (now, started, f, people_there, asked) = (v.link.state(), v.started, v.found.clone(), v.link.people(), v.link.asked());
    // At the beginning of a sentence, and within one.
    let first = f.as_ref().map(|f| f.host.clone()).filter(|h| !h.is_empty()).unwrap_or("The host".into());
    let host = if first == "The host" { "the host".to_string() } else { first.clone() };
    let from_list = v.from_list;
    // From here on the player knows how it ended; `goes_on` is not enough: it may only be looked for.
    if v.again.is_none() && matches!(now, Visiting::Closed | Visiting::Removed | Visiting::Failed(_)) && let Some(v) = &mut app.visited { v.end_seen = true; }
    let Some(v) = &app.visited else { return };
    // Which battle it is, for all states. Without a place yet the game itself.
    let named = f.as_ref().map_or((String::new(), String::new()), |f| if f.battle.map.is_empty() { (String::new(), f.battle.line()) } else { (f.battle.place(), f.battle.kind()) });
    let over = |app: &mut App, ui: &mut Ui, title: &str, text_: &str, again: bool| {
        let closes = if app.started.is_some() { "\nThe game itself closes in a moment." } else { "" };
        let s = state(Kind::Note, title, format!("{text_}{closes}"));
        visit_page(app, ui, place, &mut |_, ui, low| battle_title(ui, "", &named.0, &named.1, low), &s, &mut |app, ui| {
            if again && ui.add(main("Join again")).clicked() { return app.join_again(); }
            if ui.add(if again { button("Home") } else { main("Home") }).clicked() { app.leave(); return; }
            if !again && ui.add(button("Host a game myself")).clicked() { app.leave(); app.go(Page::Host); }
        });
    };
    if let Some(a) = &v.again {
        let (looks, other) = (a.asked, a.other.clone());
        let mut lines = vec![];
        let title = match &a.how { Visiting::Failed(t) => { lines.push(t.text.clone()); t.title.clone() } _ => format!("{first} has closed the campaign") };
        if app.started.is_some() && !app.plays_alone() { lines.push("The game itself closes in a moment.".into()); }
        // The last mission.
        if let Some(End::Over(why)) = &app.last_end && why.starts_with("You have won") { lines.push(why.clone()); }
        let s = if looks { state(Kind::Wait, "Looking for the campaign\u{2026}", "This takes a few seconds.") }
            else if let Some(t) = other { state(Kind::Warn, t.title, t.text) }
            else { state(Kind::Wait, "Your invite still works", format!("When {host} opens a campaign in the next three hours, you get in by yourself. You need no new invite.")) };
        return visit_page(app, ui, place, &mut |_, ui, low| {
            battle_title(ui, "", &named.0, &named.1, low);
            notice(ui, Kind::Note, &title, &lines.join(" "), |_| ());
        }, &s, &mut |app, ui| {
            if ui.add(main("Try again").on(!looks)).clicked() { app.look_again(); }
            if ui.add(button("Home")).clicked() { app.leave(); }
        });
    }
    match &now {
        Visiting::Closed => return over(app, ui, &format!("{first} has closed the game"), &if from_list { "Thanks for playing. You find other games in the list.".to_string() } else { format!("Thanks for playing. When {host} opens a new one, you need a new invite. A campaign invite keeps working for three hours.") }, false),
        Visiting::Removed => return over(app, ui, "The host removed you from the game", "You can join other games, or open your own.", false),
        Visiting::Failed(t) if from_list && t.title == tunnel::Problem::OldInvite.title() => return over(app, ui, "This game is no longer open", "Choose another one from the list.", false),
        Visiting::Failed(t) if from_list && t.title == tunnel::Problem::NoAnswer.title() => return over(app, ui, &t.title, "Try again, or choose another one from the list.", true),
        Visiting::Failed(t) => return over(app, ui, &t.title, &t.text, t.again),
        _ => {}
    }
    if now == Visiting::Looking {
        // After "Join again" it is not known yet whether the host is still there.
        let s = state(Kind::Wait, "Looking for the game\u{2026}", "This can take up to half a minute.");
        return visit_page(app, ui, place, &mut |_, ui, low| battle_title(ui, "Joining again", &named.0, &named.1, low), &s, &mut |app, ui| if ui.add(button("Leave the game")).clicked() { app.leave(); });
    }
    let running = app.started.is_some() && !app.plays_alone();
    let lacks = app.lacks_next();
    let stopped = app.host_doing() == Doing::Stopped;
    let tries = app.visited.as_ref().is_some_and(Visited::tries_again);
    let full = f.as_ref().is_some_and(|f| f.players >= f.battle.most);
    let campaign = f.as_ref().is_some_and(|f| f.battle.is_campaign());
    let s = if lacks && !running {
        state(Kind::Bad, "Your copy lacks this battlefield", format!("Your copy of the game has no files for {}. You can wait here until {host} chooses another one.", named.0))
    } else if app.other_files() && !running {
        state(Kind::Bad, "Your game files are different", format!("{} You can also wait here until {host} chooses another battlefield.", other_files(&named.0, &host, app.may_try(), app.mods_decide)))
    } else if running {
        state(Kind::Ok, "The game is running", match &app.said {
            Some(Said::Loading(map)) => format!("Loading {}.", crate::maps::name_of(map)),
            Some(Said::Error(e) | Said::Left(e)) => format!("{e} The game closes in a moment."),
            _ if stopped => format!("{first}\u{2019}s game has stopped. Yours closes in a moment."),
            None | Some(Said::Starting | Said::Menu | Said::Joining) => format!("It goes to {host}\u{2019}s battle by itself."),
            _ => "Leave this window open while you play. You are connected through it.".into(),
        })
    } else if tries {
        state(Kind::Wait, "Waiting for a place", "All places are still taken. Your game tries again by itself in a moment.")
    } else if started || app.plays_alone() && now != Visiting::Entering {
        // While the game is open from playing alone, what to do is said above.
        state(Kind::Note, "You are not in the battle", if started { format!("You are still connected to {host}. Go back, or wait here for the next battle.") } else { format!("You are still connected to {host}.") })
    } else if now == Visiting::Entering {
        if asked { state(Kind::Wait, format!("Waiting for {host} to let you in"), format!("{first} sees your name in the launcher and has to press \u{201c}Let in\u{201d}. Tell {host} that you are waiting.")) }
        else if full { state(Kind::Wait, "Waiting for a place", if campaign { FOR_TWO } else { "All places are taken. You get in by yourself as soon as somebody leaves." }) }
        else { state(Kind::Wait, "Joining\u{2026}", "") }
    } else if stopped {
        state(Kind::Wait, format!("{first}\u{2019}s game has stopped"), format!("You are still connected. Your game starts by itself when {host} starts again."))
    } else {
        state(Kind::Wait, format!("Waiting for {host} to start"), if campaign { "Your game starts by itself then. You do not have to do anything. In the game you first choose your class." } else { "Your game starts by itself then. You do not have to do anything. In the game you first choose your side." })
    };
    let title = if now == Visiting::Entering { format!("Joining {host}\u{2019}s game") } else { format!("You are in {host}\u{2019}s game") };
    visit_page(app, ui, place, &mut |app, ui, low| {
        battle_title(ui, &title, &named.0, &named.1, low);
        if let Some(f) = &f {
            let me = people_there.iter().find(|p| p.you);
            let (kind, line) = connection(me.and_then(|p| p.delay).or(f.delay), me.map_or(0.0, |p| p.loss));
            let way = if f.way.is_empty() { String::new() } else { format!(". {}.", f.way) };
            say(ui, kind, |ui| text(ui, &format!("{line}{way}")));
        }
        super::start::troubles(app, ui);
        super::start::alone(app, ui);
        if let Visiting::Silent(s) = now {
            notice(ui, Kind::Warn, &format!("{first}\u{2019}s PC has not answered for {s} seconds"), "Often it comes back by itself. Wait a little.", |_| ());
        }
    }, &s, &mut |app, ui| {
        if running && ui.add(main("Show the game")).clicked() { app.show_game(); }
        if lacks && !running && ui.add(button("Check my game files")).clicked() { app.check_again(); app.go(Page::Settings(Section::Files)); }
        if !running && !lacks && app.other_files() && app.may_try() && ui.add(main("Play anyway")).clicked() { app.try_anyway(); }
        if !running && started && !tries && !lacks && !app.other_files() && !app.plays_alone() && ui.add(main("Back into the battle")).clicked() { app.back(); }
        if ui.add(button("Leave the game")).clicked() { app.leave(); }
    });
}

#[test]
fn an_invite_in_its_message() {
    let i = tunnel::Invite { host: [7; 32], secret: [9; 16], addresses: vec!["203.0.113.5:2350".parse().unwrap()], server: None };
    let said = message(&i.code());
    // As it is, and as chats and Windows change it.
    for s in [said.clone(), said.replace('\n', "\r\n"), said.replace('\n', " "), format!("> {}", said.replace('\n', "\n> ")), format!("Ben, 21:04\n{said}\nBen, 21:05\nare you there?")] {
        assert_eq!(tunnel::Invite::read(&s).map(|i| i.code()), Ok(i.code()), "{s}");
    }
}
