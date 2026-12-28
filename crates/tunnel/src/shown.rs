//! How a game stands in the server list of the game itself.
//!
//! The game calls "who is there?" into the network, 23 bytes: version(2), 0, mark(4),
//! its own number(4), its clock(4), content(8). A host's game calls back: version, 1,
//! mark, number and clock copied, address(4, 0 = where this comes from), port(4), name,
//! players, places, text of the mode, map, text of the map, add-ons (4 each, highest
//! byte first).
//!
//! The question never leaves the PC: this library answers it at once from what it
//! knows of the host. The host's side asks its own game now and then, and tells who
//! looks at the game what it says. So nobody can make a host work by searching.
use crate::frames::clean;

const MARK: [u8; 4] = [0x0a, 0x23, 0xa4, 0xc1];
const CONTENT: [u8; 8] = [0x0e, 0xa1, 0xb3, 0x98, 0x0e, 0xa1, 0xb3, 0x98];

/// What the game's list needs beside the name. The three hashes and the add-ons are
/// the game's; whoever only knows words for map and mode gets them from the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Shown { pub players: u32, pub places: u32, pub mode_text: u32, pub map: u32, pub map_text: u32, pub add_ons: u32 }
pub const SHOWN: usize = 24;

fn is_question(q: &[u8]) -> bool { q.len() == 23 && q[2] == 0 && q[3..7] == MARK && q[15..] == CONTENT }
/// A question to the own game.
pub fn question(number: u32) -> Vec<u8> { [&[0x0a, 0, 0][..], &MARK, &number.to_be_bytes(), &[0; 4], &CONTENT].concat() }

impl Shown {
    pub fn write(&self) -> [u8; SHOWN] {
        let mut b = [0; SHOWN];
        for (b, v) in b.chunks_mut(4).zip([self.players, self.places, self.mode_text, self.map, self.map_text, self.add_ons]) { b.copy_from_slice(&v.to_be_bytes()); }
        b
    }
    pub fn read(b: &[u8]) -> Option<Self> {
        if b.len() != SHOWN { return None; }
        let v = |k: usize| u32::from_be_bytes(b[4 * k..4 * k + 4].try_into().unwrap());
        let s = Self { players: v(0), places: v(1), mode_text: v(2), map: v(3), map_text: v(4), add_ons: v(5) };
        // More are no game.
        (s.players <= 16 && s.places <= 16).then_some(s)
    }
    /// What the own game has answered to `question(number)`.
    pub fn from_answer(a: &[u8], number: u32) -> Option<Self> {
        if a.len() < 27 || a[2] != 1 || a[3..7] != MARK || a[7..11] != number.to_be_bytes() { return None; }
        let n = u32::from_be_bytes(a[23..27].try_into().unwrap()) as usize;
        Self::read(a.get(27..)?.get(n..)?)
    }
    /// The answer to the question `q` of this PC's game. Only what is made here gets
    /// into the game; the name is cut to what a list can show.
    /// The list takes the time since the clock in the answer for the way there and back:
    /// `age` is how long ago `q` was asked, `delay` what the list is to show.
    pub fn answer(&self, q: &[u8], age: u64, delay: Option<u32>, port: u16, name: &str) -> Option<Vec<u8>> {
        if !is_question(q) { return None; }
        let name: String = clean(name, 32).chars().map(in_a_list).collect();
        let mut a = q[..15].to_vec();
        a[2] = 1;
        let clock = u32::from_be_bytes(q[11..15].try_into().unwrap()).wrapping_add(age as u32).wrapping_sub(delay.map_or(0, |d| d.max(1)));
        a[11..15].copy_from_slice(&clock.to_be_bytes());
        a.extend([0; 4]);
        a.extend(u32::from(port).to_be_bytes());
        a.extend((name.len() as u32).to_be_bytes());
        a.extend(name.as_bytes());
        a.extend(self.write());
        Some(a)
    }
}

/// A letter as the game's list can show it. Some signs could mean something to that page. Its
/// font has the Latin and the Cyrillic letters, but not all with accents: there the plain one stays.
fn in_a_list(c: char) -> char {
    const WITHOUT: &str = "ĀāĂăĈĉĊċČčĎďĐđĒēĔĕĖėĚěĜĝĞğĠġĢģĤĥĦħĨĩĪīĬĭĮįİĴĵĶķĸĹĺĻļĽľĿŀŅņŇňŉŊŋŌōŎŏŐőŔŕŖŗŘřŜŝŞşŢţŤťŦŧŨũŪūŬŭŮůŰűŲųŴŵŶŷſȘșȚț";
    const PLAIN: &[u8] = b"AaAaCcCcCcDdDdEeEeEeEeGgGgGgGgHhHhIiIiIiIiIJjKkkLlLlLlLlNnNnnNnOoOoOoRrRrRrSsSsTtTtTtUuUuUuUuUuUuWwYysSsTt";
    match c {
        '\u{2018}' | '\u{2019}' => '\'',
        '×' | '÷' => '?',
        'À'..='ÿ' | 'А'..='я' | 'Ё' | 'ё' => c,
        _ if c.is_ascii_alphanumeric() || " -_'.,:;!?()+*#=/ĄąĆćĘęıŁłŃńŒœŚśŠšŸŹźŻżŽž".contains(c) => c,
        _ => WITHOUT.chars().position(|w| w == c).map_or('?', |i| PLAIN[i].into()),
    }
}

/// The game asks to be let in: its first packet to a host.
pub fn is_wish(p: &[u8]) -> bool { p.len() >= 5 && p[3..7.min(p.len())] != MARK && p[4] & 1 != 0 }
/// The game says goodbye.
pub fn is_goodbye(p: &[u8]) -> bool { p.len() >= 5 && p[3..7.min(p.len())] != MARK && p[4] & 0x41 == 0x40 }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_a_list() {
        let shown = |n: &str| n.chars().map(in_a_list).collect::<String>();
        assert_eq!(shown("Łódź Đurđevac’s 100% <b>game</b>"), "Łódź Durdevac's 100? ?b?game?/b?");
        assert_eq!(shown("Čeněk Őz Ștefan ĳ × 你好"), "Cenek Oz Stefan ? ? ??");
        assert_eq!(shown("Иван Ёлкин, Zoë, žluť, İ ı ŉ ſ ț"), "Иван Ёлкин, Zoë, žlut, I ı n s t");
    }
    /// A name comes from another PC: no letter at all may end the program.
    #[test]
    fn every_letter() {
        for c in '\0'..=char::MAX { let p = in_a_list(c); assert!(p == c || p.is_ascii() || p == '?', "{c}"); }
    }
    fn bytes(hex: &str) -> Vec<u8> { (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap()).collect() }
    /// Question and answer as two real games sent them.
    #[test]
    fn as_the_game_does_it() {
        let q = bytes("0a00000a23a4c115e3dd1b02e16eb70ea1b3980ea1b398");
        let a = bytes("0a00010a23a4c115e3dd1b02e16eb7000000000000092e000000096d61726761726574650000000100000010c2b3be7b000000000000000000000000");
        let s = Shown::from_answer(&a, 0x15e3dd1b).unwrap();
        assert_eq!(s, Shown { players: 1, places: 16, mode_text: 0xc2b3be7b, ..Shown::default() });
        assert_eq!(s.answer(&q, 0, None, 2350, "margarete"), Some(a.clone()));
        let name = |n: &str| { let a = s.answer(&q, 0, None, 2350, n).unwrap(); String::from_utf8(a[27..a.len() - SHOWN].to_vec()).unwrap() };
        assert_eq!(name("Zo\u{eb}\u{2019}s <b>%s&amp; \u{4f60}\u{7}!"), "Zo\u{eb}'s ?b??s?amp; ?!");
        let late = s.answer(&q, 4000, Some(90), 2350, "margarete").unwrap();
        assert_eq!((late[11..15].to_vec(), &late[15..]), ((0x02e16eb7u32 + 3910).to_be_bytes().to_vec(), &a[15..]));
        assert_eq!(Shown::read(&s.write()), Some(s));
        assert!(Shown::from_answer(&a, 7).is_none() && s.answer(&a, 0, None, 2350, "x").is_none());
        let mut own = question(0x15e3dd1b);
        own[11..15].copy_from_slice(&q[11..15]);
        assert_eq!(own, q);
        for n in 0..a.len() { let _ = Shown::from_answer(&a[..n], 0x15e3dd1b); assert!(s.answer(&q[..n.min(22)], 0, None, 1, "").is_none()); }
        let mut long = a.clone(); long[23..27].copy_from_slice(&[0xff; 4]);
        assert!(Shown::from_answer(&long, 0x15e3dd1b).is_none());
    }
    #[test]
    fn first_and_last_packets() {
        assert!(is_wish(&[0x0a, 0, 0, 0, 1]) && !is_goodbye(&[0x0a, 0, 0, 0, 1]));
        let bye = [0x0a, 0, 0, 1, 0x40, 0, 0, 0, 0, 6, 0, 0, 0];
        assert!(is_goodbye(&bye) && !is_wish(&bye));
        let later = [0x0a, 0, 0, 1, 0x84, 0xef, 0x33];
        assert!(!is_wish(&later) && !is_goodbye(&later));
        for n in 0..5 { assert!(!is_wish(&bye[..n]) && !is_goodbye(&bye[..n])); }
        assert!(!is_wish(&question(1)));
    }
}
