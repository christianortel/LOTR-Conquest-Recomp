//! Plays through the launcher as people do, with clicks and with the keyboard
//! alone. The names of buttons are what a screen reader says.

mod pretend;
use egui::accesskit::Role;
use egui::{Event, Key, vec2};
use egui_kittest::{Harness, kittest::{NodeT, Queryable}};
use launcher::files::PROGRAM;
use launcher::app::{App, Dialog, Page, Section};
use launcher::game::{Cause, End, Said, Start};
use launcher::net::*;
use launcher::{pages, theme};
use pretend::*;

struct Player { app: App, clipboard: Option<String>, copied: Option<String>, clipboard_taken: bool }
type Play<'a> = Harness<'a, Player>;

fn sit_down<'a>(app: App) -> Play<'a> {
    let mut h = Harness::builder().with_size(vec2(1160.0, 744.0)).with_step_dt(0.1).with_accessibility_check(true).with_context_setup(theme::set).build_ui_state(|ui, p: &mut Player| {
        p.app.logic();
        pages::show(&mut p.app, ui);
        // What the window does after every picture.
        if std::mem::take(&mut p.app.wishes.paste) { let c = p.clipboard.clone(); p.app.pasted(c); }
        if let Some(c) = p.app.wishes.copied.take() { let there = !p.clipboard_taken; p.app.copied(c, there); }
        ui.ctx().output(|o| for c in &o.commands { if let egui::OutputCommand::CopyText(t) = c { p.copied = Some(t.clone()); } });
    }, Player { app, clipboard: None, copied: None, clipboard_taken: false });
    h.run_steps(4);
    h
}
fn click(h: &mut Play, name: &str) {
    h.get(part(name)).click();
    h.run_steps(4);
}
/// Something to press: headings may have the same words.
fn part(name: &str) -> egui_kittest::kittest::By<'_> {
    egui_kittest::kittest::by().label(name).predicate(|n| [Role::Button, Role::Tab, Role::RadioButton, Role::ComboBox, Role::ListBoxOption, Role::Switch].contains(&n.role()))
}
fn by_role(name: &str, role: Role) -> egui_kittest::kittest::By<'_> { egui_kittest::kittest::by().label(name).role(role) }
/// Without scrolling, above the last line of the window.
fn in_view(h: &Play, name: &str) {
    let r = h.get(part(name)).rect();
    assert!(r.top() > 64.0 && r.bottom() < 744.0 - 42.0, "{name:?} is at {r:?}");
}
fn sees(h: &Play, text: &str) -> bool { h.query_all_by_label_contains(text).next().is_some() }
/// Tab until the part with this name is chosen, then Enter.
fn by_keyboard(h: &mut Play, name: &str) {
    go_to(h, name);
    h.key_press(Key::Enter);
    h.run_steps(4);
}
fn go_to(h: &mut Play, name: &str) {
    let mut seen = vec![];
    for _ in 0..70 {
        let now = h.query_all(kittest_focused()).next().and_then(|n| n.accesskit_node().label());
        if now.as_deref() == Some(name) { return; }
        seen.push(now);
        h.key_press(Key::Tab);
        h.run_steps(2);
    }
    panic!("the keyboard does not reach {name:?}, only {seen:?}");
}
fn kittest_focused() -> egui_kittest::kittest::By<'static> { egui_kittest::kittest::by().predicate(|n| n.is_focused()) }

#[test]
fn first_start() {
    let (app, w) = launcher("first", true);
    let mut h = sit_down(app);
    assert!(sees(&h, "Your game is ready"));
    click(&mut h, "Continue");
    // No name, no game.
    click(&mut h, "Continue");
    assert!(sees(&h, "Type a name first"));
    // What is typed next goes into the field again.
    h.event(Event::Text("Zo\u{eb} <b> the very long one".into()));
    h.run_steps(2);
    click(&mut h, "Continue");
    assert_eq!(h.state().app.page, Page::Home);
    assert_eq!(h.state().app.name(), "Zo\u{eb} b the very");
    let _ = &w;
    click(&mut h, "First time? How to play together");
    assert_eq!(h.state().app.page, Page::HelpWith(Topic::Together));
}

#[test]
fn first_start_with_the_keyboard_alone() {
    let (app, w) = launcher("first-keys", true);
    let mut h = sit_down(app);
    // The main button is chosen from the start.
    h.key_press(Key::Enter);
    h.run_steps(4);
    h.event(Event::Text("Anna".into()));
    h.run_steps(1);
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert_eq!((h.state().app.page, h.state().app.name()), (Page::Home, "Anna".into()));
    by_keyboard(&mut h, "Play alone");
    assert_eq!(w.borrow().starts, [(Start::Alone, "Anna".into(), "".into())]);
    // The next time nothing is asked any more.
    drop(h);
    let h = sit_down(again(&w));
    assert_eq!(h.state().app.page, Page::Home);
}

#[test]
fn finding_the_game() {
    let (_, w) = launcher("finding", true);
    w.borrow_mut().report = Some(None);
    let mut h = sit_down(again(&w));
    assert!(sees(&h, "Where is your game?"));
    // A folder with a damaged copy, then the check after the repair.
    w.borrow_mut().report = Some(Some(incomplete()));
    w.borrow_mut().chosen = Some("E:\\Conquest".into());
    click(&mut h, "Choose the folder");
    h.run_steps(3);
    assert!(sees(&h, "3 files are missing or damaged"));
    // The port has to look in the same folder.
    let ini = std::fs::read_to_string(w.borrow().home.join("conquest.ini")).unwrap();
    assert!(ini.contains("game_folder = E:\\Conquest"), "{ini}");
    click(&mut h, "Open the folder");
    assert_eq!(w.borrow().opened, ["E:\\Conquest"]);
    w.borrow_mut().report = Some(Some(complete()));
    click(&mut h, "Check again");
    assert!(sees(&h, "Your game is ready"));
}

#[test]
fn playing_without_some_files() {
    let (_, w) = launcher("without", false);
    w.borrow_mut().report = Some(Some(incomplete()));
    let mut h = sit_down(again(&w));
    click(&mut h, "Play without these files");
    assert_eq!(h.state().app.page, Page::Home);
    // Asked once, not at every start.
    let mut h = sit_down(again(&w));
    assert_eq!(h.state().app.page, Page::Home);
    click(&mut h, "Host a game");
    assert!(h.get(part("Mines of Moria, files are missing")).accesskit_node().is_disabled());
}

#[test]
fn hosting_with_the_keyboard_alone() {
    let (app, w) = launcher("hosting", false);
    let mut h = sit_down(app);
    by_keyboard(&mut h, "Host a game");
    by_keyboard(&mut h, "Capture the Ring");
    // Helm's Deep does not have it, so another place is chosen.
    assert_eq!(h.state().app.map().id, "Minas_Morgul");
    by_keyboard(&mut h, "Mount Doom");
    by_keyboard(&mut h, "Fewer players");
    assert!(!h.state().app.form.show_home, "nobody at home is told unasked");
    by_keyboard(&mut h, "Create the game");
    // Once a word about the question of Windows; its first button is chosen.
    assert_eq!(h.state().app.dialog, Some(Dialog::Firewall));
    h.key_press(Key::Enter);
    h.run_steps(4);
    let battle = w.borrow().hosting.clone().unwrap();
    assert_eq!((battle.rules.as_str(), w.borrow().shown.unwrap().at_home), ("win=3 time=0 soldiers=on skill=easy heroes=best balance=on", false));
    assert_eq!((battle.map.as_str(), battle.mode.as_str(), battle.most, battle.name.as_str()), ("Mount_Doom", "ctr", 7, "Anna's game"));
    assert!(sees(&h, "The invite is being made"));
    w.borrow_mut().invite = Some(INVITE.into());
    w.borrow_mut().reach = reach(launcher::parts::Kind::Ok);
    h.run_steps(2);
    go_to(&mut h, "Copy the invite");
    h.key_press(Key::Enter);
    h.run_steps(3);
    // A message that tells the friend what to do, with the invite at its end.
    let copied = h.state().copied.clone().unwrap();
    assert!(copied.contains("Join a game") && copied.ends_with(&format!("\n{INVITE}")), "{copied}");
    by_keyboard(&mut h, "Start playing");
    assert_eq!(w.borrow().starts, [(Start::Host(battle), "Anna".into(), "127.0.0.1".into())]);
    assert!(w.borrow().awake);
    // The others learn how far the game is.
    for said in [Said::Hosting, Said::Loading("Mount_Doom".into()), Said::Playing(2, 7)] { w.borrow_mut().said = Some(said); h.run_steps(2); }
    assert_eq!(w.borrow().told, [Doing::Waiting, Doing::Loading, Doing::Open, Doing::Playing]);
    // The match is over; the next one is somewhere else, with the same friends.
    w.borrow_mut().said = None;
    w.borrow_mut().end = Some(End::Over("The match is over.".into()));
    h.run_steps(3);
    assert!(sees(&h, "The match is over") && w.borrow().told.last() == Some(&Doing::Waiting));
    // Said in one line, so that what comes next is in view: also after a crash, with a
    // router that opened nothing.
    assert!(!sees(&h, "The game has closed"));
    w.borrow_mut().reach = reach(launcher::parts::Kind::Warn);
    h.run_steps(3);
    in_view(&h, "Start playing");
    h.state_mut().app.last_end = Some(End::Crashed(Cause::Unknown));
    h.run_steps(3);
    assert!(sees(&h, "stopped because of an error") && h.query(part("Play again")).is_none());
    assert_eq!(w.borrow().told.last(), Some(&Doing::Waiting));
    in_view(&h, "Start playing");
    in_view(&h, "Change the battle");
    by_keyboard(&mut h, "Change the battle");
    by_keyboard(&mut h, "The Shire");
    by_keyboard(&mut h, "Choose this battle");
    assert_eq!((w.borrow().hosting.as_ref().unwrap().map.as_str(), h.state().app.page), ("Shire", Page::Hosted));
    by_keyboard(&mut h, "Start playing");
    let Start::Host(second) = w.borrow().starts[1].0.clone() else { panic!() };
    assert_eq!((second.map.as_str(), second.mode.as_str(), second.name.as_str()), ("Shire", "ctr", "Anna's game"));
}

#[test]
fn choosing_a_battle_by_its_picture() {
    let (app, w) = launcher("by-picture", false);
    w.borrow_mut().pictures = true;
    let mut h = sit_down(app);
    click(&mut h, "Host a game");
    click(&mut h, "Isengard");
    assert_eq!(h.state().app.map().id, "Isengard");
    // Mount Doom has no team battle, and says so.
    click(&mut h, "Team Deathmatch");
    assert!(h.get(part("Mount Doom, not in this mode")).accesskit_node().is_disabled());
    // With the arrows from picture to picture.
    go_to(&mut h, "Isengard");
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().app.map().id, "MinasTirith");
    // The map, large; Esc puts it away and stays on the page.
    by_keyboard(&mut h, "Show the map of Minas Tirith");
    assert_eq!(h.state().app.dialog, Some(Dialog::Map("MinasTirith".into())));
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert_eq!((h.state().app.dialog.clone(), h.state().app.page), (None, Page::Host));
    click(&mut h, "Show the map of Minas Tirith");
    click(&mut h, "Close");
    assert!(h.state().app.dialog.is_none());
}

#[test]
fn ending_a_game_with_guests() {
    let (mut app, w) = launcher("ending", false);
    app.keep("firewall_told", "yes");
    let mut h = sit_down(app);
    click(&mut h, "Host a game");
    click(&mut h, "Create the game");
    w.borrow_mut().guests = vec![person(1, "Ben", Doing::Waiting), person(2, "Chiara", Doing::Waiting)];
    h.run_steps(2);
    click(&mut h, "Remove Ben");
    click(&mut h, "Remove");
    assert_eq!(w.borrow().removed, [1]);
    // Two players can have the same name.
    w.borrow_mut().guests = vec![person(4, "Ben", Doing::Waiting), person(5, "Ben", Doing::Waiting)];
    h.run_steps(2);
    h.get_all(part("Remove Ben")).nth(1).unwrap().click();
    h.run_steps(4);
    click(&mut h, "Remove");
    assert_eq!(w.borrow().removed, [1, 5]);
    click(&mut h, "Start playing");
    // The window must not simply close under the others.
    assert!(!h.state_mut().app.may_close());
    h.run_steps(2);
    click(&mut h, "Keep it open");
    assert!(w.borrow().hosting.is_some());
    click(&mut h, "End the game for everybody");
    click(&mut h, "End the game");
    assert!(w.borrow().hosting.is_none());
    assert_eq!((w.borrow().closed, h.state().app.page), (1, Page::Home));
    h.run_steps(2);
    assert!(!w.borrow().awake && h.state_mut().app.may_close());
}

/// The rules of a battle: chosen with the keyboard, told to the game, kept for the
/// next time, and with one press back to the game's own.
#[test]
fn choosing_the_rules() {
    let (mut app, w) = launcher("rules", false);
    app.keep("firewall_told", "yes");
    let mut h = sit_down(app);
    click(&mut h, "Host a game");
    // They lie over the painting only when somebody wants to see them.
    assert!(h.query(part("Points to win")).is_none());
    click(&mut h, "See them");
    assert!(h.query(part("Back to the game\u{2019}s own rules")).is_none());
    for (list, downs) in [("Points to win", 2), ("Time limit", 2), ("Who becomes a hero", 2), ("Choosing a side", 1), ("Computer soldiers", 1), ("Their skill", 2)] {
        go_to(&mut h, list);
        for _ in 0..downs { h.key_press(Key::ArrowDown); h.run_steps(2); }
    }
    assert!(sees(&h, "6 changed"));
    click(&mut h, "Show it in my home");
    click(&mut h, "Create the game");
    assert_eq!((w.borrow().hosting.clone().unwrap().rules.as_str(), w.borrow().shown.unwrap().at_home), ("win=500 time=20 soldiers=5 skill=difficult heroes=off balance=off", true));
    // The next battle is of another kind; what was chosen for points is no number of rings.
    click(&mut h, "Change the battle");
    click(&mut h, "Capture the Ring");
    click(&mut h, "See them");
    go_to(&mut h, "Computer soldiers");
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    // Without computer soldiers there is no skill to choose.
    assert!(h.query(part("Their skill")).is_none() && h.query(part("Points to win")).is_none());
    click(&mut h, "Choose this battle");
    let rules = "win=3 time=20 soldiers=off skill=difficult heroes=off balance=off";
    assert_eq!(w.borrow().hosting.clone().unwrap().rules, rules);
    click(&mut h, "Start playing");
    assert!(matches!(&w.borrow().starts[0].0, Start::Host(b) if b.rules == rules));
    drop(h);
    // The next evening.
    let mut h = sit_down(again(&w));
    click(&mut h, "Host a game");
    assert_eq!((h.state().app.mode().id(), h.state().app.form.rules[0]), ("ctr", 4));
    click(&mut h, "See them");
    by_keyboard(&mut h, "Back to the game\u{2019}s own rules");
    assert_eq!(h.state().app.form.rules, launcher::rules::USUAL);
}

/// Somebody in the home network wants to join: the host decides.
#[test]
fn somebody_asks() {
    let (mut app, w) = launcher("asks", false);
    app.keep("firewall_told", "yes");
    let mut h = sit_down(app);
    click(&mut h, "Host a game");
    click(&mut h, "Create the game");
    h.state_mut().app.wishes.to_front = false;
    w.borrow_mut().asking = vec![(3, "Dora".into()), (4, "Dora".into())];
    h.run_steps(3);
    // The host may be playing: the button in the taskbar flashes, once.
    assert!(std::mem::take(&mut h.state_mut().app.wishes.to_front));
    h.run_steps(3);
    assert!(!h.state().app.wishes.to_front);
    assert!(sees(&h, "Dora wants to join"));
    h.get_all(part("Let in")).nth(1).unwrap().click();
    h.run_steps(4);
    click(&mut h, "No");
    assert_eq!(w.borrow().answered, [(4, true), (3, false)]);
    assert!(!sees(&h, "wants to join"));
}

/// The invite went to the wrong people.
#[test]
fn a_new_invite() {
    let (mut app, w) = launcher("renew", false);
    app.keep("firewall_told", "yes");
    let mut h = sit_down(app);
    click(&mut h, "Host a game");
    click(&mut h, "Create the game");
    w.borrow_mut().invite = Some(INVITE.into());
    h.run_steps(3);
    // Another program holds the clipboard: nobody may believe that it worked.
    h.state_mut().clipboard_taken = true;
    click(&mut h, "Copy the invite");
    assert!(sees(&h, "Windows did not copy it") && !sees(&h, "Copied."));
    h.state_mut().clipboard_taken = false;
    click(&mut h, "Copy the invite");
    assert!(!sees(&h, "Windows did not copy it") && sees(&h, "Copied."));
    click(&mut h, "Make a new invite");
    assert!(sees(&h, "The old invite stops working"));
    // Enter without reading changes nothing.
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert_eq!((w.borrow().renewed, &h.state().app.dialog), (0, &None));
    click(&mut h, "Make a new invite");
    click(&mut h, "Make a new one");
    assert_eq!(w.borrow().renewed, 1);
    assert!(sees(&h, "The invite has changed. Send the new one."));
    click(&mut h, "Copy the invite");
    assert!(h.state().copied.as_ref().unwrap().ends_with(&format!("\n{INVITE}1")));
}

#[test]
fn joining_with_an_invite() {
    let (app, w) = launcher("joining", false);
    let mut h = sit_down(app);
    h.state_mut().clipboard = Some("a shopping list".into());
    click(&mut h, "Join a game");
    assert!(w.borrow().listening);
    // Something else in the clipboard is not shown.
    click(&mut h, "Paste");
    assert!(sees(&h, "This is not an invite") && !sees(&h, "shopping"));
    h.state_mut().clipboard = Some(format!("Come and play!\r\n{INVITE}\r\n"));
    click(&mut h, "Paste");
    assert!(sees(&h, "Looking for the game"));
    w.borrow_mut().visiting = Visiting::Found;
    w.borrow_mut().found = Some(found());
    h.run_steps(3);
    assert!(sees(&h, "Pelennor Fields, Capture the Ring") && !w.borrow().entered);
    click(&mut h, "Join");
    assert!(w.borrow().entered && !w.borrow().listening);
    w.borrow_mut().visiting = Visiting::In;
    w.borrow_mut().people = vec![person(0, "Ben", Doing::Waiting)];
    h.run_steps(3);
    assert!(sees(&h, "Waiting for Ben to start") && w.borrow().starts.is_empty());
    // As soon as the host's game takes players, this one starts by itself.
    w.borrow_mut().people[0].doing = Doing::Loading;
    h.run_steps(3);
    assert!(w.borrow().starts.is_empty());
    w.borrow_mut().people[0].doing = Doing::Open;
    h.run_steps(3);
    assert_eq!(w.borrow().starts, [(Start::Join("127.0.1.1".into()), "Anna".into(), "127.0.0.1,127.0.1.1".into())]);
    // After a crash it does not start again and again by itself.
    w.borrow_mut().said = None;
    w.borrow_mut().end = Some(End::Crashed(Cause::Unknown));
    h.run_steps(3);
    assert!(sees(&h, "The game stopped because of an error"));
    assert_eq!(w.borrow().starts.len(), 1);
    // One button leads back, not two.
    assert!(h.query(part("Play again")).is_none());
    click(&mut h, "Back into the battle");
    assert_eq!(w.borrow().starts.len(), 2);
    // While the host has no battle there is nothing to go back to.
    w.borrow_mut().said = None;
    w.borrow_mut().end = Some(End::Over("The host has ended the game.".into()));
    w.borrow_mut().people[0].doing = Doing::Waiting;
    h.run_steps(3);
    assert!(sees(&h, "This battle is over") && sees(&h, "still connected to Ben") && !sees(&h, "has ended the game") && h.query(part("Back into the battle")).is_none());
    w.borrow_mut().people[0].doing = Doing::Open;
    h.run_steps(3);
    assert_eq!(w.borrow().starts.len(), 3);
    // The host's next battle is joined by itself again.
    w.borrow_mut().said = None;
    w.borrow_mut().end = Some(End::Over("The match is over.".into()));
    w.borrow_mut().people[0].doing = Doing::Waiting;
    h.run_steps(3);
    assert!(sees(&h, "The match is over") && sees(&h, "Waiting for Ben to start"));
    w.borrow_mut().people[0].doing = Doing::Open;
    h.run_steps(3);
    assert_eq!(w.borrow().starts.len(), 4);
    w.borrow_mut().visiting = Visiting::Closed;
    h.run_steps(3);
    assert!(sees(&h, "Ben has closed the game"));
    h.get(by_role("Home", Role::Button)).click();
    h.run_steps(4);
    assert_eq!((h.state().app.page, w.borrow().closed), (Page::Home, 1));
}

/// Nobody answers: the two can swap.
#[test]
fn swapping_who_hosts() {
    let (app, w) = launcher("swap", false);
    let mut h = sit_down(app);
    h.state_mut().clipboard = Some(INVITE.into());
    click(&mut h, "Join a game");
    click(&mut h, "Paste");
    w.borrow_mut().visiting = Visiting::Failed(Trouble { swap: true, ..Trouble::new("The game does not answer", "x", true) });
    h.run_steps(3);
    click(&mut h, "Host a game myself");
    assert!(h.state().app.page == Page::Host && h.state().app.visited.is_none());
    // The invite that did not work is gone, too.
    click(&mut h, "Home");
    click(&mut h, "Join a game");
    assert!(h.state().app.typed.is_empty() && !sees(&h, "does not answer"));
}

fn campaign(players: u32) -> Found { let mut f = found(); (f.battle.map, f.battle.mode, f.battle.most, f.players) = ("Helm'sDeep".into(), "Campaign".into(), 2, players); f }
/// Lets the time pass until the next look.
fn later(h: &mut Play) { std::thread::sleep(std::time::Duration::from_millis(5200)); h.run_steps(3); }

/// The host closes the campaign and opens it again: the same invite leads in, by itself.
#[test]
fn a_campaign_that_is_opened_again() {
    let (app, w) = launcher("campaign", false);
    w.borrow_mut().found = Some(campaign(1));
    w.borrow_mut().visiting = Visiting::Found;
    let mut h = sit_down(app);
    by_keyboard(&mut h, "Join a game");
    h.state_mut().clipboard = Some(INVITE.into());
    click(&mut h, "Paste");
    click(&mut h, "Join");
    w.borrow_mut().people = vec![person(0, "Ben", Doing::Playing)];
    w.borrow_mut().visiting = Visiting::In;
    h.run_steps(3);
    assert_eq!((w.borrow().starts.len(), w.borrow().awake), (1, true));
    // Between two missions: he has left the game, and is told to wait. Nothing starts twice.
    w.borrow_mut().said = None;
    h.run_steps(3);
    assert!(sees(&h, "Back into the battle") || sees(&h, "You are not in the battle"));
    w.borrow_mut().people[0].doing = Doing::Loading;
    h.run_steps(3);
    assert!(sees(&h, "Waiting for Ben to start") && w.borrow().starts.len() == 1);
    w.borrow_mut().people[0].doing = Doing::Playing;
    h.run_steps(3);
    assert_eq!(w.borrow().starts.len(), 2);
    // With his game running the word changes nothing.
    for doing in [Doing::Loading, Doing::Open, Doing::Playing] { w.borrow_mut().people[0].doing = doing; h.run_steps(3); }
    assert_eq!((w.borrow().starts.len(), w.borrow().closed), (2, 0));
    // The end, for now. Whoever waits for another evening does not keep the PC awake.
    w.borrow_mut().visiting = Visiting::Closed;
    w.borrow_mut().said = None;
    h.run_steps(3);
    assert!(sees(&h, "Ben has closed the campaign") && sees(&h, "Your invite still works"));
    assert!(!w.borrow().awake && h.state_mut().app.may_close());
    // Nobody there yet; then a match, which this invite does not open; the button looks at once.
    w.borrow_mut().visiting = Visiting::Looking;
    w.borrow_mut().entered = false;
    later(&mut h);
    w.borrow_mut().visiting = Visiting::Failed(Trouble { swap: true, ..Trouble::new("The game does not answer", "Ask.", true) });
    h.run_steps(3);
    assert!(sees(&h, "Your invite still works") && !sees(&h, "does not answer"));
    // An answer that may change later is one, too.
    w.borrow_mut().visiting = Visiting::Looking;
    click(&mut h, "Try again");
    w.borrow_mut().visiting = Visiting::Failed(Trouble::new("You and the host have different versions", "Get the same.", true));
    h.run_steps(3);
    assert!(sees(&h, "different versions") && !sees(&h, "Your invite still works"));
    w.borrow_mut().visiting = Visiting::Looking;
    click(&mut h, "Try again");
    assert!(sees(&h, "Looking for the campaign"));
    w.borrow_mut().visiting = Visiting::Failed(Trouble::new("This invite is no longer valid", "Ask for the new one.", false));
    h.run_steps(3);
    assert!(sees(&h, "no longer valid"));
    // The campaign again: in by himself, and into the battle as soon as it runs.
    w.borrow_mut().people[0].doing = Doing::Waiting;
    w.borrow_mut().visiting = Visiting::Found;
    click(&mut h, "Try again");
    h.run_steps(3);
    assert!(w.borrow().entered && w.borrow().awake);
    w.borrow_mut().visiting = Visiting::In;
    h.run_steps(3);
    assert!(sees(&h, "Waiting for Ben to start") && w.borrow().starts.len() == 2);
    w.borrow_mut().people[0].doing = Doing::Open;
    h.run_steps(3);
    assert_eq!(w.borrow().starts.len(), 3);
    // Between two games there is no mode, and that is no other kind of game.
    w.borrow_mut().found.as_mut().unwrap().battle.mode.clear();
    h.run_steps(3);
    // The host's PC went off: the same. The button leads home.
    w.borrow_mut().said = None;
    w.borrow_mut().visiting = Visiting::Failed(Trouble::new("The connection to Ben is lost", "Maybe.", true));
    h.run_steps(3);
    assert!(sees(&h, "The connection to Ben is lost") && sees(&h, "Your invite still works"));
    by_keyboard(&mut h, "Home");
    assert_eq!(h.state().app.page, Page::Home);
    assert!(h.state().app.visited.is_none());
}
/// After the last mission the host's game goes to the menus while the friend still sees the film:
/// the launcher does not cut it off, and says how it ended.
#[test]
fn the_last_film_goes_on() {
    let (app, w) = launcher("film", false);
    w.borrow_mut().people = vec![person(0, "Ben", Doing::Playing)];
    w.borrow_mut().found = Some(campaign(1));
    let mut h = sit_down(app);
    by_keyboard(&mut h, "Join a game");
    h.state_mut().clipboard = Some(INVITE.into());
    w.borrow_mut().visiting = Visiting::Found;
    click(&mut h, "Paste");
    click(&mut h, "Join");
    w.borrow_mut().visiting = Visiting::In;
    h.run_steps(3);
    w.borrow_mut().said = Some(Said::Playing(2, 2));
    h.run_steps(3);
    w.borrow_mut().visiting = Visiting::Closed;
    h.run_steps(3);
    w.borrow_mut().visiting = Visiting::Looking;
    std::thread::sleep(std::time::Duration::from_millis(3300));
    h.run_steps(3);
    assert_eq!(w.borrow().closed, 0, "the film goes on");
    w.borrow_mut().said = None;
    w.borrow_mut().end = Some(End::Over("You have won the campaign.".into()));
    h.run_steps(3);
    assert!(sees(&h, "You have won the campaign") && sees(&h, "Your invite still works") && w.borrow().closed == 0);
}
/// After a match the host goes over to his campaign: the friend is still there, but his invite
/// was for the match.
#[test]
fn a_campaign_after_a_match() {
    let (app, w) = launcher("match-first", false);
    w.borrow_mut().found = Some(found());
    w.borrow_mut().visiting = Visiting::Found;
    let mut h = sit_down(app);
    by_keyboard(&mut h, "Join a game");
    h.state_mut().clipboard = Some(INVITE.into());
    click(&mut h, "Paste");
    click(&mut h, "Join");
    w.borrow_mut().visiting = Visiting::In;
    h.run_steps(3);
    w.borrow_mut().found = Some(campaign(2));
    h.run_steps(3);
    w.borrow_mut().visiting = Visiting::Closed;
    h.run_steps(3);
    assert!(!sees(&h, "Your invite still works"), "for the campaign it does not");
    assert!(sees(&h, "Ben has closed the game"));
}
/// A third friend with the same invite.
#[test]
fn a_campaign_is_for_two() {
    let (app, w) = launcher("three", false);
    w.borrow_mut().found = Some(campaign(2));
    w.borrow_mut().visiting = Visiting::Found;
    let mut h = sit_down(app);
    by_keyboard(&mut h, "Join a game");
    h.state_mut().clipboard = Some(INVITE.into());
    click(&mut h, "Paste");
    assert!(sees(&h, "for two players"));
    w.borrow_mut().visiting = Visiting::Entering;
    click(&mut h, "Wait for a place");
    assert!(sees(&h, "Waiting for a place") && sees(&h, "for two players"));
    // Who only waited does not take the friend's place when it is opened again.
    w.borrow_mut().visiting = Visiting::Closed;
    h.run_steps(3);
    assert!(sees(&h, "Ben has closed the game") && !sees(&h, "Your invite still works"));
}
/// The file with the invite of the own campaign stays out of every report.
#[test]
fn a_report_without_the_campaign() {
    let (app, w) = launcher("report-own", false);
    let user = w.borrow().home.join("user");
    std::fs::write(user.join("campaign.ini"), format!("invite = {INVITE}\r\nport = 2350\r\nused = 1800000000\r\n")).unwrap();
    let text = launcher::report::text(&app);
    assert!(text.contains("Conquest Launcher") && !text.contains(&INVITE[8..32]) && !text.contains("campaign.ini") && !text.contains("1800000000"));
}

/// A guest whose host has gone: the own game does not go on for long without him, and
/// the way home at the top leads home.
#[test]
fn the_host_has_gone() {
    let (app, w) = launcher("gone", false);
    w.borrow_mut().near = vec![Near { found: found(), invite: INVITE.into(), other_version: false }];
    w.borrow_mut().visiting = Visiting::In;
    w.borrow_mut().people = vec![person(0, "Ben", Doing::Playing)];
    w.borrow_mut().found = Some(found());
    let mut h = sit_down(app);
    let join = |h: &mut Play| { click(h, "Join a game"); click(h, "Ask to join"); h.run_steps(3); };
    join(&mut h);
    assert!(w.borrow().starts.len() == 1 && w.borrow().awake);
    // The player is somewhere else when it happens, and still gets to know it.
    click(&mut h, "Settings");
    w.borrow_mut().visiting = Visiting::Closed;
    h.run_steps(3);
    assert!(w.borrow().closed == 0 && !w.borrow().awake, "the game has a moment to end by itself");
    std::thread::sleep(std::time::Duration::from_millis(3100));
    h.run_steps(3);
    assert_eq!(w.borrow().closed, 1);
    click(&mut h, "Current game");
    // Nobody is in it any more, so nobody is listed.
    assert!(sees(&h, "Ben has closed the game") && !sees(&h, "of 8 players"));
    h.run_steps(2);
    h.get(by_role("Home", Role::Tab)).click();
    h.run_steps(4);
    assert!(h.state().app.page == Page::Home && h.state().app.visited.is_none() && h.query(part("Current game")).is_none());

    // After a removal the same, also by way of another page.
    w.borrow_mut().visiting = Visiting::In;
    join(&mut h);
    w.borrow_mut().visiting = Visiting::Removed;
    h.run_steps(3);
    click(&mut h, "Help");
    click(&mut h, "Home");
    assert_eq!(h.state().app.page, Page::Home);

    // Who has lost the connection can look into Help and still join again.
    w.borrow_mut().said = None;
    w.borrow_mut().visiting = Visiting::In;
    join(&mut h);
    w.borrow_mut().visiting = Visiting::Failed(Trouble::new("The connection to Ben is lost", "Maybe.", true));
    h.run_steps(3);
    click(&mut h, "Help");
    click(&mut h, "Current game");
    click(&mut h, "Join again");
    assert!(w.borrow().entered);
}

/// The host's launcher had a free place before the host's game: the player's own game is
/// sent away, and started again by itself, but not for ever.
#[test]
fn the_place_is_not_free_yet() {
    let (app, w) = launcher("place", false);
    w.borrow_mut().near = vec![Near { found: found(), invite: INVITE.into(), other_version: false }];
    w.borrow_mut().visiting = Visiting::In;
    w.borrow_mut().people = vec![person(0, "Ben", Doing::Playing)];
    w.borrow_mut().found = Some(found());
    let mut h = sit_down(app);
    click(&mut h, "Join a game");
    click(&mut h, "Ask to join");
    h.run_steps(3);
    let full = |h: &mut Play| { w.borrow_mut().said = None; w.borrow_mut().end = Some(End::Over("This game is full.".into())); h.run_steps(3); };
    for n in 1..=5 {
        assert_eq!(w.borrow().starts.len(), n);
        full(&mut h);
        assert!(sees(&h, "Waiting for a place") && !sees(&h, "This game is full") && h.query(part("Back into the battle")).is_none());
        assert_eq!(w.borrow().starts.len(), n, "not at once");
        std::thread::sleep(std::time::Duration::from_millis(5050));
        h.run_steps(3);
    }
    // After the fifth time the player decides.
    assert_eq!(w.borrow().starts.len(), 6);
    full(&mut h);
    assert!(sees(&h, "This game is full") && !sees(&h, "Waiting for a place"));
    click(&mut h, "Back into the battle");
    assert_eq!(w.borrow().starts.len(), 7);
    // Meanwhile the host's battle ends: the next one counts anew.
    full(&mut h);
    assert!(sees(&h, "Waiting for a place"));
    w.borrow_mut().people[0].doing = Doing::Waiting;
    h.run_steps(3);
    assert!(sees(&h, "Waiting for Ben to start") && !sees(&h, "Waiting for a place"));
    w.borrow_mut().people[0].doing = Doing::Open;
    h.run_steps(3);
    assert_eq!(w.borrow().starts.len(), 8);
    // Whoever does not want to wait can leave.
    full(&mut h);
    click(&mut h, "Leave the game");
    assert!(h.state().app.page == Page::Home && h.state().app.visited.is_none());
}

/// The host's game crashes: the guest's does not stand still for long, and follows into
/// the next battle, also if the host was quick.
#[test]
fn the_hosts_game_has_stopped() {
    let (app, w) = launcher("stopped", false);
    w.borrow_mut().near = vec![Near { found: found(), invite: INVITE.into(), other_version: false }];
    w.borrow_mut().visiting = Visiting::In;
    w.borrow_mut().people = vec![person(0, "Ben", Doing::Playing)];
    w.borrow_mut().found = Some(found());
    let mut h = sit_down(app);
    click(&mut h, "Join a game");
    click(&mut h, "Ask to join");
    h.run_steps(3);
    w.borrow_mut().said = Some(Said::Playing(2, 8));
    let wait = |h: &mut Play| { std::thread::sleep(std::time::Duration::from_millis(3100)); h.run_steps(3); };
    // A normal end: the score may still be on the screen.
    w.borrow_mut().people[0].doing = Doing::Waiting;
    h.run_steps(3);
    wait(&mut h);
    assert_eq!(w.borrow().closed, 0);
    for quick in [false, true] {
        let (starts, closed) = (w.borrow().starts.len(), w.borrow().closed);
        w.borrow_mut().people[0].doing = Doing::Stopped;
        h.run_steps(3);
        assert!(sees(&h, "Yours closes in a moment") && w.borrow().closed == closed);
        if quick { w.borrow_mut().people[0].doing = Doing::Loading; h.run_steps(3); }
        wait(&mut h);
        assert_eq!((w.borrow().closed, w.borrow().starts.len()), (closed + 1, starts));
        h.run_steps(3);
        if !quick { assert!(sees(&h, "game has stopped") && sees(&h, "You are still connected") && h.query(part("Back into the battle")).is_none()); }
        w.borrow_mut().people[0].doing = Doing::Open;
        h.run_steps(3);
        assert_eq!(w.borrow().starts.len(), starts + 1);
        w.borrow_mut().people[0].doing = Doing::Playing;
        w.borrow_mut().said = Some(Said::Playing(2, 8));
        wait(&mut h);
        assert_eq!(w.borrow().closed, closed + 1, "the new game stays");
    }
}

#[test]
fn joining_at_home_and_coming_back() {
    let (app, w) = launcher("near", false);
    w.borrow_mut().near = vec![Near { found: found(), invite: INVITE.into(), other_version: false }];
    w.borrow_mut().visiting = Visiting::Entering;
    let mut h = sit_down(app);
    by_keyboard(&mut h, "Join a game");
    by_keyboard(&mut h, "Ask to join");
    w.borrow_mut().asked = true;
    h.run_steps(2);
    assert!(sees(&h, "Waiting for Ben to let you in"));
    w.borrow_mut().asked = false;
    h.run_steps(2);
    assert!(!sees(&h, "to let you in"));
    assert!(w.borrow().entered);
    w.borrow_mut().visiting = Visiting::Failed(Trouble::new("The connection to Ben is lost", "Maybe.", true));
    h.run_steps(3);
    w.borrow_mut().visiting = Visiting::Entering;
    w.borrow_mut().entered = false;
    h.run_steps(1);
    w.borrow_mut().visiting = Visiting::Failed(Trouble::new("The connection to Ben is lost", "Maybe.", true));
    h.run_steps(3);
    by_keyboard(&mut h, "Join again");
    assert!(w.borrow().entered);
}

#[test]
fn a_game_started_alone_is_in_the_way() {
    let (mut app, w) = launcher("alone", false);
    app.keep("firewall_told", "yes");
    let mut h = sit_down(app);
    click(&mut h, "Play alone");
    // What the game says is only that it is there, whatever is played in it.
    w.borrow_mut().said = Some(Said::Menu);
    h.run_steps(2);
    assert!(sees(&h, "The game is running") && !sees(&h, "in the menu"));
    click(&mut h, "Host a game");
    click(&mut h, "Create the game");
    // The others are not told that the host plays with them, and the page says what to do.
    assert!(sees(&h, "Your game is open") && !sees(&h, "Your game is running"));
    assert!(h.get(part("Start playing")).accesskit_node().is_disabled());
    click(&mut h, "Close the game");
    assert_eq!(w.borrow().closed, 1);
    click(&mut h, "Start playing");
    assert!(matches!(w.borrow().starts[1].0, Start::Host(_)));
    drop(h);

    // The same for a guest: the own game starts as soon as the other one is closed.
    let (app, w) = launcher("alone-guest", false);
    w.borrow_mut().near = vec![Near { found: found(), invite: INVITE.into(), other_version: false }];
    w.borrow_mut().visiting = Visiting::In;
    w.borrow_mut().people = vec![person(0, "Ben", Doing::Playing)];
    w.borrow_mut().found = Some(found());
    let mut h = sit_down(app);
    click(&mut h, "Play alone");
    click(&mut h, "Join a game");
    click(&mut h, "Ask to join");
    h.run_steps(3);
    assert!(sees(&h, "still open from playing alone") && w.borrow().starts.len() == 1);
    click(&mut h, "Close the game");
    h.run_steps(3);
    assert_eq!(w.borrow().starts.last().unwrap().0, Start::Join("127.0.1.1".into()));
}

#[test]
fn a_battlefield_that_this_copy_lacks() {
    let (_, w) = launcher("lacks", false);
    w.borrow_mut().report = Some(Some(incomplete()));
    w.borrow_mut().near = vec![Near { found: found(), invite: INVITE.into(), other_version: false }];
    w.borrow_mut().visiting = Visiting::In;
    w.borrow_mut().people = vec![person(0, "Ben", Doing::Waiting)];
    w.borrow_mut().found = Some(found());
    let mut h = sit_down(again(&w));
    click(&mut h, "Play without these files");
    click(&mut h, "Join a game");
    click(&mut h, "Ask to join");
    // The host goes on to Moria: this game could only fail there.
    w.borrow_mut().found.as_mut().unwrap().battle.map = "Moria".into();
    w.borrow_mut().people[0].doing = Doing::Open;
    h.run_steps(3);
    assert!(sees(&h, "no files for Mines of Moria") && w.borrow().starts.is_empty());
    // To one whose file has another size: it is there, so the player decides.
    w.borrow_mut().found.as_mut().unwrap().battle.map = "Shire".into();
    h.run_steps(3);
    assert!(sees(&h, "Your game files are different") && !sees(&h, "no files for") && w.borrow().starts.is_empty());
    assert_eq!(w.borrow().told.last(), Some(&Doing::OtherFiles));
    // And to one that is there.
    w.borrow_mut().found.as_mut().unwrap().battle.map = "Isengard".into();
    h.run_steps(3);
    assert!(!sees(&h, "Your game files are different"));
    assert_eq!(w.borrow().starts.len(), 1);
}

/// As a friend with another edition of the game sees it who pastes the invite.
#[test]
fn a_battlefield_of_another_size_and_play_anyway() {
    let (_, w) = launcher("sized", false);
    w.borrow_mut().report = Some(Some(incomplete()));
    w.borrow_mut().visiting = Visiting::In;
    w.borrow_mut().people = vec![person(0, "Ben", Doing::Open)];
    w.borrow_mut().found = Some(found());
    w.borrow_mut().found.as_mut().unwrap().battle.map = "Shire".into();
    let mut h = sit_down(again(&w));
    click(&mut h, "Play without these files");
    h.state_mut().app.go(Page::Join);
    h.state_mut().app.pasted(Some(INVITE.into()));
    h.run_steps(3);
    assert!(sees(&h, "Your game files are different"));
    click(&mut h, "Play anyway");
    h.run_steps(3);
    assert_eq!(w.borrow().starts.len(), 1);
}

/// The same battlefield, but not the same files: the two games would drift apart.
#[test]
fn files_that_differ() {
    let (app, w) = launcher("differ", false);
    w.borrow_mut().near = vec![Near { found: found(), invite: INVITE.into(), other_version: false }];
    w.borrow_mut().visiting = Visiting::In;
    w.borrow_mut().people = vec![person(0, "Ben", Doing::Open)];
    w.borrow_mut().found = Some(found());
    w.borrow_mut().files = Files::Checking;
    let mut h = sit_down(app);
    click(&mut h, "Join a game");
    click(&mut h, "Ask to join");
    h.run_steps(3);
    assert!(w.borrow().starts.is_empty(), "not before it is known");
    w.borrow_mut().files = Files::Other;
    h.run_steps(3);
    assert!(sees(&h, "Your game files are different") && sees(&h, "until Ben chooses another battlefield") && w.borrow().starts.is_empty());
    assert_eq!(w.borrow().told.last(), Some(&Doing::OtherFiles));
    w.borrow_mut().files = Files::Same;
    h.run_steps(3);
    assert_eq!((w.borrow().starts.len(), w.borrow().told.last()), (1, Some(&Doing::Loading)));
}

/// With a friend it can be tried all the same, before joining and later; not with strangers from the list.
#[test]
fn files_that_differ_and_play_anyway() {
    for later in [false, true] {
        let (app, w) = launcher(if later { "anyway-later" } else { "anyway" }, false);
        w.borrow_mut().near = vec![Near { found: found(), invite: INVITE.into(), other_version: false }];
        w.borrow_mut().visiting = Visiting::In;
        w.borrow_mut().people = vec![person(0, "Ben", Doing::Open)];
        w.borrow_mut().found = Some(found());
        w.borrow_mut().files = Files::Other;
        let mut h = sit_down(app);
        click(&mut h, "Join a game");
        click(&mut h, "Ask to join");
        h.run_steps(3);
        assert!(sees(&h, "Your game files are different") && w.borrow().starts.is_empty());
        if later { w.borrow_mut().people[0].doing = Doing::Waiting; h.run_steps(3); }
        click(&mut h, "Play anyway");
        h.run_steps(3);
        assert!(!sees(&h, "Your game files are different") && !sees(&h, "Play anyway"));
        if later { assert!(w.borrow().starts.is_empty(), "not before the host plays"); w.borrow_mut().people[0].doing = Doing::Open; h.run_steps(3); }
        assert_eq!((w.borrow().starts.len(), w.borrow().told.last()), (1, Some(&Doing::Loading)));
    }
}

/// The host reads who could not join, and puts it away.
#[test]
fn somebody_with_another_version() {
    let (mut app, w) = launcher("refused", false);
    app.keep("firewall_told", "yes");
    let mut h = sit_down(app);
    click(&mut h, "Host a game");
    click(&mut h, "Create the game");
    w.borrow_mut().refused = vec![Trouble::new("Ben could not join", "Ben has an older version of the game program.", false), Trouble::new("Dora could not join", "Dora has a newer launcher.", false)];
    h.run_steps(3);
    assert!(sees(&h, "Dora could not join") && sees(&h, "Dora has a newer launcher. One more could not join either."));
    click(&mut h, "Close this message");
    h.run_steps(2);
    assert!(!sees(&h, "could not join") && w.borrow().refused.is_empty());
}

#[test]
fn an_invite_that_changes() {
    let (mut app, w) = launcher("changes", false);
    app.keep("firewall_told", "yes");
    let mut h = sit_down(app);
    click(&mut h, "Host a game");
    click(&mut h, "Create the game");
    w.borrow_mut().invite = Some(INVITE.into());
    h.run_steps(2);
    click(&mut h, "Copy the invite");
    assert!(sees(&h, "Copied."));
    w.borrow_mut().invite = Some(format!("{INVITE}7"));
    h.run_steps(2);
    assert!(sees(&h, "The invite has changed") && !sees(&h, "Copied."));
    click(&mut h, "Copy the invite");
    assert!(sees(&h, "Copied.") && h.state().copied.as_ref().unwrap().ends_with(&format!("\n{INVITE}7")));
    // Enter alone ends nothing: the button without harm is chosen.
    click(&mut h, "Start playing");
    click(&mut h, "End the game for everybody");
    h.key_press(Key::Enter);
    h.run_steps(4);
    assert!(h.state().app.dialog.is_none() && h.state().app.hosted.is_some());
}

#[test]
fn broken_files_are_no_dead_end() {
    let (app, w) = launcher("broken", false);
    let mut h = sit_down(app);
    click(&mut h, "Settings");
    click(&mut h, "Game files");
    // The player takes a wrong folder and then goes on as if nothing were.
    w.borrow_mut().report = Some(Some(other_edition()));
    w.borrow_mut().chosen = Some("E:\\Other".into());
    click(&mut h, "Choose another folder");
    h.run_steps(3);
    assert!(sees(&h, "This copy cannot be used yet"));
    for (tab, title) in [("Help", "How do we play together?"), ("Settings", "Resolution"), ("Home", "This copy cannot be used yet")] {
        click(&mut h, tab);
        assert!(sees(&h, title), "{title}");
    }
    // The settings of the port were not touched by the wrong one.
    let ini = std::fs::read_to_string(w.borrow().home.join("conquest.ini")).unwrap_or_default();
    assert!(!ini.contains("E:\\Other"));
    w.borrow_mut().report = Some(Some(complete()));
    click(&mut h, "Check again");
    click(&mut h, "Continue");
    assert_eq!(h.state().app.page, Page::Home);
}

/// What the launcher says about a program that does not fit is what the game itself says, and a report holds the facts.
#[test]
fn a_copy_that_cannot_be_used() {
    use conquest_pe::{Misfit, Why};
    let (app, w) = launcher("misfit", false);
    let mut h = sit_down(app);
    for (file, why, title) in [(PROGRAM, Why::Protected, "This copy cannot be used yet"), (PROGRAM, Why::Changed, "This copy is changed or damaged"), (PROGRAM, Why::CutOff { is: 1000, should: 6_660_740 }, "A file of your game is damaged"),
        ("binkw32.dll", Why::OtherBuild { time: 0x6093_0000 }, "This copy cannot be used yet")] {
        w.borrow_mut().report = Some(Some(misfit(file, why)));
        h.state_mut().app.check_again();
        h.run_steps(3);
        h.state_mut().app.go(Page::Files);
        h.run_steps(3);
        let own = Misfit { file: file.into(), why, facts: String::new() };
        let game = own.text(&complete().folder.display().to_string(), launcher::files::known_time(file));
        assert!(sees(&h, title), "{title}");
        for part in game.split("\n\n") { assert!(sees(&h, part), "{part}"); }
        let report = launcher::report::text(&h.state().app);
        assert!(report.contains(&format!("  {own}: ")) && report.contains("differs in 198 of 215 pages"), "{report}");
    }
}

#[test]
fn letters_the_game_does_not_have() {
    let (app, _) = launcher("letters", true);
    let mut h = sit_down(app);
    click(&mut h, "Continue");
    h.event(Event::Text("\u{418}\u{432}\u{430}\u{43d}".into()));
    h.run_steps(2);
    assert!(sees(&h, "The game can only show the letters A to Z"));
    h.event(Event::Text("Ivan".into()));
    h.run_steps(2);
    assert!(!sees(&h, "The game can only show"));
}

#[test]
fn settings_are_written_and_the_rest_stays() {
    let (_, w) = launcher("settings", false);
    let home = w.borrow().home.clone();
    std::fs::write(home.join("conquest.ini"), "; my own note\r\nfps_limit = 75\r\nsomething_new = 5\r\nsound = yes\r\n").unwrap();
    let mut h = sit_down(again(&w));
    click(&mut h, "Settings");
    // A value from the file that is not in the list is shown as it is.
    assert_eq!(h.get(part("Highest frame rate")).value().as_deref(), Some("Your own value (75)"));
    // Those that are new in 0.3.0 are not in this file yet.
    for (field, before, presses, after) in [("Frame rate of matches you host", "Automatic", 1, "25, as in 2009"), ("Black borders at the sides", "None", 2, "Picture in 16:9"), ("Field of view", "Original", 1, "A little wider")] {
        assert_eq!(h.get(part(field)).value().as_deref(), Some(before));
        go_to(&mut h, field);
        for _ in 0..presses { h.key_press(Key::ArrowDown); h.run_steps(3); }
        assert_eq!(h.get(part(field)).value().as_deref(), Some(after));
    }
    let only = "Only at your screen's resolution";
    assert!(!sees(&h, only));
    click(&mut h, "Resolution");
    click(&mut h, "1920 \u{d7} 1080");
    h.run_steps(3);
    assert!(sees(&h, only));
    click(&mut h, "Sound and language");
    h.get_by_role_and_label(Role::Switch, "Sound in the game").click();
    h.run_steps(3);
    click(&mut h, "Language");
    click(&mut h, "German");
    let ini = std::fs::read_to_string(home.join("conquest.ini")).unwrap();
    for line in ["; my own note", "fps_limit = 75", "something_new = 5", "sound = no", "field_of_view = 1.1", "match_rate = 25", "picture = 16:9", "language = German"] { assert!(ini.lines().any(|l| l == line), "{line} in {ini}"); }
    let pc = std::fs::read_to_string(home.join("user/The Lord of the Rings - Conquest/pc.ini")).unwrap();
    for line in ["Width 1920", "Height 1080", "Refresh 144", "Fullscreen 0", "Perf_Texture 2"] { assert!(pc.lines().any(|l| l == line), "{line} in {pc}"); }
    click(&mut h, "Playing together");
    h.get_by_role_and_label(Role::TextInput, "Port").focus();
    h.run_steps(1);
    h.event(Event::Text("80".into()));
    h.run_steps(2);
    assert!(sees(&h, "This cannot be right") && h.state().app.settings.own.get("port") == "");
    h.event(Event::Text("80".into()));
    h.run_steps(2);
    assert_eq!(h.state().app.settings.own.get("port"), "8080");
}

/// A list opened with the mouse: the arrows work in it, and Esc closes only the list.
#[test]
fn a_list_with_mouse_and_keys() {
    let (app, _) = launcher("list", false);
    let mut h = sit_down(app);
    click(&mut h, "Settings");
    click(&mut h, "Field of view");
    assert!(sees(&h, "Widest"));
    h.key_press(Key::ArrowDown);
    h.run_steps(3);
    assert_eq!(h.get(part("Field of view")).value().as_deref(), Some("A little wider"));
    h.key_press(Key::Escape);
    h.run_steps(4);
    assert!(!sees(&h, "Widest") && h.state().app.page == Page::Settings(Section::Display));
    // Tab goes on to the next field and closes the list.
    click(&mut h, "Field of view");
    assert!(sees(&h, "Widest"));
    h.key_press(Key::Tab);
    h.run_steps(4);
    let now = h.query_all(kittest_focused()).next().and_then(|n| n.accesskit_node().label());
    assert!(!sees(&h, "Widest") && now.as_deref() == Some("Health and map"), "{now:?}");
    h.key_press(Key::Escape);
    h.run_steps(4);
    assert_eq!(h.state().app.page, Page::Home);
}

/// Whoever goes through the settings with the keyboard goes on from the part chosen last.
#[test]
fn mods_are_switched_on_and_off() {
    let (app, w) = launcher("mods", false);
    let home = w.borrow().home.clone();
    let mut h = sit_down(app);
    click(&mut h, "Settings");
    click(&mut h, "Mods");
    assert!(sees(&h, "You have no mods yet."));
    click(&mut h, "Open the folder");
    assert!(home.join("mods").is_dir() && w.borrow().opened.last().is_some_and(|o| o.ends_with("mods")));
    for f in ["Leaves/Levels/Shire.BIN", "Riders/Levels/Shire.PAK"] { let p = home.join("mods").join(f); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, "x").unwrap(); }
    click(&mut h, "Look again");
    h.run_steps(3);
    for (name, line, decide) in [("Leaves", "mods = Leaves", false), ("Riders", "mods = Leaves | Riders", true), ("Leaves", "mods = Riders", true)] {
        h.get_by_role_and_label(Role::Switch, name).click();
        h.run_steps(3);
        let ini = std::fs::read_to_string(home.join("conquest.ini")).unwrap();
        assert!(ini.lines().any(|l| l.trim_end() == line), "{line}: {ini}");
        assert_eq!(h.state().app.mods_decide, decide);
    }
    // Another launcher knows it.
    assert!(again(&w).mod_on("riders"));
}

#[test]
fn the_keyboard_stays_at_the_part_of_the_settings() {
    let (app, _) = launcher("parts", false);
    let mut h = sit_down(app);
    click(&mut h, "Settings");
    for (name, page) in [("Controls", Section::Controls), ("Sound and language", Section::Sound), ("Playing together", Section::Network)] {
        by_keyboard(&mut h, name);
        assert_eq!(h.state().app.page, Page::Settings(page));
        let now = h.query_all(kittest_focused()).next().and_then(|n| n.accesskit_node().label());
        assert_eq!(now.as_deref(), Some(name));
    }
    h.key_press(Key::Tab);
    h.run_steps(4);
    let now = h.query_all(kittest_focused()).next().and_then(|n| n.accesskit_node().label());
    assert_eq!(now.as_deref(), Some("Mods"));
}

/// An address that means nothing outside the home does not get into an invite.
#[test]
fn the_wrong_address() {
    let (app, _) = launcher("address", false);
    let mut h = sit_down(app);
    click(&mut h, "Settings");
    click(&mut h, "Playing together");
    for (typed, fine) in [("192.168.1.20", false), ("203.0.113.7", true)] {
        h.get_by_role_and_label(Role::TextInput, "Your internet address").focus();
        h.run_steps(1);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
        h.event(Event::Text(typed.into()));
        h.run_steps(2);
        assert_eq!((sees(&h, "only works inside your home"), h.state().app.settings.own.get("address")), (!fine, if fine { typed } else { "" }), "{typed}");
        // The reason comes into sight by itself.
        h.run_steps(8);
        if !fine {
            let r = h.get_by_label_contains("only works inside your home").rect();
            assert!(r.top() > 64.0 && r.bottom() < 744.0 - 38.0 - 22.0, "the reason is at {r:?}");
        }
    }
}

#[test]
fn escape_leads_back() {
    let (app, _) = launcher("escape", false);
    let mut h = sit_down(app);
    for (page, back) in [(Page::Host, Page::Home), (Page::Settings(Section::Sound), Page::Home), (Page::HelpWith(Topic::Lag), Page::Help), (Page::Report, Page::Help)] {
        h.state_mut().app.go(page);
        h.run_steps(3);
        h.key_press(Key::Escape);
        h.run_steps(3);
        assert_eq!(h.state().app.page, back);
    }
}

/// A game that says nothing: an older one, or one that shows a message.
#[test]
fn a_game_that_does_not_come() {
    let (app, w) = launcher("late", false);
    let mut h = sit_down(app);
    click(&mut h, "Play alone");
    w.borrow_mut().said = Some(Said::Starting);
    h.run_steps(3);
    assert!(sees(&h, "It is starting") && !sees(&h, "longer than usual"));
    if let Some(before) = std::time::Instant::now().checked_sub(std::time::Duration::from_secs(100)) {
        h.state_mut().app.begun = before;
        h.run_steps(3);
        assert!(h.state().app.watching() && sees(&h, "longer than usual"));
        w.borrow_mut().said = Some(Said::Menu);
        h.run_steps(3);
        assert!(!h.state().app.watching() && !sees(&h, "longer than usual"));
    }
}

#[test]
fn a_report() {
    let (app, w) = launcher("report", false);
    let user = std::env::var("USERNAME").unwrap_or_default();
    std::fs::write(w.borrow().home.join("user/conquest.log"), format!("[1] game files: C:\\Users\\{user}\\Games\n[2] fine\n[3] profile Anna, hosted by ANNA\n")).unwrap();
    let mut h = sit_down(app);
    h.state_mut().app.keep("key", "secretsecret");
    launcher::app::keep_line(&h.state().app.log, "hosting on port 2350");
    click(&mut h, "Play alone");
    w.borrow_mut().said = None;
    w.borrow_mut().end = Some(End::Crashed(Cause::Unknown));
    h.run_steps(3);
    click(&mut h, "Save a report");
    click(&mut h, "Save it on the desktop");
    let path = h.state().app.saved.clone().unwrap().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    // Looked at from the message about the crash, which goes away with it.
    assert!(text.contains("Last end of the game: Some(Crashed(Unknown))"), "{text}");
    assert!(text.contains("[2] fine") && text.contains("hosting on port 2350") && text.contains("Screen: 3840 x 1080"), "{text}");
    assert_eq!(h.state().app.name(), "Anna");
    assert!(text.contains("[3] profile (player), hosted by (player)") && !text.contains("Anna"), "{text}");
    assert!(!text.contains("secretsecret") && (user.len() < 3 || !text.to_lowercase().contains(&user.to_lowercase())), "{text}");
    click(&mut h, "Read it");
    assert_eq!(w.borrow().opened, [path.display().to_string()]);
}

#[test]
fn public_games() {
    // Without a meeting server nothing is said about it.
    let (mut app, w) = launcher("public", false);
    app.keep("firewall_told", "yes");
    let mut h = sit_down(app);
    click(&mut h, "Host a game");
    assert!(!sees(&h, "Show my game to everyone"));
    click(&mut h, "Home");
    click(&mut h, "Join a game");
    assert!(!sees(&h, "Public games"));
    click(&mut h, "Home");
    let one = |other_version| Near { found: Found { host: String::new(), ..found() }, invite: INVITE.into(), other_version };
    w.borrow_mut().list = List::Games(vec![one(true)]);
    click(&mut h, "Join a game");
    assert!(sees(&h, "Public games") && h.get(part("Other version")).accesskit_node().is_disabled());
    w.borrow_mut().list = List::Games(vec![one(false)]);
    w.borrow_mut().visiting = Visiting::Entering;
    h.run_steps(2);
    click(&mut h, "Join");
    assert!(w.borrow().entered);
    w.borrow_mut().visiting = Visiting::Closed;
    h.run_steps(3);
    h.get(by_role("Home", Role::Tab)).click();
    h.run_steps(4);
    // Only who asks for it is shown to everybody.
    for on in [false, true] {
        click(&mut h, "Host a game");
        if on { click(&mut h, "Show my game to everyone"); }
        click(&mut h, "Create the game");
        assert_eq!(w.borrow().shown, Some(Shown { at_home: false, everybody: on }));
        assert_eq!(sees(&h, "Your game is in the list of public games"), on);
        click(&mut h, "Close this game");
    }
}

#[test]
fn hiding_during_a_game() {
    // The setting counts for the next game: this one must not claim what is not true.
    let (mut app, w) = launcher("hiding", false);
    app.keep("firewall_told", "yes");
    w.borrow_mut().list = List::Games(vec![]);
    let mut h = sit_down(app);
    click(&mut h, "Host a game");
    click(&mut h, "Create the game");
    assert!(sees(&h, "can find out your internet address"));
    h.state_mut().app.keep("hide_address", "yes");
    h.run_steps(3);
    assert!(sees(&h, "can find out your internet address"), "the address of the open game is not hidden");
}

#[test]
fn words_for_strangers() {
    // Who comes from the public list has no invite, knows nobody, and cannot ask for anything.
    let (mut app, w) = launcher("words", false);
    app.keep("firewall_told", "yes");
    w.borrow_mut().list = List::Games(vec![Near { found: Found { host: String::new(), ..found() }, invite: INVITE.into(), other_version: false }]);
    let mut h = sit_down(app);
    for (end, words) in [(Visiting::Closed, ["The host has closed the game", "You find other games in the list."]), (Visiting::Failed(Trouble::new(&tunnel::Problem::OldInvite.title(), &tunnel::Problem::OldInvite.text(), false)), ["This game is no longer open", "Choose another one from the list."])] {
        w.borrow_mut().visiting = Visiting::Entering;
        click(&mut h, "Join a game");
        click(&mut h, "Join");
        h.run_steps(3);
        assert!(sees(&h, "Joining the host\u{2019}s game"));
        w.borrow_mut().visiting = end;
        h.run_steps(3);
        assert!(words.iter().all(|t| sees(&h, t)) && !sees(&h, "invite"));
        h.get(by_role("Home", Role::Button)).click();
        h.run_steps(4);
    }
}

/// Without a meeting server, because the player has switched it off or the program knows none, no
/// page offers what needs one.
#[test]
fn without_a_server() {
    let (mut app, w) = launcher("no-server", false);
    app.keep("firewall_told", "yes");
    app.keep("use_server", "no");
    let known = !tunnel::SERVER.is_empty();
    let mut h = sit_down(app);
    let look = |h: &Play, where_: &str, server: bool| {
        for t in ["ublic game", "to everyone", "to everybody", "Hide my address", "Everybody sees", "Strangers", "through the server"] {
            let may = server && t == "ublic game";
            assert!(may || !sees(h, t), "{where_} says {t:?}");
        }
        assert_eq!(sees(h, "meeting server") || sees(h, "Meeting server") || sees(h, "a server"), server, "{where_}");
    };
    look(&h, "the first page", false);
    for (page, server) in [(Page::Host, false), (Page::Join, false), (Page::Help, false), (Page::Settings(Section::Network), true)].into_iter()
        .chain([Topic::Together, Topic::InGame, Topic::Router, Topic::Joining, Topic::Firewall, Topic::Start, Topic::Lag].map(|t| (Page::HelpWith(t), t == Topic::Router))) {
        h.state_mut().app.go(page);
        h.run_steps(4);
        look(&h, &format!("{page:?}"), server);
        match page {
            Page::Settings(_) => assert!(sees(&h, "Conquest Rust has none of its own") != known && h.query_by_role_and_label(Role::Switch, "Use the meeting server").is_some() == known && h.query_by_role_and_label(Role::Switch, "Show my games to everyone").is_none()),
            Page::HelpWith(Topic::Router) => assert!(sees(&h, if known { "Use the meeting server" } else { "if you know one" }) && sees(&h, "only another host or a meeting server")),
            _ => {}
        }
    }
    // Also not with the switch left on from a time when there was one.
    h.state_mut().app.show_all(true);
    h.state_mut().app.go(Page::Host);
    h.run_steps(4);
    click(&mut h, "Create the game");
    look(&h, "the open game", false);
    assert_eq!(w.borrow().shown, Some(Shown { at_home: false, everybody: false }));
}

/// The address of the server is typed once, here. The game reads the same lines of the same
/// file (crates/runtime, `online::entered` and `hosting::start`).
#[test]
fn one_address_for_launcher_and_game() {
    let (app, w) = launcher("one-address", false);
    let mut h = sit_down(app);
    let line = |key: &str| std::fs::read_to_string(w.borrow().home.join("user/launcher.ini")).unwrap().lines().find(|l| l.starts_with(key)).map(String::from);
    click(&mut h, "Settings");
    click(&mut h, "Playing together");
    for (typed, kept) in [("nonsense", None), ("Meet.example.org:2371", Some("server = Meet.example.org:2371"))] {
        h.get_by_role_and_label(Role::TextInput, "Address of the server").focus();
        h.run_steps(1);
        h.key_press_modifiers(egui::Modifiers::COMMAND, Key::A);
        h.event(Event::Text(typed.into()));
        h.run_steps(2);
        assert_eq!((sees(&h, "This cannot be right"), line("server").as_deref()), (kept.is_none(), kept), "{typed}");
    }
    // From now on there is one (the pretended connection knows it by its list).
    w.borrow_mut().list = List::Games(vec![]);
    h.run_steps(3);
    assert!(!sees(&h, "has none of its own"));
    for on in ["yes", "no", "yes"] {
        h.get_by_role_and_label(Role::Switch, "Show my games to everyone").click();
        h.run_steps(3);
        assert_eq!(line("show_all").unwrap(), format!("show_all = {on}"));
    }
    // Who wants no server at all keeps the address for later. The game reads this line too.
    if !tunnel::SERVER.is_empty() {
        for on in ["no", "yes"] {
            h.get_by_role_and_label(Role::Switch, "Use the meeting server").click();
            h.run_steps(3);
            assert_eq!((line("use_server").unwrap(), line("server").unwrap()), (format!("use_server = {on}"), "server = Meet.example.org:2371".into()));
            assert_eq!(h.query_by_role_and_label(Role::TextInput, "Address of the server").is_some(), on == "yes");
        }
    }
    // It is the same switch as on the page where a battle is chosen.
    h.state_mut().app.go(Page::Host);
    h.run_steps(4);
    click(&mut h, "Show my game to everyone");
    assert_eq!(line("show_all").unwrap(), "show_all = no");
    h.state_mut().app.go(Page::HelpWith(Topic::InGame));
    h.run_steps(4);
    assert!(sees(&h, "public games of the meeting server"));
}

// ---- a newer version ----

/// A launcher that knows a page for newer versions, and what the page says.
fn with_page(name: &str, file: Option<Vec<u8>>) -> (App, Shared) {
    let (_, w) = launcher(name, false);
    (w.borrow_mut().page, w.borrow_mut().file) = (PAGE, Some(file));
    (again(&w), w)
}
fn own_file(w: &Shared) -> String { std::fs::read_to_string(w.borrow().home.join("user/launcher.ini")).unwrap() }
const IS_OUT: &str = "is out: Fixes a crash with many soldiers.";
fn crash(newer: u32, together: u32) -> Option<Vec<u8>> { Some(news(newer, together, "Fixes a crash with many soldiers.")) }

/// Without an address nobody is asked, and no page has a word about it.
#[test]
fn asleep_without_a_page_for_newer_versions() {
    let (_, w) = launcher("asleep", false);
    w.borrow_mut().file = Some(crash(1, 1));
    // Also if a launcher that had one was here before.
    let ini = format!("name = Anna\r\nnewest = {}\r\n", "version 9.9.9; together 9.9.9; words Fixes a crash with many soldiers.");
    std::fs::write(w.borrow().home.join("user/launcher.ini"), &ini).unwrap();
    let mut h = sit_down(again(&w));
    for day in 26..29 {
        w.borrow_mut().today[2] = day;
        let sections = [Section::Display, Section::Controls, Section::Sound, Section::Network, Section::Files];
        for page in [Page::Home, Page::Help, Page::Report, Page::Host].into_iter().chain(sections.map(Page::Settings)) {
            h.state_mut().app.go(page);
            h.run_steps(3);
            for word in ["is out", "Look for", "Look now", "Get it", "Later", "newer", "new version"] { assert!(!sees(&h, word), "{word:?} on {page:?}"); }
        }
        h.state_mut().app.look_now();
        h.run_steps(3);
    }
    assert_eq!((w.borrow().asked_web, own_file(&w)), (0, ini));
}
#[test]
fn a_newer_version_is_told() {
    let (app, w) = with_page("newer", crash(1, 0));
    let mut h = sit_down(app);
    assert!(sees(&h, IS_OUT) && !sees(&h, "You need it"));
    assert_eq!(w.borrow().asked_web, 1);
    // The built-in page, never an address from the file.
    click(&mut h, "Get it");
    assert_eq!(w.borrow().opened, [PAGE]);
    // Once a day, but it is said at every start until the player has it or puts it off.
    for _ in 0..3 { h = sit_down(again(&w)); assert!(sees(&h, IS_OUT)); }
    assert_eq!(w.borrow().asked_web, 1);
    by_keyboard(&mut h, "Later");
    assert!(!sees(&h, "is out"));
    // Not at the next start, and not the next day.
    w.borrow_mut().today = [2026, 12, 27, 9, 0];
    let mut h = sit_down(again(&w));
    assert!(!sees(&h, "is out") && w.borrow().asked_web == 2);
    // Help still knows it.
    click(&mut h, "Help");
    assert!(sees(&h, IS_OUT));
    // A still newer one, while this launcher is open.
    click(&mut h, "Home");
    (w.borrow_mut().today, w.borrow_mut().file) = ([2026, 12, 28, 9, 0], Some(Some(news(2, 0, "New sounds."))));
    h.run_steps(4);
    assert!(sees(&h, "is out: New sounds."));
    // Also where nothing can be remembered: the file is a folder here.
    let own = w.borrow().home.join("user/launcher.ini");
    std::fs::remove_file(&own).unwrap();
    std::fs::create_dir(&own).unwrap();
    click(&mut h, "Later");
    assert!(!sees(&h, "is out"));
}
#[test]
fn the_button_update() {
    use launcher::update::{Step, Why};
    let (app, w) = with_page("update", crash(1, 1));
    w.borrow_mut().updates = true;
    let mut h = sit_down(app);
    let job = || w.borrow().update.clone().unwrap();
    assert!(sees(&h, IS_OUT) && !sees(&h, "Get it"));
    // Stopped by hand: nothing was changed, and it can begin again.
    click(&mut h, "Update");
    assert!(sees(&h, "Looking for the download"));
    job().set(Step::Loading(3_300_000, 13_200_000));
    h.run_steps(3);
    assert!(sees(&h, "3.3 of 13.2 MB"));
    click(&mut h, "Cancel");
    assert!(job().stopped() && h.state().app.dialog.is_none() && sees(&h, IS_OUT));
    // Every reason is told, and leads to the page.
    for (n, why) in [Why::NoAnswer, Why::NotSigned, Why::Broken, Why::NoPlace, Why::InUse, Why::NotStarted].into_iter().enumerate() {
        click(&mut h, "Update");
        job().set(Step::Failed(why));
        h.run_steps(3);
        assert!(sees(&h, "The update did not work") && sees(&h, why.text()), "{why:?}");
        click(&mut h, if n == 1 { "Open the page" } else { "Back" });
        assert!(h.state().app.dialog.is_none() && h.state().app.newest.updating.is_none());
    }
    assert_eq!(w.borrow().opened, [PAGE]);
    // While the files are changed nothing stops it: no button, no key, not the window's cross.
    click(&mut h, "Update");
    job().set(Step::Placing);
    h.run_steps(3);
    assert!(h.get(part("Cancel")).accesskit_node().is_disabled() && !h.state_mut().app.may_close());
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().app.dialog.is_some() && !job().stopped() && !h.state().app.wishes.quit);
    job().set(Step::Done);
    h.run_steps(2);
    assert!(h.state().app.wishes.quit);
}
/// From Help too, but not while a game is open. During the download the window may close.
#[test]
fn update_from_help() {
    use launcher::update::Step;
    let (app, w) = with_page("update-help", crash(1, 0));
    w.borrow_mut().updates = true;
    let mut h = sit_down(app);
    click(&mut h, "Help");
    click(&mut h, "Update");
    w.borrow().update.clone().unwrap().set(Step::Loading(1, 2));
    assert!(h.state_mut().app.may_close() && w.borrow().update.as_ref().unwrap().stopped());
    h.state_mut().app.stop_update();
    w.borrow_mut().update = None;
    h.state_mut().app.started = Some(Start::Alone);
    w.borrow_mut().said = Some(Said::Playing(1, 1));
    h.run_steps(3);
    assert!(!sees(&h, "Update"));
    h.state_mut().app.update();
    assert!(w.borrow().update.is_none());
}
#[test]
fn a_version_that_is_needed() {
    let (app, w) = with_page("needed", crash(1, 1));
    let mut h = sit_down(app);
    assert!(sees(&h, IS_OUT) && sees(&h, "You need it to play with people who have it."));
    click(&mut h, "Later");
    assert!(!sees(&h, "is out"));
    // Only until the next start.
    let mut h = sit_down(again(&w));
    assert!(sees(&h, "You need it to play with people who have it."));
    // Somebody put off the same version when it was not needed yet.
    w.borrow_mut().file = Some(crash(2, 0));
    w.borrow_mut().today[2] = 27;
    h = { drop(h); sit_down(again(&w)) };
    click(&mut h, "Later");
    w.borrow_mut().file = Some(crash(2, 2));
    w.borrow_mut().today[2] = 28;
    let h = sit_down(again(&w));
    assert!(sees(&h, "You need it to play"));
}
/// The same version, an older one, or something that is no answer: nothing is said.
#[test]
fn nothing_newer() {
    for (n, file) in [crash(0, 0), Some(b"version 0.0.1".to_vec()), None, Some(vec![]), Some(b"<html>version 9.9.9</html>".to_vec()), Some(b"version 9.9.9\nversion 9.9.9".to_vec()), Some(vec![b'a'; 2049])].into_iter().enumerate() {
        let (app, w) = with_page(&format!("nothing-{n}"), file);
        let h = sit_down(app);
        assert!(!sees(&h, "is out") && !sees(&h, "answer") && w.borrow().asked_web == 1, "{n}");
        assert!(!own_file(&w).contains("newest ="), "{n}");
    }
    // What was known before stays when the page does not answer, and goes when it takes it back.
    let (app, w) = with_page("taken-back", crash(1, 0));
    drop(sit_down(app));
    (w.borrow_mut().today[2], w.borrow_mut().file) = (27, Some(None));
    assert!(sees(&sit_down(again(&w)), IS_OUT));
    (w.borrow_mut().today[2], w.borrow_mut().file) = (28, Some(crash(0, 0)));
    assert!(!sees(&sit_down(again(&w)), "is out"));
    w.borrow_mut().file = Some(None);
    assert!(!sees(&sit_down(again(&w)), "is out"));
}
/// A file without words, words that look like a line of the file, and a slip of the pen.
#[test]
fn told_again_at_the_next_start() {
    for (n, rest) in ["", "\nwords New maps; together 99.0.0 is a joke", "\nwords New maps; together 0.0.1"].into_iter().enumerate() {
        let (app, w) = with_page(&format!("again-{n}"), None);
        drop(app);
        let next = String::from_utf8(news(1, 0, "")).unwrap().lines().next().unwrap().to_string();
        w.borrow_mut().file = Some(Some(format!("{next}{rest}").into_bytes()));
        assert!(sees(&sit_down(again(&w)), "is out"), "{rest:?}");
        let h = sit_down(again(&w));
        assert!(w.borrow().asked_web == 1 && sees(&h, "is out") && !sees(&h, "You need it"), "{rest:?}");
    }
    let (app, w) = with_page("slip", Some(b"version 3.0.2".to_vec()));
    let mut h = sit_down(app);
    click(&mut h, "Later");
    drop(h);
    (w.borrow_mut().today[2], w.borrow_mut().file) = (27, Some(crash(1, 0)));
    assert!(sees(&sit_down(again(&w)), IS_OUT));
}
/// How often it is asked.
#[test]
fn once_a_day() {
    let (app, w) = with_page("daily", None);
    let asked = || w.borrow().asked_web;
    let mut h = sit_down(app);
    h.run_steps(20);
    assert_eq!((asked(), own_file(&w).contains("newest_asked = 2026-12-26")), (1, true));
    // It stays open over midnight.
    w.borrow_mut().today = [2026, 12, 27, 0, 1];
    h.run_steps(5);
    assert_eq!(asked(), 2);
    drop(h);
    // The clock was wrong for a while: years ahead, and then right again.
    for (today, times) in [([2031, 1, 1, 12, 0], 3), ([2031, 1, 1, 12, 5], 3), ([2026, 12, 27, 12, 0], 4), ([2026, 12, 27, 23, 59], 4), ([2026, 12, 28, 0, 0], 5)] {
        w.borrow_mut().today = today;
        sit_down(again(&w)).run_steps(3);
        assert_eq!(asked(), times, "{today:?}");
    }
    // Where it cannot be remembered nobody is asked: the file is a folder here.
    let own = w.borrow().home.join("user/launcher.ini");
    let mut h = sit_down(again(&w));
    std::fs::remove_file(&own).unwrap();
    std::fs::create_dir(&own).unwrap();
    w.borrow_mut().today[2] = 30;
    h.run_steps(5);
    assert_eq!(asked(), 5);
}
/// Nothing goes out while somebody plays, before the first start is finished, in a locked run,
/// or when the player does not want it.
#[test]
fn when_nobody_is_asked() {
    let (_, w) = launcher("quiet", true);
    (w.borrow_mut().page, w.borrow_mut().file) = (PAGE, Some(crash(1, 1)));
    let asked = || w.borrow().asked_web;
    let mut h = sit_down(again(&w));
    assert_eq!(asked(), 0);
    click(&mut h, "Continue");
    h.event(Event::Text("Anna".into()));
    h.run_steps(1);
    assert_eq!(asked(), 0);
    // The game runs already when the first page comes.
    h.state_mut().app.started = Some(Start::Alone);
    w.borrow_mut().said = Some(Said::Playing(1, 1));
    click(&mut h, "Continue");
    h.run_steps(5);
    assert!(h.state().app.page == Page::Home && asked() == 0);
    // By hand neither.
    click(&mut h, "Help");
    assert!(h.get(part("Look now")).accesskit_node().is_disabled() && sees(&h, "Not while a game is open."));
    h.state_mut().app.look_now();
    assert_eq!(asked(), 0);
    w.borrow_mut().said = None;
    h.run_steps(3);
    // The game is over, but this is not the first page.
    assert_eq!(asked(), 0);
    click(&mut h, "Look for new versions");
    click(&mut h, "Home");
    h.run_steps(3);
    assert_eq!((asked(), own_file(&w).contains("look_for_new = no")), (0, true));
    // Hosting and visiting.
    h.state_mut().app.keep("firewall_told", "yes");
    click(&mut h, "Host a game");
    click(&mut h, "Create the game");
    h.state_mut().app.keep("look_for_new", "yes");
    h.state_mut().app.page = Page::Home;
    h.run_steps(3);
    assert!(h.state().app.hosted.is_some() && asked() == 0);
    h.state_mut().app.end_for_all();
    w.borrow_mut().locked = true;
    h.run_steps(3);
    assert!(h.state().app.page == Page::Home && asked() == 0 && !own_file(&w).contains("newest_asked"));
    // A locked run says that there was no answer.
    click(&mut h, "Help");
    click(&mut h, "Look now");
    assert!(sees(&h, "The page did not answer") && asked() == 0);
    // The line does not stand there while the game runs.
    w.borrow_mut().locked = false;
    drop(h);
    let mut h = sit_down(again(&w));
    assert!(asked() == 1 && sees(&h, "is out"));
    click(&mut h, "Play alone");
    assert!(sees(&h, "The game is running") && !sees(&h, "is out"));
}
#[test]
fn looking_by_hand() {
    let (_, w) = with_page("by-hand", crash(0, 0));
    let mut h = sit_down(again(&w));
    by_keyboard(&mut h, "Help");
    by_keyboard(&mut h, "Look now");
    assert!(sees(&h, "There is no newer one.") && w.borrow().asked_web == 2);
    // The answer takes its time; the page can be used meanwhile, and one question is enough.
    w.borrow_mut().file = None;
    click(&mut h, "Look now");
    assert!(sees(&h, "Looking\u{2026}") && !sees(&h, "no newer") && h.get(part("Look now")).accesskit_node().is_disabled());
    h.state_mut().app.look_now();
    assert_eq!(w.borrow().asked_web, 3);
    w.borrow_mut().waits.pop().unwrap().send(None).unwrap();
    h.run_steps(3);
    assert!(sees(&h, "The page did not answer. Look again later."));
    // Another page, and back: the old answer is gone.
    click(&mut h, "Home");
    click(&mut h, "Help");
    assert!(!sees(&h, "did not answer"));
    w.borrow_mut().file = Some(crash(1, 0));
    click(&mut h, "Look now");
    assert!(sees(&h, IS_OUT));
    click(&mut h, "Get it");
    assert_eq!(w.borrow().opened, [PAGE]);
    // Whoever wants no daily question still gets an answer here, but no line on the first page.
    click(&mut h, "Look for new versions");
    click(&mut h, "Home");
    assert!(!sees(&h, "is out"));
}
/// The page answers late or never: the launcher goes on, and closes at once.
#[test]
fn a_page_that_takes_its_time() {
    let (app, w) = with_page("late-page", None);
    w.borrow_mut().file = None;
    let mut h = sit_down(app);
    assert!(w.borrow().waits.len() == 1 && !sees(&h, "Looking"));
    click(&mut h, "Host a game");
    // It is said when the player is back on the first page.
    w.borrow_mut().waits.pop().unwrap().send(crash(1, 0)).unwrap();
    h.run_steps(3);
    assert!(!sees(&h, "is out"));
    click(&mut h, "Home");
    assert!(sees(&h, IS_OUT));
    w.borrow_mut().today[2] = 27;
    h.run_steps(3);
    assert_eq!(w.borrow().waits.len(), 1);
    let from = std::time::Instant::now();
    assert!(h.state_mut().app.may_close());
    h.state_mut().app.quit();
    drop(h);
    assert!(from.elapsed() < std::time::Duration::from_millis(300));
    assert!(w.borrow_mut().waits.pop().unwrap().send(None).is_err());
}
