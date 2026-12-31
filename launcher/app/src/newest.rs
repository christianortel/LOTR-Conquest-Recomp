//! A word about a newer version: where it is asked, what an answer may look like and
//! what is made of it. `web.rs` asks, `App` decides when. The file only tells; the new version
//! comes by the button "Update" (`update.rs`) or from the page.
//! `docs/update-notice.md` tells how to switch it on.

/// The small text file that names the newest version. As long as this or `PAGE` is
/// empty the launcher is asleep: it asks nobody, starts no thread for it and says no
/// word about it.
pub const FILE: &str = "https://github.com/christianortel/LOTR-Conquest-Recomp/releases/latest/download/newest.txt";
/// The ZIP files lie below this: `/v<version>/<name>`.
pub const ZIPS: &str = "https://github.com/christianortel/LOTR-Conquest-Recomp/releases/download";
/// The page that "Get it" opens in the browser.
pub const PAGE: &str = "https://github.com/christianortel/LOTR-Conquest-Recomp/releases/latest";

pub const AWAKE: bool = !FILE.is_empty() && !PAGE.is_empty();
/// Largest file that is read.
pub const MOST: usize = 2048;
/// Longest text about a version.
const WORDS: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);
impl Version {
    /// Three numbers like "0.3.2" and nothing else.
    pub fn read(s: &str) -> Option<Self> {
        let number = |p: &str| (p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit()) && (p == "0" || !p.starts_with('0'))).then(|| p.parse().ok()).flatten();
        let mut parts = s.split('.').map(number);
        let all = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Self(all))
    }
    /// That of this launcher.
    pub fn own() -> Self { Self::read(crate::VERSION).unwrap_or(Self([u32::MAX; 3])) }
}
impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { let [a, b, c] = self.0; write!(f, "{a}.{b}.{c}") }
}

#[derive(Clone, Debug, PartialEq)]
pub struct News {
    pub version: Version,
    /// The oldest version that can still play with it.
    together: Option<Version>,
    words: String,
}
impl News {
    /// Whether it is newer than this launcher.
    pub fn newer(&self) -> bool { self.version > Version::own() }
    /// Whether this launcher cannot play with those who have it.
    pub fn needed(&self) -> bool { self.together.is_some_and(|t| t > Version::own()) }
    /// What the player reads. The words between two pairs of stars stand out.
    pub fn line(&self) -> String {
        let end = if self.words.is_empty() { "." } else if self.words.ends_with(['.', '!', '?', '\u{2026}']) { "" } else { "." };
        let about = if self.words.is_empty() { "" } else { ": " };
        let needed = if self.needed() { " You need it to play with people who have it." } else { "" };
        format!("**Version {}** is out{about}{}{end}{needed}", self.version, self.words)
    }
    /// The same in one line for launcher.ini: it is asked once a day, but said at every start.
    pub fn keep(&self) -> String {
        let together = self.together.map_or(String::new(), |t| format!("; together {t}"));
        let words = if self.words.is_empty() { String::new() } else { format!("; words {}", self.words) };
        format!("version {}{together}{words}", self.version)
    }
    /// The words come last, and whatever stands in them belongs to them.
    pub fn kept(line: &str) -> Option<Self> {
        let (front, words) = line.split_once("; words ").unwrap_or((line, ""));
        read(format!("{}\nwords {words}", front.replacen("; together ", "\ntogether ", 1)).as_bytes())
    }
}

/// Reads the file. Whatever is odd in it is no news at all:
///   version 0.3.2
///   together 0.3.1
///   words Fixes a crash with many soldiers.
pub fn read(file: &[u8]) -> Option<News> {
    if file.len() > MOST { return None; }
    let text = std::str::from_utf8(file).ok()?;
    let mut found = [None; 3];
    // Notepad may put a mark before the first line.
    for line in text.strip_prefix('\u{feff}').unwrap_or(text).lines() {
        let (key, value) = line.trim().split_once([' ', '\t']).unwrap_or((line.trim(), ""));
        let Some(n) = ["version", "together", "words"].iter().position(|k| *k == key) else { continue };
        // Said twice: nobody knows which one is meant.
        if found[n].replace(value.trim()).is_some() { return None; }
    }
    let version = Version::read(found[0]?)?;
    let together = match found[1] { Some(t) => Some(Version::read(t)?), None => None };
    if together.is_some_and(|t| t > version) { return None; }
    Some(News { version, together, words: clean(found[2].unwrap_or("")) })
}
/// One line of letters and signs that every player can read. If there is anything in it that
/// looks like a link, nothing of it is shown: the only way to a page is the launcher's button.
fn clean(words: &str) -> String {
    let good = |c: char| ((' '..='~').contains(&c) && c != '*') || (c.is_alphabetic() && (c as u32) < 0x250) || "\u{2018}\u{2019}\u{201c}\u{201d}\u{2013}\u{2014}\u{2026}".contains(c);
    let kept: String = words.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).filter(|c| good(*c)).collect();
    let kept = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    if like_a_link(&kept) { return String::new(); }
    if kept.chars().count() <= WORDS { return kept; }
    let cut: String = kept.chars().take(WORDS - 1).collect();
    // Not in the middle of a word, unless it is all one.
    let whole = cut.rfind(' ').map_or(cut.as_str(), |n| &cut[..n]);
    format!("{}\u{2026}", whole.trim_end_matches([',', '.', ';', ':', ' ', '-']))
}
fn like_a_link(s: &str) -> bool {
    s.contains(['/', '\\', '@']) || s.split(' ').any(|w| {
        let w = w.trim_matches(|c: char| !c.is_alphanumeric());
        let numbers = |sign: char, most: usize| w.split(sign).count() <= most && w.split(sign).all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        // "0.3.2" is a version, "20:15" a time; four numbers are an address.
        w.contains('.') && !numbers('.', 3) || w.contains(':') && !numbers(':', 2)
    })
}

/// As it is remembered on which day somebody was asked. Another day than today's counts, also
/// a later one: a clock that was put back must not end the questions.
pub fn day([y, m, d, ..]: [u16; 5]) -> String { format!("{y:04}-{m:02}-{d:02}") }

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version { Version::read(s).unwrap() }

    #[test]
    fn versions() {
        assert!(v("0.3.10") > v("0.3.9") && v("0.4.0") > v("0.3.99") && v("1.0.0") > v("0.99.99"));
        assert!(v("0.3.1") == v("0.3.1") && v("0.3.1") >= v("0.3.1") && !(v("0.3.1") > v("0.3.1")));
        assert_eq!(v("0.30.12").to_string(), "0.30.12");
        for bad in ["", ".", "..", "0", "0.3", "0.3.", ".3.1", "0.3.1.0", "0.3.01", "00.3.1", "v0.3.1", "0.3.1-beta", "0.3.x", "0,3,1", " 0.3.1", "0.3.1 ", "-1.0.0", "+1.0.0", "0.3.100000", "0.3.99999999999999999999", "0.3.\u{0661}", "\u{ff10}.3.1", "0.3.1\0"] {
            assert_eq!(Version::read(bad), None, "{bad:?}");
        }
        // Else no launcher would ever hear of a newer one.
        assert_eq!(Version::own().to_string(), crate::VERSION);
    }

    #[test]
    fn a_good_file() {
        let all = read(b"version 0.3.2\ntogether 0.3.1\nwords Fixes a crash with many soldiers.\n").unwrap();
        assert_eq!(all, News { version: v("0.3.2"), together: Some(v("0.3.1")), words: "Fixes a crash with many soldiers.".into() });
        // As Notepad saves it, in another order, with lines that a later launcher may know.
        assert_eq!(read(b"\xef\xbb\xbf  words\tFixes a crash with many soldiers.\r\n\r\n; a remark\r\nsize 27 MB\r\ntogether   0.3.1 \r\nversion 0.3.2").unwrap(), all);
        assert_eq!(read(b"version 1.0.0").unwrap(), News { version: v("1.0.0"), together: None, words: String::new() });
        assert_eq!(read("version 1.0.0\nwords Bj\u{f6}rn\u{2019}s \u{201c}castle\u{201d} \u{2013} version 1.0.0, at 20:15.".as_bytes()).unwrap().words, "Bj\u{f6}rn\u{2019}s \u{201c}castle\u{201d} \u{2013} version 1.0.0, at 20:15.");
    }
    #[test]
    fn an_odd_file_is_no_news() {
        let long = format!("version 0.3.2\nwords {}", "a".repeat(MOST));
        let odd: [&[u8]; 18] = [
            b"", b"\n\n", b"\0\0\0", b"version", b"version ", b"version 0.3", b"version 0.3.2 beta", b"Version 0.3.2", b"version: 0.3.2", b"version=0.3.2", b"together 0.3.1\nwords Hello",
            b"version 0.3.2\nversion 0.3.3", b"version 0.3.2\ntogether", b"version 0.3.2\ntogether yes", b"version 0.3.2\ntogether 0.3.3",
            b"version 0.3.2\nwords \xff\xfe", b"v\0e\0r\0s\0i\0o\0n\0 \x000\0.\x003\0.\x002\0", long.as_bytes(),
        ];
        for bad in odd { assert_eq!(read(bad), None, "{:?}", String::from_utf8_lossy(&bad[..bad.len().min(60)])); }
        // A page of a hotel's network instead of the file.
        assert_eq!(read(b"<!DOCTYPE html><html><head><title>Welcome</title></head>\n<body>version 0.3.2</body></html>"), None);
        assert!(read(&long.as_bytes()[..MOST]).is_some());
    }
    #[test]
    fn words_that_want_too_much() {
        let words = |s: &str| read(format!("version 0.3.2\nwords {s}").as_bytes()).unwrap().words;
        for link in ["Get it at https://example.com now", "http:example", "see www.example.com", "example.com", "EXAMPLE.COM.", "(example.com)", "a@example", "example.com/x", "a\\b", "\\\\server\\share", "at 192.168.1.2", "192.168.1.2:80", "localhost:80", "exam\u{200b}ple.com", "e\u{202e}xample.c\u{ad}om", "ftp example.org.", "x.y"] {
            assert_eq!(words(link), "", "{link:?}");
        }
        // Dots and signs that only look like the real ones are gone, and with them the address.
        for (s, is) in [("example\u{3002}com", "examplecom"), ("example\u{ff0e}com", "examplecom"), ("a\u{ff0f}b", "ab"), ("**Loud** \u{1f525}\u{7}\u{1b}[31mwords\u{202e}", "Loud [31mwords"), (" a \u{a0}\u{2003} b\t c ", "a b c")] { assert_eq!(words(s), is, "{s:?}"); }
        let long = words(&"many soldiers, ".repeat(40));
        assert!(long.chars().count() <= WORDS && long.len() > 100 && long.ends_with("many\u{2026}"), "{long}");
        assert_eq!(words(&"W".repeat(500)).chars().count(), WORDS);
        assert_eq!(words(&"\u{f6}".repeat(120)), "\u{f6}".repeat(120));
    }
    /// Rubbish of every kind: no answer may end the program, and nothing gets past the rules.
    #[test]
    fn rubbish() {
        let mut n = 7u64;
        let mut next = |most: usize| { n ^= n << 13; n ^= n >> 7; n ^= n << 17; n as usize % most };
        let parts: [&[u8]; 18] = [b"version 0.3.2\n", b"\nversion 0.3.12\n", b"version ", b"\ntogether ", b"\nwords ", b"0.3.2", b"0.3.10", b"\n", b"\r\n", b" ", b".", b"\xc3", b"\xe2\x80\xae", b"**", b"https://x.y", "\u{1f525}".as_bytes(), b"many soldiers ", b"\0"];
        let mut news = 0;
        for _ in 0..100_000 {
            let mut file = Vec::new();
            for _ in 0..next(14) { if next(4) == 0 { file.push(next(256) as u8); } else { file.extend(parts[next(parts.len())]); } }
            let Some(r) = read(&file) else { continue };
            news += 1;
            assert!(r.words.chars().count() <= WORDS && !like_a_link(&r.words) && !r.words.contains("**") && !r.words.chars().any(char::is_control), "{r:?}");
            assert!(r.line().matches("**").count() == 2);
            // What is remembered is the same tomorrow.
            assert_eq!(News::kept(&r.keep()), Some(r));
        }
        assert!(news > 1000, "{news}");
    }
    #[test]
    fn what_the_player_reads() {
        let [a, b, c] = Version::own().0;
        let news = |version: u32, rest: &str| read(format!("version {a}.{b}.{version}\n{rest}").as_bytes()).unwrap();
        let next = c + 1;
        let plain = news(next, &format!("together {a}.{b}.{c}\nwords Fixes a crash with many soldiers."));
        assert_eq!((plain.newer(), plain.needed(), plain.line()), (true, false, format!("**Version {a}.{b}.{next}** is out: Fixes a crash with many soldiers.")));
        let needed = news(next, &format!("together {a}.{b}.{next}\nwords New maps"));
        assert_eq!((needed.newer(), needed.needed(), needed.line()), (true, true, format!("**Version {a}.{b}.{next}** is out: New maps. You need it to play with people who have it.")));
        assert_eq!(news(next, "").line(), format!("**Version {a}.{b}.{next}** is out."));
        assert!(!news(c, "").newer() && !news(c, "").needed());
    }
    #[test]
    fn remembered() {
        for file in ["version 0.3.2\ntogether 0.3.1\nwords One; together 0.1.0; words two; three", "version 0.3.2\nwords a; b", "version 0.3.2", "version 0.3.2\ntogether 0.3.2", "version 0.3.2\nwords a; together 0.3.2", "version 0.3.2\nwords a; together 99.0.0 is a joke", "version 0.3.2\nwords together 0.3.2; words"] {
            let news = read(file.as_bytes()).unwrap();
            // launcher.ini keeps no blanks at the end of a line.
            assert_eq!(news.keep(), news.keep().trim());
            assert!(!news.keep().contains('\n'));
            assert_eq!(News::kept(&news.keep()), Some(news));
        }
        // Somebody wrote into launcher.ini, or it is empty.
        for bad in ["", "yes", "0.3.2", "version 0.3.2; together 9.9.9; words x"] { assert_eq!(News::kept(bad), None, "{bad}"); }
        assert_eq!(day([2026, 1, 9, 23, 59]), "2026-01-09");
    }
    /// Either nothing is filled in, or both, and both can be used.
    #[test]
    fn the_two_addresses() {
        assert_eq!(FILE.is_empty(), PAGE.is_empty(), "fill in both or none");
        if AWAKE { for a in [FILE, PAGE] { assert!(a.starts_with("https://") && crate::web::Address::read(a).is_some(), "{a}"); } }
    }
    /// For whoever writes the file: NEWEST_FILE=<file> cargo test --lib my_file -- --ignored --nocapture
    #[test]
    #[ignore = "looks at the file in NEWEST_FILE"]
    fn my_file() {
        let news = read(&std::fs::read(std::env::var_os("NEWEST_FILE").expect("NEWEST_FILE names the file")).unwrap()).expect("no launcher would take this file");
        println!("{}\n{news:?}", news.line().replace("**", ""));
    }
}
