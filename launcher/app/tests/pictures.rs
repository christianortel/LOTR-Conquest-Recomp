//! Shows every page in every state, in several sizes and scalings, without a
//! window. Checks that no text is cut off or covers another one; with
//! LAUNCHER_PICTURES=<folder> the pictures are also written there.

mod pretend;
use egui::{Rect, Shape, Vec2, vec2};
use conquest_pe::Why;
use launcher::app::{App, Dialog, Page, Section};
use launcher::files::{Fault, PROGRAM};
use launcher::game::{Cause, End, Said, Start};
use launcher::net::*;
use launcher::parts::Kind;
use launcher::{pages, soft, theme};
use pretend::*;

/// Which states there are, and how to get there from a launcher on its first page.
type Make = fn(&mut App, &Shared);
fn hosting(a: &mut App, w: &Shared) {
    a.keep("firewall_told", "yes");
    a.go(Page::Host);
    a.create();
    let mut w = w.borrow_mut();
    w.reach = reach(Kind::Ok);
    w.invite = Some(INVITE.into());
}
fn friends(w: &Shared, doing: Doing) { w.borrow_mut().guests = vec![person(1, "Ben", doing), person(2, "Chiara", Doing::Loading)]; }
/// As if the game had been started two minutes ago.
fn long_ago(a: &mut App) { if let Some(t) = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(120)) { a.begun = t; } }
fn playing(a: &mut App, w: &Shared, how: Start, said: Said) { a.started = Some(how); w.borrow_mut().said = Some(said); }
fn pasted(a: &mut App, w: &Shared, state: Visiting) {
    a.go(Page::Join);
    w.borrow_mut().visiting = state;
    w.borrow_mut().found = Some(found());
    a.pasted(Some(format!("come and play {INVITE}")));
}
fn visiting(a: &mut App, w: &Shared, state: Visiting) {
    pasted(a, w, Visiting::Found);
    a.logic();
    a.enter();
    if state == Visiting::Entering { w.borrow_mut().visiting = state; return; }
    let you = Person { you: true, delay: Some(31), ..person(2, "Anna", Doing::Waiting) };
    w.borrow_mut().visiting = state;
    w.borrow_mut().people = vec![person(0, "Ben", Doing::Waiting), person(1, "Chiara", Doing::Loading), you];
}
fn campaign(w: &Shared, host: &str) {
    let mut w = w.borrow_mut();
    let f = w.found.as_mut().unwrap();
    (f.host, f.battle.map, f.battle.mode, f.battle.most, f.players) = (host.into(), "Helm'sDeep".into(), "Campaign".into(), 2, 2);
}
/// The page for newer versions says this.
fn newer(a: &mut App, w: &Shared, file: Vec<u8>) { (w.borrow_mut().page, w.borrow_mut().file) = (PAGE, Some(Some(file))); a.look_now(); a.logic(); }
fn updating(a: &mut App, w: &Shared, step: launcher::update::Step) { w.borrow_mut().updates = true; newer(a, w, news(1, 1, "Fixes a crash with many soldiers.")); a.update(); w.borrow().update.as_ref().unwrap().set(step); }
fn files_with(a: &mut App, w: &Shared, r: launcher::files::Report) { w.borrow_mut().report = Some(Some(r)); a.search(); }

/// Four mods: two that change the same level, one without a description, and one that is none.
fn some_mods(w: &Shared) {
    let home = w.borrow().home.join("mods");
    for (file, text) in [
        ("autumn/Levels/Shire.BIN", "x"), ("autumn/Flash/loadscreen_shire.dds", "x"), ("autumn/mod.ini", "name = Autumn in the Shire\nauthor = Chiara\nversion = 1.2\nabout = Red and golden leaves on every tree, and a low sun."),
        ("rohan/Levels/Shire.BIN", "x"), ("rohan/Levels/Shire.PAK", "x"), ("rohan/Audio/English(US)/UI.bnk", "x"), ("rohan/mod.ini", "name = Riders in the Shire\nauthor = Ben"),
        ("Quiet horns/Audio/English(US)/Horns.bnk", "x"), ("Holiday pictures/beach.bmp", "x"),
    ] { let p = home.join(file); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, text).unwrap(); }
}
fn by_server(hidden: bool) -> Reach {
    let r = if hidden { tunnel::Reach::Hidden } else { tunnel::Reach::Server };
    Reach { kind: Kind::Ok, title: r.title().into(), text: r.text().into(), help: None, home_only: false }
}
fn public() -> Vec<Near> {
    let one = |name: &str, map: &str, mode: &str, players, other_version| Near { invite: INVITE.into(), other_version, found: Found { host: String::new(), way: String::new(), players, delay: None, battle: launcher::game::Battle { name: name.into(), map: map.into(), mode: mode.into(), most: 16, ..Default::default() } } };
    vec![one("Friday night battle", "Helm'sDeep", "conquest", 11, false), one("Ringers only", "PelennorFields", "ctr", 4, false), one("Full house", "Moria", "teamdm", 16, false), one("Older game", "Shire", "hero_teamdm", 2, true)]
}

const STATES: &[(&str, Make)] = &[
    ("files-looking", |a, w| { a.first = true; w.borrow_mut().report = None; a.search(); }),
    ("files-found", |a, _| { a.first = true; a.go(Page::Files); }),
    ("files-long", |a, w| { a.first = true; files_with(a, w, launcher::files::Report { folder: format!("D:\\{}\\{}", "Spiele ".repeat(14), "Conquest".repeat(16)).into(), ..incomplete() }); }),
    ("files-not-found", |a, w| { a.first = true; w.borrow_mut().report = Some(None); a.search(); }),
    ("files-wrong-folder", |a, w| files_with(a, w, launcher::files::Report { needed: vec![(PROGRAM, Fault::Missing)], ..complete() })),
    ("files-incomplete", |a, w| files_with(a, w, incomplete())),
    ("files-broken", |a, w| files_with(a, w, launcher::files::Report { needed: vec![("Levels/shell.BIN", Fault::Missing)], ..incomplete() })),
    ("files-edition", |a, w| files_with(a, w, other_edition())),
    ("files-edition-no-date", |a, w| files_with(a, w, misfit(PROGRAM, Why::OtherBuild { time: 0 }))),
    ("files-protected", |a, w| files_with(a, w, misfit(PROGRAM, Why::Protected))),
    ("files-changed", |a, w| files_with(a, w, misfit(PROGRAM, Why::Changed))),
    ("files-cut-off", |a, w| files_with(a, w, misfit(PROGRAM, Why::CutOff { is: 5_200_000, should: 6_660_740 }))),
    ("files-cut-short", |a, w| files_with(a, w, misfit(PROGRAM, Why::CutOff { is: 700, should: 0 }))),
    ("files-empty", |a, w| files_with(a, w, misfit(PROGRAM, Why::Empty))),
    ("files-no-program", |a, w| files_with(a, w, misfit(PROGRAM, Why::NoProgram))),
    ("files-unreadable", |a, w| files_with(a, w, misfit(PROGRAM, Why::Unreadable))),
    ("files-blocked", |a, w| files_with(a, w, misfit(PROGRAM, Why::Blocked))),
    ("files-library-edition", |a, w| files_with(a, w, misfit("binkw32.dll", Why::OtherBuild { time: 0x6093_0000 }))),
    ("files-library-missing", |a, w| files_with(a, w, launcher::files::Report { needed: vec![("binkw32.dll", Fault::Missing)], ..complete() })),
    ("files-locked", |a, w| files_with(a, w, launcher::files::Report { needed: vec![(PROGRAM, Fault::Locked)], ..complete() })),
    ("files-directx", |a, w| files_with(a, w, launcher::files::Report { directx: vec!["d3dx9_38.dll", "xinput1_3.dll"], ..complete() })),
    ("name-first", |a, _| { a.first = true; a.go(Page::Name); a.name_form.clear(); }),
    ("name-missing", |a, _| { a.go(Page::Name); a.name_form.clear(); a.save_name(); }),
    ("name-odd", |a, _| { a.first = true; a.go(Page::Name); a.name_form = "Anna".into(); a.name_odd = true; }),
    ("name-change", |a, _| a.go(Page::Name)),
    ("home", |_, _| ()),
    ("home-running", |a, w| playing(a, w, Start::Alone, Said::Menu)),
    ("home-crash", |a, _| a.last_end = Some(End::Crashed(Cause::Unknown))),
    ("home-crash-file", |a, _| a.last_end = Some(End::Crashed(Cause::Files("levels/moria.bin".into())))),
    ("home-not-started", |a, _| a.last_end = Some(End::NotStarted)),
    ("home-no-program", |a, _| a.start_trouble = Some("\u{201c}Conquest Rust.exe\u{201d} is not in the launcher\u{2019}s folder. Copy it there again.".into())),
    ("home-newer", |a, w| newer(a, w, news(1, 0, "Fixes a crash with many soldiers."))),
    ("home-newer-long", |a, w| newer(a, w, news(1, 1, &"More soldiers, better maps, ".repeat(8)))),
    ("home-newer-wide", |a, w| newer(a, w, news(1, 1, &"W".repeat(120)))),
    ("home-newer-crash", |a, w| { newer(a, w, news(1, 1, "")); a.last_end = Some(End::Crashed(Cause::Unknown)); }),
    ("home-update", |a, w| { w.borrow_mut().updates = true; newer(a, w, news(1, 1, "Fixes a crash with many soldiers.")); }),
    ("home-updating", |a, w| updating(a, w, launcher::update::Step::Loading(4_700_000, 13_300_000))),
    ("home-update-placing", |a, w| updating(a, w, launcher::update::Step::Placing)),
    ("home-update-failed", |a, w| updating(a, w, launcher::update::Step::Failed(launcher::update::Why::NoPlace))),
    ("help-newer", |a, w| { a.go(Page::Help); newer(a, w, news(1, 1, "Fixes a crash with many soldiers.")); }),
    ("help-newer-long", |a, w| { a.go(Page::Help); newer(a, w, news(1, 1, &"W".repeat(120))); }),
    ("help-newest", |a, w| { a.go(Page::Help); newer(a, w, news(0, 0, "")); }),
    ("help-looking", |a, w| { a.go(Page::Help); w.borrow_mut().page = PAGE; a.look_now(); }),
    ("help-no-answer", |a, w| { a.go(Page::Help); newer(a, w, vec![]); }),
    ("help-not-now", |a, w| { a.go(Page::Help); newer(a, w, news(1, 0, "")); playing(a, w, Start::Alone, Said::Menu); }),
    ("host", |a, _| a.go(Page::Host)),
    ("host-ring", |a, _| { a.go(Page::Host); a.form.mode = 1; a.form.players = 16; }),
    ("host-map", |a, _| { a.go(Page::Host); a.dialog = Some(Dialog::Map("Moria".into())); }),
    ("host-hero", |a, _| { a.go(Page::Host); a.form.mode = 3; a.form.rules[7] = 1; }),
    ("host-no-soldiers", |a, _| { a.go(Page::Host); a.form.rules = [0, 0, 0, 5, 2, 0, 1, 1]; }),
    ("host-rules", |a, _| { a.go(Page::Host); a.form.rules[4] = 1; a.form.see_rules = true; }),
    ("host-lacks", |a, w| { a.files = Some(incomplete()); w.borrow_mut().report = Some(Some(incomplete())); a.go(Page::Host); }),
    ("host-trouble", |a, _| { a.go(Page::Host); a.form.trouble = Some(Trouble::new("Conquest Rust is already open", "Close the other copy of the launcher and of the game, then try again.", true)); }),
    ("host-firewall", |a, _| { a.go(Page::Host); a.create(); }),
    ("hosted-checking", |a, w| { hosting(a, w); w.borrow_mut().reach = reach(Kind::Wait); w.borrow_mut().invite = None; }),
    ("hosted-open", hosting),
    ("hosted-home-only", |a, w| { hosting(a, w); w.borrow_mut().reach = reach(Kind::Warn); }),
    ("hosted-friends", |a, w| { hosting(a, w); friends(w, Doing::Waiting); a.hosted.as_mut().unwrap().copied = Some(INVITE.into()); }),
    ("hosted-asked", |a, w| { hosting(a, w); friends(w, Doing::Waiting); w.borrow_mut().asking = vec![(7, "Dora".into()), (8, "W".repeat(15))]; }),
    ("hosted-asked-full", |a, w| { a.form.players = 3; hosting(a, w); friends(w, Doing::Waiting); w.borrow_mut().asking = vec![(7, "Dora".into())]; }),
    ("hosted-new-invite", |a, w| { hosting(a, w); a.dialog = Some(Dialog::NewInvite); }),
    ("hosted-changed", |a, w| { hosting(a, w); friends(w, Doing::Waiting); a.hosted.as_mut().unwrap().copied = Some("CONQUEST0OLD".into()); }),
    ("hosted-alone", |a, w| { hosting(a, w); friends(w, Doing::Waiting); playing(a, w, Start::Alone, Said::Menu); }),
    ("hosted-long", |a, w| {
        a.keep("name", &"W".repeat(15));
        a.form.name = "W".repeat(24);
        hosting(a, w);
        w.borrow_mut().invite = Some(format!("{INVITE}{INVITE}"));
        w.borrow_mut().guests = (1..16).map(|n| Person { silent: if n == 3 { 19 } else { 0 }, delay: Some(1234), ..person(n, &"W".repeat(15), Doing::Playing) }).collect();
        a.hosted.as_mut().unwrap().battle.most = 16;
    }),
    ("hosted-loading", |a, w| { hosting(a, w); friends(w, Doing::Loading); a.start_hosted(); w.borrow_mut().said = Some(Said::Loading("Isengard".into())); }),
    ("hosted-over", |a, w| { hosting(a, w); friends(w, Doing::Waiting); a.last_end = Some(End::Over("The match is over.".into())); }),
    ("hosted-refused", |a, w| {
        hosting(a, w);
        w.borrow_mut().guests = vec![person(1, "Ben", Doing::NoFiles), person(2, &"W".repeat(15), Doing::OtherFiles)];
        w.borrow_mut().refused = vec![Trouble::new("Emil could not join", "x", false), Trouble::new("Dora could not join", "Dora has an older version of the game program. Tell Dora to get the same version as you.", false)];
    }),
    ("hosted-over-router", |a, w| { hosting(a, w); friends(w, Doing::Waiting); w.borrow_mut().reach = reach(Kind::Warn); a.hosted.as_mut().unwrap().played = true; a.last_end = Some(End::Over("The match is over.".into())); }),
    ("hosted-crash-router", |a, w| { hosting(a, w); friends(w, Doing::Playing); w.borrow_mut().reach = reach(Kind::Warn); a.hosted.as_mut().unwrap().played = true; a.last_end = Some(End::Crashed(Cause::Unknown)); }),
    ("visit-over", |a, w| { visiting(a, w, Visiting::In); a.last_end = Some(End::Over("The host has ended the game.".into())); }),
    ("visit-crash", |a, w| { visiting(a, w, Visiting::In); w.borrow_mut().people[0].doing = Doing::Playing; a.visited.as_mut().unwrap().started = true; a.last_end = Some(End::Crashed(Cause::Unknown)); }),
    ("host-next", |a, w| { hosting(a, w); friends(w, Doing::Waiting); a.go(Page::Host); }),
    ("home-late", |a, w| { playing(a, w, Start::Alone, Said::Starting); long_ago(a); }),
    ("hosted-late", |a, w| { hosting(a, w); friends(w, Doing::Loading); a.start_hosted(); w.borrow_mut().said = Some(Said::Starting); long_ago(a); }),
    ("hosted-battle", |a, w| { hosting(a, w); friends(w, Doing::Playing); w.borrow_mut().guests[1].silent = 5; a.start_hosted(); w.borrow_mut().said = Some(Said::Playing(3, 8)); }),
    ("hosted-crash", |a, w| { hosting(a, w); friends(w, Doing::Playing); a.last_end = Some(End::Crashed(Cause::Graphics)); }),
    ("hosted-remove", |a, w| { hosting(a, w); friends(w, Doing::Waiting); a.dialog = Some(Dialog::Remove(1, "Ben".into())); }),
    ("hosted-end", |a, w| { hosting(a, w); friends(w, Doing::Waiting); a.dialog = Some(Dialog::EndForAll); }),
    ("hosted-quit", |a, w| { hosting(a, w); friends(w, Doing::Waiting); a.may_close(); }),
    ("join", |a, _| a.go(Page::Join)),
    ("join-nothing-copied", |a, _| { a.go(Page::Join); a.pasted(None); }),
    ("join-wrong", |a, _| { a.go(Page::Join); a.pasted(Some("https://example.com".into())); }),
    ("join-incomplete", |a, _| { a.go(Page::Join); a.typed = "CONQUEST0G4K7P".into(); a.typed(); }),
    ("join-looking", |a, w| { pasted(a, w, Visiting::Looking); w.borrow_mut().found = None; }),
    ("join-found", |a, w| pasted(a, w, Visiting::Found)),
    ("join-slow", |a, w| { pasted(a, w, Visiting::Found); w.borrow_mut().found.as_mut().unwrap().delay = Some(230); }),
    ("join-full", |a, w| { pasted(a, w, Visiting::Found); w.borrow_mut().found.as_mut().unwrap().players = 8; }),
    ("join-lacks", |a, w| { pasted(a, w, Visiting::Found); a.files = Some(incomplete()); w.borrow_mut().found.as_mut().unwrap().battle.map = "Moria".into(); }),
    ("join-other-files", |a, w| { pasted(a, w, Visiting::Found); w.borrow_mut().files = Files::Other; }),
    ("join-silent", |a, w| pasted(a, w, Visiting::Failed(Trouble { swap: true, ..Trouble::new("The game does not answer", "Ask your friend whether the game is still open. If it is, swap: you host, and your friend joins you. That often works.", true) }))),
    ("join-version", |a, w| pasted(a, w, Visiting::Failed(Trouble::new("You and the host have different versions", "Ben has a newer version of the game program. Get the same version and try again.", true)))),
    ("join-near", |a, w| {
        let one = |host: &str, map: &str, players| Near { invite: INVITE.into(), other_version: false, found: Found { way: String::new(), host: host.into(), players, delay: None, battle: launcher::game::Battle { name: format!("{host}'s game"), map: map.into(), mode: "teamdm".into(), most: 6, ..Default::default() } } };
        w.borrow_mut().near = vec![one("Lena", "Helm'sDeep", 2), one("Maximilian the 1", "MinasTirith_Top", 6)];
        a.go(Page::Join);
    }),
    ("host-public", |a, w| { a.keep("firewall_told", "yes"); w.borrow_mut().list = List::Looking; a.go(Page::Host); a.form.show_all = true; }),
    ("hosted-public", |a, w| { w.borrow_mut().list = List::Looking; a.form.show_all = true; hosting(a, w); w.borrow_mut().reach = by_server(false); friends(w, Doing::Waiting); w.borrow_mut().guests[1].by_server = true; }),
    ("hosted-hidden", |a, w| { w.borrow_mut().list = List::Looking; a.keep("hide_address", "yes"); hosting(a, w); w.borrow_mut().reach = by_server(true); }),
    ("join-public", |a, w| { w.borrow_mut().list = List::Games(public()); a.go(Page::Join); }),
    ("join-public-empty", |a, w| { w.borrow_mut().list = List::Games(vec![]); a.go(Page::Join); }),
    ("join-public-looking", |a, w| { w.borrow_mut().list = List::Looking; a.go(Page::Join); }),
    ("join-public-version", |a, w| { w.borrow_mut().list = List::OtherVersion; a.go(Page::Join); }),
    ("join-public-silent", |a, w| { w.borrow_mut().list = List::Silent; a.go(Page::Join); }),
    ("visit-by-server", |a, w| { visiting(a, w, Visiting::In); w.borrow_mut().found.as_mut().unwrap().way = "Through the meeting server".into(); w.borrow_mut().people[0].by_server = true; }),
    ("settings-server", |a, w| { w.borrow_mut().list = List::Looking; a.keep("server", "meet.example.org"); a.keep("hide_address", "yes"); a.go(Page::Settings(Section::Network)); }),
    ("join-long", |a, w| {
        let host = "W".repeat(15);
        let long = Found { way: "Through the meeting server".into(), host: host.clone(), players: 16, delay: None, battle: launcher::game::Battle { name: "W".repeat(24), map: "MinasTirith_Top".into(), mode: "hero_teamdm".into(), most: 16, ..Default::default() } };
        w.borrow_mut().near = vec![Near { invite: INVITE.into(), other_version: false, found: long.clone() }];
        pasted(a, w, Visiting::Found);
        w.borrow_mut().found = Some(Found { delay: Some(999), players: 2, ..long });
    }),
    ("visit-entering", |a, w| visiting(a, w, Visiting::Entering)),
    ("visit-asking", |a, w| { visiting(a, w, Visiting::Entering); w.borrow_mut().asked = true; }),
    ("visit-declined", |a, w| visiting(a, w, Visiting::Failed(Trouble::new("Ben did not let you in", "With an invite from the host you can still join.", false)))),
    ("visit-full", |a, w| { visiting(a, w, Visiting::Entering); w.borrow_mut().found.as_mut().unwrap().players = 8; }),
    ("visit-full-again", |a, w| {
        visiting(a, w, Visiting::In);
        w.borrow_mut().people[0].doing = Doing::Playing;
        a.logic();
        (w.borrow_mut().said, w.borrow_mut().end) = (None, Some(End::Over("This game is full.".into())));
    }),
    ("visit-host-stopped", |a, w| { visiting(a, w, Visiting::In); w.borrow_mut().people[0].doing = Doing::Stopped; }),
    ("visit-waiting", |a, w| visiting(a, w, Visiting::In)),
    ("visit-choosing", |a, w| { visiting(a, w, Visiting::In); if let Some(f) = &mut w.borrow_mut().found { (f.battle.map, f.battle.mode) = (String::new(), String::new()); } }),
    ("visit-playing", |a, w| { visiting(a, w, Visiting::In); w.borrow_mut().people[0].doing = Doing::Playing; a.logic(); w.borrow_mut().said = Some(Said::Playing(3, 8)); }),
    ("visit-game-closed", |a, w| { visiting(a, w, Visiting::In); w.borrow_mut().people[0].doing = Doing::Playing; a.visited.as_mut().unwrap().started = true; a.last_end = Some(End::Over("The connection to the host was lost.".into())); }),
    ("visit-alone", |a, w| { visiting(a, w, Visiting::In); w.borrow_mut().people[0].doing = Doing::Playing; playing(a, w, Start::Alone, Said::Menu); }),
    ("visit-lacks", |a, w| { visiting(a, w, Visiting::In); a.files = Some(incomplete()); w.borrow_mut().found.as_mut().unwrap().battle.map = "Moria".into(); w.borrow_mut().people[0].doing = Doing::Playing; }),
    ("visit-other-files", |a, w| { visiting(a, w, Visiting::In); w.borrow_mut().files = Files::Other; w.borrow_mut().people[0].doing = Doing::Playing; w.borrow_mut().people[2].doing = Doing::OtherFiles; }),
    ("visit-long", |a, w| {
        visiting(a, w, Visiting::In);
        let mut w = w.borrow_mut();
        w.found.as_mut().unwrap().host = "W".repeat(15);
        for p in &mut w.people { p.name = "W".repeat(15); }
    }),
    ("visit-silent", |a, w| visiting(a, w, Visiting::Silent(12))),
    ("visit-lost", |a, w| visiting(a, w, Visiting::Failed(Trouble::new("The connection to Ben is lost", "Maybe the game was closed there, or one of you lost the internet connection.", true)))),
    ("visit-ended", |a, w| visiting(a, w, Visiting::Closed)),
    ("campaign-full", |a, w| { pasted(a, w, Visiting::Found); campaign(w, "Ben"); }),
    ("campaign-waits-for-a-place", |a, w| { visiting(a, w, Visiting::Entering); campaign(w, "Ben"); }),
    ("campaign-closed", |a, w| { visiting(a, w, Visiting::In); campaign(w, "Ben"); a.logic(); w.borrow_mut().visiting = Visiting::Closed; }),
    ("campaign-closed-long", |a, w| { visiting(a, w, Visiting::In); campaign(w, &"W".repeat(15)); a.logic(); w.borrow_mut().visiting = Visiting::Closed; }),
    ("campaign-lost", |a, w| { visiting(a, w, Visiting::In); campaign(w, "Ben"); a.logic(); w.borrow_mut().visiting = Visiting::Failed(Trouble::new("The connection to Ben is lost", "Maybe the game was closed there, or one of you lost the internet connection.", true)); a.logic(); }),
    ("campaign-looks", |a, w| { visiting(a, w, Visiting::In); campaign(w, "Ben"); a.logic(); w.borrow_mut().visiting = Visiting::Closed; a.logic(); w.borrow_mut().visiting = Visiting::Looking; a.look_again(); }),
    ("campaign-other-game", |a, w| {
        visiting(a, w, Visiting::In);
        campaign(w, "Ben");
        a.logic();
        w.borrow_mut().visiting = Visiting::Closed;
        a.logic();
        w.borrow_mut().visiting = Visiting::Failed(Trouble::new("This invite is no longer valid", "The host has opened the game again or changed the invite. Ask for the new one.", false));
        a.look_again();
    }),
    ("visit-removed", |a, w| visiting(a, w, Visiting::Removed)),
    ("settings-display", |a, _| a.go(Page::Settings(Section::Display))),
    ("settings-controls", |a, _| { a.settings.port.set("controller", "Jump:B"); a.go(Page::Settings(Section::Controls)); }),
    ("settings-sound", |a, _| a.go(Page::Settings(Section::Sound))),
    ("settings-network", |a, _| a.go(Page::Settings(Section::Network))),
    ("settings-mods-none", |a, _| a.go(Page::Settings(Section::Mods))),
    ("settings-mods", |a, w| { some_mods(w); a.switch_mod("autumn", true); a.switch_mod("rohan", true); a.go(Page::Settings(Section::Mods)); }),
    ("host-mods", |a, w| { some_mods(w); a.switch_mod("rohan", true); a.go(Page::Host); }),
    ("join-mods", |a, w| { some_mods(w); a.switch_mod("rohan", true); pasted(a, w, Visiting::Found); w.borrow_mut().files = Files::Other; a.logic(); }),
    ("crashed-mods", |a, w| { some_mods(w); a.switch_mod("rohan", true); a.last_end = Some(End::Crashed(Cause::Unknown)); }),
    ("settings-files", |a, _| a.go(Page::Settings(Section::Files))),
    ("settings-files-changed", |a, w| { files_with(a, w, misfit(PROGRAM, Why::Changed)); a.logic(); a.go(Page::Settings(Section::Files)); }),
    ("settings-files-edition", |a, w| { files_with(a, w, other_edition()); a.logic(); a.go(Page::Settings(Section::Files)); }),
    ("settings-files-incomplete", |a, w| { w.borrow_mut().report = Some(Some(incomplete())); a.search(); a.logic(); a.accept(); a.go(Page::Settings(Section::Files)); }),
    ("help", |a, _| a.go(Page::Help)),
    ("help-in-game", |a, _| a.go(Page::HelpWith(Topic::InGame))),
    ("help-together", |a, _| a.go(Page::HelpWith(Topic::Together))),
    ("help-joining", |a, _| a.go(Page::HelpWith(Topic::Joining))),
    ("help-router", |a, _| a.go(Page::HelpWith(Topic::Router))),
    ("help-firewall", |a, _| a.go(Page::HelpWith(Topic::Firewall))),
    ("help-start", |a, _| a.go(Page::HelpWith(Topic::Start))),
    ("help-lag", |a, _| a.go(Page::HelpWith(Topic::Lag))),
    ("report", |a, _| a.go(Page::Report)),
    ("report-saved", |a, _| { a.go(Page::Report); a.saved = Some(Ok("C:\\x\\Conquest report 2026-12-26 17.05.txt".into())); }),
];

struct Screen { ctx: egui::Context, painter: soft::Painter, size: Vec2, scale: f32, time: f64 }
impl Screen {
    fn new(size: Vec2, scale: f32) -> Self {
        let ctx = egui::Context::default();
        theme::set(&ctx);
        Self { ctx, painter: soft::Painter::default(), size, scale, time: 0.0 }
    }
    fn show(&mut self, app: &mut App) -> egui::FullOutput {
        self.time += 0.1;
        let mut input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Default::default(), self.size)), time: Some(self.time), focused: true, max_texture_side: Some(4096), ..Default::default() };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.scale);
        app.logic();
        let mut out = self.ctx.run_ui(input, |ui| pages::show(app, ui));
        self.painter.learn(&mut out.textures_delta);
        out
    }
    /// Shows the page until nothing changes any more, with all its pictures.
    fn settled(&mut self, app: &mut App, world: &Shared) -> egui::FullOutput {
        let woken = world.borrow().woken.clone();
        let count = || woken.load(std::sync::atomic::Ordering::SeqCst);
        let mut out = self.show(app);
        for _ in 0..4 { self.painter.forget(&mut out.textures_delta); out = self.show(app); }
        while world.borrow().pictures {
            let (before, until) = (count(), std::time::Instant::now() + std::time::Duration::from_millis(400));
            for _ in 0..2 { self.painter.forget(&mut out.textures_delta); out = self.show(app); }
            while count() == before && std::time::Instant::now() < until { std::thread::sleep(std::time::Duration::from_millis(5)); }
            if count() == before { break; }
        }
        self.painter.forget(&mut out.textures_delta);
        self.show(app)
    }
    fn picture(&mut self, mut out: egui::FullOutput) -> (Vec<u32>, usize) {
        let (w, h) = ((self.size.x * self.scale) as usize, (self.size.y * self.scale) as usize);
        let mut pixels = vec![0; w * h];
        let shapes = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        self.painter.paint(&mut pixels, w, out.pixels_per_point, &shapes, theme::GROUND);
        self.painter.forget(&mut out.textures_delta);
        (pixels, w)
    }
}

/// All texts of a page: where each is, what of that place can be seen, and the text.
fn texts(shapes: &[egui::epaint::ClippedShape]) -> Vec<(Rect, Rect, String)> {
    fn add(s: &Shape, clip: Rect, all: &mut Vec<(Rect, Rect, String)>) {
        match s {
            Shape::Text(t) if !t.galley.text().trim().is_empty() => all.push((t.galley.mesh_bounds.translate(t.pos.to_vec2()), clip, t.galley.text().into())),
            Shape::Vec(v) => for s in v { add(s, clip, all); },
            _ => {}
        }
    }
    let mut all = vec![];
    for s in shapes { add(&s.shape, s.clip_rect, &mut all); }
    all
}
/// Texts that are cut off at the side, or that cover each other.
fn faults(shapes: &[egui::epaint::ClippedShape], size: Vec2) -> Vec<String> {
    let all = texts(shapes);
    let mut bad = vec![];
    for (n, (r, clip, t)) in all.iter().enumerate() {
        // A field scrolls a long invite.
        if t.contains(INVITE) && clip.height() < 30.0 { continue; }
        if r.left() < clip.left() - 0.5 || r.right() > clip.right() + 0.5 { bad.push(format!("cut off: {t:?} {r:?} in {clip:?}")); }
        let side = (size.x - 1124.0) / 2.0;
        // The first letter of a place's name may have a flourish.
        if side > 100.0 && (r.left() < side - 10.0 || r.right() > size.x - side + 1.0) { bad.push(format!("not in the middle: {t:?} {r:?}")); }
        for (o, c, other) in &all[n + 1..] {
            // The name of a place has a shadow: the same words, 2 lower.
            if t == other && (r.min - o.min).length() < 3.0 { continue; }
            let both = r.intersect(*clip).intersect(o.intersect(*c));
            if both.width() > 1.5 && both.height() > 1.5 { bad.push(format!("{t:?} covers {other:?} {both:?}")); }
        }
    }
    bad
}

/// The first picture, as the window makes it: the letters of the game are waited for.
fn begin(screen: &mut Screen, app: &mut App) {
    app.art.set_still(true);
    app.logic();
    app.art.wait_for_letters(std::time::Duration::from_secs(5));
    let mut out = screen.show(app);
    screen.painter.forget(&mut out.textures_delta);
}

fn all_in(size: Vec2, scale: f32, name: &str) {
    let folder = std::env::var_os("LAUNCHER_PICTURES").map(std::path::PathBuf::from);
    let only = std::env::var("LAUNCHER_ONLY").unwrap_or_default();
    let mut bad = vec![];
    // The same with the player's own pictures and letters, if there is a copy of the game.
    let with = STATES.iter().filter(|_| game().is_some()).map(|s| (format!("{}-pictures", s.0), s.1));
    let all = STATES.iter().map(|s| (s.0.to_string(), s.1)).chain(with);
    for (state, make) in all.filter(|s| s.0.contains(&only)) {
        let state = state.as_str();
        let (mut app, world) = launcher(&format!("{name}-{state}"), false);
        world.borrow_mut().pictures = state.ends_with("-pictures");
        let mut screen = Screen::new(size, scale);
        begin(&mut screen, &mut app);
        make(&mut app, &world);
        let mut out = screen.settled(&mut app, &world);
        // A dialog lies over the page on purpose.
        if app.dialog.is_none() { bad.extend(faults(&out.shapes, size).into_iter().map(|f| format!("{state}: {f}"))); }
        if folder.is_none() { screen.painter.forget(&mut out.textures_delta); }
        if let Some(d) = &folder {
            let (pixels, width) = screen.picture(out);
            write(&d.join(name), state, &pixels, width);
        }
        let _ = std::fs::remove_dir_all(&world.borrow().home);
    }
        assert!(bad.is_empty(), "{name}:\n{}", bad.join("\n"));
}
/// Each battlefield behind the page, if there is a copy of the game and a folder.
#[test]
fn every_battlefield() {
    let (Some(_), Some(d)) = (game(), std::env::var_os("LAUNCHER_PICTURES").map(std::path::PathBuf::from)) else { return };
    for (size, scale) in [(vec2(1180.0, 760.0), 1.0), (vec2(1920.0, 1040.0), 1.0), (vec2(3840.0, 1040.0), 1.0)] {
        for (n, m) in launcher::maps::MAPS.iter().enumerate() {
            let (mut app, world) = launcher(&format!("field-{}-{}", size.x, m.id), false);
            world.borrow_mut().pictures = true;
            let mut screen = Screen::new(size, scale);
            begin(&mut screen, &mut app);
            app.form.map = n;
            app.form.mode = launcher::maps::Mode::ALL.iter().position(|o| m.has(*o)).unwrap();
            app.go(Page::Host);
            let out = screen.settled(&mut app, &world);
            let (pixels, width) = screen.picture(out);
            write(&d.join(format!("fields-{}", size.x)), m.id, &pixels, width);
            let _ = std::fs::remove_dir_all(&world.borrow().home);
        }
    }
}
fn write(folder: &std::path::Path, name: &str, pixels: &[u32], width: usize) {
    std::fs::create_dir_all(folder).unwrap();
    let file = std::fs::File::create(folder.join(format!("{name}.png"))).unwrap();
    let mut e = png::Encoder::new(std::io::BufWriter::new(file), width as u32, (pixels.len() / width) as u32);
    e.set_color(png::ColorType::Rgb);
    e.set_depth(png::BitDepth::Eight);
    let bytes: Vec<u8> = pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
    e.write_header().unwrap().write_image_data(&bytes).unwrap();
}

/// In the window that opens the next step is in sight, without scrolling.
#[test]
fn the_next_step_is_in_sight() {
    let mut bad = vec![];
    for (state, button) in [("host", "Create the game"), ("host-next", "Choose this battle"), ("hosted-alone", "Copy the invite"), ("hosted-alone", "Start playing"), ("hosted-friends", "Start playing")] {
        for pictures in [false, true] {
            let (mut app, world) = launcher(&format!("sight-{state}-{pictures}"), false);
            world.borrow_mut().pictures = pictures;
            let mut screen = Screen::new(vec2(1160.0, 744.0), 1.0);
            begin(&mut screen, &mut app);
            STATES.iter().find(|s| s.0 == state).unwrap().1(&mut app, &world);
            let mut out = screen.settled(&mut app, &world);
            screen.painter.forget(&mut out.textures_delta);
            // The button is somewhat higher than its words.
            let seen = texts(&out.shapes).iter().any(|(r, clip, t)| t == button && clip.contains_rect(r.expand2(vec2(0.0, 12.0))));
            if !seen { bad.push(format!("{button:?} on the page {state}, with pictures: {pictures}")); }
            let _ = std::fs::remove_dir_all(&world.borrow().home);
        }
    }
    assert!(bad.is_empty(), "not in sight: {}", bad.join("; "));
}

/// The picture behind appears and changes slowly, and then nothing is painted any
/// more until something happens.
#[test]
fn everything_comes_to_rest() {
    for state in ["home", "home-crash", "home-newer", "help-newer", "files-found", "name-change", "host", "host-public", "hosted-friends", "join", "join-found", "join-public", "visit-playing", "visit-ended", "settings-display", "help"] {
        let (mut app, world) = launcher(&format!("rest-{state}"), false);
        world.borrow_mut().pictures = true;
        let mut screen = Screen::new(vec2(1180.0, 760.0), 1.0);
        begin(&mut screen, &mut app);
        app.art.set_still(false);
        STATES.iter().find(|s| s.0 == state).unwrap().1(&mut app, &world);
        // A field that is being typed in blinks.
        let blinks = state.starts_with("name") || state.starts_with("join");
        let mut waits = std::time::Duration::ZERO;
        // Six seconds of the page's own time. In the last one a field may blink once.
        for n in 0..60 {
            let mut out = screen.show(&mut app);
            screen.painter.forget(&mut out.textures_delta);
            let wait = out.viewport_output[&egui::ViewportId::ROOT].repaint_delay;
            waits = if blinks && n >= 50 { waits.max(wait) } else { wait };
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(waits >= std::time::Duration::from_millis(if blinks { 300 } else { 900 }), "{state} wants to be painted again after {waits:?}");
        assert!(!app.backdrop.changing(), "{state}");
        let _ = std::fs::remove_dir_all(&world.borrow().home);
    }
}

/// How long a page takes that is painted 30 times a second while something is awaited.
#[test]
#[ignore = "only a measurement"]
fn speed() {
    for (size, scale) in [(vec2(1160.0, 744.0), 1.0), (vec2(1160.0, 744.0), 2.0), (vec2(3840.0, 1040.0), 1.0)] {
        for state in ["home", "visit-waiting", "host", "visit-waiting-pictures", "host-pictures"] {
            let (mut app, world) = launcher(&format!("speed-{state}-{}", size.x * scale), false);
            let mut screen = Screen::new(size, scale);
            world.borrow_mut().pictures = state.ends_with("-pictures");
            screen.show(&mut app).textures_delta.clear();
            let state_ = state.trim_end_matches("-pictures");
            STATES.iter().find(|s| s.0 == state_).unwrap().1(&mut app, &world);
            let mut out = screen.show(&mut app);
            for _ in 0..4 { let _ = screen.picture(out); out = screen.show(&mut app); }
            let from = std::time::Instant::now();
            for _ in 0..30 { let _ = screen.picture(out); out = screen.show(&mut app); }
            screen.painter.forget(&mut out.textures_delta);
            println!("{} x {} at {scale}, {state}: {:.1} ms", size.x, size.y, from.elapsed().as_secs_f64() * 1000.0 / 30.0);
        }
    }
}

#[test] fn normal() { all_in(vec2(1180.0, 760.0), 1.0, "100"); }
#[test] fn scaled_125() { all_in(vec2(1180.0, 760.0), 1.25, "125"); }
#[test] fn scaled_150() { all_in(vec2(1160.0, 700.0), 1.5, "150"); }
#[test] fn scaled_200_on_a_full_hd_screen() { all_in(vec2(920.0, 430.0), 2.0, "200"); }
/// The window on a small screen of 1280 x 720, without the title and the task bar.
#[test] fn hd_screen() { all_in(vec2(1180.0, 640.0), 1.0, "hd"); }
#[test] fn small_window() { all_in(vec2(700.0, 560.0), 1.0, "small"); }
#[test] fn smallest_window() { all_in(vec2(480.0, 360.0), 1.0, "smallest"); }
#[test] fn wide_screen() { all_in(vec2(3840.0, 1040.0), 1.0, "wide"); }
