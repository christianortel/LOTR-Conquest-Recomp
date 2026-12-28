//! Words in the game's menus. What they call a local game goes over the internet
//! now. The game has another word that fits, in each of its languages, left from
//! the consoles: whoever asks for the old one gets that one. Its files stay as
//! they are, and no text of ours is needed.
//!
//! "EA Nation" led to servers that are gone. Two patches in `Conquest.txt` leave
//! it out of the page where the kind of multiplayer game is chosen.

use super::{Saved, push};
use conquest_cpu::*;
use conquest_runtime::online::{Mode, mode};
use std::sync::atomic::{AtomicU16, Ordering::Relaxed};

unsafe extern "Rust" {
    fn o_0041e417(c: &mut Cpu);
}

/// The game asks for its texts by the hash of a name: here "Local" and "OnlineGame".
const LOCAL: u32 = 0x67cd_f03e;
const ONLINE: u32 = 0x2ba3_82d0;
/// "Lobby_LAN_IA", "Lobby_LAN_Good" and "Lobby_LAN_Evil", the lobby's titles: the
/// old word in brackets, then what is played.
const TITLES: [u32; 3] = [0xeba9_bb38, 0xdc8c_0705, 0xb1df_7d0d];
/// "NoServersFoundRefresh": what stands in the list of games while it is empty.
const NO_GAMES: u32 = 0xd455_ca57;
const HOW: &str = "No games found yet. Copy a friend's invite, then come back here.";
/// Name of the game's language, one of the nine it knows.
const LANGUAGE: u32 = 0xa3_e1e0;

/// A text by its hash, [esp+4], from the table in esi: eax gets its address.
#[unsafe(no_mangle)]
unsafe fn f_0041e417(c: &mut Cpu) {
    let name = r32(c.esp + 4);
    o_0041e417(c);
    if (name == LOCAL || TITLES.contains(&name)) && english() { online(c, name) }
    // The page is made long before the list opens.
    if name == NO_GAMES && mode() != Mode::Off && english() { c.eax = how(); }
}
unsafe fn how() -> u32 {
    static TEXT: [AtomicU16; HOW.len() + 1] = [const { AtomicU16::new(0) }; HOW.len() + 1];
    for (to, b) in TEXT.iter().zip(HOW.bytes()) { to.store(b.into(), Relaxed); }
    TEXT.as_ptr() as u32
}
/// Players with another language keep the words they know.
unsafe fn english() -> bool { (0..8).all(|i| r8(LANGUAGE + i) == b"English\0"[i as usize]) }

/// Puts the other word in place of the text in eax, unless the table has none.
unsafe fn online(c: &mut Cpu, name: u32) {
    let saved = Saved::of(c);
    push(c, ONLINE);
    push(c, 0x41_e417);
    o_0041e417(c);
    let new = c.eax;
    saved.restore(c);
    if r16(new) != 0 { c.eax = if name == LOCAL { new } else { title(c.eax, new) } }
}
/// A title with another word in its brackets. The game copies a title before it
/// asks for the next one.
unsafe fn title(old: u32, word: u32) -> u32 {
    static TITLE: [AtomicU16; 128] = [const { AtomicU16::new(0) }; 128];
    let text = |at: u32| (0..127).map(move |i| unsafe { r16(at + 2 * i) }).take_while(|&w| w != 0);
    let Some(end) = text(old).position(|w| w == b')' as u16) else { return old };
    let new = [b'(' as u16].into_iter().chain(text(word)).chain(text(old).skip(end)).chain(core::iter::repeat(0));
    // The last place stays 0.
    for (to, w) in TITLE[..127].iter().zip(new) { to.store(w, Relaxed); }
    TITLE.as_ptr() as u32
}
