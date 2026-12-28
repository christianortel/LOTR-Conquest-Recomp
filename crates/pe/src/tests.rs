//! The rule, tried on a small program made up here and on changed copies of it.

use crate::*;
use crate::needs::{Use, sum};

const TEXT: u32 = 0x6000_0020;
const READ: u32 = 0x4000_0040;
const WRITE: u32 = 0xc000_0040;

#[derive(Clone)]
struct Part { name: &'static str, rva: u32, size: u32, bytes: Vec<u8>, flags: u32 }
#[derive(Clone)]
struct Pe { time: u32, align: usize, parts: Vec<Part>, dirs: Vec<(usize, u32, u32)>, tail: Vec<u8> }

/// Numbers that look random, the same every time.
struct Dice(u64);
impl Dice {
    fn next(&mut self) -> u32 { self.0 = self.0.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1); (self.0 >> 33) as u32 }
    fn bytes(&mut self, n: usize) -> Vec<u8> { (0..n).map(|_| self.next() as u8).collect() }
}

impl Pe {
    fn file(&self) -> Vec<u8> {
        let mut f = vec![0u8; 0x400];
        let put = |f: &mut Vec<u8>, o: usize, v: u32| f[o..o + 4].copy_from_slice(&v.to_le_bytes());
        f[..2].copy_from_slice(b"MZ");
        put(&mut f, 0x3c, 0x80);
        f[0x80..0x84].copy_from_slice(b"PE\0\0");
        put(&mut f, 0x84, 0x14c | (self.parts.len() as u32) << 16);
        put(&mut f, 0x88, self.time);
        put(&mut f, 0x94, 0x0103_00e0);
        let opt = 0x98;
        let end = self.parts.iter().map(|p| p.rva + p.size).max().unwrap();
        for (o, v) in [(0, 0x10b), (16, 0x1010), (28, 0x40_0000), (32, 0x1000), (36, 0x200), (56, end.next_multiple_of(0x1000)), (60, 0x400), (92, 16)] { put(&mut f, opt + o, v); }
        for &(i, rva, size) in &self.dirs { put(&mut f, opt + 96 + i * 8, rva); put(&mut f, opt + 100 + i * 8, size); }
        for (i, p) in self.parts.iter().enumerate() {
            let o = opt + 0xe0 + i * 40;
            f[o..o + p.name.len()].copy_from_slice(p.name.as_bytes());
            let at = f.len().next_multiple_of(self.align) as u32;
            for (k, v) in [(8, p.size), (12, p.rva), (16, p.bytes.len() as u32), (20, at), (36, p.flags)] { put(&mut f, o + k, v); }
            f.resize(at as usize, 0);
            f.extend(&p.bytes);
        }
        f.extend(&self.tail);
        f
    }
    fn part(&mut self, name: &str) -> &mut Part { self.parts.iter_mut().find(|p| p.name == name).unwrap() }
    fn with(&self, change: impl FnOnce(&mut Pe)) -> Vec<u8> { let mut p = self.clone(); change(&mut p); p.file() }
}

fn list(entries: &[(u32, u32)]) -> Vec<u8> {
    let mut b = vec![0u8; 14];
    b.extend((entries.len() as u16).to_le_bytes());
    for (n, to) in entries { b.extend(n.to_le_bytes()); b.extend(to.to_le_bytes()); }
    b
}
/// One icon and one text, as a section at `rva`.
fn resources(rva: u32, icon: &[u8]) -> Vec<u8> {
    let sub = 0x8000_0000u32;
    let mut b = list(&[(3, 0x20 | sub), (6, 0x50 | sub)]);
    for (at, id, data) in [(0x20u32, 1, 0x80u32), (0x50, 7, 0x90)] {
        b.resize(at as usize, 0);
        b.extend(list(&[(id, (at + 0x18) | sub)]));
        b.extend(list(&[(0x409, data)]));
    }
    b.resize(0x80, 0);
    for v in [rva + 0xa0 + 8, icon.len() as u32, 0, 0, rva + 0xa0, 8, 0, 0] { b.extend(v.to_le_bytes()); }
    b.resize(0xa0, 0);
    b.extend([3, 0, b'A', 0, b'b', 0, b'c', 0]);
    b.extend(icon);
    b
}

/// A program as a linker would write it, with everything that does not count.
fn known() -> Pe {
    let mut dice = Dice(7);
    // Four pages of data, with room for what only Windows reads in the second.
    let mut rdata = dice.bytes(0x3900);
    for b in &mut rdata { *b &= 0x3f; }
    rdata[0x1000..0x1400].fill(0);
    let mut put = |o: usize, b: &[u8]| rdata[o..o + b.len()].copy_from_slice(b);
    let long = |v: &[u32]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
    // Two libraries: "a.dll" with two names, "b.dll" with a number.
    put(0x1000, &long(&[0x77dd_1000, 0x77dd_2000, 0, 0x7c80_1000, 0]));
    put(0x1100, &long(&[0x3140, 0, 0, 0x3180, 0x3000, 0x314c, 0, 0, 0x3188, 0x300c, 0, 0, 0, 0, 0]));
    put(0x1140, &long(&[0x3160, 0x316a, 0, 0x8000_0011, 0]));
    put(0x1160, b"\x01\0Close\0");
    put(0x116a, b"\x02\0Open\0");
    put(0x1180, b"a.dll\0\0\0b.dll\0");
    put(0x1200, &long(&[0, 5, 0, 2, 0x30, 0x3240, 0x2a40]));
    put(0x1240, b"RSDS0123456789abcdef\x01\0\0\0C:\\work\\game.pdb\0");
    put(0x1300, &long(&[0x48, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x41_0000, 0x55_0000, 9]));
    let mut code = dice.bytes(0x9800);
    for b in &mut code { *b = *b & 0x1f | 0x40; }
    let mut data = dice.bytes(0x700);
    data[0] = 1;
    Pe {
        time: 0x497a_4155, align: 0x200, tail: vec![],
        parts: vec![
            // Data comes right behind the code's addresses, so the small tables above count from 0x2000.
            Part { name: ".text", rva: 0x1000, size: 0x1000, bytes: code[..0x1000].into(), flags: TEXT },
            Part { name: ".rdata", rva: 0x2000, size: 0x4000, bytes: rdata, flags: READ },
            Part { name: ".data", rva: 0x6000, size: 0x5000, bytes: data, flags: WRITE },
            Part { name: ".rsrc", rva: 0xb000, size: 0x1000, bytes: resources(0xb000, &[1; 40]), flags: READ },
            Part { name: ".more", rva: 0xc000, size: 0xa000, bytes: code, flags: TEXT | WRITE },
        ],
        dirs: vec![(1, 0x3100, 0x3c), (2, 0xb000, 0xd0), (6, 0x3200, 0x1c), (10, 0x3300, 0x40), (12, 0x3000, 0x14)],
    }
}
fn needs() -> Needs { Needs::of("game.exe", &known().file()).unwrap() }
/// Everything the game reads: all but the header, the code, and the icons and texts.
fn seen(i: &Image) -> u64 { sum(&i.mapped[0x2000..0xb000]) }

fn fits(what: &str, file: &[u8]) -> Fit {
    let own = needs().fit(&known().file()).map_err(|e| e.to_string()).unwrap();
    let f = needs().fit(file).map_err(|e| format!("{what}: {e}")).unwrap();
    assert_eq!(seen(&f.image), seen(&own.image), "{what}");
    assert_eq!(f.image.imports.len(), 3);
    assert_eq!(f.image.sections.iter().map(|s| s.characteristics).collect::<Vec<_>>(), [TEXT, READ, WRITE, READ, TEXT | WRITE], "{what}");
    // The game and Windows find the same in memory as in the list.
    let head = Head::read(&f.image.mapped).unwrap();
    assert_eq!((head.base, head.timestamp, head.sections.len(), head.sections[1].rva, head.sections[1].writable()), (0x40_0000, 0x497a_4155, 5, 0x2000, false), "{what}");
    f
}
fn why(file: &[u8]) -> Why { needs().fit(file).err().expect("this must not fit").why }

#[test]
fn what_is_needed() {
    let n = needs();
    let kinds: Vec<Use> = n.sections.iter().map(|s| s.0).collect();
    assert_eq!(kinds, [Use::Code, Use::Data, Use::Data, Use::Free, Use::Code]);
    // The addresses of the imports, the list of them, the note for debuggers with its place, the table of handlers.
    assert_eq!(n.free, [(0x40_3000, 0x14), (0x40_3100, 0x3c), (0x40_3140, 0x14), (0x40_3160, 0x11), (0x40_3180, 0xe), (0x40_3200, 0x1c), (0x40_3240, 0x30), (0x40_3300, 0x48)]);
    assert_eq!(n.pages.keys().copied().collect::<Vec<_>>(), [0x40_2000, 0x40_3000, 0x40_4000, 0x40_5000, 0x40_6000]);
    assert_eq!(n.imports.iter().map(|i| format!("{} {} {:x}", i.dll, i.symbol, i.iat_va)).collect::<Vec<_>>(), ["a.dll Close 403000", "a.dll Open 403004", "b.dll #17 40300c"]);
    // As text and back.
    let again = Needs::read(&n.to_string()).unwrap();
    assert_eq!(again.to_string(), n.to_string());
    assert!(again.fit(&known().file()).is_ok());
    for bad in ["", "file x", "base zz", "section data 1 2", "section data 402000 ffffffff 0 .x", "nonsense 1", "base 400000\nsize 1000\nsection data 401000 1000 0 .x", "import a.dll"] { assert!(Needs::read(bad).is_err(), "{bad}"); }
}

#[test]
fn copies_that_fit() {
    let k = known();
    let own = fits("the same file", &k.file());
    assert!(own.odd.is_empty(), "{:?}", own.odd);
    // Icons and texts are in memory, and the list of them where the header says.
    assert_eq!((own.image.mapped[0xb0a8], &own.image.mapped[0xb0a2..0xb0a4]), (1, &b"A\0"[..]));
    let mut dice = Dice(3);
    let odd = |what: &str, change: &dyn Fn(&mut Pe)| fits(what, &k.with(|p| change(p))).odd;
    assert_eq!(odd("bytes at the end", &|p| p.tail = vec![7; 3000]), [format!("{} bytes instead of {}", k.file().len() + 3000, k.file().len())]);
    assert_eq!(odd("built at another time", &|p| p.time = 0x49ab_0000), ["built 1 March 2009 (49ab0000)"]);
    assert_eq!(odd("another name", &|p| p.part(".more").name = ".stuff"), ["sections .text .rdata .data .rsrc .stuff"]);
    assert_eq!(odd("another place in the file", &|p| p.align = 0x1000).len(), 1);
    assert_eq!(odd("filled up", &|p| for q in &mut p.parts { q.bytes.resize(q.size as usize, 0); }).len(), 1);
    assert!(odd("all may be written and run", &|p| for q in &mut p.parts { q.flags = 0xe000_0020; }).is_empty());
    assert_eq!(odd("code blanked", &|p| for n in [".text", ".more"] { p.part(n).bytes.fill(0xcc); }), ["other code"]);
    let noise = dice.bytes(0x9800);
    assert_eq!(odd("code encrypted", &|p| p.part(".more").bytes = noise.clone()), ["other code"]);
    assert_eq!(odd("a section less", &|p| { p.parts.pop(); }).len(), 3);
    assert_eq!(odd("a section more", &|p| p.parts.push(Part { name: ".guard", rva: 0x16000, size: 0x3000, bytes: vec![9; 0x3000], flags: 0xe000_0020 })).len(), 2);
    // What only Windows reads.
    assert!(odd("another place for each import", &|p| p.part(".rdata").bytes[0x1000..0x1014].fill(0x5a)).is_empty());
    assert!(odd("no list of imports", &|p| { for (at, n) in [(0x1100, 0x3c), (0x1140, 0x14), (0x1160, 0x11), (0x1180, 0xe)] { p.part(".rdata").bytes[at..at + n].fill(0xff); } p.dirs.retain(|d| d.0 != 1); }).is_empty());
    assert!(odd("no notes for debuggers", &|p| { p.part(".rdata").bytes[0x1200..0x1270].fill(0); p.dirs.retain(|d| d.0 != 6); }).is_empty());
    assert!(odd("another table of handlers", &|p| p.part(".rdata").bytes[0x1340..0x1348].fill(0x77)).is_empty());
}

#[test]
fn a_copy_without_notes_knows_one_with_them() {
    // The file the port was made from has none; others may have theirs where it holds zeros.
    let blank = known().with(|p| p.part(".rdata").bytes[0x1200..0x1270].fill(0));
    let n = Needs::of("game.exe", &blank).unwrap();
    assert!(n.fit(&known().file()).is_ok());
    assert!(n.fit(&known().with(|p| p.part(".rdata").bytes[0x1240] = b'X')).is_err(), "these are no notes");
}

#[test]
fn other_icons() {
    let k = known();
    let with = |rva: u32, bytes: Vec<u8>| k.with(|p| { let q = p.part(".rsrc"); (q.rva, q.size) = (rva, bytes.len() as u32); q.bytes = bytes; p.dirs[1].1 = rva; });
    let f = fits("another icon", &with(0xb000, resources(0xb000, &[2; 60])));
    assert_eq!((f.image.mapped[0xb0a8], f.odd.len()), (2, 0));
    // Larger than its place: it covers addresses of code, which only count as numbers.
    let f = fits("a large icon", &k.with(|p| { let bytes = resources(0xb000, &[3; 0x20000]); p.parts.pop(); let q = p.part(".rsrc"); q.size = bytes.len() as u32; q.bytes = bytes; }));
    assert_eq!((f.image.mapped[0x2_0000], f.image.mapped.len()), (3, 0x2_c000));
    let f = fits("icons at the end", &with(0x30000, resources(0x30000, &[4; 60])));
    assert_eq!((f.image.mapped[0x300a8], f.image.sections[3].rva), (4, 0x30000));
    // Without them, or with a list that leads astray, the game has none.
    let none = |what: &str, file: &[u8]| { let f = fits(what, file); assert!(f.odd.contains(&"no icons and texts".to_string()), "{what}: {:?}", f.odd); assert_eq!(Head::read(&f.image.mapped).unwrap().directories[2], (0, 0)); };
    none("no icons", &k.with(|p| { p.dirs.retain(|d| d.0 != 2); }));
    none("blank icons", &with(0xb000, vec![0; 4]));
    none("far away", &with(0x300_0000, resources(0x300_0000, &[4; 60])));
    none("in the data", &k.with(|p| p.dirs[1].1 = 0x2000));
    for (o, v) in [(0x10, 0x8000_0fff), (0x14, 0x8000_0000u32), (0x14, 0x8000_7fff), (0x80, 0x10), (0x80, 0xffff_ffff), (0x84, 0xffff_ffff), (0x84, 0x1000), (0xc, 0xffff_ffff)] {
        let mut bytes = resources(0xb000, &[1; 40]);
        bytes[o..o + 4].copy_from_slice(&v.to_le_bytes());
        none(&format!("{v:x} at {o:x}"), &with(0xb000, bytes));
    }
}

#[test]
fn copies_that_do_not_fit() {
    let k = known();
    let file = k.file();
    for (name, at) in [(".rdata", 0), (".rdata", 0x10ff), (".rdata", 0x1014), (".rdata", 0x38ff), (".data", 0), (".data", 0x6ff)] {
        assert_eq!(why(&k.with(|p| p.part(name).bytes[at] ^= 1)), Why::Changed, "{name} {at:x}");
    }
    // Memory that the game expects to be zero.
    assert_eq!(why(&k.with(|p| { let b = &mut p.part(".data").bytes; b.resize(0x2000, 0); b[0x1fff] = 1; })), Why::Changed);
    assert_eq!(needs().fit(&k.with(|p| p.part(".data").bytes[0x123] ^= 1)).err().unwrap().facts.rsplit("; ").next(), Some("differs in 1 of 9 pages of data: 406000"));
    assert_eq!(why(b""), Why::Empty);
    assert_eq!(why(&file[..file.len() - 1]), Why::CutOff { is: file.len() as u64 - 1, should: file.len() as u64 });
    assert_eq!(why(&file[..0x900]), Why::CutOff { is: 0x900, should: file.len() as u64 });
    assert_eq!(why(&file[..0x90]), Why::CutOff { is: 0x90, should: 0 });
    assert_eq!(why(b"MZ"), Why::CutOff { is: 2, should: 0 });
    for no in [vec![0; 5000], b"hello".to_vec(), dice_file(), { let mut f = file.clone(); f[0x80] = 0; f }] { assert_eq!(why(&no), Why::NoProgram); }
    // A program for 64 bits is no damaged one.
    assert_eq!(why(&{ let mut f = file.clone(); f[0x84] = 0x64; f[0x85] = 0x86; f }), Why::OtherBuild { time: 0 });
    let mut dice = Dice(5);
    // Nearly all data differs: another build, unless the sections are not those of a linker or cannot be read.
    let mut other = k.clone();
    other.time = 0x4960_0000;
    for n in [".rdata", ".data"] { for b in &mut other.part(n).bytes { *b = (dice.next() & 0x1f) as u8; } }
    assert_eq!(why(&other.with(|p| p.part(".more").name = ".code")), Why::OtherBuild { time: 0x4960_0000 });
    assert_eq!(why(&other.with(|p| p.part(".rsrc").name = ".guard")), Why::Protected);
    assert_eq!(why(&other.with(|p| p.part(".more").bytes = dice.bytes(0x9800))), Why::Protected);
    // Built at another time and a little different: also another version, though little differs.
    assert_eq!(why(&k.with(|p| { p.time = 0x4960_0000; p.part(".data").bytes[5] ^= 1; })), Why::OtherBuild { time: 0x4960_0000 });
    // The right build time and little that differs, but a section that no linker writes.
    assert_eq!(why(&k.with(|p| { p.part(".data").bytes[5] ^= 1; p.part(".more").name = ".guard"; })), Why::Protected);
    // The same for a copy of which only a little cannot be read.
    assert_eq!(why(&k.with(|p| { p.part(".data").bytes[5] ^= 1; p.part(".more").bytes = Dice(8).bytes(0x9800); })), Why::Protected);
}
fn dice_file() -> Vec<u8> { Dice(1).bytes(9000) }

/// Whatever somebody has under that name, the check ends with an answer.
#[test]
fn nothing_breaks_it() {
    let (file, n, mut dice) = (known().file(), needs(), Dice(11));
    for round in 0..1500 {
        let mut f = file.clone();
        // Mostly the header and the lists, which other numbers depend on.
        let places = [0x40..0x400, 0x3c..0x400, 0x5c00..0x5e00, 0x1400 + 0x1000..0x1400 + 0x1400];
        for _ in 0..1 + dice.next() % 4 {
            let r = &places[dice.next() as usize % places.len()];
            let at = (r.start + dice.next() as usize % r.len()).min(f.len() - 4);
            let v = match dice.next() % 5 { 0 => 0xffff_ffff, 1 => 0x8000_0000, 2 => dice.next() & 0xffff, 3 => 0x7fff_ffff, _ => dice.next() };
            if dice.next() % 2 == 0 { f[at] = v as u8 } else { f[at..at + 4].copy_from_slice(&v.to_le_bytes()); }
        }
        if round % 7 == 0 { f.truncate(dice.next() as usize % f.len()); }
        if let Ok(f) = n.fit(&f) { assert!(f.image.mapped.len() <= 0x201_0000 && f.image.sections.iter().all(|s| (s.rva + s.size()) as usize <= f.image.mapped.len())); }
        let _ = Needs::of("game.exe", &f);
    }
}

#[test]
fn words() {
    let all = [Why::Missing, Why::Locked, Why::Blocked, Why::Unreadable, Why::Empty, Why::CutOff { is: 5_200_000, should: 6_660_740 }, Why::CutOff { is: 700, should: 0 }, Why::NoProgram, Why::Changed, Why::Protected, Why::OtherBuild { time: 0x4960_0000 }, Why::OtherBuild { time: 0 }, Why::OtherBuild { time: 0xffff_ffff }];
    for why in all {
        let m = Misfit { file: "Conquest.exe".into(), why, facts: "1 byte".into() };
        let text = m.text("D:\\Games", 0x497a_4155);
        assert!(text.contains("Conquest.exe in D:\\Games") && text.contains('.') && !text.contains("  "), "{text}");
        for no in ["crack", "pirate", "illegal", "remove the ", "download", "sorry", "unfortunately"] { assert!(!text.to_lowercase().contains(no), "{text}"); }
        assert_eq!(m.is_other(), text.contains("cannot use this copy"), "{text}");
        assert!(m.to_string().starts_with(&format!("Conquest.exe {}: 1 byte", m.title())), "{m}");
        // Only of these it can be said.
        assert_eq!(matches!(why, Why::Protected | Why::OtherBuild { .. }), text.contains("Your game itself is fine"), "{text}");
        println!("{}\n{text}\n", m.title());
    }
    let other = |time| Misfit { file: "a".into(), why: Why::OtherBuild { time }, facts: String::new() }.found("b", 0x497a_4155);
    assert_eq!(other(0x4960_0000), "The a in b is a different version: it was made on 4 January 2009, and Conquest Rust only knows the one made on 23 January 2009.");
    // No date that is none, and not twice the same.
    for time in [0, 0x2a42_5e19, 0xffff_ffff, 0x497a_0000] { assert_eq!(other(time), "The a in b is a different version than the one that Conquest Rust knows."); }
    let cut = Misfit { file: "a".into(), why: Why::CutOff { is: 5_200_000, should: 6_660_740 }, facts: String::new() };
    assert!(cut.text("b", 0).starts_with("The a in b is not complete: 1.4 MB of 6.6 MB are missing at its end."));
    let little = Misfit { why: Why::CutOff { is: 6_660_739, should: 6_660_740 }, ..cut };
    assert_eq!(little.found("b", 0), "The a in b is not complete: its last part is missing.");
}

#[test]
fn files_on_the_drive() {
    let d = std::env::temp_dir().join(format!("conquest-pe-{}", std::process::id()));
    std::fs::create_dir_all(d.join("folder")).unwrap();
    // Never the made-up program itself: virus protections take it for a bad one.
    std::fs::write(d.join("text.exe"), b"this is a text").unwrap();
    std::fs::write(d.join("empty.exe"), b"").unwrap();
    let n = needs();
    let why = |name: &str| look(&d.join(name), &n).err().map(|e| e.why);
    assert_eq!((why("text.exe"), why("empty.exe"), why("folder"), why("none.exe"), why("none/none.exe")), (Some(Why::NoProgram), Some(Why::Empty), Some(Why::Missing), Some(Why::Missing), Some(Why::Missing)));
    std::fs::remove_dir_all(&d).unwrap();
    let reasons = [2, 3, 5, 32, 225, 226, 1117].map(|n| crate::fit::reason(&std::io::Error::from_raw_os_error(n)));
    assert_eq!(reasons, [Why::Missing, Why::Missing, Why::Locked, Why::Unreadable, Why::Blocked, Why::Blocked, Why::Unreadable]);
}

#[test]
fn dates() {
    assert_eq!(day(0x497a_4155), "23 January 2009");
    assert_eq!(day(0), "1 January 1970");
    assert_eq!(day(1_709_210_000), "29 February 2024");
}

/// The lists for the two files of the game.
#[test]
fn the_games_own_files() {
    let (c, b) = (Needs::read(CONQUEST).unwrap(), Needs::read(BINK).unwrap());
    assert_eq!((c.file.as_str(), c.base, c.time, c.length), ("Conquest.exe", 0x40_0000, 0x497a_4155, 6_660_740));
    assert_eq!((b.file.as_str(), b.base, b.time, b.length), ("binkw32.dll", 0x1800_0000, 0x47fd_2d94, 171_008));
    assert!(c.pages.len() > 200 && c.imports.len() == 286 && b.exports.iter().any(|e| e.name.as_deref() == Some("_BinkOpen@8")));
}

/// Not a test: what the rule says about files.
/// FILES="C:\one\Conquest.exe;D:\two\binkw32.dll" cargo test -p conquest-pe -- --ignored --nocapture what_is_this
#[test]
#[ignore]
fn what_is_this() {
    for f in std::env::var("FILES").unwrap_or_default().split(';') {
        let path = std::path::Path::new(f);
        let list = if path.file_name().is_some_and(|n| n.eq_ignore_ascii_case("binkw32.dll")) { BINK } else { CONQUEST };
        match look(path, &Needs::read(list).unwrap()) {
            Ok(fit) => println!("{f}: fits; {}", if fit.odd.is_empty() { "the known file".into() } else { fit.odd.join(", ") }),
            Err(e) => println!("{f}: {:?}; {e}", e.why),
        }
    }
}

#[test]
fn rejects_garbage_without_panicking() {
    assert!(Image::parse(b"").is_err());
    assert!(Image::parse(b"MZ").is_err());
    let mut b = vec![0u8; 0x200];
    b[..2].copy_from_slice(b"MZ");
    b[0x3c..0x40].copy_from_slice(&0xffff_fff0u32.to_le_bytes());
    assert!(Image::parse(&b).is_err());
}
