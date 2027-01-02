//! The pictures of a controller's buttons. Every level's texts and films name them, but in the
//! PC version all these names lead to one empty texture there. Only the menus' level (`shell`)
//! still has the pictures. They are copied from the player's own file into his user folder, once,
//! and the game reads them from there: for a texture that a level does not have it looks for
//! `flash/<name>.dds`. A mod may bring others.

use crate::{game, log};
use crate::picture::method;
use crate::win::P;
use miniz_oxide::inflate::decompress_to_vec_zlib_with_limit as unpack;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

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
    if !ready() { return None; }
    READ.store(true, Relaxed);
    Some(folder().join(name(n) + ".dds"))
}
static READ: AtomicBool = AtomicBool::new(false);
/// Whether one of the pictures was asked for since the last call, and not a mod's.
pub fn last_read() -> bool { READ.swap(false, Relaxed) }

/// Where a picture comes from.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum From { Menus, Drawn, Mod }

const DXT5: u32 = u32::from_le_bytes(*b"DXT5");
/// Draws a button's picture, one of `NAMES`, on a texture of Direct3D.
pub unsafe fn draw(texture: u32, button: usize, from: From) {
    let r = unsafe { drawn(texture as P, button, from) };
    static SAID: OnceLock<()> = OnceLock::new();
    match r {
        Ok(()) => { SAID.get_or_init(|| log("the pictures of the buttons can change")); }
        Err(e) => log(format!("the picture of the button {} cannot change: {e}", NAMES[button])),
    }
}
unsafe fn drawn(texture: P, button: usize, from: From) -> Result<(), String> {
    let check = |what: &str, r: u32| if r == 0 { Ok(()) } else { Err(format!("{what} failed, error {r:#x}")) };
    unsafe {
        let mut d = [0u32; 8]; // Format first, width and height last.
        check("GetLevelDesc", method(texture, 17, &[0, d.as_mut_ptr() as u32]))?;
        let (w, h, levels) = (d[6], d[7], method(texture, 13, &[]));
        if d[0] != DXT5 || levels != 1 || w > 256 || h > 256 || w % 4 != 0 || h % 4 != 0 { return Err(format!("its texture is another: {d:x?}, {levels}")); }
        let name = name(NAMES[button]) + ".dds";
        let file = |path: PathBuf| std::fs::read(path).ok().filter(|f| word(f, 84) == Some(DXT5 as usize) && word(f, 16) == Some(w as usize) && word(f, 12) == Some(h as usize)).and_then(|f| Some(f.get(128..128 + (w * h) as usize)?.to_vec()));
        let blocks = match from {
            From::Drawn => Some(dxt5(&crate::playstation::picture(NAMES[button], w as usize, h as usize), w as usize)),
            From::Menus => file(folder().join(name)),
            From::Mod => None, // never changes
        }.ok_or("its file is gone or of another kind")?;
        // The card's own texture takes pixels only from another one.
        let (mut device, mut copy): (P, P) = (std::ptr::null_mut(), std::ptr::null_mut());
        check("GetDevice", method(texture, 3, &[&mut device as *mut P as u32]))?;
        let r = check("CreateTexture", method(device, 23, &[w, h, 1, 0, DXT5, 2, &mut copy as *mut P as u32, 0])).and_then(|_| {
            let mut lock = [0u32; 2]; // Bytes per line of blocks, address.
            check("LockRect", method(copy, 19, &[0, lock.as_mut_ptr() as u32, 0, 0]))?;
            for (i, line) in blocks.chunks_exact(w as usize * 4).enumerate() { std::ptr::copy_nonoverlapping(line.as_ptr(), (lock[1] + i as u32 * lock[0]) as *mut u8, line.len()); }
            method(copy, 20, &[0]);
            check("UpdateTexture", method(device, 31, &[copy as u32, texture as u32]))
        });
        if !copy.is_null() { method(copy, 2, &[]); }
        method(device, 2, &[]);
        r
    }
}
/// Packs a picture as the card has it: 4 by 4 points in 16 bytes.
fn dxt5(all: &[[u8; 4]], w: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(all.len());
    for y in (0..all.len() / w).step_by(4) {
        for x in (0..w).step_by(4) {
            let p: [[i32; 4]; 16] = std::array::from_fn(|i| all[(y + i / 4) * w + x + i % 4].map(i32::from));
            let nearest = |n: usize, far: &dyn Fn(usize) -> i32| (0..n).min_by_key(|&i| far(i)).unwrap() as u64;
            let (high, low) = (p.iter().map(|p| p[3]).max().unwrap(), p.iter().map(|p| p[3]).min().unwrap());
            let step: [i32; 8] = std::array::from_fn(|i| match i { 0 => high, 1 => low, i => ((8 - i as i32) * high + (i as i32 - 1) * low) / 7 });
            let bits = if high == low { 0 } else { p.iter().enumerate().fold(0, |b, (i, p)| b | nearest(8, &|n| (step[n] - p[3]).abs()) << (3 * i)) };
            out.extend([high as u8, low as u8]);
            out.extend(&bits.to_le_bytes()[..6]);
            // The two colours farthest from each other; what nobody sees does not count.
            let far = |a: &[i32; 4], b: &[i32; 4]| (0..3).map(|i| (a[i] - b[i]).pow(2)).sum::<i32>();
            let seen: Vec<_> = p.iter().filter(|p| p[3] > 0).collect();
            let (a, b) = seen.iter().flat_map(|a| seen.iter().map(move |b| (**a, **b))).max_by_key(|(a, b)| far(a, b)).unwrap_or_default();
            let short = |c: [i32; 4]| ((c[0] * 31 + 127) / 255) << 11 | ((c[1] * 63 + 127) / 255) << 5 | (c[2] * 31 + 127) / 255;
            let long = |v: i32| [(v >> 11) * 255 / 31, (v >> 5 & 63) * 255 / 63, (v & 31) * 255 / 31, 0];
            let (s, t) = (short(a), short(b));
            let (c, e) = (long(s), long(t));
            let step = [c, e, std::array::from_fn(|i| (2 * c[i] + e[i]) / 3), std::array::from_fn(|i| (c[i] + 2 * e[i]) / 3)];
            let bits = p.iter().enumerate().fold(0u64, |b, (i, p)| b | if p[3] == 0 { 0 } else { nearest(4, &|n| far(&step[n], p)) } << (2 * i));
            out.extend((s as u16).to_le_bytes());
            out.extend((t as u16).to_le_bytes());
            out.extend((bits as u32).to_le_bytes());
        }
    }
    out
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
