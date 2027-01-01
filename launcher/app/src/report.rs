//! One text file with what others need to find the cause of a problem.

use crate::app::App;
use crate::game::PROGRAM;
use std::fmt::Write;
use std::path::PathBuf;

/// The end of a log says what went wrong; the start, which files and settings.
const START: usize = 60_000;
const REST: usize = 400_000;

pub fn write(app: &App) -> std::io::Result<PathBuf> {
    let [y, m, d, h, min] = app.out.today();
    let path = app.out.desktop().join(format!("Conquest report {y}-{m:02}-{d:02} {h:02}.{min:02}.txt"));
    std::fs::write(&path, text(app))?;
    Ok(path)
}

pub fn text(app: &App) -> String {
    let mut t = String::new();
    let home = app.out.home();
    let _ = writeln!(t, "Conquest Launcher {}", crate::VERSION);
    let size = |p: PathBuf| std::fs::metadata(p).map_or("not there".into(), |m| format!("{} bytes", m.len()));
    let _ = writeln!(t, "{PROGRAM}: {}", size(home.join(PROGRAM)));
    let _ = writeln!(t, "Build of the game program: {}", app.net.about());
    let _ = writeln!(t, "Windows: {}", crate::win::windows_version());
    let _ = writeln!(t, "Graphics: {}", crate::win::graphics_cards().join("; "));
    let ((w, h, rate), _) = app.out.screen();
    let _ = writeln!(t, "Screen: {w} x {h}, {rate} per second");
    match &app.files {
        None => t += "Game files: not found\n",
        Some(r) => {
            let _ = writeln!(t, "Game files: {:?} in {}", r.verdict(), r.folder.display());
            for (name, fault) in r.needed.iter().chain(&r.levels).chain(&r.rest) {
                let _ = match fault { crate::files::Fault::Program(m) => writeln!(t, "  {m}"), f => writeln!(t, "  {name}: {f:?}") };
            }
            for (name, odd) in &r.odd { let _ = writeln!(t, "  {name} is another copy than the known one, but it fits: {odd}"); }
            for name in &r.directx { let _ = writeln!(t, "  {name}: not on this PC"); }
        }
    }
    for m in &app.mods { let _ = writeln!(t, "Mod, {}: {} {} ({} files, {} that do not count){}", if app.mod_on(&m.folder) { "on" } else { "off" }, m.name, m.version, m.len(), m.useless, if m.decides() { ", changes levels" } else { "" }); }
    let _ = writeln!(t, "Last end of the game: {:?}", app.ended);
    if let Ok(e) = std::fs::read(home.join("user").join(crate::errors::FILE)) { let _ = writeln!(t, "Last error of the launcher: {}", String::from_utf8_lossy(&e).trim()); }
    for (name, body) in [("conquest.ini", app.settings.port.text()), ("pc.ini", app.settings.game.text()), ("launcher.ini", &without_own(app.settings.own.text()))] {
        let _ = writeln!(t, "\n==== {name} ====\n{}", body.trim());
    }
    let lines = app.log.lock().unwrap();
    if !lines.is_empty() { let _ = writeln!(t, "\n==== connection ====\n{}", lines.join("\n")); }
    drop(lines);
    let log = std::fs::read(home.join("user/conquest.log")).unwrap_or_default();
    let log = String::from_utf8_lossy(&log);
    let _ = writeln!(t, "\n==== log of the last game ====");
    if log.len() > START + REST {
        let cut = |mut n: usize| { while !log.is_char_boundary(n) { n += 1; } n };
        let _ = writeln!(t, "{}\n[...]\n{}", &log[..cut(START)], &log[cut(log.len() - REST)..]);
    } else { t += &log; }
    let var = |n: &str| std::env::var_os(n).map(|v| v.to_string_lossy().into_owned()).unwrap_or_default();
    // The folder of a Windows user often has another name than the user.
    let folder = std::path::Path::new(&var("USERPROFILE")).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    without_player(&clean(&t, &[var("USERNAME"), folder, var("COMPUTERNAME")]), &app.name()).replace('\r', "").replace('\n', "\r\n")
}

/// The key would let others pass as this player; the names are nobody's business. Whether
/// there is a meeting server is worth knowing, but not which: it may be somebody's home.
fn without_own(ini: &str) -> String {
    let is = |l: &str, name: &str| l.split_once('=').is_some_and(|(k, v)| k.trim_start_matches('\u{feff}').trim().eq_ignore_ascii_case(name) && !v.trim().is_empty());
    let own = |l: &str| l.split_once('=').is_some_and(|(k, _)| ["key", "name", "game", "address"].iter().any(|o| k.trim_start_matches('\u{feff}').trim().eq_ignore_ascii_case(o)));
    ini.lines().filter(|l| !own(l)).map(|l| if is(l, "server") { "server = (one is set)" } else { l }).collect::<Vec<_>>().join("\n")
}

/// Takes out the player's name in the game. It can be a usual word, so only where it
/// stands alone; one of two letters only as it is written.
fn without_player(text: &str, name: &str) -> String {
    if name.len() < 2 { return text.into(); }
    let (low, small) = if name.len() > 2 { (text.to_ascii_lowercase(), name.to_ascii_lowercase()) } else { (text.into(), name.into()) };
    let (mut out, mut from) = (String::with_capacity(text.len()), 0);
    for (at, _) in low.match_indices(&small) {
        let end = at + small.len();
        let part_of_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        if part_of_word(text[..at].chars().next_back()) || part_of_word(text[end..].chars().next()) { continue; }
        out += &text[from..at];
        out += "(player)";
        from = end;
    }
    out + &text[from..]
}

/// Takes out names, addresses and invites.
pub fn clean(text: &str, names: &[String]) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') { out += &clean_line(line, names); }
    out
}
fn clean_line(line: &str, names: &[String]) -> String {
    let mut s = line.to_string();
    // The folder after \Users\ is the name of the Windows user, long or short.
    for mark in ["\\users\\", "/users/"] {
        let mut from = 0;
        while let Some(at) = s[from..].to_ascii_lowercase().find(mark) {
            // Some lines hold a path with every \ doubled.
            let start = from + at + mark.len();
            let start = start + s[start..].len() - s[start..].trim_start_matches(['\\', '/']).len();
            let end = s[start..].find(['\\', '/', '\r', '\n', '"']).map_or(s.trim_end().len().max(start), |n| start + n);
            s.replace_range(start..end, "(user)");
            from = start + 6;
        }
    }
    for name in names.iter().filter(|n| n.len() > 2) {
        let low = name.to_ascii_lowercase();
        let mut from = 0;
        while let Some(at) = s[from..].to_ascii_lowercase().find(&low) {
            s.replace_range(from + at..from + at + name.len(), "(name)");
            from += at + 6;
        }
    }
    // The name of the player's profile in the game: "Anna_Save.dat".
    let mut from = 0;
    while let Some(at) = s[from..].to_ascii_lowercase().find("_save.dat") {
        let start = s[..from + at].rfind(['\\', '/', ',', ':', '"']).map_or(from, |n| n + 1).max(from);
        s.replace_range(start..from + at, "(profile)");
        from = start + "(profile)_save.dat".len();
    }
    // Word by word, so that times and versions stay as they are.
    let mut out = String::new();
    let mut word = String::new();
    for c in s.chars().chain(['\0']) {
        if c.is_ascii_alphanumeric() || ".:-%".contains(c) { word.push(c); continue; }
        out += if address(&word) { "(address)" } else if invite(&word) { "(invite)" } else { &word };
        word.clear();
        if c != '\0' { out.push(c); }
    }
    out
}
/// Also a damaged one, or one with something before it.
fn invite(word: &str) -> bool { word.to_ascii_uppercase().split_once("CONQUEST").is_some_and(|(_, rest)| rest.len() >= 24) }
fn address(word: &str) -> bool {
    let word = word.trim_matches(['.', ':', '-']);
    let v4 = word.split_once(':').map_or(word, |p| p.0);
    if let Ok(ip) = v4.parse::<std::net::Ipv4Addr>() { return !ip.is_loopback() && !ip.is_unspecified(); }
    word.matches(':').count() > 1 && word.split('%').next().unwrap_or("").parse::<std::net::Ipv6Addr>().is_ok_and(|ip| !ip.is_loopback())
}

#[cfg(test)]
mod tests {
    #[test]
    fn ways_a_name_can_hide() {
        let names = ["chris_000".to_string(), "Zo\u{eb}".to_string()];
        let c = super::clean("cannot read \"C:\\\\Users\\\\Anna Maria\\\\x.bin\"\nD:\\Conquest\\user\\Big Ben_Save.dat, user/Zo\u{eb}_save.dat\nD:\\OneDrive - Zo\u{eb}\\y\n\\\\?\\C:\\Users\\", &names);
        for bad in ["Anna", "Maria", "Ben", "Zo\u{eb}"] { assert!(!c.contains(bad), "{bad} in {c}"); }
        for good in ["\\\\x.bin", "user\\(profile)_Save.dat", "\\y"] { assert!(c.contains(good), "{good} in {c}"); }
        // Notepad may put a mark before the first line, and there the key is.
        let own = super::without_own("\u{feff}key = 0123456789\r\nname = Anna\r\ngame = Anna's game\r\nplayers = 8\r\naddress = 203.0.113.9");
        assert_eq!(own, "players = 8");
        assert_eq!(super::without_own("server = anna.example.org:99\nshow_all = yes\nserver ="), "server = (one is set)\nshow_all = yes\nserver =");
    }
    #[test]
    fn the_name_in_the_game() {
        let c = super::without_player("Anna joins, ANNA: hello; annals of Hannah, \"anna\"\nAnna", "Anna");
        assert_eq!(c, "(player) joins, (player): hello; annals of Hannah, \"(player)\"\n(player)");
        assert_eq!(super::without_player("Zo\u{eb} B., zo\u{eb}b and Zo\u{eb}", "Zo\u{eb}"), "(player) B., zo\u{eb}b and (player)");
        assert_eq!(super::without_player("Al, al, All", "Al"), "(player), al, All");
    }
    #[test]
    fn invites() {
        let real = tunnel::Invite { host: [7; 32], secret: [9; 16], addresses: vec!["203.0.113.7:2350".parse().unwrap()], server: None }.code();
        for text in [real.clone(), real.to_lowercase(), format!("a \"{real}\"."), format!("invite:{real}"), format!("x={real}\r\n")] {
            let c = super::clean(&text, &[]);
            assert!(c.contains("(invite)") && !c.contains(&real[20..40]) && !c.contains(&real.to_lowercase()[20..40]), "{c}");
        }
        assert_eq!(super::clean("Conquest Rust.exe, conquest.ini, ConquestLauncherWindow", &[]), "Conquest Rust.exe, conquest.ini, ConquestLauncherWindow");
    }
    #[test]
    fn nothing_private_stays() {
        let names = ["Benjamin".to_string(), "BIGPC".to_string()];
        let dirty = "open C:\\Users\\Benjamin\\x -> ok\nC:\\USERS\\BENJAM~1\\a, \"C:/Users/Anna Maria/b\"\nBenjamin's PC bigpc\n\
            from 203.0.113.7:2350 and 192.168.1.20, [2001:db8::1]:2350 fe80::1%12\nat 12:30:15 version 1.2.3, 127.0.1.1:2350, 0x1f:2 60 fps\nCONQUEST-4K7P-QX2M-9RTD-W6HA-3FJC\nC:\\Users\\Zo\u{eb}";
        let c = super::clean(dirty, &names);
        for bad in ["Benjamin", "BENJAM~1", "Anna", "bigpc", "203.0", "192.168", "2001:", "fe80", "4K7P", "Zo\u{eb}"] { assert!(!c.contains(bad), "{bad} in {c}"); }
        for good in ["\\x -> ok", "/b\"", "12:30:15", "1.2.3", "127.0.1.1:2350", "0x1f:2", "60 fps"] { assert!(c.contains(good), "{good} in {c}"); }
    }
}
