//! Invites: one long word to copy and paste. It holds the host's public key, the
//! secret of this game and the addresses to try. Whoever reads it can join and
//! can find out where on the internet the host is.
//!
//! Written in Crockford's base 32: no I, L, O, U; letters may be small, and O, I, L
//! count as 0, 1, 1. Without dashes, so that a double click selects all of it.
//!
//! Before base 32: 1 byte version (high 4 bits) and number of entries (low 4
//! bits), 32 bytes key, 16 bytes secret, 2 bytes port, the entries, 2 bytes
//! checksum. An address is 1 byte kind (4 or 6; +8 if a port of its own follows)
//! and its bytes. The meeting server is kind 1, 1 byte length and its name; an invite
//! with it has version 2 and often no address at all.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

const VERSION: u8 = 1;
const WITH_SERVER: u8 = 2;
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
pub const PREFIX: &str = "CONQUEST";
pub const MOST_ADDRESSES: usize = 8;

#[derive(Clone, PartialEq, Eq)]
pub struct Invite {
    /// Public key of the host's launcher.
    pub host: [u8; 32],
    /// Whoever knows it may come in.
    pub secret: [u8; 16],
    /// All ways to the host, the most promising first.
    pub addresses: Vec<SocketAddr>,
    /// The meeting server that knows the host.
    pub server: Option<String>,
}

/// Must not get into a log by accident: neither the secret nor where the host is.
impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result { write!(f, "Invite(hidden, {} addresses{})", self.addresses.len(), if self.server.is_some() { ", server" } else { "" }) }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    NotACode,
    /// A letter is wrong or missing.
    Mistyped,
    /// Made by a newer launcher.
    Newer,
}

/// CRC-16/CCITT-FALSE: finds every single wrong letter.
fn check(data: &[u8]) -> u16 {
    data.iter().fold(0xFFFF, |mut c: u16, &b| {
        c ^= u16::from(b) << 8;
        for _ in 0..8 { c = if c & 0x8000 != 0 { c << 1 ^ 0x1021 } else { c << 1 }; }
        c
    })
}

/// Not nobody, everybody or a whole group.
pub fn can_be_a_pc(a: &SocketAddr) -> bool { a.port() != 0 && !a.ip().is_unspecified() && !a.ip().is_multicast() && a.ip() != Ipv4Addr::BROADCAST }

impl Invite {
    pub fn code(&self) -> String {
        let addresses = &self.addresses[..self.addresses.len().min(MOST_ADDRESSES)];
        let port = addresses.first().map_or(0, SocketAddr::port);
        let (version, count) = if self.server.is_some() { (WITH_SERVER, addresses.len() + 1) } else { (VERSION, addresses.len()) };
        let mut raw = vec![version << 4 | count as u8];
        raw.extend(self.host);
        raw.extend(self.secret);
        raw.extend(port.to_be_bytes());
        for a in addresses {
            let own = if a.port() == port { 0 } else { 8 };
            match a.ip() {
                IpAddr::V4(ip) => { raw.push(4 | own); raw.extend(ip.octets()); }
                IpAddr::V6(ip) => { raw.push(6 | own); raw.extend(ip.octets()); }
            }
            if own != 0 { raw.extend(a.port().to_be_bytes()); }
        }
        if let Some(s) = &self.server { raw.extend([1, s.len() as u8]); raw.extend(s.as_bytes()); }
        raw.extend(check(&raw).to_be_bytes());

        let mut text = String::from(PREFIX);
        let (mut bits, mut have) = (0u32, 0);
        for b in raw {
            bits = bits << 8 | u32::from(b);
            have += 8;
            while have >= 5 { have -= 5; text.push(LETTERS[(bits >> have & 31) as usize] as char); }
        }
        if have > 0 { text.push(LETTERS[(bits << (5 - have) & 31) as usize] as char); }
        text
    }

    /// Accepts what people paste: text before and after it, small letters,
    /// spaces, dashes and line ends in it.
    pub fn read(text: &str) -> Result<Self, Wrong> {
        let up = text.to_ascii_uppercase();
        let mut worst = Wrong::NotACode;
        // "Conquest" may also be a word of the message around it.
        for (at, _) in up.match_indices(PREFIX) {
            match Self::word(&up.as_bytes()[at + PREFIX.len()..]) {
                Ok(i) => return Ok(i),
                Err(Wrong::NotACode) => {}
                Err(e) => worst = e,
            }
        }
        Err(worst)
    }

    fn word(text: &[u8]) -> Result<Self, Wrong> {
        let mut letters = 0;
        let (mut bits, mut have) = (0u32, 0);
        let mut bytes = text.iter().filter_map(|&c| match c {
            b'-' | b' ' | b'\r' | b'\n' | b'\t' => None,
            b'O' => Some(Some(0)),
            b'I' | b'L' => Some(Some(1)),
            c => Some(LETTERS.iter().position(|&l| l == c)),
        }).map_while(|v| v).inspect(|_| letters += 1).filter_map(|v| {
            bits = bits << 5 | v as u32;
            have += 5;
            if have < 8 { return None; }
            have -= 8;
            Some((bits >> have) as u8)
        // Behind a wrong character nothing counts any more, however often it is asked.
        }).fuse();
        let mut raw = Vec::new();
        let mut take = |raw: &mut Vec<u8>, n: usize| { raw.extend(bytes.by_ref().take(n)); };
        take(&mut raw, 1);
        let Some(&first) = raw.first() else { return Err(Wrong::NotACode) };
        let (version, count) = (first >> 4, usize::from(first & 15));
        take(&mut raw, 32 + 16 + 2);
        let (mut addresses, mut server, mut entries) = (Vec::new(), None, 0);
        let known = [VERSION, WITH_SERVER].contains(&version);
        if raw.len() == 51 && known {
            let common = u16::from_be_bytes([raw[49], raw[50]]);
            for _ in 0..count {
                let at = raw.len();
                take(&mut raw, 1);
                let Some(&kind) = raw.get(at) else { break };
                if kind == 1 {
                    take(&mut raw, 1);
                    let len = usize::from(raw.get(at + 1).copied().unwrap_or(0));
                    take(&mut raw, len);
                    let Some(name) = raw.get(at + 2..at + 2 + len) else { break };
                    server = std::str::from_utf8(name).ok().and_then(crate::meeting::server_name);
                    entries += 1;
                    continue;
                }
                let (len, own) = match kind { 4 => (4, 0), 6 => (16, 0), 12 => (4, 2), 14 => (16, 2), _ => break };
                take(&mut raw, len + own);
                let Some(b) = raw.get(at + 1..at + 1 + len + own) else { break };
                let ip = if len == 4 { Ipv4Addr::from(<[u8; 4]>::try_from(&b[..4]).unwrap()).into() } else { IpAddr::from(Ipv6Addr::from(<[u8; 16]>::try_from(&b[..16]).unwrap())) };
                addresses.push(SocketAddr::new(ip, if own == 0 { common } else { u16::from_be_bytes([b[len], b[len + 1]]) }));
                entries += 1;
            }
        }
        let end = raw.len();
        take(&mut raw, 2);
        if known && end >= 51 && raw.len() == end + 2 && entries == count && check(&raw[..end]).to_be_bytes() == raw[end..] {
            // Only addresses that can be a PC.
            addresses.retain(can_be_a_pc);
            return Ok(Self { host: raw[1..33].try_into().unwrap(), secret: raw[33..49].try_into().unwrap(), addresses, server });
        }
        // A word of the message is short; a damaged invite is still long.
        if letters < 24 { Err(Wrong::NotACode) } else if version > WITH_SERVER { Err(Wrong::Newer) } else { Err(Wrong::Mistyped) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn samples() -> Vec<Invite> {
        let v4: SocketAddr = "203.0.113.77:2350".parse().unwrap();
        let home: SocketAddr = "192.168.178.23:2350".parse().unwrap();
        let other: SocketAddr = "203.0.113.77:61234".parse().unwrap();
        let v6: SocketAddr = "[2001:db8:1234:5678:9abc:def0:1234:5678]:2350".parse().unwrap();
        vec![
            Invite { host: [0x5A; 32], secret: [9; 16], addresses: vec![], server: None },
            Invite { host: [0xC3; 32], secret: [0xFF; 16], addresses: vec![v4, home], server: None },
            Invite { host: [1; 32], secret: [0; 16], addresses: vec![other, home, v6], server: Some("meet.example.org".into()) },
            Invite { host: [0; 32], secret: [0xA5; 16], addresses: vec![v6, other, v6, home, v4, v6, v6, v6], server: None },
            Invite { host: [0x77; 32], secret: [3; 16], addresses: vec![], server: Some("203.0.113.200:99".into()) },
        ]
    }

    #[test]
    fn there_and_back() {
        for i in samples() {
            assert_eq!(format!("{i:?}"), format!("Invite(hidden, {} addresses{})", i.addresses.len(), if i.server.is_some() { ", server" } else { "" }));
            let code = i.code();
            println!("{} addresses, {} letters: {code}", i.addresses.len(), code.len());
            assert_eq!(Invite::read(&code), Ok(i.clone()));
            let cut: String = code.to_lowercase().chars().enumerate().flat_map(|(n, c)| [Some(c), (n % 40 == 39).then_some('\n')]).flatten().collect();
            assert_eq!(Invite::read(&format!("Conquest tonight? come and play!  {cut}\r\nsee you, Ben")), Ok(i));
        }
    }

    #[test]
    fn every_wrong_letter_is_noticed() {
        let mut tried = 0;
        for i in samples() {
            let code = i.code().into_bytes();
            for at in PREFIX.len()..code.len() {
                for &l in LETTERS.iter().filter(|&&l| l != code[at]) {
                    let mut c = code.clone();
                    c[at] = l;
                    let r = Invite::read(std::str::from_utf8(&c).unwrap());
                    // The last letter may hold unused bits only; then the code still means the same.
                    assert!(r.is_err() || r.as_ref() == Ok(&i), "{at}");
                    tried += 1;
                }
                let r = Invite::read(std::str::from_utf8(&code[..at]).unwrap());
                assert_eq!(r, Err(if at < PREFIX.len() + 24 { Wrong::NotACode } else { Wrong::Mistyped }), "cut at {at}");
            }
        }
        println!("{tried} wrong letters tried");
    }

    /// Short texts whose check fits: a wrong character stands where the code would go on.
    #[test]
    fn short_with_a_right_check() {
        assert_eq!(Invite::read("CONQUEST23.SW2"), Err(Wrong::NotACode));
        for len in 1..60 {
            let mut raw = vec![VERSION << 4; len];
            raw.extend(check(&raw).to_be_bytes());
            let (mut bits, mut have, mut t) = (0u32, 0, String::new());
            for b in raw { bits = bits << 8 | u32::from(b); have += 8; while have >= 5 { have -= 5; t.push(LETTERS[(bits >> have & 31) as usize] as char); } }
            if have > 0 { t.push(LETTERS[(bits << (5 - have) & 31) as usize] as char); }
            for at in 0..=t.len() { let mut t = t.clone(); t.insert(at, '.'); let _ = Invite::read(&format!("{PREFIX}{t}")); }
            let _ = Invite::read(&format!("{PREFIX}{t}"));
        }
    }

    /// Everybody can make a text whose sum is right, whatever stands in it.
    #[test]
    fn rubbish_with_a_right_sum() {
        use crate::rubbish::{Dice, rounds};
        let (mut d, mut good) = (Dice::new(), 0);
        for _ in 0..rounds(100_000) {
            let entries = d.below(16);
            let count = if d.below(8) == 0 { d.byte() & 15 } else { entries as u8 };
            let mut raw = vec![[1, 2, 2, 3, 0, 15][d.below(6)] << 4 | count];
            raw.extend(d.array::<50>());
            for _ in 0..entries {
                match d.below(6) {
                    0 => { raw.push(1); let name = ["a.b", "203.0.113.200:99", "[2001:db8::1]:5", "", "x", "\u{e4}.de", "a.b:0"][d.below(7)]; raw.push(if d.below(5) == 0 { d.byte() } else { name.len() as u8 }); raw.extend(name.bytes()); }
                    1 => { raw.push(4); raw.extend(d.array::<4>()); }
                    2 => { raw.push(6); raw.extend(d.array::<16>()); }
                    3 => { raw.push(12); raw.extend(d.array::<6>()); }
                    4 => { raw.push(14); raw.extend(d.array::<18>()); }
                    _ => { let b = d.bytes(20); raw.extend(b); }
                }
            }
            if d.below(6) == 0 { raw = d.spoil(&raw); }
            raw.extend(check(&raw).to_be_bytes());
            let (mut bits, mut have, mut t) = (0u32, 0, String::from(PREFIX));
            for b in raw { bits = bits << 8 | u32::from(b); have += 8; while have >= 5 { have -= 5; t.push(LETTERS[(bits >> have & 31) as usize] as char); } }
            if have > 0 { t.push(LETTERS[(bits << (5 - have) & 31) as usize] as char); }
            if d.below(10) == 0 { t = String::from_utf8_lossy(&d.spoil(t.as_bytes())).into_owned(); }
            let Ok(i) = Invite::read(&t) else { continue };
            good += 1;
            // What was read can be written, and means the same again.
            assert!(i.addresses.len() <= 15 && i.addresses.iter().all(can_be_a_pc));
            let again = Invite::read(&i.code()).unwrap();
            assert_eq!((again.host, again.secret, &again.server), (i.host, i.secret, &i.server));
            assert_eq!(again.addresses, i.addresses[..i.addresses.len().min(MOST_ADDRESSES)]);
            // Whatever the key: the first packet can be made.
            if good % 50 == 0 { assert_eq!(crate::seal::Knock::new(&crate::Key::new(), &i.host, &i.secret, b"hello").packet.len(), meet::KNOCK_LEN); }
        }
        println!("{good} of {} were readable", rounds(100_000));
        assert!(good > rounds(10_000));
        // Keys with which the arithmetic always ends in the same place, and some that are none.
        for k in [[0; 32], [0xFF; 32], { let mut k = [0; 32]; k[0] = 1; k }, { let mut k = [0xFF; 32]; k[0] = 0xEC; k[31] = 0x7F; k }] { crate::seal::Knock::new(&crate::Key::new(), &k, &[0; 16], &[0; 128]); }
    }

    #[test]
    fn rubbish() {
        for t in ["", "hello", "CONQUEST", "Conquest Rust is great", "CONQUEST-123", "CONQUEST%%%", "\u{130}CONQUEST\u{df}"] {
            assert_eq!(Invite::read(t), Err(Wrong::NotACode), "{t}");
        }
        assert_eq!(Invite::read(&format!("CONQUEST{}", "Z".repeat(5000))), Err(Wrong::Newer));
        assert_eq!(Invite::read(&format!("CONQUEST{}", "0".repeat(5000))), Err(Wrong::Mistyped));
        let nowhere = Invite { addresses: ["0.0.0.0:2350", "255.255.255.255:2350", "224.0.0.1:2350", "127.0.0.9:0", "127.0.0.9:7"].map(|a| a.parse().unwrap()).into(), ..samples()[0].clone() };
        assert_eq!(Invite::read(&nowhere.code()).unwrap().addresses, ["127.0.0.9:7".parse().unwrap()]);
    }
}
