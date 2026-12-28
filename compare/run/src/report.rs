//! Tells differences from what only looks like one, and puts them into words.
//! The original's value always comes first.

use super::standin::{FLAGS, State, ten};
use conquest_cpu::Cpu;

/// Something that is not the same on both sides.
#[derive(Clone, Debug)]
pub struct Diff {
    pub kind: &'static str,
    pub detail: String,
    /// If it is a word of memory: where, and both values.
    pub word: Option<(u32, u32, u32)>,
}
impl Diff {
    pub fn new(kind: &'static str, detail: String) -> Diff { Diff { kind, detail, word: None } }
    pub fn word(kind: &'static str, place: String, at: u32, a: u32, b: u32) -> Diff { Diff { kind, detail: format!("{place}: {a:08x} / {b:08x}"), word: Some((at, a, b)) } }
    /// Both words are NaNs and no small negative numbers.
    pub fn nans(&self) -> bool { self.word.is_some_and(|w| usual(w.1) && usual(w.2)) }
}

const NAMES: [&str; 8] = ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"];
pub fn name(n: usize) -> String { match n { 0..8 => NAMES[n].into(), 8..16 => format!("xmm{}", n - 8), _ => format!("mm{}", n - 16) } }
pub fn flags(f: u32) -> String {
    [(1, "cf"), (4, "pf"), (0x40, "zf"), (0x80, "sf"), (0x800, "of")].iter().filter(|n| f & n.0 != 0).map(|n| n.1).collect::<Vec<_>>().join(" ")
}

// The compiler may swap the operands of an addition, and then another NaN comes out.
pub fn nan32(v: u32) -> bool { v & 0x7fff_ffff > 0x7f80_0000 }
fn usual(v: u32) -> bool { nan32(v) && (v < 0xffff_0000 || v == !0) }
fn nan64(v: u64) -> bool { v & !(1 << 63) > 0x7ff << 52 }
/// What kind of instruction of the original put a word into memory. Only of floats may there be two different NaNs:
/// -1 and -2 look like NaNs too.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Sort { Plain, Float, /** Of a double. */ Low, /** Of a double. */ High }
/// Address, value, sort.
pub type Word = (u32, u32, Sort);
/// `near`: the words of both sides at a distance.
pub fn same(a: u32, b: u32, sort: Sort, near: impl Fn(i32) -> (u32, u32)) -> bool {
    let long = |low: u32, high: u32| nan64(low as u64 | (high as u64) << 32);
    a == b || match sort {
        Sort::Plain => false,
        Sort::Float => nan32(a) && nan32(b),
        Sort::Low => { let (x, y) = near(4); long(a, x) && long(b, y) }
        Sort::High => { let (x, y) = near(-4); long(x, a) && long(y, b) }
    }
}
/// Floats, or doubles: NaNs made from those have hardly anything in the lower word.
fn same_vector(a: &[u8; 16], b: &[u8; 16]) -> bool {
    (0..2).all(|n| {
        let [x, y] = [a, b].map(|v| u64::from_le_bytes(v[n * 8..n * 8 + 8].try_into().expect("eight bytes")));
        let float = |x: u32, y: u32| x == y || nan32(x) && nan32(y);
        float(x as u32, y as u32) && float((x >> 32) as u32, (y >> 32) as u32) || nan64(x) && nan64(y) && (x | y) & 0x1fff_ffff == 0
    })
}
fn same_float(a: [u8; 10], b: [u8; 10]) -> bool {
    let nan = |v: &[u8; 10]| v[9] & 0x7f == 0x7f && v[8] == 0xff && (v[..7] != [0; 7] || v[7] & 0x7f != 0);
    a == b || nan(&a) && nan(&b)
}

pub fn hex(v: &[u8]) -> String {
    if v.len() % 4 != 0 { return v.iter().rev().map(|b| format!("{b:02x}")).collect(); }
    v.chunks(4).map(|w| format!("{:08x}", u32::from_le_bytes(w.try_into().expect("four bytes")))).collect::<Vec<_>>().join(" ")
}
/// The first word that is not in memory as it should be: address, value, what is there.
pub fn words(wanted: &[Word], word: impl Fn(u32) -> u32) -> Option<(u32, u32, u32)> {
    let near = |at: u32| (wanted.iter().find(|w| w.0 == at).map_or(0, |w| w.1), word(at));
    wanted.iter().find(|&&(at, v, sort)| !same(v, word(at), sort, |d| near(at.wrapping_add_signed(d)))).map(|&(at, v, _)| (at, v, word(at)))
}
/// Differences between the registers in `which` and between the flags in `f`.
pub fn registers(a: &State, b: &State, which: u32, f: u32) -> Option<String> {
    let mut out = Vec::new();
    for n in 0..8 {
        if which >> n & 1 != 0 && a.r[n] != b.r[n] { out.push(format!("{} {:08x} / {:08x}", NAMES[n], a.r[n], b.r[n])); }
        if which >> (8 + n) & 1 != 0 && !same_vector(&a.xmm[n], &b.xmm[n]) { out.push(format!("xmm{n} {} / {}", hex(&a.xmm[n]), hex(&b.xmm[n]))); }
        if which >> (16 + n) & 1 != 0 && a.mm[n] != b.mm[n] { out.push(format!("mm{n} {} / {}", hex(&a.mm[n]), hex(&b.mm[n]))); }
    }
    if (a.flags ^ b.flags) & f != 0 { out.push(format!("flags [{}] / [{}]", flags(a.flags & f), flags(b.flags & f))); }
    if out.is_empty() { None } else { Some(out.join(", ")) }
}
/// Differences of the x87 stack; the `dead` slots that were popped last do not count.
pub fn floats(top: u32, st: &[[u8; 10]; 8], dead: u32, c: &Cpu) -> Option<String> {
    if top != c.ftop() { return Some(format!("top {top} / {}", c.ftop())); }
    (0..8u32.saturating_sub(dead)).find_map(|n| {
        let (a, b) = (st[(top + n & 7) as usize], ten(c.st(n)));
        (!same_float(a, b)).then(|| format!("st{n} {} / {}", hex(&a), hex(&b)))
    })
}

pub fn state(s: &State) -> String {
    let mut out: String = (0..8).map(|n| format!("{} {:08x} ", NAMES[n], s.r[n])).collect();
    out += &format!("[{}]", flags(s.flags & FLAGS));
    out
}
pub fn more_state(s: &State) -> String {
    let v: Vec<String> = (0..8).filter(|&n| s.xmm[n] != [0; 16]).map(|n| format!("xmm{n} {}", hex(&s.xmm[n]))).collect();
    v.join("  ")
}

/// Counts for the last line.
#[derive(Default)]
pub struct Totals {
    pub functions: u32,
    pub complete: u32,
    pub different: u32,
    /// With a `TABLE` line.
    pub strays: u32,
    pub edges: u64,
    pub covered: u64,
    pub proved: u64,
    pub cases: u64,
    pub compared: u64,
    pub steps: u64,
    /// Compared cases by how they ended.
    pub endings: std::collections::BTreeMap<&'static str, u64>,
    /// Cases and functions left out, by reason.
    pub skipped: std::collections::BTreeMap<String, u64>,
}
impl Totals {
    pub fn print(&self, part: &str) {
        let list = |m: Vec<String>| if m.is_empty() { "-".into() } else { m.join(", ") };
        println!("TOTAL\t{part}\tfunctions {}\tcomplete {}\tdifferent {}\tedges {}/{}\tproved {}\tcases {}\tcompared {}\tinstructions {}\tended: {}\tleft out: {}\tnot as in the tables: {}",
            self.functions, self.complete, self.different, self.covered, self.edges, self.proved, self.cases, self.compared, self.steps,
            list(self.endings.iter().map(|(k, n)| format!("{k} {n}")).collect()), list(self.skipped.iter().map(|(k, n)| format!("{k} {n}")).collect()), self.strays);
    }
}
