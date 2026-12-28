//! What the person who runs the server does not want on it: names of public games,
//! and whole addresses. A small text file, read again whenever it was changed.
use std::net::IpAddr;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rules { words: Vec<String>, nets: Vec<(IpAddr, u8)> }

/// Only letters and digits, small, and the usual tricks undone: `G0 L.D` is `gold`.
fn plain(t: &str) -> String {
    t.chars().flat_map(char::to_lowercase).map(|c| match c { '0' => 'o', '1' | '!' | '|' => 'i', '3' => 'e', '4' | '@' => 'a', '5' | '$' => 's', '7' => 't', c => c }).filter(|c| c.is_alphanumeric()).collect()
}
fn bits(ip: IpAddr) -> (u128, u8) { match ip { IpAddr::V4(i) => (u128::from(u32::from(i)) << 96, 32), IpAddr::V6(i) => (i.into(), 128) } }

impl Rules {
    /// One rule in each line, `#` begins a remark:
    /// `word gold` keeps every game out of the list whose name contains it;
    /// `address 203.0.113.7` or `address 2001:db8:7::/48` keeps everybody from there off the server.
    /// Also the numbers of the lines that say neither.
    pub fn read(text: &str) -> (Self, Vec<usize>) {
        let (mut r, mut wrong) = (Self::default(), Vec::new());
        for (n, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let line = line.split('#').next().unwrap().trim();
            if line.is_empty() { continue; }
            let ok = match line.split_once(char::is_whitespace) {
                Some(("word", w)) if !plain(w).is_empty() => { r.words.push(plain(w)); true }
                Some(("address", a)) => {
                    let (ip, len) = a.trim().split_once('/').map_or((a.trim(), None), |(i, l)| (i, Some(l)));
                    match ip.parse::<IpAddr>() {
                        Ok(ip) => { let most = bits(ip).1; match len.map_or(Ok(most), str::parse) { Ok(l) if l > 0 && l <= most => { r.nets.push((ip, l)); true } _ => false } }
                        Err(_) => false,
                    }
                }
                _ => false,
            };
            if !ok { wrong.push(n + 1); }
        }
        (r, wrong)
    }
    pub fn bad_word(&self, text: &str) -> bool { let t = plain(text); self.words.iter().any(|w| t.contains(w)) }
    pub fn bad_address(&self, ip: IpAddr) -> bool { let (a, kind) = bits(ip); self.nets.iter().any(|&(n, l)| { let (b, k) = bits(n); k == kind && (a ^ b) >> (128 - u32::from(l)) == 0 }) }
}

#[test]
fn reads_rules() {
    let (r, wrong) = Rules::read("\u{feff}# mine\r\nword Gold\r\n\r\naddress 203.0.113.7 # him\r\naddress 2001:db8:7::/48\naddress 198.51.100.0/24\nwords x\naddress 1.2.3.4/33\naddress 1.2.3.4/0\nword ...\naddress here\n");
    assert_eq!(wrong, [7, 8, 9, 10, 11]);
    for (t, bad) in [("BUY G0LD", true), ("g.o.l.d", true), ("Ben's game", false), ("", false)] { assert_eq!(r.bad_word(t), bad, "{t}"); }
    for (a, bad) in [("203.0.113.7", true), ("203.0.113.8", false), ("2001:db8:7:ffff::1", true), ("2001:db8:8::1", false), ("198.51.100.200", true), ("198.51.101.1", false), ("::", false)] { assert_eq!(r.bad_address(a.parse().unwrap()), bad, "{a}"); }
    assert_eq!(Rules::default(), Rules::read("").0);
}
