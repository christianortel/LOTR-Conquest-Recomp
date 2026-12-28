//! What functions are tested with: a case is a number from which everything at
//! the start and everything callees do follows, plus a list of values that were
//! changed on purpose, each at the place where it comes from.

use base::{Compare, Kind, Machine, Origin};

/// Mixes two numbers into an evenly spread one (splitmix64).
pub fn mix(a: u64, b: u64) -> u64 {
    let mut x = a ^ b.wrapping_add(0x9e37_79b9_7f4a_7c15).wrapping_mul(0xff51_afd7_ed55_8ccd);
    x = (x ^ x >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ x >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ x >> 31
}

/// Where the value is, bytes, value.
pub type Change = (Origin, u8, u64);

#[derive(Clone, Default, Debug)]
pub struct Case {
    pub seed: u64,
    /// Another one gives other numbers but the same pointers, so that `set` stays right.
    pub salt: u64,
    pub set: Vec<Change>,
    /// No -1 either, see `one_nan`.
    pub calm: bool,
}

/// What kind of value a place gets.
#[derive(Clone, Copy, PartialEq)]
pub enum Want { Any, Pointer, Number }

impl Case {
    /// This bit of the seed: functions called by those that really run really run too.
    pub const DEEP: u64 = 1 << 60;
    pub fn deep(&self) -> bool { self.seed & Case::DEEP != 0 }
    /// And this one: ebx, ebp, esi and edi come back changed from calls where the translator thinks they may.
    pub const CHANGED: u64 = 1 << 61;
    /// The `n`th case made from nothing.
    pub fn fresh(seed: u64, n: u32) -> Case {
        let bit = |on: bool, b: u64| if on { b } else { 0 };
        Case::new(mix(seed, n as u64) & !(Case::DEEP | Case::CHANGED) | bit(n % 2 != 0, Case::DEEP) | bit(n % 4 == 0, Case::CHANGED))
    }
    pub fn new(seed: u64) -> Case { Case { seed, ..Case::default() } }
    pub fn with(&self, changes: &[Change]) -> Case {
        let mut c = self.clone();
        for new in changes {
            c.set.retain(|old| (old.0, old.1) != (new.0, new.1));
            c.set.push(*new);
        }
        c
    }
    /// The same case with a single NaN: what differs without a mistake because there were two is the same then.
    pub fn calm(&self) -> Case {
        let mut c = Case { calm: true, ..self.clone() };
        for s in &mut c.set { match s.1 { 4 => s.2 = one_nan(s.2 as u32) as u64, 8 if f64::from_bits(s.2).is_nan() => s.2 = 0xfff8 << 48, _ => {} } }
        c
    }
    /// The value at `at`, changed if the case says so.
    pub fn changed(&self, at: Origin, v: u64) -> u64 {
        self.set.iter().filter(|c| c.0 == at).fold(v, |v, &(_, size, new)| merge(v, size, new))
    }
    pub fn number(&self, key: u64) -> u64 { mix(self.seed, key) }
    /// Changes with the salt.
    fn plain(&self, key: u64) -> u64 { mix(self.seed ^ self.salt.wrapping_mul(0x2545_f491_4f6c_dd1d), key ^ 0x5a5a) }
    pub fn place(&self, key: u64, arena: (u32, u32)) -> u32 {
        let h = mix(self.seed, key ^ 0x9_1ace);
        // Most pointers of one case lead to things of one sort.
        let zone = if h & 3 == 0 { (h >> 8) as u32 % 8 } else { [0, 1, 2, 3, 4, 5, 6, 7, 0, 1][(self.seed >> 40) as usize % 10] };
        place(h >> 16, zone, arena)
    }
    pub fn word(&self, key: u64, want: Want, arena: (u32, u32)) -> u32 {
        let (h, p) = (self.number(key) % 100, self.plain(key));
        // Pointers, zeros, small numbers, ones, floats; the rest is anything.
        let shares: [u64; 5] = match (want, (self.seed >> 48) % 8) {
            (Want::Pointer, _) => [82, 6, 6, 1, 0],
            (Want::Number, _) => [0, 20, 35, 10, 20],
            (_, 0..=3) => [52, 10, 14, 6, 10],
            (_, 4) => [40, 5, 5, 5, 40],
            (_, 5) => [40, 25, 25, 5, 0],
            _ => [60, 8, 12, 5, 5],
        };
        let mut left = h;
        for (n, share) in shares.into_iter().enumerate() {
            if left < share { return match n { 0 => self.place(key, arena), 1 => 0, 2 => (p % 40) as u32, 3 => 1, _ => float(p).to_bits() }; }
            left -= share;
        }
        match p % 8 { 0 => if self.calm { NAN } else { !0 }, 1 => 0x8000_0000, 2 => (p >> 32) as u32 & 0xffff, 3 => (p >> 32) as u32 & 0xff, _ => one_nan((p >> 32) as u32) }
    }
    pub fn float(&self, key: u64) -> f32 { float(self.plain(key)) }
}

/// Which of two NaNs comes out of an addition is up to the compiler, and `movmskps` makes a decision of its sign.
/// So there is only one, the one the processor makes itself. -1 is one too, but too good a number to do without.
fn one_nan(v: u32) -> u32 { if v & 0x7fff_ffff > 0x7f80_0000 { NAN } else { v } }
const NAN: u32 = 0xffc0_0000;

/// `v` with its low `size` bytes replaced.
pub fn merge(v: u64, size: u8, new: u64) -> u64 {
    let m = mask(size);
    v & !m | new & m
}
pub fn mask(size: u8) -> u64 { if size >= 8 { !0 } else { (1 << (size as u32 * 8)) - 1 } }

/// An ordinary number.
pub fn float(h: u64) -> f32 {
    const SOME: [f32; 12] = [0.0, 1.0, -1.0, 0.5, 2.0, 10.0, -10.0, 100.0, 0.001, 1e6, 3.0, -0.25];
    match h % 4 {
        0 | 1 => SOME[(h >> 8) as usize % SOME.len()],
        2 => ((h >> 8) % 20001) as f32 / 100.0 - 100.0,
        _ => ((h >> 8) % 2_000_001) as f32 / 1_000_000.0 - 1.0,
    }
}
/// As an 80-bit number; only for zero and normal ones.
pub fn wide(v: f64) -> [u8; 10] {
    let (bits, mut out) = (v.to_bits(), [0; 10]);
    let (exponent, fraction) = ((bits >> 52 & 0x7ff) as u16, bits & (1 << 52) - 1);
    let (e, f) = match (exponent, fraction) {
        (0, _) => (0, 0),
        (0x7ff, _) => (0x7fff, 1 << 63 | fraction << 11),
        _ => (exponent + (16383 - 1023), 1 << 63 | fraction << 11),
    };
    out[..8].copy_from_slice(&f.to_le_bytes());
    out[8..].copy_from_slice(&(e | (bits >> 48) as u16 & 0x8000).to_le_bytes());
    out
}

// ---- the arena ----
// Eight zones: four with a mixture that looks like objects pointing to each
// other, then zeros, floats, small numbers and text.

/// A place in a zone with room before and after it.
fn place(h: u64, zone: u32, arena: (u32, u32)) -> u32 {
    let size = arena.1 / 8;
    arena.0 + zone * size + 0x1000 + (h as u32 % ((size - 0x5000) / 16)) * 16
}
/// What the arena holds at offset `at` before any case changes it.
pub fn content(at: u32, arena: (u32, u32)) -> u32 {
    let h = mix(0xa4e4a, at as u64);
    let (zone, r, v) = (at / (arena.1 / 8), h as u32 % 100, h >> 32);
    let pointer = || place(v >> 4, if v & 3 == 0 { (v >> 2) as u32 % 8 } else { (v >> 2) as u32 % 4 }, arena);
    let (small, real) = ((v % 12) as u32, float(v).to_bits());
    match zone {
        // Tightly linked things: lists and trees that go on and on, or end.
        1 => match r { 0..80 => place(v >> 4, 1, arena), 80..94 => 0, 94..97 => 1, _ => small },
        0..=3 => match r { 0..50 => pointer(), 50..60 => 0, 60..74 => small, 74..80 => 1, 80..92 => real, _ => one_nan(v as u32) },
        4 => if r < 92 { 0 } else { pointer() },
        5 => if r < 85 { real } else { pointer() },
        6 => match r { 0..65 => small, 65..85 => 0, 85..90 => 1, _ => pointer() },
        _ => u32::from_le_bytes(core::array::from_fn(|n| {
            let c = (mix(0x7e47, (at + n as u32) as u64) % 40) as u8;
            match c { 0..3 => 0, 3..29 => b'a' + c - 3, 29..39 => b'0' + c - 29, _ => b' ' }
        })),
    }
}
/// The same for the stack: what earlier calls may have left there.
pub fn rubbish(at: u32, arena: (u32, u32)) -> u32 {
    let h = mix(0x57ac4, at as u64);
    let v = h >> 32;
    match h % 10 { 0..3 => place(v >> 4, (v & 7) as u32, arena), 3..5 => 0, 5..7 => (v % 9) as u32, 7 => float(v).to_bits(), _ => one_nan(v as u32) }
}

/// And for global variables that are zero before the game starts.
pub fn global(at: u32, arena: (u32, u32)) -> u32 {
    let h = mix(0x9_10ba1, at as u64);
    let v = h >> 32;
    match h % 20 { 0..8 => 0, 8..14 => place(v >> 4, (v & 7) as u32, arena), 14..17 => (v % 20) as u32 + 1, 17 => float(v).to_bits(), _ => one_nan(v as u32) }
}

// ---- steering ----

/// Values that would decide a comparison another way.
pub fn flips(c: &Compare) -> Vec<Change> {
    let mut out: Vec<Change> = Vec::new();
    let m = mask(c.size);
    let mut add = |at: Origin, old: u64, new: u64| if at != Origin::None && (old ^ new) & m != 0 && !out.contains(&(at, c.size, new & m)) { out.push((at, c.size, new & m)) };
    for ((x, at), (y, other)) in [(c.a, c.b), (c.b, c.a)] {
        match c.kind {
            Kind::Difference => for v in [y, y.wrapping_add(1), y.wrapping_sub(1)] { add(at, x, v) },
            // `test eax, eax`
            Kind::Bits if at == other && at != Origin::None => for v in [0, 1, m & !(m >> 1), m] { add(at, x, v) },
            Kind::Bits => for v in [x ^ y, x & !y, x | y, y & y.wrapping_neg(), x & !y | y & y.wrapping_neg()] { add(at, x, v) },
            Kind::Float => for v in near(y, c.size) { add(at, x, v) },
        }
    }
    out
}
/// The same, and values at the limits. The number tells the sorts apart.
pub fn corners(c: &Compare) -> Vec<(u8, Vec<Change>)> {
    let mut out: Vec<(u8, Vec<Change>)> = Vec::new();
    let half = mask(c.size) / 2 + 1;
    for (side, (_, at), (y, _)) in [(0, c.a, c.b), (1, c.b, c.a)] {
        if at == Origin::None { continue; }
        let values = match c.kind {
            // The last one differs only in the upper half.
            Kind::Difference => vec![y, y.wrapping_add(1), y.wrapping_sub(1), y.wrapping_add(half), y.wrapping_add(half - 1), y ^ 1 << (c.size as u32 * 4)],
            Kind::Bits => vec![0, y & y.wrapping_neg(), half, mask(c.size) & !half, 1 << (c.size as u32 * 4)],
            Kind::Float => near(y, c.size),
        };
        out.extend(values.into_iter().enumerate().map(|(n, v)| (side << 4 | n as u8, vec![(at, c.size, v & mask(c.size))])));
    }
    // Equal, and no byte is like another.
    if c.kind == Kind::Difference && c.a.1 != Origin::None && c.b.1 != Origin::None {
        let v = 0x9a6b_3c5d_8e4f_2d71 & mask(c.size);
        out.push((0xff, vec![(c.a.1, c.size, v), (c.b.1, c.size, v)]));
    }
    out
}
/// Another value of the same sort as `old`. As a float a small negative number is a NaN.
pub fn another(old: u32, h: u64, floats: bool) -> u32 {
    let v = (h >> 8) as u32;
    let real = || (((h >> 8) % 2_000_001) as f32 / 10_000.0 - 100.0).to_bits();
    match old {
        _ if floats && h >> 40 & 3 != 0 => real(),
        0..=0xff => match h % 8 { 0..=3 => v & 0xff, 4 => v & 0x7fff | 0x80, 5 => if floats { !0 } else { (v & 0xff).wrapping_neg() }, _ => v % 16 },
        _ if (0x3000_0000..0x5000_0000).contains(&(old & 0x7fff_ffff)) => real(),
        _ => match h % 4 { 0 => real(), 1 => v & 0xffff, _ => one_nan(v) },
    }
}
/// A value that is negative at every size, but no NaN.
pub fn low(old: u32, h: u64) -> u32 { let v = old ^ (h >> 8) as u32 | 0x8080_8080; if v & 0x7f80_0000 == 0x7f80_0000 { v & !0x4000_0000 } else { v } }
/// A float, some a little larger and smaller, and one that is not a number.
fn near(y: u64, size: u8) -> Vec<u64> {
    let v = if size == 4 { f32::from_bits(y as u32) as f64 } else { f64::from_bits(y) };
    if v.is_nan() { return vec![bits(0.0, size), bits(1.0, size)]; }
    let by = if v.abs() > 1e6 || v.abs() < 1e-6 && v != 0.0 { v.abs() * 0.5 } else { 1.0 };
    let mut out: Vec<u64> = [v + by, v - by, v, v + by * 1e-3, -v].into_iter().map(|v| bits(v, size)).collect();
    out.push(if size == 4 { NAN as u64 } else { 0xfff8 << 48 });
    out
}
pub fn bits(v: f64, size: u8) -> u64 { if size == 4 { (v as f32).to_bits() as u64 } else { v.to_bits() } }

/// From how a comparison moved when the value at one place went from `old` to
/// `tried`: values for that place that make both sides equal, or nearly.
pub fn solve(before: &Compare, after: &Compare, old: u64, tried: u64) -> Vec<Change> {
    if before.kind == Kind::Float {
        let real = |v: u64| if before.size == 4 { f32::from_bits(v as u32) as f64 } else { f64::from_bits(v) };
        let apart = |c: &Compare| real(c.a.0) - real(c.b.0);
        let (x0, x1) = (f32::from_bits(old as u32) as f64, f32::from_bits(tried as u32) as f64);
        let slope = (apart(after) - apart(before)) / (x1 - x0);
        let x = x0 - apart(before) / slope;
        if !x.is_finite() || slope == 0.0 { return Vec::new(); }
        let by = (1.0 / slope).abs().max(x.abs() * 1e-3).min(1e30);
        return [x + by, x - by, x].into_iter().map(|v| (Origin::None, 4, bits(v, 4))).collect();
    }
    let shift = 64 - 8 * before.size.min(8) as u32;
    // Of bits tested, the ones that count shall be the other way round.
    let goal = if before.a.0 & before.b.0 != 0 { before.a.0 & !before.b.0 } else { before.a.0 | before.b.0 };
    let apart = |c: &Compare| (c.a.0.wrapping_sub(if c.kind == Kind::Bits { goal } else { c.b.0 }) << shift) as i64 >> shift;
    let step = (tried as u32).wrapping_sub(old as u32) as i32 as i64;
    let slope = apart(after).wrapping_sub(apart(before));
    if slope == 0 || step == 0 { return Vec::new(); }
    let x = -(apart(before) as i128) * step as i128 / slope as i128;
    [0, 1, -1].into_iter().map(|d| (Origin::None, 4, (old as u32 as i128 + x + d) as u32 as u64)).filter(|c| c.2 != old & 0xffff_ffff).collect()
}

// ---- where values go ----

/// Places that a value depends on, with what was there.
pub type Sources = Vec<(Origin, u64)>;

/// Follows values through arithmetic, which `Origin` does not. Slow, so only
/// for cases that lead to a decision nothing else has turned yet.
#[derive(Default)]
pub struct Taint {
    r: [Sources; 8],
    xmm: [Sources; 8],
    st: [Sources; 8],
    pub flags: Sources,
    status: Sources,
    words: std::collections::HashMap<u32, Sources>,
    /// Everything looked at, in order.
    pub all: Sources,
    /// What decisions depended on.
    pub decides: Sources,
    /// What addresses came from.
    pub leads: Sources,
    now: Sources,
    at: u32,
    top: u32,
}

fn join(to: &mut Sources, more: &[(Origin, u64)]) {
    for s in more { if to.len() < 8 && !to.iter().any(|t| t.0 == s.0) { to.push(*s); } }
}

impl Taint {
    fn word(&self, m: &Machine, at: u32) -> Sources {
        if let Some(s) = self.words.get(&at) { return s.clone(); }
        match m.memory.origin(at) {
            Origin::None => Vec::new(),
            from if m.memory.allowed(at, 4, false) => vec![(from, u32::from_le_bytes(m.memory.peek(at)) as u64)],
            _ => Vec::new(),
        }
    }
    pub fn register(&self, m: &Machine, n: usize) -> Sources {
        if m.from[n] != Origin::None { vec![(m.from[n], m.r[n] as u64)] } else { self.r[n].clone() }
    }
    pub fn before(&mut self, m: &Machine, op: &super::Op) {
        let mut now = Vec::new();
        self.at = m.address(&op.i);
        self.top = m.top;
        for n in 0..8 {
            if op.reads >> n & 1 != 0 { join(&mut now, &self.register(m, n)); }
            if op.reads >> (8 + n) & 1 != 0 {
                if m.xmm_from[n] != Origin::None { join(&mut now, &[(m.xmm_from[n], u32::from_le_bytes(m.xmm[n][..4].try_into().expect("four bytes")) as u64)]); }
                else { join(&mut now, &self.xmm[n]); }
            }
        }
        if op.loads {
            for k in 0..(op.i.memory_size().size() as u32).div_ceil(4).clamp(1, 4) { join(&mut now, &self.word(m, self.at.wrapping_add(4 * k))); }
            // What is in a table depends on the place in it.
            if op.i.memory_index() != iced_x86::Register::None { join(&mut now, &self.register(m, base::number(op.i.memory_index()))); }
        }
        if op.loads || op.stores { for r in [op.i.memory_base(), op.i.memory_index()] { if r.is_gpr32() { let s = self.register(m, base::number(r)); join_all(&mut self.leads, &s); } } }
        if op.i.is_string_instruction() { for n in [6, 7] { let s = self.word(m, m.r[n]); join(&mut now, &s); } }
        if op.part == super::Part::X87 {
            let other = (0..op.i.op_count()).map(|n| op.i.op_register(n)).filter(|r| r.is_st()).map(|r| r.number() as u32).max().unwrap_or(0);
            for n in [0, other] { join(&mut now, &self.st[(m.top + n & 7) as usize].clone()); }
            if op.i.op0_register() == iced_x86::Register::AX { now = self.status.clone(); }
        }
        // Flags that become a value or decide about one.
        if op.i.rflags_read() & 0x3f != 0 { join(&mut now, &self.flags.clone()); }
        join_all(&mut self.all, &now);
        self.now = now;
    }
    pub fn after(&mut self, m: &Machine, op: &super::Op) {
        let now = std::mem::take(&mut self.now);
        for n in 0..8 {
            if op.writes >> n & 1 != 0 { self.r[n] = now.clone(); }
            if op.writes >> (8 + n) & 1 != 0 { self.xmm[n] = now.clone(); }
        }
        if op.stores && m.memory.origin(self.at) == Origin::None { self.words.insert(self.at, now.clone()); } else if op.stores { self.words.remove(&self.at); }
        if op.i.mnemonic() == iced_x86::Mnemonic::Push { self.words.insert(m.r[4], now.clone()); }
        if op.part == super::Part::X87 && !op.stores && op.writes == 0 {
            if op.i.fpu_stack_increment_info().increment() < 0 { self.st[m.top as usize] = if op.loads { self.word(m, self.at) } else { now.clone() }; }
            else { self.st[m.top as usize] = now.clone(); }
            self.status = now.clone();
        }
        if op.i.rflags_modified() & 0x3f != 0 && op.i.flow_control() == iced_x86::FlowControl::Next { self.flags = now; }
    }
    /// The flags decide about something now.
    pub fn decide(&mut self) { join_all(&mut self.decides, &self.flags); }
    /// A call has changed these registers.
    pub fn forget(&mut self, changed: u32) {
        for n in 0..8 {
            if changed >> n & 1 != 0 { self.r[n].clear(); }
            if changed >> (8 + n) & 1 != 0 { self.xmm[n].clear(); }
        }
    }
}
fn join_all(to: &mut Sources, more: &[(Origin, u64)]) {
    for s in more { if to.len() < 200 && !to.iter().any(|t| t.0 == s.0) { to.push(*s); } }
}
