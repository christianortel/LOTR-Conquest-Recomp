//! Changes single values in `conquest.ini` (`key = value`), the game's `pc.ini`
//! (`Key value`) and the launcher's own file, and leaves every other byte alone.

use std::path::Path;

#[derive(Clone, Copy, PartialEq)]
pub enum Form { Equals, Space }

fn pair(line: &str, form: Form) -> Option<(&str, &str)> {
    let l = line.trim_start_matches('\u{feff}').trim();
    if l.starts_with([';', '[']) { return None; }
    let (k, v) = match form { Form::Equals => l.split_once('=')?, Form::Space => l.split_once(char::is_whitespace)? };
    Some((k.trim(), v.trim()))
}
/// The first line with the key counts, as in the port.
pub fn get<'a>(text: &'a str, key: &str, form: Form) -> Option<&'a str> {
    text.lines().find_map(|l| pair(l, form).filter(|p| p.0.eq_ignore_ascii_case(key)).map(|p| p.1))
}
/// A new key goes to the end.
pub fn set(text: &str, key: &str, value: &str, form: Form) -> String {
    let value: String = value.chars().filter(|c| !c.is_control()).collect();
    let line = match form { Form::Equals => format!("{key} = {value}"), Form::Space => format!("{key} {value}") };
    let (mut out, mut done) = (String::with_capacity(text.len() + 32), false);
    for l in text.split_inclusive('\n') {
        let body = l.trim_end_matches(['\r', '\n']);
        if !done && pair(body, form).is_some_and(|p| p.0.eq_ignore_ascii_case(key)) {
            out.push_str(line.trim_end());
            out.push_str(&l[body.len()..]);
            done = true;
        } else { out.push_str(l) }
    }
    if !done {
        if !out.is_empty() && !out.ends_with('\n') { out.push_str("\r\n"); }
        out.push_str(line.trim_end());
        out.push_str("\r\n");
    }
    out
}

/// `None` if there is no such file. An error means that there is one which cannot
/// be read now: whoever took it for an empty one would write over the settings.
pub fn load(path: &Path) -> std::io::Result<Option<String>> {
    // A virus scanner may hold it for a moment.
    let mut tries = 0;
    loop {
        match std::fs::read(path) {
            Ok(b) => return Ok(Some(text(b))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(_) if tries < 20 => { tries += 1; std::thread::sleep(std::time::Duration::from_millis(5)) }
            Err(e) => return Err(e),
        }
    }
}
pub fn read(path: &Path) -> Option<String> { load(path).ok().flatten() }
/// Older editors save in the computer's own code page, or in two bytes per letter.
fn text(b: Vec<u8>) -> String {
    let wide = |of: fn([u8; 2]) -> u16| String::from_utf16_lossy(&b[2..].chunks_exact(2).map(|c| of([c[0], c[1]])).collect::<Vec<_>>());
    match b.get(..2) {
        Some([0xff, 0xfe]) => wide(u16::from_le_bytes),
        Some([0xfe, 0xff]) => wide(u16::from_be_bytes),
        _ => String::from_utf8(b).unwrap_or_else(|e| crate::win::from_code_page(e.as_bytes())),
    }
}
/// Complete or not at all: neither a full disc nor a power cut may cost the
/// player the settings.
pub fn write(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() { std::fs::create_dir_all(folder)?; }
    let new = path.with_extension("new");
    let whole = std::fs::File::create(&new).and_then(|mut f| {
        std::io::Write::write_all(&mut f, text.as_bytes())?;
        // On the disc before it takes the old file's place, else both can be gone.
        f.sync_all()
    });
    if let Err(e) = whole { let _ = std::fs::remove_file(&new); return Err(e); }
    // A virus scanner may hold either file for a moment.
    let mut tries = 0;
    loop {
        match std::fs::rename(&new, path) {
            Err(_) if tries < 20 => { tries += 1; std::thread::sleep(std::time::Duration::from_millis(5)) }
            Err(e) => { let _ = std::fs::remove_file(&new); return Err(e) }
            Ok(()) => return Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Form::*;

    #[test]
    fn changes_one_value_and_nothing_else() {
        let port = crate::settings::PORT_DEFAULT.replace('\n', "\r\n");
        let new = set(&port, "FPS_limit", "144", Equals);
        assert_eq!(get(&new, "fps_limit", Equals), Some("144"));
        let changed: Vec<_> = port.lines().zip(new.lines()).filter(|(a, b)| a != b).collect();
        assert_eq!(changed, [("fps_limit = 0", "FPS_limit = 144")]);
        assert_eq!(port.matches("\r\n").count(), new.matches("\r\n").count());
        assert_eq!(set(&set(&port, "controller", "Jump:X", Equals), "controller", "", Equals), port);
        // A value cannot smuggle in another line.
        assert_eq!(get(&set(&port, "new_one", "a\r\nsound = no", Equals), "sound", Equals), Some("yes"));
        let pc = "[Display]\r\nWidth 3840\r\nHeight 1080\r\nVsync 1\r\n";
        assert_eq!(set(pc, "Width", "1920", Space), pc.replace("3840", "1920"));
        assert_eq!(get("\u{feff}name = Anna", "name", Equals), Some("Anna"));
    }

    #[test]
    fn files_of_all_editors() {
        let d = crate::tests::folder("ini");
        let p = d.join("a.ini");
        assert_eq!(load(&p).unwrap(), None);
        write(&p, "name = Bj\u{f6}rn\r\n").unwrap();
        assert_eq!(load(&p).unwrap().as_deref(), Some("name = Bj\u{f6}rn\r\n"));
        assert!(!d.join("a.new").exists());
        let wide: Vec<u8> = "\u{feff}name = Bj\u{f6}rn\r\n".encode_utf16().flat_map(u16::to_le_bytes).collect();
        std::fs::write(&p, wide).unwrap();
        assert_eq!(get(&load(&p).unwrap().unwrap(), "name", Equals), Some("Bj\u{f6}rn"));
    }

    /// Somebody else holds the file: it must not be taken for a missing one.
    #[test]
    fn a_file_that_cannot_be_read_now() {
        use std::os::windows::fs::OpenOptionsExt;
        let p = crate::tests::folder("held").join("launcher.ini");
        std::fs::write(&p, "name = Anna\r\n").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(4).open(&p).unwrap();
        assert!(load(&p).is_err());
        let _ = crate::real_net::key(&p);
        drop(held);
        assert_eq!(get(&load(&p).unwrap().unwrap(), "name", Equals), Some("Anna"));
    }
}
