//! Packs data the way zlib does by default: repeats, and one block with its own
//! Huffman codes. The codes are always the same ones, 8 and 9 bits long.

struct Bits { bytes: Vec<u8>, used: u32 }
impl Bits {
    /// Numbers go in with the lowest bit first, codes with the highest.
    fn put(&mut self, v: u32, n: u32) {
        for i in 0..n {
            if self.used % 8 == 0 { self.bytes.push(0); }
            *self.bytes.last_mut().unwrap() |= (v >> i & 1) as u8 * (1 << (self.used % 8));
            self.used += 1;
        }
    }
    fn code(&mut self, v: u32, n: u32) { self.put(v.reverse_bits() >> (32 - n), n) }
    /// Letters, end (256) and lengths: 226 codes of 8 bits, then 60 of 9.
    fn letter(&mut self, s: u32) { if s < 226 { self.code(s, 8) } else { self.code(452 + s - 226, 9) } }
    /// Distances: two codes of 4 bits, then 28 of 5.
    fn distance(&mut self, s: u32) { if s < 2 { self.code(s, 4) } else { self.code(s + 2, 5) } }
}

pub fn pack(data: &[u8]) -> Vec<u8> {
    let mut out = Bits { bytes: vec![0x78, 0x9c], used: 0 };
    for (v, n) in [(1, 1), (2, 2), (29, 5), (29, 5), (8, 4)] { out.put(v, n); } // last block, own codes, how many of each
    for l in [0, 0, 0, 0, 2, 0, 2, 0, 0, 2, 0, 2] { out.put(l, 3); } // two bits each for the lengths 8, 9, 5 and 4
    for s in 0..286 { out.code(if s < 226 { 2 } else { 3 }, 2); }
    for s in 0..30 { out.code((s >= 2) as u32, 2); }
    let mut seen = std::collections::HashMap::new();
    let mut at = 0;
    while at < data.len() {
        let old = data.get(at..at + 3).and_then(|k| seen.insert(k, at)).filter(|o| at - o <= 0x8000);
        let same = old.map_or(0, |o| (0..258).take_while(|n| at + n < data.len() && data[o + n] == data[at + n]).count());
        if same < 3 { out.letter(data[at] as u32); at += 1; continue; }
        // A length or distance is a code and some of its lower bits.
        let split = |v: u32, step: u32| { let more = (31 - (v | 1).leading_zeros()).saturating_sub(step); ((more << step) + (v >> more), v & ((1 << more) - 1), more) };
        let (code, rest, bits) = if same == 258 { (28, 0, 0) } else { split(same as u32 - 3, 2) };
        out.letter(257 + code);
        out.put(rest, bits);
        let (code, rest, bits) = split((at - old.unwrap()) as u32 - 1, 1);
        out.distance(code);
        out.put(rest, bits);
        at += same;
    }
    out.letter(256);
    let (a, b) = data.iter().fold((1u32, 0u32), |(a, b), &v| ((a + v as u32) % 65521, (b + a + v as u32) % 65521));
    out.bytes.extend((b << 16 | a).to_be_bytes());
    out.bytes
}

#[test]
fn known_bytes() {
    // Three letters, one repeat, the end; these bytes were unpacked with the real zlib.
    let p = pack(b"abcabcabc");
    assert_eq!(p[..2], [0x78, 0x9c]);
    assert_eq!(p[p.len() - 12..], [0x55, 0xd5, 0xd0, 0xc8, 0xf8, 0x19, 0x79, 0x04, 0x11, 0x3d, 0x03, 0x73]);
}
