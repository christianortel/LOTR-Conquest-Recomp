//! Checks what other players' packets hold before the game uses it.
//!
//! The original trusts a packet once its form is right: a count goes straight
//! into a loop that writes, a number straight into a table. The translation does
//! the same writes, so whoever may send a packet could overwrite the memory of a
//! host or a guest, or end the game. Each function here takes the place of one
//! that reads or uses such a value. What does not fit marks the packet as broken;
//! the game then drops that connection, as it does for a packet that is cut off.
//!
//! The reader of a packet: +4 errors, +10h end, +14h bits in it, +18h place,
//! +1Ch bits in it.

use crate::{push, Saved};
use conquest_cpu::*;
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};

unsafe extern "Rust" {
    fn o_0067fe9a(c: &mut Cpu);
    fn o_00680236(c: &mut Cpu);
    fn f_0067ea94(c: &mut Cpu);
    fn f_00824223(c: &mut Cpu);
    fn f_0041fe1f(c: &mut Cpu);
    fn f_0041fdf4(c: &mut Cpu);
    fn o_008c6d79(c: &mut Cpu);
    fn o_0073176c(c: &mut Cpu);
    fn o_007f3ff7(c: &mut Cpu);
    fn o_008c8501(c: &mut Cpu);
    fn o_0073094f(c: &mut Cpu);
    fn o_0071b7b5(c: &mut Cpu);
    fn o_007f648f(c: &mut Cpu);
    fn o_0086e78f(c: &mut Cpu);
    fn f_00414d8a(c: &mut Cpu);
    fn f_0042c0f1(c: &mut Cpu);
    fn o_00905fde(c: &mut Cpu);
    fn o_00906428(c: &mut Cpu);
    fn o_009063e4(c: &mut Cpu);
    fn o_00466910(c: &mut Cpu);
    fn o_0048722f(c: &mut Cpu);
    fn o_0090654d(c: &mut Cpu);
    fn o_0071a4cb(c: &mut Cpu);
    fn o_0071a6a5(c: &mut Cpu);
    fn o_008c6fda(c: &mut Cpu);
    fn o_008a3bba(c: &mut Cpu);
    fn o_00802dd2(c: &mut Cpu);
    fn o_00956134(c: &mut Cpu);
    fn o_0086a214(c: &mut Cpu);
    fn f_008c66f4(c: &mut Cpu);
    fn o_006807e7(c: &mut Cpu);
    fn o_004934f1(c: &mut Cpu);
    fn o_0087e484(c: &mut Cpu);
    fn o_0068047a(c: &mut Cpu);
    fn o_0071b233(c: &mut Cpu);
    fn o_0071b0a0(c: &mut Cpu);
    fn o_004915e0(c: &mut Cpu);
    fn o_0071ac79(c: &mut Cpu);
    fn o_0071ad05(c: &mut Cpu);
    fn o_004210f6(c: &mut Cpu);
    fn o_008c8280(c: &mut Cpu);
    fn o_008c7cac(c: &mut Cpu);
    fn o_0071b124(c: &mut Cpu);
    fn o_008c79d6(c: &mut Cpu);
    fn o_008c7979(c: &mut Cpu);
    fn o_008c811e(c: &mut Cpu);
    fn o_008c803a(c: &mut Cpu);
    fn o_008c794b(c: &mut Cpu);
    fn o_008c79b3(c: &mut Cpu);
    fn o_008c7ac4(c: &mut Cpu);
    fn o_008c813b(c: &mut Cpu);
    fn o_00906195(c: &mut Cpu);
    fn o_00884019(c: &mut Cpu);
    fn o_00407633(c: &mut Cpu);
    fn o_0040c6ce(c: &mut Cpu);
    fn o_0040db5c(c: &mut Cpu);
    fn o_0040ebf4(c: &mut Cpu);
    fn o_00427daf(c: &mut Cpu);
    fn o_00427ebc(c: &mut Cpu);
    fn o_00906378(c: &mut Cpu);
    fn o_007186c1(c: &mut Cpu);
    fn o_00718543(c: &mut Cpu);
    fn o_008dedfc(c: &mut Cpu);
    fn o_0040dd97(c: &mut Cpu);
    fn o_00492c9e(c: &mut Cpu);
    fn o_00824579(c: &mut Cpu);
    fn o_0084d93a(c: &mut Cpu);
    fn o_00744054(c: &mut Cpu);
    fn o_007302de(c: &mut Cpu);
    fn o_0073942d(c: &mut Cpu);
    fn o_0071a200(c: &mut Cpu);
    fn o_008a3b26(c: &mut Cpu);
    fn o_0082591f(c: &mut Cpu);
    fn o_007f5252(c: &mut Cpu);
    fn o_0071a511(c: &mut Cpu);
    fn o_0040520d(c: &mut Cpu);
    fn o_0087c499(c: &mut Cpu);
    fn o_007ff591(c: &mut Cpu);
    fn o_00906232(c: &mut Cpu);
    fn o_009063b1(c: &mut Cpu);
    fn o_00408347(c: &mut Cpu);
    fn o_006813c2(c: &mut Cpu);
    fn o_00681388(c: &mut Cpu);
    fn o_00681730(c: &mut Cpu);
    fn o_00849551(c: &mut Cpu);
    fn f_007e93de(c: &mut Cpu);
    fn f_007f4f33(c: &mut Cpu);
    fn f_0071aa28(c: &mut Cpu);
    fn f_0068095b(c: &mut Cpu);
    fn f_00680c67(c: &mut Cpu);
    fn f_008c636d(c: &mut Cpu);
    fn f_007e5079(c: &mut Cpu);
}

/// Off only while `check` shows what the original does with the same packet.
pub static ON: AtomicBool = AtomicBool::new(true);
/// How often something was refused.
pub static REFUSED: AtomicU32 = AtomicU32::new(0);

/// Notes what was refused, at most 40 times: a flood must not fill the disk.
fn refused(what: impl FnOnce() -> String) {
    if REFUSED.fetch_add(1, Relaxed) < 40 { conquest_runtime::log(format!("network: refused {}", what())); }
}
/// Marks a packet as broken and goes to its end, as not every reader of the
/// game looks at the mark.
unsafe fn broken(reader: u32) {
    w32(reader + 4, r32(reader + 4) | 2);
    w32(reader + 0x18, r32(reader + 0x10));
    w32(reader + 0x1c, r32(reader + 0x14));
}
/// Returns in place of the original: its result, and the bytes of arguments it takes off.
fn back(c: &mut Cpu, eax: u32, args: u32) { (c.eax, c.esp) = (eax, c.esp + 4 + args) }

/// Calls a function of the game, then puts every register back.
unsafe fn ask(c: &mut Cpu, f: unsafe fn(&mut Cpu), [eax, ecx]: [u32; 2], args: &[u32]) -> u32 {
    let saved = Saved::of(c);
    for &a in args.iter().rev() { push(c, a); }
    push(c, 0x90_6195);
    (c.eax, c.ecx) = (eax, ecx);
    f(c);
    let r = c.eax;
    saved.restore(c);
    r
}
/// The next bits of a packet, one bit and then a number, without taking them.
unsafe fn ahead(c: &mut Cpu, reader: u32, bit: bool, bits: u32) -> (bool, u32) {
    let before = [4, 0x18, 0x1c].map(|at| r32(reader + at));
    let place = c.esp;
    c.esp -= 8;
    let (one, number) = (c.esp, c.esp + 4);
    w32(one, 0);
    w32(number, !0);
    if bit { ask(c, o_00905fde, [reader, 0], &[one]); }
    if bits > 0 { ask(c, o_00906195, [reader, 0], &[number, bits]); }
    let r = (r32(one) != 0, r32(number));
    c.esp = place;
    for (at, v) in [4, 0x18, 0x1c].into_iter().zip(before) { w32(reader + at, v); }
    r
}

/// +0: what a host has, +4: what a guest has; 0 without a network game.
unsafe fn session() -> u32 { let s = r32(0xcd_8038); if s == 0 { 0 } else { r32(s + 0xc) } }
unsafe fn hosting() -> bool { let s = session(); s != 0 && r32(s) != 0 }

/// Does what the head of a packet says: (connection, where it came from, _), esi the
/// head: +10h flags, of which 1 is a first knock and gets a free place. For all others
/// the original goes by the connection's number in the packet alone, so one guest could
/// speak for another, or end his game. +18Ch of a connection is the address it was
/// opened from, +0C4h its state: 0 closed, 1 free. Of an address: +0Ch IP, +10h port.
#[unsafe(no_mangle)]
unsafe fn f_0067fe9a(c: &mut Cpu) {
    let (connection, from) = (r32(c.esp + 4), r32(c.esp + 8));
    if ON.load(Relaxed) && r32(c.esi + 0x10) & 1 == 0 && r32(connection + 0xc4) >= 2 {
        let known = r32(connection + 0x18c);
        if known != 0 && from != 0 && (r32(known + 0xc), r32(known + 0x10)) != (r32(from + 0xc), r32(from + 0x10)) {
            refused(|| "a packet for a connection of somebody else".into());
            return back(c, 0, 12);
        }
    }
    o_0067fe9a(c)
}

// ONE RULE FOR EVERY GUEST: one friend is one address for the game, and one address has
// one connection with one player. The newest one counts.
// - How many friends one home may send is not decided here: the connection between the
//   PCs gives every friend an address of his own, also two in one home (tunnel/src/host.rs,
//   `enter`: four places or half of all for one address on the internet, no limit in the
//   host's own home).
// - f_00680236: the second connection from an address ends the first. So one guest cannot
//   hold all 15 that the original has.
// - f_0071ad05: whatever player an earlier connection of this address still has goes before
//   the new one gets his; then each connection gets one player only. So a friend whose game
//   crashed is back at once.

/// The address that a connection was opened from, IP and port; 0, 0 without one.
unsafe fn sender(connection: u32) -> (u32, u32) {
    let from = if connection == 0 { 0 } else { r32(connection + 0x18c) };
    if from == 0 { (0, 0) } else { (r32(from + 0xc), r32(from + 0x10)) }
}
/// A packet for one end of the network: ([its connections, address it came from]); at a
/// host (+14h) whoever opens a second connection from the same address loses the first
/// one, as if he had left (2, 6).
#[unsafe(no_mangle)]
unsafe fn f_00680236(c: &mut Cpu) {
    let end = r32(c.esp + 4);
    let all = || (0..r32(end + 0x58).min(32)).map(|n| r32(end + 0x18 + 4 * n)).filter(|&p| p != 0);
    if !ON.load(Relaxed) || r8(end + 0x14) == 0 { return o_00680236(c); }
    let free = all().enumerate().fold(0u32, |free, (n, p)| free | u32::from(r32(p + 0xc4) == 1) << n);
    o_00680236(c);
    let Some((_, new)) = all().enumerate().find(|&(n, p)| free >> n & 1 != 0 && (2..=4).contains(&r32(p + 0xc4))) else { return };
    let who = sender(new);
    if who == (0, 0) { return; }
    for old in all().filter(|&p| p != new && (2..=4).contains(&r32(p + 0xc4)) && sender(p) == who) {
        refused(|| "two connections for the same guest: the first one ends".into());
        ask(c, f_0067ea94, [old, 0], &[2, 6]);
    }
}

// ---- the readers everything else uses ----

/// One bit: (place), eax reader. Without the 0, a loop "while the next bit is 1"
/// never ends in a packet that was cut off.
#[unsafe(no_mangle)]
unsafe fn f_00905fde(c: &mut Cpu) {
    if ON.load(Relaxed) { w8(r32(c.esp + 4), 0); }
    o_00905fde(c)
}
/// Up to 32 bits: (place, bits), eax reader. After the end of a packet the original
/// leaves the place as it was, and most callers use what is there all the same.
#[unsafe(no_mangle)]
unsafe fn f_00906195(c: &mut Cpu) {
    let (reader, at) = (c.eax, r32(c.esp + 4));
    o_00906195(c);
    if r32(reader + 4) != 0 && ON.load(Relaxed) { w32(at, 0); }
}
/// 16 bits: (place), eax reader. The same.
#[unsafe(no_mangle)]
unsafe fn f_00906232(c: &mut Cpu) {
    let (reader, at) = (c.eax, r32(c.esp + 4));
    o_00906232(c);
    if r32(reader + 4) != 0 && ON.load(Relaxed) { w8(at, 0); w8(at + 1, 0); }
}
/// Signed, esi bits: (place), edi reader. The same.
#[unsafe(no_mangle)]
unsafe fn f_009063b1(c: &mut Cpu) {
    let (reader, at) = (c.edi, r32(c.esp + 4));
    o_009063b1(c);
    if r32(reader + 4) != 0 && ON.load(Relaxed) { w32(at, 0); }
}
/// Fraction between two bounds: (place), edi reader. The same.
#[unsafe(no_mangle)]
unsafe fn f_00408347(c: &mut Cpu) {
    let (reader, at) = (c.edi, r32(c.esp + 4));
    o_00408347(c);
    if r32(reader + 4) != 0 && ON.load(Relaxed) { w32(at, 0); }
}
/// Number from 0 to eax: (reader, place). It has as many bits as eax, so for 4
/// a packet may also hold 5, 6 and 7.
#[unsafe(no_mangle)]
unsafe fn f_00906428(c: &mut Cpu) {
    let (most, from, reader, at) = (c.eax, r32(c.esp), r32(c.esp + 4), r32(c.esp + 8));
    o_00906428(c);
    if ON.load(Relaxed) && r32(reader + 4) == 0 && r32(at) > most {
        refused(|| format!("{} where {most} is the most, at {from:08x}", r32(at)));
        broken(reader);
        w32(at, 0);
    }
}
/// Number from esi to eax, both signed: (reader, place).
#[unsafe(no_mangle)]
unsafe fn f_009063e4(c: &mut Cpu) {
    let (most, least, from, reader, at) = (c.eax as i32, c.esi as i32, r32(c.esp), r32(c.esp + 4), r32(c.esp + 8));
    o_009063e4(c);
    let v = r32(at) as i32;
    if ON.load(Relaxed) && !(least..=most).contains(&v) {
        refused(|| format!("{v} outside {least} to {most}, at {from:08x}"));
        broken(reader);
        w32(at, least as u32);
    }
}
/// edi bits, esi reader; al tells whether there were enough.
#[unsafe(no_mangle)]
unsafe fn f_00466910(c: &mut Cpu) {
    if ON.load(Relaxed) && (c.edi as i32) < 0 {
        refused(|| "a negative length".into());
        broken(c.esi);
        return back(c, 0, 0);
    }
    o_00466910(c)
}
/// edi bytes, esi reader (+4 errors, +0Ch end, +10h place): (where to).
#[unsafe(no_mangle)]
unsafe fn f_0048722f(c: &mut Cpu) {
    if ON.load(Relaxed) && (c.edi as i32) < 0 {
        refused(|| "a negative length".into());
        w32(c.esi + 4, r32(c.esi + 4) | 2);
        w32(c.esi + 0x10, r32(c.esi + 0xc));
        return back(c, 0, 4);
    }
    o_0048722f(c)
}
/// Text into eax, which callers use even if there was none.
#[unsafe(no_mangle)]
unsafe fn f_0090654d(c: &mut Cpu) {
    if ON.load(Relaxed) && r32(c.esp + 4) != 0 { w8(c.eax, 0); }
    o_0090654d(c)
}

/// Numbers with a point, directions and turns that a packet holds in a few bits. Like the
/// readers above these leave the place as it was if a packet has ended before, and it
/// is used all the same: a soldier then stood at a place that is no number, and with
/// him the camera. They now give what a packet full of zeros gives, which is a number.
macro_rules! numbers { ($($new:ident $old:ident $reader:ident;)*) => { $(
    #[unsafe(no_mangle)]
    unsafe fn $new(c: &mut Cpu) {
        static ZEROS: [u32; 16] = [0; 16];
        let (before, reader, args) = (Saved::of(c), c.$reader, [r32(c.esp + 4), r32(c.esp + 8)]);
        $old(c);
        if r32(reader + 4) == 0 || !ON.load(Relaxed) { return; }
        let after = Saved::of(c);
        before.restore(c);
        w32(c.esp + 4, args[0]);
        w32(c.esp + 8, args[1]);
        let zeros = ZEROS.as_ptr() as u32;
        let mut empty = [0, 0, 0, zeros, zeros + 64, 0, zeros, 0];
        c.$reader = empty.as_mut_ptr() as u32;
        $old(c);
        after.restore(c);
        std::hint::black_box(&empty);
    }
)* } }
numbers! {
    f_00407633 o_00407633 esi;
    f_0040c6ce o_0040c6ce eax;
    f_0040db5c o_0040db5c eax;
    f_0040ebf4 o_0040ebf4 esi;
    f_00427daf o_00427daf eax;
    f_00427ebc o_00427ebc edi;
}
/// A number with a point as it is, 32 bits: (reader, place). Some of these patterns are no
/// number, and every sum with one is none either.
#[unsafe(no_mangle)]
unsafe fn f_00906378(c: &mut Cpu) {
    let at = r32(c.esp + 8);
    o_00906378(c);
    if ON.load(Relaxed) && !rf32(at).is_finite() {
        refused(|| "a number that is none".into());
        w32(at, 0);
    }
}

// ---- numbers of players and things ----

/// Player by number: (number, 16 bits), ecx the table. ffff is nobody.
#[unsafe(no_mangle)]
unsafe fn f_0071a4cb(c: &mut Cpu) {
    let n = r32(c.esp + 4) as u16;
    if ON.load(Relaxed) && n >= 16 && n != 0xffff {
        refused(|| format!("player number {n}"));
        return back(c, 0, 4);
    }
    o_0071a4cb(c)
}
/// Makes a player: (reader, number, base). One bit, then for a player of this PC
/// its place, of which there are four.
#[unsafe(no_mangle)]
unsafe fn f_0071a6a5(c: &mut Cpu) {
    if ON.load(Relaxed) {
        let reader = r32(c.esp + 4);
        let s = session();
        let guest = s != 0 && r32(s) == 0 && r32(s + 4) != 0;
        let (own, place) = ahead(c, reader, true, 32);
        let players = r32(0xcd_7f20);
        if !guest || players == 0 || own && (place >= 4 || r32(players + 0x64 + 4 * place) == 0) {
            refused(|| format!("a player at place {place}, guest: {guest}"));
            broken(reader);
            return back(c, 0, 12);
        }
        // A second thing for a player who has one, or one with a number that no player has: the
        // lists of what belongs to them then lead into each other. And places for numbers.
        let ghosts = r32(c.ecx + 0x60);
        let wanted = r32(c.esp + 8) & 0xffff;
        if ask(c, f_00680c67, [wanted, ghosts], &[]) == 0
            && (wanted >= 16 || own && r32(r32(players + 0x64 + 4 * place) + 0x1990) != 0 || !two_left(ghosts + 0x2c)) {
            refused(|| format!("a second player at place {place}, number {wanted}"));
            broken(reader);
            return back(c, 0, 12);
        }
        // With all 16 places taken the original gets no player, and uses it all the same.
        let (this, number) = (c.ecx, r32(c.esp + 8));
        if !own && (0..16).all(|n| r32(players + 0x24 + 4 * n) != 0) && ask(c, f_00680c67, [number, r32(this + 0x60)], &[]) == 0 {
            refused(|| "a player more than there are places".into());
            broken(reader);
            return back(c, 0, 12);
        }
    }
    o_0071a6a5(c)
}
/// Whether a store of numbers has two places left. The original takes the first free one without
/// a look whether there is any; to give a thing another number it needs one more for a moment.
unsafe fn two_left(store: u32) -> bool { let free = r32(store); free != 0 && r32(free) != 0 }
thread_local! {
    /// While the guard asks whether a kind exists: whether the table of classes has it.
    static LOOKED: core::cell::Cell<Option<bool>> = const { core::cell::Cell::new(None) };
}
/// The class of an object by the hash of its name. 007e5079 finds it this way and
/// then builds the object: for the guard's question it gets no class, so that
/// nothing is built (it stayed in the game's heap for ever, one per arrow).
#[unsafe(no_mangle)]
unsafe fn f_008a3bba(c: &mut Cpu) {
    o_008a3bba(c);
    if LOOKED.get().is_some() {
        // Of these two marks a class has one if its things are sent: a host asks for them, too (008c675a).
        // A thing of any other class gets nothing that could take the packet's words, and ended the game.
        LOOKED.set(Some(c.eax != 0 && r32(c.eax + 8) & 6 != 0));
        c.eax = 0;
    }
}
/// Makes an object of the world: (reader, number, base), ecx the world's list.
/// 32 bits for its kind come first.
#[unsafe(no_mangle)]
unsafe fn f_008c6fda(c: &mut Cpu) {
    let (this, reader, number) = (c.ecx, r32(c.esp + 4), r32(c.esp + 8) & 0xffff);
    let mut new = false;
    if ON.load(Relaxed) {
        let ghosts = r32(this + 0x74);
        let known = ask(c, f_00680c67, [number, ghosts], &[]);
        new = known == 0;
        let there = if known != 0 {
            ask(c, f_008c636d, [number, this], &[]) != 0
        } else if number < r32(ghosts + 0x44) {
            true // The original says no by itself.
        } else if !two_left(ghosts + 0x2c) || !two_left(this + 0x20) {
            false
        } else {
            let kind = ahead(c, reader, false, 32).1;
            // The original reads its list of kinds without looking where that ends.
            let world = r32(this + 0x70);
            let inside = kind & 0x3fff < r32(r32(world + 0xc) + 0xc);
            // Up to here the original has no way back either, and looks for it the same way.
            let place = c.esp;
            c.esp -= 4;
            w32(c.esp, kind << 18 | 1);
            let at = c.esp;
            LOOKED.set(Some(false));
            if inside { ask(c, f_007e5079, [at, 0], &[world]); }
            c.esp = place;
            LOOKED.take() == Some(true)
        };
        if !there {
            refused(|| format!("object {number} of an unknown kind, or one too many"));
            broken(reader);
            return back(c, 0, 12);
        }
    }
    o_008c6fda(c);
    if new && c.eax != 0 { undo(c, this, reader, number); }
}
/// A new thing whose start has said no is gone after this step, but the original has put it into
/// the world's list all the same, where the end of the level fell over it. It also lacks parts, so
/// that the rest of the packet cannot be read. So it is taken out again while it is still whole,
/// and the packet ends here. eax: what the packet's words go to; none then.
unsafe fn undo(c: &mut Cpu, list: u32, reader: u32, number: u32) {
    let thing = ask(c, f_008c636d, [number, list], &[]);
    if thing == 0 || r32(r32(thing + 0x124) + 0x80) & 4 == 0 { return; }
    refused(|| format!("object {number}, which could not start ({:08x}, {} projectiles)", r32(thing), r32(PROJECTILES)));
    let saved = Saved::of(c);
    push(c, 0);
    push(c, thing);
    push(c, 0x7e_6377);
    c.esi = list;
    f_008c66f4(c);
    saved.restore(c);
    broken(reader);
    c.eax = 0;
}
/// Places in each store for the bodies of projectiles: one for those that move, one for the rest.
const BODIES: u32 = 1024;
/// Makes the two stores as the program starts. The original has 192 places in each and takes one
/// without looking whether any is left. Every reader asks the store itself where it lies and how
/// big it is: [store] > +0 first place, +4 first free one, +8 how many. A place: next, last, body.
#[unsafe(no_mangle)]
unsafe fn f_00956134(c: &mut Cpu) {
    o_00956134(c);
    for store in [r32(0xcd_fc98), r32(0xce_05b8)] {
        let places = Box::leak(vec![0u32; 3 * BODIES as usize].into_boxed_slice()).as_mut_ptr() as u32;
        for n in 1..BODIES { w32(places + 12 * n, places + 12 * (n - 1)); }
        w32(store, places);
        w32(store + 4, places + 12 * (BODIES - 1));
        w32(store + 8, BODIES);
    }
}
/// A projectile comes to rest. While all that move are gone through, it is noted in a list with
/// 192 places. One too many stays among those that move, and is asked again in the next step.
#[unsafe(no_mangle)]
unsafe fn f_0086a214(c: &mut Cpu) {
    let list = r32(0xce_0ed8);
    if list != 0 && r32(list + 4) >= 192 { c.esp += 4; } else { o_0086a214(c) }
}
/// How many projectiles there are.
const PROJECTILES: u32 = 0xa4_6908;
/// A projectile starts. The original says no while 192 are there. A host then has none and tells
/// nobody. A guest has more than his host, as those that the host has ended stay for a moment. He
/// said no to one that the host had sent: it was read without its body, everything behind it in the
/// packet was wrong, and he lost the connection. So a guest takes as many as the host sends.
#[unsafe(no_mangle)]
unsafe fn f_00802dd2(c: &mut Cpu) {
    const MOST: u32 = 0xbf;
    // Counted off once too often it is below 0, which the original takes for far too many: no shot
    // would fly any more in this level.
    if r32(PROJECTILES) as i32 <= -1 { w32(PROJECTILES, 0); }
    let (there, session) = (r32(PROJECTILES), session());
    if there <= MOST || there >= BODIES - 8 || session == 0 || r32(session) != 0 || r32(session + 4) == 0 { return o_00802dd2(c); }
    w32(PROJECTILES, MOST);
    o_00802dd2(c);
    w32(PROJECTILES, there + r32(PROJECTILES) - MOST);
}
/// Chooses who makes a thing: (reader, number, base), ecx the list: +0Ch, count at +10h.
#[unsafe(no_mangle)]
unsafe fn f_006807e7(c: &mut Cpu) {
    if ON.load(Relaxed) {
        let (reader, count) = (r32(c.esp + 4), r32(c.ecx + 0x10));
        let which = ahead(c, reader, false, 3).1;
        if which >= count {
            refused(|| format!("a thing of kind {which} of {count}"));
            broken(reader);
            return back(c, 0, 12);
        }
    }
    o_006807e7(c)
}
/// Things that the host made, changed or removed: edi reader. A host has none to
/// take from anybody; the original does not ask.
#[unsafe(no_mangle)]
unsafe fn f_004934f1(c: &mut Cpu) {
    let reader = c.edi;
    if ON.load(Relaxed) && hosting() && ahead(c, reader, true, 0).0 {
        refused(|| "changes to the world from a guest".into());
        broken(reader);
        return back(c, 0, 0);
    }
    o_004934f1(c)
}
/// Reads one of a body's animations: eax reader, ecx where to. Its number is a
/// local variable of the only caller (008f721c), which counts it up while the
/// packet says so.
#[unsafe(no_mangle)]
unsafe fn f_0087e484(c: &mut Cpu) {
    if ON.load(Relaxed) && r32(c.esp) == 0x8f_742d && r32(c.esp + 4 + 0x14) >= 0x200 {
        refused(|| "more than 512 animations of a body".into());
        broken(c.eax);
        c.esp += 4;
        return;
    }
    o_0087e484(c)
}

/// Which of its eight remembered states a thing has got, by its address.
static STATES: std::sync::Mutex<std::collections::BTreeMap<u32, u8>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
/// A new thing in eax: (list, number, kind). It has no states yet, whatever was at
/// its address before.
#[unsafe(no_mangle)]
unsafe fn f_00681730(c: &mut Cpu) {
    STATES.lock().unwrap().remove(&c.eax);
    o_00681730(c)
}
/// Remembers a thing's present state as number 0 to 7: (number), ecx the thing.
#[unsafe(no_mangle)]
unsafe fn f_00681388(c: &mut Cpu) {
    *STATES.lock().unwrap().entry(c.ecx).or_default() |= 1 << (r32(c.esp + 4) & 7);
    o_00681388(c)
}
/// Reads a thing's state as the difference to a remembered one: (reader, _, number),
/// eax the thing. The number has a sign, -1 is none; the original takes -8 to -2 too
/// and reads in front of the eight, and numbers it was never sent, where there is
/// anything. A soldier then got a team from there and ended the game (00730313).
#[unsafe(no_mangle)]
unsafe fn f_006813c2(c: &mut Cpu) {
    let (thing, reader, number) = (c.eax, r32(c.esp + 4), r32(c.esp + 12) as i32);
    if ON.load(Relaxed) && number != -1 {
        let known = STATES.lock().unwrap().get(&thing).copied().unwrap_or(0);
        if !(0..8).contains(&number) || known >> number & 1 == 0 {
            refused(|| format!("a difference to state {number}, which there is not ({known:08b})"));
            broken(reader);
            return back(c, 0, 12);
        }
    }
    o_006813c2(c)
}
/// Gives a creature (eax) what a packet says about it (edi): +8 its team, a place in
/// several tables. A packet can hold 0 to 32.
#[unsafe(no_mangle)]
unsafe fn f_00849551(c: &mut Cpu) {
    let (team, now) = (r32(c.edi + 8), r32(c.eax + 0x1b4));
    if ON.load(Relaxed) && team > 0x20 && team != now {
        refused(|| format!("team {team}"));
        w32(c.edi + 8, now);
    }
    o_00849551(c)
}

// ---- messages ----

/// Who sends a message, by its number. Names in the original: EID_...
const FROM_GUESTS: [u32; 11] = [1, 4, 6, 9, 0xb, 0x10, 0x12, 0x16, 0x1b, 0x1d, 0x21];
/// Both sides send 1, 4 and 1Bh: the buttons to press, by a host (008b584f), and how
/// that went, by a guest (008b56aa, 008b577c).
const FROM_GUESTS_ONLY: [u32; 8] = [6, 9, 0xb, 0x10, 0x12, 0x16, 0x1d, 0x21];
/// Makes an empty message by number: eax the table, ecx place of the number.
#[unsafe(no_mangle)]
unsafe fn f_004915e0(c: &mut Cpu) {
    let number = r32(c.ecx);
    let host = hosting();
    if ON.load(Relaxed) && if host { !FROM_GUESTS.contains(&number) } else { FROM_GUESTS_ONLY.contains(&number) } {
        refused(|| format!("message {number:x} from a {}", if host { "guest" } else { "host" }));
        return back(c, 0, 0);
    }
    o_004915e0(c)
}
/// Part of a longer text: ecx the message, (connection, _). +8 up to 32 bytes,
/// +28h bits in all if it is the first part, +2Ch bytes of this part. The place
/// they go to (+8 the text, +0CCh its bytes, +0D0h how many are there) has 0C0h.
#[unsafe(no_mangle)]
unsafe fn f_0068047a(c: &mut Cpu) {
    if ON.load(Relaxed) {
        let (total, size) = (r32(c.ecx + 0x28), r32(c.ecx + 0x2c));
        let blocks = r32(r32(r32(r32(r32(c.esp + 4) + 4)) + 0x34));
        let now = r32(blocks + 0x18);
        let (have, bytes) = if total != 0 { (0, total.div_ceil(8)) } else if now != 0 { (r32(now + 0xd0), r32(now + 0xcc)) } else { (0, 0) };
        let room = total == 0 || now == 0 && r32(blocks) != 0 && r32(blocks + 8) < 0x21;
        if !room || size == 0 || size > 0x20 || bytes > 0xc0 || have > bytes || size > bytes - have {
            refused(|| format!("{size} bytes of a text that has {have} of {bytes}"));
            drop_connection(c);
            return back(c, 0, 8);
        }
    }
    o_0068047a(c)
}
/// Lightning: ecx the message, (reader). +34h a count of 32 bits, +8 its targets:
/// there is room for 22.
#[unsafe(no_mangle)]
unsafe fn f_0071b233(c: &mut Cpu) {
    if ON.load(Relaxed) {
        let reader = r32(c.esp + 4);
        let count = ahead(c, reader, false, 32).1;
        if count > 22 {
            refused(|| format!("lightning with {count} targets"));
            broken(reader);
            return back(c, 0, 4);
        }
    }
    o_0071b233(c)
}
/// The level to load: ecx the message, (reader). Its name becomes part of a path.
#[unsafe(no_mangle)]
unsafe fn f_0071b0a0(c: &mut Cpu) {
    let (this, reader) = (c.ecx, r32(c.esp + 4));
    o_0071b0a0(c);
    if !ON.load(Relaxed) || c.eax as u8 == 0 { return; }
    let name = (0..0x20).map(|i| r8(this + 8 + i)).take_while(|&b| b != 0);
    if !name.clone().all(|b| b.is_ascii_alphanumeric() || b"_'- ".contains(&b)) || name.count() == 0x20 {
        refused(|| "a level's name that is none".into());
        broken(reader);
        c.eax = 0;
        return;
    }
    // The original loads whatever is named, and ends for a level that is not there.
    if let Some(why) = no_level(this + 8, r32(this + 0x34)) {
        refused(|| why.into());
        broken(reader);
        c.eax = 0;
    }
}
/// Why the level with this name cannot be loaded in this mode, by the game's own lists
/// (level_info.dat) and its files. Without a list everything is let through. For a mode
/// that the level does not have the original reads animations beyond their end (004b2330).
unsafe fn no_level(name: u32, mode: u32) -> Option<&'static str> {
    let text = |at: u32| (0..0x20).map(move |i| r8(at + i)).take_while(|&b| b != 0).map(char::from).collect::<String>();
    let all = r32(0xcd_7fdc);
    if all == 0 { return None; }
    let list = all + 8;
    let (levels, count, modes, kinds) = (r32(list + 0x4c), r32(list + 0x50), r32(list + 0x58), r32(list + 0x5c));
    if levels == 0 || count == 0 { return None; }
    let name = text(name);
    // The campaign writes one of them with a capital letter, the list does not.
    let Some(level) = (0..count).map(|n| levels + n * 0x30).find(|&l| text(l).eq_ignore_ascii_case(&name)) else { return Some("a level that the game does not have") };
    if ["BIN", "PAK"].iter().any(|kind| !std::path::Path::new(&format!("Levels/{name}.{kind}")).exists()) { return Some("a level without its files"); }
    let has = match MISSIONS.iter().find(|m| m.0 == mode) {
        Some((_, missions)) => missions.contains(&name.to_ascii_lowercase().as_str()),
        // The modes of a level are bits, in the order of the list of modes.
        None => modes == 0 || (0..kinds.min(32)).any(|n| r32(modes + n * 0xc) == mode && r32(level + 0x2c) >> n & 1 != 0),
    };
    (!has).then_some("a level in a mode that it does not have")
}
/// The two campaigns, "goodcampaign" and "evilcampaign", stand in the list of modes, but
/// not with the levels: their missions, as 00746900 and 0074675d put them together.
const MISSIONS: [(u32, &[&str]); 2] = [
    (0x101d_0faf, &["helm'sdeep", "isengard", "moria", "osgiliath", "minastirith", "pelennorfields", "minas_morgul", "blackgates"]),
    (0x179a_06db, &["mount_doom", "osgiliath", "minastirith_top", "moria", "weathertop", "rivendell", "shire"]),
];


/// Ends the connection a message came from, as the original does it for a full game.
unsafe fn drop_connection(c: &mut Cpu) {
    let connection = r32(c.esp + 4);
    ask(c, f_0068095b, [r32(connection + 4), 0], &[0]);
}
/// Whether the message in ecx may go on: (connection, _). `player` is its number
/// for the player it is about, who has to exist, and at a host to be the sender's.
unsafe fn about(c: &mut Cpu, what: &str, player: u32, hud: bool) -> bool {
    if !ON.load(Relaxed) { return true; }
    let connection = r32(c.esp + 4);
    let p = ask(c, f_007e93de, [0, 0], &[player]);
    if p == 0 || hud && r32(p + 0x84) == 0 {
        // Not a reason to end the connection: he may just have left.
        refused(|| format!("{what} for player {player}, who is not here"));
        return false;
    }
    if hosting() && ask(c, f_007f4f33, [p, 0], &[]) != r32(connection) {
        refused(|| format!("{what} for player {player}, from somebody else"));
        return false;
    }
    true
}
/// `world`: whether the original goes on to use the level's world without a look
/// whether there is one. Between two levels there is none.
macro_rules! message {
    ($(#[$doc:meta])* $new:ident, $old:ident, $what:literal, $player:expr, $hud:literal, $world:expr) => {
        $(#[$doc])*
        #[unsafe(no_mangle)]
        unsafe fn $new(c: &mut Cpu) {
            let player: unsafe fn(u32) -> u32 = $player;
            let player = player(c.ecx);
            let world: unsafe fn(u32) -> bool = $world;
            if ON.load(Relaxed) && world(c.ecx) && r32(0xcd_7f88) == 0 {
                refused(|| concat!($what, " without a level").into());
                return back(c, 0, 8);
            }
            if about(c, $what, player, $hud) { $old(c) } else { back(c, 0, 8) }
        }
    };
}
message!(f_008c79d6, o_008c79d6, "a wish to spawn", |m| r32(m + 0x1c), false, |_| true);
message!(f_008c7979, o_008c7979, "a hero", |m| r32(m + 8), false, |m| r8(m + 0xc) == 0);
message!(f_008c794b, o_008c794b, "a change of sides", |m| r32(m + 8), false, |_| false);
message!(f_008c79b3, o_008c79b3, "a wish not to spawn", |m| r32(m + 8), false, |_| true);
message!(f_008c7ac4, o_008c7ac4, "a place to spawn", |m| r32(m + 0xc), true, |_| true);
message!(f_008c813b, o_008c813b, "a side", |m| r32(m + 8) & 0xffff, true, |_| false);
/// A state of the HUD: +8 whose, +0Ch which, 0 to 8. The host tells all the others, in
/// 4 bits: with 9 to 15 one guest would end everybody else's connection.
#[unsafe(no_mangle)]
unsafe fn f_008c811e(c: &mut Cpu) {
    let (player, state) = (r32(c.ecx + 8) & 0xffff, r32(c.ecx + 0xc));
    let known = !ON.load(Relaxed) || state <= 8;
    if !known { refused(|| format!("state {state} of the HUD")); }
    // State 0 also takes the player out of his team, in the level's world.
    if ON.load(Relaxed) && state == 0 && r32(0xcd_7f88) == 0 {
        refused(|| "a state of the HUD without a level".into());
        return back(c, 0, 8);
    }
    if known && about(c, "a state of the HUD", player, true) { o_008c811e(c) } else { back(c, 0, 8) }
}
/// Buttons to press: +8 the player, +0Ch of how many kinds, +10h how many. A guest
/// writes that many into 8 places (008b584f), each chosen by a remainder of the kinds
/// from a table. Seen in the game's scripts: 4 or 1 kinds, 0 to 3 buttons.
#[unsafe(no_mangle)]
unsafe fn f_0071ac79(c: &mut Cpu) {
    if ON.load(Relaxed) {
        let (kinds, count) = (r32(c.ecx + 0xc) as i32, r32(c.ecx + 0x10));
        if !hosting() && (kinds < 0 || count > 8) {
            refused(|| format!("{count} buttons of {kinds} kinds"));
            return back(c, 0, 8);
        }
        let p = ask(c, f_007e93de, [0, 0], &[r32(c.ecx + 8)]);
        if p != 0 && r32(p + 0x84) == 0 {
            refused(|| "buttons for a player without a HUD".into());
            return back(c, 0, 8);
        }
    }
    o_0071ac79(c)
}
/// The next player to watch: +8 who watches, +0Ch which way. The original adds
/// the latter to a place in a table before it takes the remainder of 16.
#[unsafe(no_mangle)]
unsafe fn f_008c803a(c: &mut Cpu) {
    let (player, way) = (r32(c.ecx + 8) & 0xffff, r32(c.ecx + 0xc) as i32);
    let known = !ON.load(Relaxed) || (-1..=1).contains(&way);
    if !known { refused(|| format!("a step of {way} players")); }
    if known && about(c, "a player to watch", player, true) { o_008c803a(c) } else { back(c, 0, 8) }
}
/// A guest asks for a player: (connection, _). The original makes one for each time he
/// asks, so that one guest could take all places of a match.
#[unsafe(no_mangle)]
unsafe fn f_0071ad05(c: &mut Cpu) {
    let (connection, players) = (r32(r32(c.esp + 4)), r32(0xcd_7f20));
    if ON.load(Relaxed) && hosting() { back_again(c, connection); }
    if ON.load(Relaxed) && players != 0 {
        for n in 0..16 {
            let p = r32(players + 0x24 + 4 * n);
            if p != 0 && ask(c, f_007f4f33, [p, 0], &[]) == connection {
                refused(|| "a second player for the same guest".into());
                return back(c, 0, 8);
            }
        }
    }
    o_0071ad05(c)
}
/// Text by number: esi the table, +4 its entries; (number). While a level changes there
/// are none, and the original's search ends the game then.
#[unsafe(no_mangle)]
unsafe fn f_004210f6(c: &mut Cpu) {
    if ON.load(Relaxed) && r32(c.esi + 4) == 0 { return back(c, 0, 4); }
    o_004210f6(c)
}
/// Whether all local players have a HUD to write to, with this `part` of it: both come and
/// go with a level. The original looks for them in message 15h only (008c8158).
unsafe fn huds(part: u32) -> bool {
    let players = r32(0xcd_7f20);
    !ON.load(Relaxed) || players != 0 && (0..4).map(|n| r32(players + 0x64 + 4 * n)).all(|p| p == 0 || r32(p + 0x84) != 0 && r32(r32(p + 0x84) + part) != 0)
}
/// Text for the local players, from the host.
#[unsafe(no_mangle)]
unsafe fn f_008c8280(c: &mut Cpu) {
    if huds(0x10) { return o_008c8280(c); }
    refused(|| "a text for a player without a HUD".into());
    back(c, 0, 8)
}
/// The same with another part of the HUD.
#[unsafe(no_mangle)]
unsafe fn f_008c7cac(c: &mut Cpu) {
    if huds(0x18) { return o_008c7cac(c); }
    refused(|| "a line for a player without a HUD".into());
    back(c, 0, 8)
}
/// Somebody whose game has crashed and who is back at once: they have a new connection
/// now, but the host keeps their old one for 15 s more, and with it their player. In a
/// campaign for two they would read "This game is full." So the players of every other
/// connection from the same address go first, in the way of the original when it notices
/// that a connection is dead (0071cef7). The old connection itself then ends as ever.
unsafe fn back_again(c: &mut Cpu, connection: u32) {
    let from = address(connection);
    if from == (0, 0) { return; }
    for old in (0..16).filter(|&n| n != connection && address(n) == from) {
        ask(c, f_0071aa28, [r32(session()) + 0xa0, 0], &[old]);
    }
}
/// The address of a guest by the number of their connection. From the server's entry for
/// them (+10h) it is the way of 0071cf53 to the connection.
unsafe fn address(connection: u32) -> (u32, u32) {
    let entry = if connection < 16 { r32(r32(session()) + 0x10 + 4 * connection) } else { 0 };
    sender([4, 0, 0x60].iter().fold(entry, |at, step| if at == 0 { 0 } else { r32(at + step) }))
}
/// Whether a level that the host has named does not run yet, and how far it is.
static LOADS: AtomicU32 = AtomicU32::new(0);
const NAMED: u32 = 1;
const BEGUN: u32 = 2;
/// Loads a level because the host says so: (connection, _). The original begins at once,
/// whatever it is doing, and while it still reads another level that ends the guest's
/// game. So nothing happens then. Nobody is lost by it: a host of the original names none
/// to a guest who loads (0071be1e), and once the guest is there he compares the levels
/// himself and names the right one again (0071ba31).
#[unsafe(no_mangle)]
unsafe fn f_0071b124(c: &mut Cpu) {
    if ON.load(Relaxed) && LOADS.load(Relaxed) != 0 {
        refused(|| "a level while another one loads".into());
        return back(c, 0, 8);
    }
    LOADS.store(NAMED, Relaxed);
    o_0071b124(c)
}
/// Once per step: whether that level runs, by the game's active states.
pub unsafe fn level(states: unsafe fn() -> Vec<String>) {
    let loads = LOADS.load(Relaxed);
    if loads == 0 { return; }
    let states = states();
    let is = |name: &str| states.iter().any(|s| s == name);
    let left = session() == 0 || r32(session() + 4) == 0;
    if left || loads == BEGUN && is("GuestPlays") { LOADS.store(0, Relaxed); }
    else if is("GameLoad") { LOADS.store(BEGUN, Relaxed); }
}

// ---- what broken movements lead to ----

/// Puts together a pose from others: (the list of steps, _, _), eax the mixture: +4 its
/// own number, +0D8h how many poses, from +18h on 18h bytes for each: share, +4 +8 shares
/// of single bones, +0Ch its number. A packet may say that there is no animation for one,
/// -1. The original looks for that only if there is a single one; else it takes for the
/// pose's address what lies in the memory there. Such a one counts for nothing now, and
/// if there is no other, the creature stands as its model does.
#[unsafe(no_mangle)]
unsafe fn f_00884019(c: &mut Cpu) {
    let (steps, mix) = (r32(c.esp + 4), c.eax);
    let count = u32::from(r8(mix + 0xd8));
    let part = |n: u32| mix + 0x18 + 0x18 * n;
    let number = |n: u32| r32(part(n) + 0xc) as i32;
    if count == 1 || count > 8 || count > 0 && (0..count).all(|n| number(n) >= 0) || !ON.load(Relaxed) { return o_00884019(c); }
    refused(|| "a mixture with a pose that there is not".into());
    // +14h of a model: how it stands. The original takes the address from here at once.
    let stands = [0, r32(r32(mix + 0xf0) + 0x14)];
    let own = steps + 0x4014 + 4 * r32(mix + 4);
    let before = r32(own);
    w32(own, stands.as_ptr() as u32);
    if count == 0 { w8(mix + 0xd8, 1); w32(part(0) + 0xc, !0); }
    for n in (0..count.max(1)).filter(|&n| number(n) < 0) {
        for at in [0, 4, 8] { w32(part(n) + at, 0); }
        w32(part(n) + 0xc, r32(mix + 4));
    }
    let single = r8(mix + 0xd8) == 1;
    // A second one without a share, as a single one goes another way.
    if single { for at in (0..0x18).step_by(4) { w32(part(1) + at, r32(part(0) + at)); } w8(mix + 0xd8, 2); }
    o_00884019(c);
    if r32(own) == stands.as_ptr() as u32 { w32(own, before); }
}

/// How many corners the outline below has so far.
static CORNERS: AtomicU32 = AtomicU32::new(0);
/// The outline of eight points on the ground that the camera sees, for the grass: (where to, how
/// many). There is room for eight. The original goes from corner to corner until it is back
/// at the first one, which it never is if a point is no number.
#[unsafe(no_mangle)]
unsafe fn f_007186c1(c: &mut Cpu) {
    CORNERS.store(1, Relaxed);
    o_007186c1(c)
}
/// Its next corner, -1 if there is none, which ends it just as the first one does.
#[unsafe(no_mangle)]
unsafe fn f_00718543(c: &mut Cpu) {
    if CORNERS.fetch_add(1, Relaxed) >= 8 && ON.load(Relaxed) { return back(c, !0, 0); }
    o_00718543(c)
}

/// A projectile that sticks in something moves with it: (projectile, where, how far up). It gives
/// its new place to what draws it (+128h), and the original does not ask whether there
/// is any. Without it goes as one that sticks in nothing.
#[unsafe(no_mangle)]
unsafe fn f_007ff591(c: &mut Cpu) {
    static NOTHING: u32 = 0;
    if ON.load(Relaxed) && r32(r32(c.esp + 4) + 0x128) == 0 {
        refused(|| "a projectile without a body in something".into());
        w32(c.esp + 12, &raw const NOTHING as u32);
    }
    o_007ff591(c)
}

/// Movements that go over into each other, one step on: eax the list, 18h bytes for each with
/// its number first, how many at +60h. For each the original's only caller then looks
/// into a table, also for the number -1, which a packet may hold for "none".
#[unsafe(no_mangle)]
unsafe fn f_0087c499(c: &mut Cpu) {
    let list = c.eax;
    o_0087c499(c);
    let count = r32(list + 0x60);
    if !ON.load(Relaxed) || count > 4 || (0..count).all(|n| r32(list + 0x18 * n) as i32 >= 0) { return; }
    refused(|| "a movement that there is not".into());
    let mut left = 0;
    for n in (0..count).filter(|&n| r32(list + 0x18 * n) as i32 >= 0).collect::<Vec<_>>() {
        for at in (0..0x18).step_by(4) { w32(list + 0x18 * left + at, r32(list + 0x18 * n + at)); }
        left += 1;
    }
    w32(list + 0x60, left);
}

/// A movement by its number: (number, 16 bits). +4 its parts, 38h bytes for each, +8 how
/// many. Some have none. A packet that names a part of such a one is broken (009063e4 above
/// says so), but its reader (0087c8d2) looks at the part before it asks. It gets an empty one.
#[unsafe(no_mangle)]
unsafe fn f_0040520d(c: &mut Cpu) {
    let from = r32(c.esp);
    o_0040520d(c);
    if from != 0x87_c953 || !ON.load(Relaxed) || c.eax != 0 && r32(c.eax + 8) != 0 && r32(c.eax + 4) != 0 { return; }
    static PART: [u32; 14] = [0; 14];
    static NONE: [AtomicU32; 8] = [const { AtomicU32::new(0) }; 8];
    NONE[1].store(PART.as_ptr() as u32, Relaxed);
    c.eax = NONE.as_ptr() as u32;
}

/// Takes a player out of the table of all players: (table), eax the player. A packet may name
/// a number that nobody has; only the original's lines after this one ask for that.
#[unsafe(no_mangle)]
unsafe fn f_0071a511(c: &mut Cpu) {
    if ON.load(Relaxed) && c.eax == 0 {
        refused(|| "the end of a player who is not here".into());
        return back(c, 0, 4);
    }
    o_0071a511(c)
}

/// Gives a player (eax) an army (edi), a place in several tables like that of a creature above.
#[unsafe(no_mangle)]
unsafe fn f_007f5252(c: &mut Cpu) {
    let army = c.edi;
    if ON.load(Relaxed) && army > 0x20 && army != r32(c.eax + 0x1ca0) {
        refused(|| format!("a player in army {army}"));
        return back(c, 0, 0);
    }
    o_007f5252(c)
}

/// Lets a creature (edi) move in another way: (its name, _, _, _, _). The original
/// looks the name up and uses what it finds, also if that is nothing.
#[unsafe(no_mangle)]
unsafe fn f_0082591f(c: &mut Cpu) {
    let name = r32(c.esp + 4);
    if ON.load(Relaxed) && ask(c, f_00824223, [0, name], &[]) == 0 {
        refused(|| "a way to move that there is not".into());
        return back(c, 0, 20);
    }
    o_0082591f(c)
}

/// An object by its handle: eax its address. The upper 14 bits are a place in one of the world's
/// two tables, the rest has to stand in that place, or there is no such object any more.
/// Whatever a packet leaves in a handle, a place behind the tables is none.
#[unsafe(no_mangle)]
unsafe fn f_008a3b26(c: &mut Cpu) {
    /// Places in the table of all that comes and goes, as in Conquest.txt.
    const COMES_AND_GOES: u32 = 4096;
    // Where a carried thing has been brought (007f42f9): a place in a list by its number from a packet,
    // ecx. edx is the list's own start, esi still what the two were asked with that know the lists.
    if r32(c.esp) == 0x7f_4425 && ON.load(Relaxed) {
        let known = [f_0041fe1f as unsafe fn(&mut Cpu), f_0041fdf4].into_iter().any(|f| {
            let list = ask(c, f, [0, 0], &[]);
            list + u32::from(r16(list + 2)) == c.edx && c.ecx < u32::from(r16(list))
        });
        if !known {
            refused(|| format!("goal {}", c.ecx));
            return back(c, 0, 0);
        }
    }
    let (handle, world) = (r32(c.eax), r32(0xcd_7e2c));
    // At the end of a level the second table goes, but not the number of its places.
    let places = if handle & 0x3_ffff == 1 {
        if world == 0 || r32(world + 0x274) == 0 { 0 } else { r32(world + 0x278) }
    } else if world == 0 || r32(world + 0x270) == 0 { 0 } else { COMES_AND_GOES };
    if handle >> 18 >= places && handle != r32(0xcd_82f8) && ON.load(Relaxed) {
        refused(|| format!("object {handle:08x}"));
        return back(c, 0, 0);
    }
    o_008a3b26(c)
}

/// A guest sets its clock by the host's: ecx > +4 what the last packet said, +9Dh of it whether
/// that is new. A packet can say -1 steps per second, as between two matches; the original
/// then divides by the length of a step, which is 0.
#[unsafe(no_mangle)]
unsafe fn f_0071a200(c: &mut Cpu) {
    let told = r32(c.ecx + 4);
    if ON.load(Relaxed) && r32(0xa3_e83c) as i32 <= 0 && r8(told + 0x9d) != 0 && r8(c.ecx + 8) == 0 {
        refused(|| "the time of a match that does not run".into());
        w8(told + 0x9d, 0);
    }
    o_0071a200(c)
}

/// Shows which class is chosen: (the choice), +64h the list of its classes. The original looks at the
/// first one before it asks whether there is any, and there is none if a packet has
/// changed what the player may be.
#[unsafe(no_mangle)]
unsafe fn f_0073942d(c: &mut Cpu) {
    let choice = r32(c.esp + 4);
    let list = choice + 0x64;
    if ON.load(Relaxed) && r32(list) == list && r8(choice + 0x122) != 0 && r8(choice + 0x123) == 0 {
        refused(|| "a choice between no classes".into());
        return back(c, 0, 4);
    }
    o_0073942d(c)
}

/// The HUD's places for the army of the creature that its player moves: eax the HUD, +68h that
/// creature. Only three armies have a list of places, 0 to 2.
#[unsafe(no_mangle)]
unsafe fn f_007302de(c: &mut Cpu) {
    if ON.load(Relaxed) {
        let creature = ask(c, f_008a3b26, [c.eax + 0x68, 0], &[]);
        if creature != 0 && r32(creature + 0x1b4) > 2 && is_creature(c, creature) {
            refused(|| format!("places of army {}", r32(creature + 0x1b4)));
            return back(c, 0, 0);
        }
    }
    o_007302de(c)
}
/// Whether an object is a creature: 0042c0f1 has it in esi.
unsafe fn is_creature(c: &mut Cpu, object: u32) -> bool {
    let esi = core::mem::replace(&mut c.esi, object);
    let r = ask(c, f_0042c0f1, [0, 0], &[]);
    c.esi = esi;
    r != 0
}

/// The army of the player of a HUD (eax). The big map (008ca2a8 and 008ca50b) goes through the
/// places of that army, and the list of points (008c90ef) counts in two places on the stack.
#[unsafe(no_mangle)]
unsafe fn f_00744054(c: &mut Cpu) {
    let from = r32(c.esp);
    o_00744054(c);
    if ON.load(Relaxed) && c.eax > 2 && matches!(from, 0x8c_a315 | 0x8c_a56e | 0x8c_9237) {
        refused(|| format!("a map of army {}", c.eax));
        c.eax = 0;
    }
}

/// Fixes a thing to a creature: (creature, thing, bone of the creature, bone of the thing, _).
/// -1 is none. A packet may say up to 255, whatever the model has.
#[unsafe(no_mangle)]
unsafe fn f_0084d93a(c: &mut Cpu) {
    if ON.load(Relaxed) {
        // A thing on itself, or on what is fixed to it: drawing it would never end. +11Ch: on what.
        let (thing, mut on) = (r32(c.esp + 8), r32(c.esp + 4));
        for _ in 0..32 {
            if thing == 0 || on == 0 { break; }
            if on == thing {
                refused(|| "a thing fixed to itself".into());
                return back(c, 0, 20);
            }
            on = ask(c, f_008a3b26, [on + 0x11c, 0], &[]);
        }
        for (whose, bone) in [(4, 12), (8, 16)] {
            let (object, number) = (r32(c.esp + whose), r32(c.esp + bone));
            if number == !0 || bones(object).is_none_or(|most| number < most) { continue; }
            refused(|| format!("bone {number}"));
            w32(c.esp + bone, !0);
        }
    }
    o_0084d93a(c)
}
/// How many bones an object's model has: +128h what draws it, of the kind 5 if it has bones,
/// +1A0h of that its model, +0D0h what it was made from. None if that cannot be told.
unsafe fn bones(object: u32) -> Option<u32> {
    let drawn = if object == 0 { 0 } else { r32(object + 0x128) };
    if drawn == 0 || r32(drawn + 0x98) != 5 { return None; }
    let model = r32(drawn + 0x1a0);
    let from = if model == 0 { 0 } else { r32(model + 0xd0) };
    (from != 0).then(|| r32(from + 0x94))
}

/// The creature that a player moves (edi) stops. Not all who say so (008def20) ask whether
/// the player has any; a packet may just have taken it away.
#[unsafe(no_mangle)]
unsafe fn f_00824579(c: &mut Cpu) {
    if ON.load(Relaxed) && c.edi == 0 {
        refused(|| "a player without a body stops".into());
        return back(c, 0, 0);
    }
    o_00824579(c)
}

/// Makes, changes or removes one thing: (all things, _), eax the reader. 3 bits for what is done,
/// 0 is to remove, then 16 for the thing's number, then one whether it is new. The original
/// - does not notice the end of the packet here, and goes on as often as the packet has said,
/// - gives things that wait for their end 128 numbers of their own, from +44h of the table on, which
///   no host ever names: with them the list of those that wait (008c6d79) grew without end,
/// - lets the one who has made a thing (+44h) read and remove it, without a look whether there is any.
#[unsafe(no_mangle)]
unsafe fn f_00492c9e(c: &mut Cpu) {
    let (reader, all) = (c.eax, r32(c.esp + 4));
    if ON.load(Relaxed) && r32(reader + 4) == 0 {
        // The same sum as in 00466910.
        let [end, end_bit, at, bit] = [0x10, 0x14, 0x18, 0x1c].map(|n| r32(reader + n));
        let left = (end.wrapping_sub(at).wrapping_mul(8)).wrapping_add(end_bit).wrapping_sub(bit) as i32;
        let next = if left < 19 { 0 } else { ahead(c, reader, false, 19).1 };
        let (what, number, things) = (next & 7, next >> 3, r32(all + 4));
        let own = r32(things + 0x44);
        let nobodys = left >= 19 && {
            let thing = ask(c, f_00680c67, [number, things], &[]);
            thing != 0 && r32(thing + 0x44) == 0
                && (what == 0 || what > 1 && left >= 20 && ahead(c, reader, false, 20).1 >> 19 == 0)
        };
        if left < 19 || (own..own + 0x80).contains(&number) || nobodys {
            refused(|| format!("thing {number}, to do {what}, {left} bits left"));
            broken(reader);
            return back(c, 0, 8);
        }
    }
    o_00492c9e(c)
}
/// Takes a thing out of the world's list: (number), ecx the list, +74h all things. One whose end has
/// to wait (flag 400h) gets one of 128 numbers. The original does not look whether that is still
/// in use; then one thing stands in the list of those that wait twice, and is removed twice.
#[unsafe(no_mangle)]
unsafe fn f_008c6d79(c: &mut Cpu) {
    if ON.load(Relaxed) {
        let (number, things) = (r32(c.esp + 4) & 0xffff, r32(c.ecx + 0x74));
        let thing = ask(c, f_00680c67, [number, things], &[]);
        if thing == 0 {
            refused(|| format!("the end of thing {number}, which there is not"));
            return back(c, 0, 4);
        }
        if r32(thing + 0x54) & 0x400 != 0 {
            let next = (r32(things + 0x44) + (r32(things + 0x4c) & 0x7f)) & 0xffff;
            if ask(c, f_00680c67, [next, things], &[]) != 0 {
                refused(|| "more things that wait for their end than there are numbers".into());
                w32(thing + 0x54, r32(thing + 0x54) & !0x400);
            }
        }
    }
    o_008c6d79(c)
}

/// A body (esi) goes on in another way, number edi: standing, falling and so on. +0Ch > +8 all six of
/// them; not every body has each, and a packet may name any.
#[unsafe(no_mangle)]
unsafe fn f_0040dd97(c: &mut Cpu) {
    if ON.load(Relaxed) && (c.edi > 5 || r32(r32(c.esi + 0xc) + 8 + 4 * c.edi) == 0) {
        refused(|| format!("a body that goes on as {}", c.edi));
        return back(c, 0, 8);
    }
    o_0040dd97(c)
}

/// A player gets another body: (player, body, what it rides on). +1C94h and +1C98h are those
/// until now, +1C9Ch what moves them, which the original uses without a look, as it does a
/// body for one who rides.
#[unsafe(no_mangle)]
unsafe fn f_008dedfc(c: &mut Cpu) {
    let [player, body, mount] = [4, 8, 12].map(|at| r32(c.esp + at));
    if ON.load(Relaxed) && player != 0 {
        let same = ask(c, f_00414d8a, [player + 0x1c94, 0], &[]) == body && ask(c, f_00414d8a, [player + 0x1c98, 0], &[]) == mount;
        if !same && (body == 0 && mount != 0 || ask(c, f_008a3b26, [player + 0x1c9c, 0], &[]) == 0) {
            refused(|| "a body for a player who cannot move it".into());
            return back(c, 0, 0);
        }
    }
    o_008dedfc(c)
}

/// A body (esi) gets what it can do: +5B0h six ways to go on, +700h (F0h bytes for each of two steps)
/// in which it is, which a packet may have said while there was none like that.
#[unsafe(no_mangle)]
unsafe fn f_0086e78f(c: &mut Cpu) {
    let at = (c.esi + 0x700).wrapping_add(r32(0xcd_7ec4).wrapping_mul(0xf0));
    let (all, now) = (r32(c.esi + 0x5b0), r32(at));
    if ON.load(Relaxed) && all != 0 && (now > 5 || r32(all + 4 * now) == 0) {
        refused(|| format!("a new body that goes on as {now}"));
        w32(at, 0);
    }
    o_0086e78f(c)
}

/// A line for the HUD: (its part, _, _, _, _, _), +37F4h the free places, of which there are 32.
/// The original does not ask whether one is left.
#[unsafe(no_mangle)]
unsafe fn f_0073176c(c: &mut Cpu) {
    let part = r32(c.esp + 4);
    if ON.load(Relaxed) && (part == 0 || r32(part + 0x37f4) == 0) {
        refused(|| "a line more than the HUD can keep".into());
        return back(c, 0, 24);
    }
    o_0073176c(c)
}

/// Somebody takes a thing up: (thing, creature). A packet can name something that is no creature.
#[unsafe(no_mangle)]
unsafe fn f_007f3ff7(c: &mut Cpu) {
    if ON.load(Relaxed) && r32(c.esp + 8) == 0 {
        refused(|| "a thing taken up by no creature".into());
        return back(c, 0, 8);
    }
    o_007f3ff7(c)
}

/// Message 11h, about a creature in the level, which the original takes to be there.
#[unsafe(no_mangle)]
unsafe fn f_008c8501(c: &mut Cpu) {
    if ON.load(Relaxed) && r32(0xcd_7f88) == 0 {
        refused(|| "a message about a creature without a level".into());
        return back(c, 0, 8);
    }
    o_008c8501(c)
}

/// A time for a part of the HUD: (part, time). The parts come only with the level.
#[unsafe(no_mangle)]
unsafe fn f_0073094f(c: &mut Cpu) {
    if ON.load(Relaxed) && r32(c.esp + 4) == 0 {
        refused(|| "a time for a HUD without parts".into());
        return back(c, 0, 8);
    }
    o_0073094f(c)
}

/// Shows what somebody has written: (the message), +8 to whom, 0 to 3. Without the menus, and always for 3,
/// in a part of the HUD, which comes only with the level.
#[unsafe(no_mangle)]
unsafe fn f_0071b7b5(c: &mut Cpu) {
    let kind = r32(r32(c.esp + 4) + 8);
    if (kind == 3 || kind < 3 && r32(0xcd_800c) == 0) && !huds(0x18) {
        refused(|| "chat without a HUD".into());
        return back(c, 0, 0);
    }
    o_0071b7b5(c)
}

/// Gives a player what a packet says about them: (player, what, flags). Flag 8 also changes a part of the
/// HUD, which comes only with the level. The flags are a copy of their own.
#[unsafe(no_mangle)]
unsafe fn f_007f648f(c: &mut Cpu) {
    let (player, flags) = (r32(c.esp + 4), r32(c.esp + 12));
    if ON.load(Relaxed) && r32(flags) & 8 != 0 && r32(player + 0x1c88) != 0 {
        let hud = r32(player + 0x84);
        if hud == 0 || matches!(r32(hud + 0x2c), 1 | 2) && r32(hud + 8) == 0 {
            refused(|| "a player's class for a HUD without parts".into());
            w32(flags, r32(flags) & !8);
        }
    }
    o_007f648f(c)
}
