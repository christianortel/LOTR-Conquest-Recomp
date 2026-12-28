//! Feeds harmless broken packets to the functions that `guard` protects, in memory
//! and without any network, and looks whether they write where they should not.
//! Part of `CONQUEST_CHECK=1`.

use crate::guard::{ON, REFUSED};
use conquest_cpu::*;
use core::sync::atomic::Ordering::Relaxed;

unsafe extern "Rust" {
    fn f_0067fe9a(c: &mut Cpu);
    fn f_0067ea41(c: &mut Cpu);
    fn f_00906195(c: &mut Cpu);
    fn f_00906232(c: &mut Cpu);
    fn f_009063b1(c: &mut Cpu);
    fn f_00408347(c: &mut Cpu);
    fn f_00681388(c: &mut Cpu);
    fn f_00681730(c: &mut Cpu);
    fn f_0071a6a5(c: &mut Cpu);
    fn f_006813c2(c: &mut Cpu);
    fn f_00905fde(c: &mut Cpu);
    fn f_00906428(c: &mut Cpu);
    fn f_009063e4(c: &mut Cpu);
    fn f_00466910(c: &mut Cpu);
    fn f_0048722f(c: &mut Cpu);
    fn f_0071a4cb(c: &mut Cpu);
    fn f_0068047a(c: &mut Cpu);
    fn f_00719c85(c: &mut Cpu);
    fn f_006807e7(c: &mut Cpu);
    fn f_004934f1(c: &mut Cpu);
    fn f_004915e0(c: &mut Cpu);
    fn f_008f721c(c: &mut Cpu);
    fn f_0071ac79(c: &mut Cpu);
    fn f_0071ad05(c: &mut Cpu);
    fn f_004210f6(c: &mut Cpu);
    fn f_008c8280(c: &mut Cpu);
    fn f_008c7cac(c: &mut Cpu);
    fn f_0071b0a0(c: &mut Cpu);
    fn f_008c811e(c: &mut Cpu);
    fn f_0045812e(c: &mut Cpu);
    fn f_007f4f33(c: &mut Cpu);
}

/// Bits as the game writes them: the lowest first.
#[derive(Clone, Default)]
struct Packet { bytes: Vec<u8>, bits: usize }
impl Packet {
    fn put(mut self, v: u32, bits: usize) -> Self {
        for i in 0..bits {
            if self.bits % 8 == 0 { self.bytes.push(0); }
            if v >> i & 1 != 0 { *self.bytes.last_mut().unwrap() |= 1 << (self.bits % 8); }
            self.bits += 1;
        }
        self
    }
    fn zeros(self, bits: usize) -> Self { (0..bits).fold(self, |p, _| p.put(0, 1)) }
    fn reader(&self) -> [u32; 10] {
        let at = self.bytes.as_ptr() as u32;
        [0, 0, at, 0, at + self.bits as u32 / 8, self.bits as u32 % 8, at, 0, 0, 0]
    }
}

/// Memory with a known pattern all around the part that belongs to a function.
struct Yard(Vec<u32>);
const MIDDLE: usize = 0x8000;
const PATTERN: u32 = 0xa5a5_a5a5;
impl Yard {
    fn new(own: &[u32]) -> Yard {
        let mut v = vec![PATTERN; 0x20000 / 4 + 4];
        // Aligned for vector instructions.
        let shift = (v.as_ptr() as usize / 4).wrapping_neg() % 4;
        v[MIDDLE / 4 + shift..][..own.len()].copy_from_slice(own);
        Yard(v)
    }
    fn start(&self) -> usize { MIDDLE / 4 + (self.0.as_ptr() as usize / 4).wrapping_neg() % 4 }
    fn at(&self) -> u32 { unsafe { self.0.as_ptr().add(self.start()) as u32 } }
    /// Bytes changed before and behind the first `size` ones.
    fn outside(&self, size: usize) -> (usize, usize) {
        let (s, e) = (self.start(), self.start() + size.div_ceil(4));
        let bytes = |part: &[u32]| part.iter().flat_map(|w| w.to_le_bytes()).map(|b| b != 0xa5).collect::<Vec<_>>();
        let (before, behind) = (bytes(&self.0[..s]), bytes(&self.0[e..]));
        (before.len() - before.iter().position(|&x| x).unwrap_or(before.len()), behind.iter().rposition(|&x| x).map_or(0, |i| i + 1))
    }
}

struct Call { eax: u32, ecx: u32, esi: u32, edi: u32 }
const NONE: Call = Call { eax: 0, ecx: 0, esi: 0, edi: 0 };
/// Calls, puts all registers back, and tells eax and how many arguments were taken.
unsafe fn call(c: &mut Cpu, f: unsafe fn(&mut Cpu), r: Call, args: &[u32]) -> (u32, u32) {
    let saved = crate::Saved::of(c);
    let before = c.esp;
    for &a in args.iter().rev() { crate::push(c, a); }
    let top = c.esp;
    crate::push(c, 0x7d_a360);
    (c.eax, c.ecx, c.esi, c.edi) = (r.eax, r.ecx, r.esi, r.edi);
    f(c);
    let r = (c.eax, c.esp.wrapping_sub(top) / 4);
    if c.esp > before { conquest_runtime::log("guard check: too many arguments taken"); }
    saved.restore(c);
    r
}
/// Runs a case as the original does it, then with the guard.
unsafe fn both(mut f: impl FnMut() -> String) -> [String; 2] {
    let r = [false, true].map(|on| { ON.store(on, Relaxed); f() });
    ON.store(true, Relaxed);
    r
}

pub unsafe fn run(c: &mut Cpu) {
    let (mut cases, mut wrong) = (0, 0);
    let mut expect = |what: &str, got: [String; 2], want: [&str; 2]| {
        cases += 1;
        let ok = got == want;
        if !ok { wrong += 1; }
        conquest_runtime::log(format!("guard: {what}: original {}, now {}{}", got[0], got[1], if ok { "" } else { "   <-- NOT AS EXPECTED" }));
    };

    // ---- readers ----
    expect("a bit behind the end, with 1 there before", both(|| {
        let (p, mut v) = (Packet::default().put(0, 3), 1u8);
        let mut r = p.reader();
        for _ in 0..3 { let mut x = 9u8; call(c, f_00905fde, Call { eax: r.as_mut_ptr() as u32, ..NONE }, &[&mut x as *mut u8 as u32]); }
        call(c, f_00905fde, Call { eax: r.as_mut_ptr() as u32, ..NONE }, &[&mut v as *mut u8 as u32]);
        format!("{} error {}", core::ptr::read_volatile(&v), core::ptr::read_volatile(&r[1]))
    }), ["1 error 1", "0 error 1"]);
    for (value, want) in [(4, ["4 error 0", "4 error 0"]), (7, ["7 error 0", "0 error 2"])] {
        expect(&format!("{value} of at most 4"), both(|| {
            let (p, mut v) = (Packet::default().put(value, 3).put(5, 8), 0u32);
            let mut r = p.reader();
            call(c, f_00906428, Call { eax: 4, ..NONE }, &[r.as_mut_ptr() as u32, &mut v as *mut u32 as u32]);
            format!("{} error {}", core::ptr::read_volatile(&v), core::ptr::read_volatile(&r[1]))
        }), want);
    }
    for (value, want) in [(0, ["-1 error 0", "-1 error 0"]), (6, ["5 error 0", "5 error 0"]), (7, ["6 error 0", "-1 error 2"])] {
        expect(&format!("bits {value} for -1 to 5"), both(|| {
            let (p, mut v) = (Packet::default().put(value, 3).put(5, 8), 0i32);
            let mut r = p.reader();
            call(c, f_009063e4, Call { eax: 5, esi: !0, ..NONE }, &[r.as_mut_ptr() as u32, &mut v as *mut i32 as u32]);
            format!("{} error {}", core::ptr::read_volatile(&v), core::ptr::read_volatile(&r[1]))
        }), want);
    }
    {
        // Only with the guard: the original would copy without end.
        let p = Packet::default().zeros(64);
        let mut r = p.reader();
        let mut to = [0u32; 4];
        let (ok, args) = call(c, f_00466910, Call { eax: to.as_mut_ptr() as u32, esi: r.as_mut_ptr() as u32, edi: -8i32 as u32, ecx: 0 }, &[]);
        let start = p.bytes.as_ptr() as u32;
        let mut b = [0, 0, start, start + 8, start];
        let (ok2, args2) = call(c, f_0048722f, Call { esi: b.as_mut_ptr() as u32, edi: !0, ..NONE }, &[to.as_ptr() as u32]);
        let got = format!("{} {args} {} {} {args2} {}", ok as u8, core::ptr::read_volatile(&r[1]), ok2 as u8, core::ptr::read_volatile(&b[1]));
        expect("negative lengths", ["-".into(), got], ["-", "0 0 2 0 1 2"]);
    }

    expect("numbers behind the end, with ones there before", both(|| {
        let p = Packet::default().put(0, 3);
        let mut r = p.reader();
        let at = r.as_mut_ptr() as u32;
        let mut v = [!0u32; 4];
        let to = v.as_mut_ptr() as u32;
        let scale = [0x3f80_0000u32, 0x3f80_0000, 10];
        call(c, f_00906195, Call { eax: at, ..NONE }, &[to, 9]);
        call(c, f_00906232, Call { eax: at, ..NONE }, &[to + 4]);
        call(c, f_009063b1, Call { edi: at, esi: 7, ..NONE }, &[to + 8]);
        call(c, f_00408347, Call { edi: at, esi: scale.as_ptr() as u32, ..NONE }, &[to + 12]);
        (0..4).map(|i| format!("{:x}", r32(to + 4 * i))).collect::<Vec<_>>().join(" ")
    }), ["ffffffff ffffffff ffffffff ffffffff", "0 ffff0000 0 0"]);
    {
        // A thing without parts: the original finds nothing wrong with any number.
        let mut thing = [0u32; 0x60 / 4];
        let at = thing.as_mut_ptr() as u32;
        (thing[4], thing[0x54 / 4]) = (at + 0x10, 0x40);
        core::hint::black_box(&mut thing);
        call(c, f_00681388, Call { ecx: at, ..NONE }, &[3]);
        expect("differences to states -8, -1, 2, 3 and 8 of a thing that has 3", both(|| {
            [-8i32, -1, 2, 3, 8].map(|n| {
                let p = Packet::default().zeros(80);
                let mut r = p.reader();
                let (ok, args) = call(c, f_006813c2, Call { eax: at, ..NONE }, &[r.as_mut_ptr() as u32, 0, n as u32]);
                assert_eq!(args, 3);
                format!("{}", ok as u8)
            }).join(" ")
        }), ["1 1 1 1 1", "0 1 0 1 0"]);
        // Another thing is made at the same address.
        let (_, args) = call(c, f_00681730, Call { eax: at, ..NONE }, &[0, 7, 0]);
        w32(at + 0x54, 0x40);
        expect("a difference to state 3 of a new thing where one with 3 was", both(|| {
            let p = Packet::default().zeros(80);
            let mut r = p.reader();
            let (ok, _) = call(c, f_006813c2, Call { eax: at, ..NONE }, &[r.as_mut_ptr() as u32, 0, 3]);
            format!("{} {args}", ok as u8)
        }), ["1 3", "0 3"]);
    }

    // ---- whose packet it is ----
    // Flag 20h alone only sets a byte of the connection.
    for (what, state, ip, port, want) in [
        ("from its own address", 4u32, 0x7f00_0101u32, 2350u32, ["1", "1"]),
        ("from another address", 4, 0x7f00_0102, 2350, ["1", "0"]),
        ("from another port", 4, 0x7f00_0101, 2351, ["1", "0"]),
        ("for a place that is still free", 1, 0x7f00_0102, 2350, ["1", "1"]),
    ] {
        expect(&format!("a packet {what}"), both(|| {
            let known = [0u32, 0, 0, 0x7f00_0101, 2350];
            let from = [0u32, 0, 0, ip, port];
            let mut connection = [0u32; 0x6d8 / 4];
            (connection[0xc4 / 4], connection[0x18c / 4]) = (state, known.as_ptr() as u32);
            let mut head = [0u32; 0x70 / 4];
            head[4] = 0x20;
            let at = connection.as_mut_ptr() as u32;
            let (_, args) = call(c, f_0067fe9a, Call { esi: head.as_ptr() as u32, ..NONE }, &[at, from.as_ptr() as u32, 0]);
            assert_eq!(args, 3);
            r8(at + 0x198).to_string()
        }), want);
    }

    // ---- numbers ----
    for (n, want) in [(3u32, ["103", "103"]), (0xffff, ["0", "0"]), (40, ["1140", "0"])] {
        expect(&format!("player number {n:x}"), both(|| {
            let table: Vec<u32> = (0..64).map(|i| if i == 0 { 0 } else if i <= 16 { 0x100 + i - 1 } else { 0x1140 }).collect();
            let r = call(c, f_0071a4cb, Call { ecx: table.as_ptr() as u32, ..NONE }, &[n]);
            assert_eq!(r.1, 1);
            format!("{:x}", r.0)
        }), want);
    }
    {
        // Only with the guard: the original would call whatever is behind the two.
        let list = [0u32; 2];
        let creators = [0u32, 0, 0, list.as_ptr() as u32, 2, 0];
        let p = Packet::default().put(3, 3).zeros(40);
        let mut r = p.reader();
        let (made, args) = call(c, f_006807e7, Call { ecx: creators.as_ptr() as u32, ..NONE }, &[r.as_mut_ptr() as u32, 5, 0]);
        expect("a thing of kind 3 of 2", ["-".into(), format!("{made} {args} {}", core::ptr::read_volatile(&r[1]))], ["-", "0 3 2"]);
    }

    {
        // At a guest whose 16 places are all taken: a player he knows, and one more. For
        // that one the original would read at address 1990h.
        let session = r32(0xcd_8038);
        let players = r32(0xcd_7f20);
        let one = [0u32, 1];
        let stand_in = [0u32, 0, 0, one.as_ptr() as u32];
        let places = [1u32; 0x80 / 4];
        // The list of things: one bucket (+10h, +14h) with thing 5.
        let thing = [0u32, 5, 0x1234];
        let bucket = [0u32, 0, 0, thing.as_ptr() as u32, 0];
        let mut things = [0u32; 0x60 / 4];
        (things[4], things[5]) = (bucket.as_ptr() as u32, 1);
        let mut list = [0u32; 0x64 / 4];
        list[0x60 / 4] = things.as_ptr() as u32;
        core::hint::black_box((&one, &places, &thing, &bucket, &things, &list));
        w32(0xcd_8038, stand_in.as_ptr() as u32);
        w32(0xcd_7f20, places.as_ptr() as u32);
        let got = [5u32, 6].map(|number| {
            let p = Packet::default().zeros(80);
            let mut r = p.reader();
            let (made, args) = call(c, f_0071a6a5, Call { ecx: list.as_ptr() as u32, ..NONE }, &[r.as_mut_ptr() as u32, number, 0]);
            format!("{made:x} {args} error {}", core::ptr::read_volatile(&r[1]))
        }).join(", ");
        w32(0xcd_8038, session);
        w32(0xcd_7f20, players);
        expect("a known player and a 17th", ["-".into(), got], ["-", "1234 3 error 0, 0 3 error 2"]);
    }

    // ---- the record of local players in front of the things of the world ----
    for count in [0u32, 1, 4, 5, 160] {
        // Conquest.txt changes the original here, so both show the same. Without that line
        // 160 players write 4332 bytes behind the record (measured 2026-12-26).
        expect(&format!("{count} players of a PC, room for 4"), both(|| {
            let p = Packet::default().put(5, 5).put(1, 1).put(count, 32).zeros(8000);
            let mut own = [0u32; 0xa8 / 4];
            let yard = Yard::new(&own);
            (own[2], own[4], own[0x84 / 4]) = (yard.at() + 0x14, 4, 0);
            let yard = { let mut y = yard; let s = y.start(); y.0[s..s + own.len()].copy_from_slice(&own); y };
            let (this, mut out, vector) = ([0, yard.at(), 0, 0], 0u32, [0u32; 16]);
            let mut r = p.reader();
            let (_, args) = call(c, f_00719c85, Call { ecx: this.as_ptr() as u32, ..NONE }, &[r.as_mut_ptr() as u32, &mut out as *mut u32 as u32, vector.as_ptr() as u32]);
            assert_eq!(args, 3);
            let (before, behind) = yard.outside(0xa8);
            assert_eq!(before, 0);
            format!("{behind} bytes behind it")
        }), ["0 bytes behind it"; 2]);
    }

    // ---- a text in parts ----
    // Things a connection consists of; its end is asked for at +60h.
    let mut asked = [0x4f_fac0u32; 8];
    asked[7] = 0;
    let network = [asked.as_ptr() as u32];
    for (what, parts, want) in [
        ("a text of 96 bytes", vec![(768u32, 32u32), (0, 32)], ["64 there, 0 behind", "64 there, 0 behind"]),
        ("a text of 255 bytes, 63 at once", vec![(2040, 63), (0, 63), (0, 63), (0, 63)], ["none there, 48 behind", "none there, 0 behind"]),
        ("a second beginning", vec![(768, 32), (768, 32)], ["32 there, 0 behind", "32 there, 0 behind"]),
    ] {
        expect(what, both(|| {
            let block = Yard::new(&[0; 0xd4 / 4]);
            let second = Yard::new(&[0; 0xd4 / 4]);
            unsafe { w32(block.at(), second.at()) };
            // Who gets the text once it is complete: a function that only returns.
            let nobody = [0x46_6fffu32; 4];
            let receiver = [nobody.as_ptr() as u32];
            let blocks = [block.at(), 0, 0, 0, 0, 0, 0, 0, receiver.as_ptr() as u32, 0];
            let holder = [blocks.as_ptr() as u32];
            let mut inner = [0u32; 0x80 / 4];
            (inner[0x34 / 4], inner[0x60 / 4]) = (holder.as_ptr() as u32, network.as_ptr() as u32);
            let holder2 = [inner.as_ptr() as u32];
            let connection = [0u32, holder2.as_ptr() as u32];
            for &(total, size) in &parts {
                let mut m = [0u32; 0x68 / 4];
                m[2..].fill(0x4141_4141);
                (m[0x28 / 4], m[0x2c / 4]) = (total, size);
                let (_, args) = call(c, f_0068047a, Call { ecx: m.as_ptr() as u32, ..NONE }, &[connection.as_ptr() as u32, 0]);
                assert_eq!(args, 2);
            }
            let now = core::ptr::read_volatile(&blocks[6]);
            let there = if now == 0 { "none".into() } else { r32(now + 0xd0).to_string() };
            format!("{there} there, {} behind", block.outside(0xd4).1.max(second.outside(0xd4).1))
        }), want);
    }

    // ---- every message, with random contents ----
    const MESSAGES: [(u32, u32, u32); 27] = [
        (0x1, 0x9f_e540, 0x68_056d), (0x2, 0x9e_f9b0, 0x71_b0a0), (0x3, 0x9e_f938, 0x71_b5d4), (0x4, 0x9e_f9f4, 0x71_af84),
        (0x5, 0x9e_fa30, 0x71_add0), (0x6, 0x9e_f6d0, 0x71_ac40), (0x9, 0x9e_f718, 0x8c_78d1), (0xb, 0x9d_1448, 0x8c_761c),
        (0xc, 0x9e_f760, 0x8c_75e0), (0xd, 0x9e_f784, 0x8c_780f), (0x10, 0x9e_f6f4, 0x71_ab1e), (0x12, 0x9e_a5cc, 0x8c_7fdf),
        (0x13, 0x9e_f7cc, 0x8c_80b3), (0x14, 0x9e_f7f0, 0x8c_7f7d), (0x15, 0x9e_f814, 0x8c_7ea5), (0x16, 0x9e_a63c, 0x8c_7de4),
        (0x17, 0x9e_f838, 0x8c_7d37), (0x18, 0x9e_f85c, 0x8c_7d8d), (0x19, 0x9c_7abc, 0x92_b40e), (0x1a, 0x9e_f97c, 0x71_b233),
        (0x1b, 0x9e_fa6c, 0x71_ab9a), (0x1c, 0x9e_f904, 0x8c_83ba), (0x1d, 0x9e_df28, 0x8c_77a2), (0x1e, 0x9d_146c, 0x8c_76e0),
        (0x1f, 0x9e_f880, 0x8c_7491), (0x20, 0x9e_f8a4, 0x8c_74bf), (0x21, 0x9e_f73c, 0x8c_7695),
    ];
    let mut seed = 0x1234_5678u32;
    let mut random = move || { seed ^= seed << 13; seed ^= seed >> 17; seed ^= seed << 5; seed };
    for on in [false, true] {
        ON.store(on, Relaxed);
        let before = REFUSED.load(Relaxed);
        let mut report = Vec::new();
        let mut accepted = 0;
        for (number, table, reads) in MESSAGES {
            let (mut most, mut good) = (0, 0);
            // The original does what a count of lightning says, up to four billion times.
            for _ in 0..if !on && number == 0x1a { 0 } else { 2000 } {
                let long = random() as usize % 1100;
                let p = Packet { bytes: (0..long.max(1)).map(|_| random() as u8).collect(), bits: long * 8 };
                let mut own = [0u32; 0x68 / 4];
                own[0] = table;
                if number == 6 { own[4] = 0x40; }
                let yard = Yard::new(&own);
                let mut r = p.reader();
                let f = conquest_link::DIRECT[(reads - conquest_link::FIRST) as usize].unwrap();
                let (ok, args) = call(c, f, Call { ecx: yard.at(), ..NONE }, &[r.as_mut_ptr() as u32]);
                assert_eq!(args, 1);
                good += (ok as u8 != 0) as u32;
                let (a, b) = yard.outside(0x68);
                most = most.max(a).max(b);
            }
            accepted += good;
            if most > 0 { report.push(format!("message {number:x} up to {most} bytes")); }
        }
        ON.store(true, Relaxed);
        let text = if report.is_empty() { "nothing".into() } else { report.join(", ") };
        conquest_runtime::log(format!("guard: random messages {}: written outside: {text}; {accepted} read without an error, {} refused", if on { "now" } else { "in the original" }, REFUSED.load(Relaxed) - before));
        if on { expect("random messages, those that write outside", ["-".into(), report.len().to_string()], ["-", "0"]); }
    }
    // After its targets a lightning looks something up in the world, which is not there yet.
    let empty = [0u32; 16];
    let world = r32(0xcd_7e2c);
    w32(0xcd_7e2c, empty.as_ptr() as u32);
    expect("lightning with 500 targets", both(|| {
        // The count itself lies behind the 22 places: here it is written over with itself.
        let p = (0..500).fold(Packet::default().put(500, 32), |p, i| p.put(match i { 22 => 500, 23 => 0, _ => 0x1111 }, 16)).zeros(100);
        let mut own = [0u32; 0x68 / 4];
        own[0] = 0x9e_f97c;
        let yard = Yard::new(&own);
        let mut r = p.reader();
        let f = conquest_link::DIRECT[(0x71_b233 - conquest_link::FIRST) as usize].unwrap();
        call(c, f, Call { ecx: yard.at(), ..NONE }, &[r.as_mut_ptr() as u32]);
        format!("{} bytes behind", yard.outside(0x68).1)
    }), ["904 bytes behind", "0 bytes behind"]);
    for (count, want) in [(0u32, "0"), (22, "0"), (23, "2")] {
        expect(&format!("lightning with {count} targets, error"), [String::from("-"), {
            let p = (0..count).fold(Packet::default().put(count, 32), |p, i| p.put(0x100 + i, 16)).zeros(200);
            let mut own = [0u32; 0x68 / 4];
            own[0] = 0x9e_f97c;
            let yard = Yard::new(&own);
            let mut r = p.reader();
            let f = conquest_link::DIRECT[(0x71_b233 - conquest_link::FIRST) as usize].unwrap();
            call(c, f, Call { ecx: yard.at(), ..NONE }, &[r.as_mut_ptr() as u32]);
            assert_eq!(yard.outside(0x68), (0, 0));
            core::ptr::read_volatile(&r[1]).to_string()
        }], ["-", want]);
    }
    w32(0xcd_7e2c, world);

    // ---- chat, once it is complete ----
    {
        let mut most = 0;
        for _ in 0..2000 {
            let long = random() as usize % 0xc0;
            let p = Packet { bytes: (0..long.max(1)).map(|_| random() as u8).collect(), bits: long * 8 };
            let yard = Yard::new(&[0; 0x90 / 4]);
            let mut r = p.reader();
            call(c, f_0045812e, Call { ecx: yard.at(), ..NONE }, &[r.as_mut_ptr() as u32]);
            let (a, b) = yard.outside(0x90);
            most = most.max(a).max(b);
        }
        expect("random chat texts, bytes outside", ["-".into(), most.to_string()], ["-", "0"]);
    }

    // ---- animations of a body ----
    {
        // A model with nothing but 0x200 numbered animations.
        let mut model = vec![0u32; 0x1000 / 4];
        model[0x200 / 4] = 0x1ff;
        for (what, p) in [
            ("cut off after the first", Packet::default().put(1, 1).put(5, 9).put(1, 1).put(0, 12)),
            ("600 from number 511 on", (0..600).fold(Packet::default().put(1, 1).put(0x1ff, 9), |p, _| p.put(!0, 14))),
        ] {
            let mut own = vec![0u32; 0x9508 / 4];
            let yard = Yard::new(&own);
            let at = yard.at();
            (own[0], own[0x2014 / 4], own[0x20a4 / 4], own[0x30f0 / 4]) = (at + 4, at + 0x2018, at + 0x20b0, at + 0x30f4);
            let mut yard = yard;
            let s = yard.start();
            yard.0[s..s + own.len()].copy_from_slice(&own);
            let mut r = p.reader();
            let was = REFUSED.load(Relaxed);
            call(c, f_008f721c, Call { eax: model.as_ptr() as u32, ..NONE }, &[at, r.as_mut_ptr() as u32]);
            let got = format!("pointer {}, outside {:?}, refused {}", if core::ptr::read_volatile(&yard.0[s + 0x30f0 / 4]) == at + 0x30f4 { "whole" } else { "overwritten" }, yard.outside(0x9508), REFUSED.load(Relaxed) - was);
            let want = format!("pointer whole, outside (0, 0), refused {}", if what.starts_with("cut") { 0 } else { 1 });
            expect(&format!("animations {what}"), ["-".into(), got], ["-", &want]);
        }
    }

    // ---- found with damaged packets in a real match ----
    {
        // The stand-ins hold what the game has in a match; only for this check.
        let (players, all) = (r32(0xcd_7f20), r32(0xcd_7fdc));
        let refusals = || REFUSED.load(Relaxed);
        // A text without a table: the original ends the game there (not called for that reason).
        let table = [3u32, 0];
        let (text, args) = call(c, f_004210f6, Call { esi: table.as_ptr() as u32, ..NONE }, &[0x1234_5678]);
        expect("a text while there is no table", ["-".into(), format!("{text} {args}")], ["-", "0 1"]);
        // A local player without a HUD, one whose HUD has no parts, then none at all: refused twice.
        let (player, mut other, hud) = ([0u32; 0x100], [0u32; 0x100], [0u32; 0x40]);
        other[0x84 / 4] = hud.as_ptr() as u32;
        let mut places = [0u32; 0x80 / 4];
        places[0x64 / 4] = player.as_ptr() as u32;
        core::hint::black_box((&player, &other, &hud, &places));
        w32(0xcd_7f20, places.as_ptr() as u32);
        let message = [0u32; 0x50 / 4];
        let mut got = String::new();
        for f in [f_008c8280 as unsafe fn(&mut Cpu), f_008c7cac] {
            for local in [player.as_ptr() as u32, other.as_ptr() as u32, 0] {
                w32(places.as_ptr() as u32 + 0x64, local);
                let was = refusals();
                let (_, args) = call(c, f, Call { ecx: message.as_ptr() as u32, ..NONE }, &[0, 0]);
                got += &format!("{args} {}, ", refusals() - was);
            }
        }
        expect("a text for a player without a HUD, and for nobody", ["-".into(), got], ["-", "2 1, 2 1, 2 0, 2 1, 2 1, 2 0, "]);
        // Guest 0 has a player already (the stand-in's connection is 0).
        w32(places.as_ptr() as u32 + 0x24, player.as_ptr() as u32);
        let connection = [call(c, f_007f4f33, Call { eax: player.as_ptr() as u32, ..NONE }, &[]).0];
        let was = refusals();
        let (_, args) = call(c, f_0071ad05, Call { ecx: message.as_ptr() as u32, ..NONE }, &[connection.as_ptr() as u32, 0]);
        expect("a second player for a guest", ["-".into(), format!("{args} {}", refusals() - was)], ["-", "2 1"]);
        w32(0xcd_7f20, players);
        // Levels: one that is not in the list, one that is but has no files, one that is
        // there (written with a capital letter, as the campaign does it) in the mode that it
        // has, in one that it has not, in one that is none, and as a mission that it is not.
        let mut levels = [0u32; 2 * 0x30 / 4];
        core::ptr::copy_nonoverlapping(b"Nowhere".as_ptr(), levels.as_mut_ptr() as *mut u8, 7);
        core::ptr::copy_nonoverlapping(b"legal".as_ptr(), (levels.as_mut_ptr() as *mut u8).add(0x30), 5);
        levels[(0x30 + 0x2c) / 4] = 2;
        let modes = [0x1111_1111u32, 0, 0, 0x2222_2222, 0, 0];
        let mut list = [0u32; 0x70 / 4];
        (list[(8 + 0x4c) / 4], list[(8 + 0x50) / 4]) = (levels.as_ptr() as u32, 2);
        (list[(8 + 0x58) / 4], list[(8 + 0x5c) / 4]) = (modes.as_ptr() as u32, 2);
        core::hint::black_box((&levels, &modes, &list));
        const NO: &str = "0 error 2, refused 1";
        for (name, mode, want) in [("Nowhere", 0x2222_2222, NO), ("Nowhera", 0x2222_2222, NO), ("Legal", 0x2222_2222, "1 error 0, refused 0"), ("Legal", 0x1111_1111, NO), ("Legal", 0x3333_3333, NO), ("Legal", 0x101d_0faf, NO)] {
            let message = |c: &mut Cpu| {
                let mut p = Packet::default().put(name.len() as u32, 6);
                for b in name.bytes() { p = p.put(b as u32, 8); }
                let p = p.put(mode, 32).zeros(600);
                let mut r = p.reader();
                let m = [0u32; 0x80 / 4];
                let was = refusals();
                let (ok, _) = call(c, f_0071b0a0, Call { ecx: m.as_ptr() as u32, ..NONE }, &[r.as_mut_ptr() as u32]);
                format!("{} error {}, refused {}", ok as u8, core::ptr::read_volatile(&r[1]), refusals() - was)
            };
            w32(0xcd_7fdc, 0);
            let without = message(c);
            w32(0xcd_7fdc, list.as_ptr() as u32);
            let with = message(c);
            w32(0xcd_7fdc, all);
            conquest_runtime::log(format!("guard: next line: 'original' is without a list of levels"));
            expect(&format!("the level {name}, mode {mode:x}"), [without, with], ["1 error 0, refused 0", want]);
        }
    }

    // ---- the list of the packets that have arrived ----
    {
        // Each distance to the last packet, with lists of all kinds. Nothing of it is a guard: both columns are the same.
        let mut tell = || {
            let mut wrong = Vec::new();
            for far in 0..=70u32 {
                for (count, list) in [(1u32, 1u32), (7, 0x55), (31, 0x7fff_ffff), (32, !0), (32, 0xa5a5_0f0f)] {
                    let mut line = [0u32; 0x1b0 / 4];
                    (line[0x194 / 4], line[0x19c / 4], line[0x1a0 / 4]) = (1000, count, list);
                    let at = core::hint::black_box(line.as_mut_ptr() as u32);
                    let (taken, _) = call(c, f_0067ea41, Call { esi: at, ..NONE }, &[1000 + far - 1]);
                    let now = [taken & 0xff, r32(at + 0x194), r32(at + 0x198) & 0xff, r32(at + 0x19c), r32(at + 0x1a0)];
                    let want = match far {
                        0 => [1, 1000, 1, count, list],
                        1..=32 => [1, 1000 + far, 1, (count + far).min(32), ((list as u64) << far) as u32 | 1],
                        _ => [0, 1000, 0, count, list],
                    };
                    if now != want { wrong.push(far.to_string()); }
                }
            }
            wrong.dedup();
            if wrong.is_empty() { "all right".to_string() } else { format!("wrong {}", wrong.join(" ")) }
        };
        expect("what is reported after 0 to 69 lost packets", [tell(), tell()], ["all right"; 2]);
    }

    // ---- who may send what ----
    {
        // The game's place for a host and a guest is only changed for this check.
        let session = r32(0xcd_8038);
        let (mut one, table) = ([0u32; 4], [[0u32, 0x47_b307]; 1]);
        let mut stand_in = [0u32; 8];
        stand_in[3] = one.as_mut_ptr() as u32;
        let list = [table.as_ptr() as u32, 0];
        let mut tell = |c: &mut Cpu, host: bool| {
            one = if host { [1, 0, 0, 0] } else { [0, 1, 0, 0] };
            core::hint::black_box(&mut one);
            w32(0xcd_8038, stand_in.as_ptr() as u32);
            let mut no = Vec::new();
            for number in 0..0x23u32 {
                let was = REFUSED.load(Relaxed);
                call(c, f_004915e0, Call { eax: list.as_ptr() as u32, ecx: &number as *const u32 as u32, ..NONE }, &[]);
                if REFUSED.load(Relaxed) != was { no.push(format!("{number:x}")); }
            }
            // Things of the world: a 1 first.
            let p = Packet::default().put(1, 1).zeros(100);
            let mut r = p.reader();
            let was = REFUSED.load(Relaxed);
            if host { call(c, f_004934f1, Call { edi: r.as_mut_ptr() as u32, ..NONE }, &[]); }
            let world = REFUSED.load(Relaxed) - was;
            // Buttons and states of the HUD that nobody has, refused before anything is looked up.
            let mut values = 0;
            for (kinds, count) in [(4u32, 9u32), (4, !0), (!0, 4)] {
                let m = [0u32, 0, 0, kinds, count, 0, 0];
                let was = REFUSED.load(Relaxed);
                if !host { call(c, f_0071ac79, Call { ecx: m.as_ptr() as u32, ..NONE }, &[0, 0]); }
                values += REFUSED.load(Relaxed) - was;
            }
            // The last one is known, but takes the player out of his team: there is no level.
            let level = r32(0xcd_7f88);
            w32(0xcd_7f88, 0);
            for state in [9u32, 15, !0, 0] {
                let m = [0u32, 0, 0, state];
                let was = REFUSED.load(Relaxed);
                if host { call(c, f_008c811e, Call { ecx: m.as_ptr() as u32, ..NONE }, &[0, 0]); }
                values += REFUSED.load(Relaxed) - was;
            }
            w32(0xcd_7f88, level);
            w32(0xcd_8038, session);
            format!("{}, world {world}, values {values}", no.join(" "))
        };
        let got = [tell(c, true), tell(c, false)];
        conquest_runtime::log("guard: next line: 'original' is what a host refuses, 'now' what a guest refuses");
        expect("messages from the wrong side", got, ["0 2 3 5 7 8 a c d e f 11 13 14 15 17 18 19 1a 1c 1e 1f 20 22, world 1, values 4", "6 9 b 10 12 16 1d 21, world 0, values 3"]);
    }
    conquest_runtime::log(format!("guard: {cases} cases, {wrong} not as expected"));
}
