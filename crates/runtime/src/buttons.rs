//! The pictures of a controller's buttons. Every level's texts and films name them, but in the
//! PC version all these names lead to one empty texture there. Only the menus' level (`shell`)
//! still has the pictures. They are copied from the player's own file into his user folder, once,
//! and the game reads them from there: for a texture that a level does not have it looks for
//! `flash/<name>.dds`. A mod may bring others.

use crate::{game, log};
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit as unpack;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// As the files of the game name them. Only those the HUD asks for.
pub const NAMES: [&str; 13] = ["A", "B", "X", "Y", "LB", "RB", "LT", "RT", "LS", "RS", "LSD", "RSD", "Start"];
pub fn name(button: &str) -> String { format!("UI_button_{button}") }

/// How the game shortens a name.
pub fn hash(name: &str) -> u32 {
    !name.to_ascii_lowercase().bytes().fold(!0, |c, b| (0..8).fold(c ^ (b as u32) << 24, |c, _| c << 1 ^ if c >> 31 != 0 { 0x04c1_1db7 } else { 0 }))
}
fn folder() -> PathBuf { game().user.join("buttons") }

/// Whether all pictures are there. The first call looks, and copies them if they are not.
pub fn ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| {
        let folder = folder();
        // A name that Windows' old functions cannot be given; the game would show nothing at all.
        if !crate::imports::native(&folder.join("UI_button_Start.dds")).is_some_and(|n| n.len() <= 260) { return false; }
        let file = |n: &&str| folder.join(name(n) + ".dds");
        if NAMES.iter().all(|n| std::fs::read(file(n)).is_ok_and(|d| whole(&d))) { return true; }
        let levels = game().dir.join("Levels");
        let made = pictures(&levels.join("shell.PAK"), &levels.join("shell.BIN")).is_some_and(|all| {
            std::fs::create_dir_all(&folder).is_ok() && NAMES.iter().zip(&all).all(|(n, d)| std::fs::write(file(n), d).is_ok())
        });
        log(if made { "the pictures of the controller's buttons were copied from the menus" } else { "the menus' file has no pictures of a controller's buttons: the texts name keys" });
        made
    })
}
/// Where a picture is, if this is the name of one.
pub fn file(own: &str) -> Option<PathBuf> {
    let low = own.to_ascii_lowercase().replace('\\', "/");
    let button = low.strip_prefix("flash/ui_button_")?.strip_suffix(".dds")?;
    let n = NAMES.iter().find(|n| n.eq_ignore_ascii_case(button))?;
    ready().then(|| folder().join(name(n) + ".dds"))
}

fn word(d: &[u8], at: usize) -> Option<usize> { Some(u32::from_le_bytes(d.get(at..at.checked_add(4)?)?.try_into().ok()?) as usize) }
fn half(d: &[u8], at: usize) -> Option<usize> { Some(u16::from_le_bytes(d.get(at..at.checked_add(2)?)?.try_into().ok()?) as usize) }
fn part(f: &mut File, at: usize, length: usize, packed: usize) -> Option<Vec<u8>> {
    if length > 32 << 20 || packed > 32 << 20 { return None; }
    f.seek(SeekFrom::Start(at as u64)).ok()?;
    let many = if packed > 0 { packed } else { length };
    let mut d = Vec::new();
    f.take(many as u64).read_to_end(&mut d).ok()?;
    if d.len() != many { return None; }
    if packed > 0 { d = unpack(&d, length).ok()?; }
    (d.len() == length).then_some(d)
}
/// The `.PAK` of a level lists its textures by name, the `.BIN` says where their pixels are.
/// Nothing unless every one is there.
fn pictures(pak: &Path, bin: &Path) -> Option<Vec<Vec<u8>>> {
    let (mut pak, mut bin) = (File::open(pak).ok()?, File::open(bin).ok()?);
    let head = part(&mut pak, 0, 0x1d8, 0)?;
    let all = part(&mut pak, word(&head, 0x1c)?, word(&head, 0x20)?, word(&head, 0x24)?)?;
    let first = word(&head, 0x148)?;
    let list = all.get(first..first.checked_add(word(&head, 0xe4)?.min(0x1000) * 0x48)?)?;
    let head = part(&mut bin, 0, 0xac, 0)?;
    let table = part(&mut bin, word(&head, 0x18)?, word(&head, 0x14)?.min(0x1_0000) * 0x14, 0)?;
    let rows = || table.chunks_exact(0x14).filter_map(|r| Some([word(r, 0)?, word(r, 4)?, word(r, 8)?, word(r, 12)? & 0xfff_ffff]));
    NAMES.iter().map(|n| {
        let hash = hash(&name(n)) as usize;
        let e = list.chunks_exact(0x48).find(|e| word(e, 0) == Some(hash))?;
        let (key, w, h) = (word(e, 8)?, half(e, 0x30)?, half(e, 0x32)?);
        let place = rows().find(|r| r[0] == key)?[1];
        let [_, at, length, packed] = rows().find(|r| r[1] == place && r[2] > 0)?;
        // DXT5 without smaller copies, as all of them are.
        if w == 0 || h == 0 || w > 256 || h > 256 || length != w.next_multiple_of(4) * h.next_multiple_of(4) { return None; }
        let pixels = part(&mut bin, at, length, packed)?;
        Some([&head_of(w as u32, h as u32)[..], &pixels].concat())
    }).collect()
}
fn head_of(w: u32, h: u32) -> [u8; 128] {
    let mut d = [0; 128];
    let mut set = |at: usize, v: u32| d[at..at + 4].copy_from_slice(&v.to_le_bytes());
    // Size, format and length are given; a texture.
    for (at, v) in [(0, u32::from_le_bytes(*b"DDS ")), (4, 124), (8, 0x8_1007), (12, h), (16, w), (20, w * h), (28, 1), (76, 32), (80, 4), (84, u32::from_le_bytes(*b"DXT5")), (108, 0x1000)] { set(at, v); }
    d
}
/// Whether a file was written to its end.
fn whole(d: &[u8]) -> bool {
    matches!((word(d, 12), word(d, 16)), (Some(h @ 1..=256), Some(w @ 1..=256)) if d.len() == 128 + w * h && d[..128] == head_of(w as u32, h as u32))
}

#[test]
fn a_written_picture() {
    let mut d = head_of(64, 32).to_vec();
    assert!(!whole(&d) && !whole(&[]));
    d.resize(128 + 64 * 32, 0);
    assert!(whole(&d));
    d[16] = 32;
    assert!(!whole(&d));
    assert_eq!(hash("UI_button_A"), 0x93ae_94a5);
}
