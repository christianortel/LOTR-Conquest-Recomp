//! `legal.pak` and `shell.pak` in `levels` hold nothing but a few named texts;
//! the `.bin` beside each, where textures and meshes would be, is empty.

use crate::{hash, step};
use std::path::Path;

pub const BASE: &str = include_str!("../data/MgBase.lua");
const SCREENS: &str = include_str!("../data/screens.lua");
/// The screens' names, by their hash: language and legal text; then the menus
/// from the start screen (5, 6 ...) on, as in the game's table at shell+0xf0.
const LEGAL: [u32; 2] = [0x0d65_d11b, 0x255f_f2f1];
const SHELL: [u32; 29] = [0xe4b3_25ab, 0xddfa_ec71, 0xe002_ae8c, 0x5401_1685, 0xbc0d_5a5c, 0xbd0b_9f77, 0xe349_5028, 0xdfa0_2c74, 0x1217_e9a8, 0x1e1e_24cd,
    0xaa05_474f, 0xf300_2781, 0x2179_fa4b, 0x9f98_83fa, 0xffbe_2733, 0x4e06_0f16, 0xacf9_01f3, 0x2d7e_8b17, 0x45d7_6c4b, 0xf10b_3052,
    0x3bcc_0a4a, 0xc90b_69c9, 0x7f39_ac58, 0xba6f_1217, 0x7b65_11cf, 0xc842_4361, 0xf58d_0998, 0x8934_9db0, 0x171a_345b];
const KEYS: &str = include_str!("../data/input-pc.txt");

pub fn write(folder: &Path, straight: bool) -> std::io::Result<()> {
    let levels = folder.join("levels");
    std::fs::create_dir_all(&levels)?;
    level(&levels, "legal", &LEGAL)?;
    level(&levels, "shell", &SHELL)?;
    crate::world::write(&levels, straight)?;
    // The list of levels: version 4, an empty block, texts by language, and all
    // levels the game itself puts into a match. It looks them up without a check.
    let (block, texts) = (vec![0u8; 0x200], archive(&[("Unused.txt", vec![0; 4])]));
    let maps = ["Training", "Mount_Doom", "Osgiliath", "minastirith_top", "minastirith", "Moria", "Weathertop", "Rivendell", "Shire", "Helm'sDeep",
        "Isengard", "pelennorfields", "Minas_Morgul", "BlackGates"];
    let end = 0x238 + texts.len() as u32;
    let mut list: Vec<u8> = [4, 0, 0, 0, 0, block.len() as u32, 0x38, texts.len() as u32, 0x238, 0, 0x38, maps.len() as u32, end, 0].into_iter().flat_map(u32::to_le_bytes).collect();
    list.extend(block);
    list.extend(texts);
    for name in maps {
        let next = list.len() + 0x30;
        list.extend(name.as_bytes());
        list.resize(next, 0);
    }
    std::fs::write(levels.join("level_info.dat"), list)
}

fn level(levels: &Path, name: &str, screens: &[u32]) -> std::io::Result<()> {
    let list: Vec<String> = screens.iter().map(|h| format!("\"${h:08x}\"")).collect();
    let screens = SCREENS.replace("SCREENS", &list.join(", ")).replace("IS_MENU", if name == "shell" { "true" } else { "false" });
    let text: Vec<u8> = "\u{feff}Stand-in text".encode_utf16().flat_map(u16::to_le_bytes).collect();
    let archive = archive(&[
        ("MgBase.lua", BASE.as_bytes().to_vec()),
        (if name == "legal" { "UILegal.lua" } else { "UIShell.lua" }, names(&screens).into_bytes()),
        ("input-pc.txt", keys().into_bytes()),
        ("English.txt", text),
        ("realcredits.txt", "<Credits></Credits>".into()), // Read by the credits page.
    ]);
    // Block 1: room for the language object and an empty game mode, then the archive.
    let mut block1 = vec![0; 0x100];
    block1.extend(archive);
    let block2 = vec![0u8; 0x40];
    let mut file = vec![0u8; 0x800];
    let start = file.len() as u32;
    let mut set = |at: usize, v: u32| file[at..at + 4].copy_from_slice(&v.to_le_bytes());
    set(0x1c, start);
    set(0x20, block1.len() as u32);
    set(0x28, 0x100); // The archive in block 1.
    set(0x2c, start + block1.len() as u32);
    set(0x30, block2.len() as u32);
    set(0x3c, 0x40); // Language object.
    set(0x160, 0x80); // Game modes.
    file.extend(block1);
    file.extend(block2);
    // Reads go past the end otherwise.
    file.resize(file.len().next_multiple_of(0x800), 0);
    std::fs::write(levels.join(format!("{name}.pak")), file)?;
    std::fs::write(levels.join(format!("{name}.bin")), [0u8; 0x800])
}

/// Named files: a table of (hash, offset, size), then the contents. A level's
/// objects are used in place, with vector instructions, so 16 bytes apart.
pub fn archive(files: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut table: Vec<u32> = vec![0, files.len() as u32, 0, 0];
    let start = (16 + files.len() * 12).next_multiple_of(16);
    let mut contents = Vec::new();
    for (name, data) in files {
        table.extend([hash(name), (start + contents.len()) as u32, data.len() as u32]);
        contents.extend(data);
        contents.resize(contents.len().next_multiple_of(16), 0);
    }
    table.resize(start / 4, 0);
    table.into_iter().flat_map(u32::to_le_bytes).chain(contents).collect()
}

/// Some names are only known by their hash. `$12345678` in a script becomes a
/// made-up name with that hash.
pub fn names(script: &str) -> String {
    let mut parts = script.split('$');
    let mut out = parts.next().unwrap().to_string();
    for p in parts {
        out += &forge(u32::from_str_radix(&p[..8], 16).expect("eight hexadecimal digits"));
        out += &p[8..];
    }
    out
}
pub fn forge(wanted: u32) -> String {
    // The four last bytes of a text decide the hash; run it backwards over them.
    let mut end = !wanted;
    for _ in 0..32 { end = if end & 1 != 0 { (end ^ 0x04c1_1db7) >> 1 | 1 << 31 } else { end >> 1 }; }
    (0u32..).find_map(|n| {
        let start = format!("n{n}");
        let tail = (start.bytes().fold(!0, step) ^ end).to_be_bytes();
        tail.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()).then(|| start + std::str::from_utf8(&tail).unwrap())
    }).unwrap()
}

/// The default keys in the game's own XML form.
fn keys() -> String {
    let mut out = String::from("<Input>\n  <Mapping>\n");
    for line in KEYS.lines() {
        let mut f = line.split_whitespace();
        out += &format!("    <Action name=\"{}\">", f.next().unwrap());
        for (element, prefix) in [("Keyboard", "KEY_"), ("Mouse", "MOUSE_"), ("Controller", "JOY_")] {
            match f.next() {
                None | Some("-") => {}
                Some(v) => out += &format!("<{element}>{prefix}{v}</{element}>"),
            }
        }
        out += "</Action>\n";
    }
    out + "  </Mapping>\n</Input>\n"
}

#[test]
fn made_up_names_have_the_hash() {
    for h in [0x5a5d_4cc1, 0x97e4_0e76, 0] { assert_eq!(hash(&forge(h)), h); }
}
