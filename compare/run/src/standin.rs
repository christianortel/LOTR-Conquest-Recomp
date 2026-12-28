//! Plays the functions that the tested one calls: the same way on both sides,
//! and only what the translator believes about them. The interpreter's side
//! comes first and writes down each call; `Player` holds the translated code
//! to that and does the same to its registers.

use super::Code;
use super::inputs::{self, Case, Want};
use super::report::{self, Diff, Sort, Word};
use crate::{Answer, Engine, Event, Function};
use base::{ESP, Machine, Origin};
use conquest_cpu::{Cpu, F80, X};
use iced_x86::{FlowControl, Mnemonic, OpKind, Register};
use std::collections::{HashMap, HashSet};

/// Registers that calls through pointers can pass, change and give back.
const PASSED: u32 = 0x07_07ff;
const CHANGED: u32 = 0xff_ff07;
const RETURNED: u32 = 0x01_0107;
pub const FLAGS: u32 = 0x8c5;

/// Registers and flags of either side.
#[derive(Clone, Copy, Default)]
pub struct State { pub r: [u32; 8], pub xmm: [[u8; 16]; 8], pub mm: [[u8; 8]; 8], pub flags: u32 }

impl State {
    pub fn of(m: &Machine) -> State {
        let flags = m.cf as u32 | (m.pf as u32) << 2 | (m.zf as u32) << 6 | (m.sf as u32) << 7 | (m.of as u32) << 11;
        State { r: m.r, xmm: m.xmm, mm: m.mm, flags }
    }
    pub fn of_cpu(c: &Cpu) -> State {
        let low = |x: X| -> [u8; 8] { bytes(x)[..8].try_into().expect("eight bytes") };
        State { r: [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi], xmm: c.xmm.map(bytes), mm: c.mm.map(low), flags: c.flags & FLAGS }
    }
    /// Puts the registers in `which` and the flags into a machine.
    pub fn give(&self, m: &mut Machine, which: u32) {
        for n in 0..8 {
            if which >> n & 1 != 0 { m.r[n] = self.r[n]; }
            if which >> (8 + n) & 1 != 0 { m.xmm[n] = self.xmm[n]; }
            if which >> (16 + n) & 1 != 0 { m.mm[n] = self.mm[n]; }
        }
        let f = |n: u32| self.flags >> n & 1 != 0;
        (m.cf, m.pf, m.zf, m.sf, m.of) = (f(0), f(2), f(6), f(7), f(11));
    }
    pub fn give_cpu(&self, c: &mut Cpu, which: u32) {
        let r = [&mut c.eax, &mut c.ecx, &mut c.edx, &mut c.ebx, &mut c.esp, &mut c.ebp, &mut c.esi, &mut c.edi];
        for (n, r) in r.into_iter().enumerate() {
            if which >> n & 1 != 0 { *r = self.r[n]; }
            if which >> (8 + n) & 1 != 0 { c.xmm[n] = vector(self.xmm[n]); }
            if which >> (16 + n) & 1 != 0 { let mut v = [0; 16]; v[..8].copy_from_slice(&self.mm[n]); c.mm[n] = vector(v); }
        }
        c.flags = self.flags;
    }
    /// Fills the registers in `which` with rubbish that is not the same on both sides (0 and 1), not even in single bytes.
    pub fn spoil(&mut self, which: u32, h: u64, side: usize) {
        for n in 0..8 {
            let v = inputs::mix(h, n as u64);
            if which >> n & 1 != 0 { self.r[n] = v as u32 ^ if side == 0 { 0 } else { (v >> 32) as u32 & 0x7f7f_7f7f | 0x0101_0101 }; }
            let lane = |k: u64| (if side == 0 { 0x3f00_0000 } else { 0x4180_8080 }) | (inputs::mix(v, k) as u32 & 0x7f_7f7f);
            if which >> (8 + n) & 1 != 0 { for k in 0..4 { self.xmm[n][k * 4..k * 4 + 4].copy_from_slice(&lane(k as u64).to_le_bytes()); } }
            if which >> (16 + n) & 1 != 0 { for k in 0..2 { self.mm[n][k * 4..k * 4 + 4].copy_from_slice(&lane(k as u64 + 8).to_le_bytes()); } }
        }
    }
}
fn bytes(x: X) -> [u8; 16] { unsafe { core::mem::transmute(x) } }
fn vector(v: [u8; 16]) -> X { unsafe { core::mem::transmute(v) } }
pub fn f80(v: [u8; 10]) -> F80 { let mut w = [0; 16]; w[..10].copy_from_slice(&v); F80(w) }
pub fn ten(v: F80) -> [u8; 10] { v.0[..10].try_into().expect("ten bytes") }

/// One call as the interpreter saw it, and what the stand-in made of it.
pub struct Call {
    /// Where the call or jump is.
    pub at: u32,
    pub to: u32,
    /// None: direct. Otherwise through a pointer, and for jumps from where.
    pub pointer: Option<Option<u32>>,
    pub enter: bool,
    pub before: State,
    /// Registers and flags that must be equal.
    pub same: u32,
    pub flags_in: u32,
    pub back: u32,
    /// Words on the stack that belong to the callee.
    pub arguments: Vec<Word>,
    pub st: [[u8; 10]; 8],
    /// Number of the slots that were popped last and mean nothing.
    pub top: u32,
    pub dead: u32,
    /// For the interpreter and for translated code. They differ only in what no caller may use.
    pub after: [State; 2],
    pub changes: u32,
    /// Of `changes`, what differs between the two.
    pub spoiled: u32,
    pub writes: Vec<(u32, u32)>,
    pub drop: u32,
    pub push: Vec<[u8; 10]>,
    pub pops: u32,
    /// Never comes back, so both sides end here.
    pub last: bool,
    /// Words in memory written since the call before.
    pub stores: Vec<Word>,
}

/// Knows all functions and finds out what is not in the table.
pub struct Cast {
    pub functions: HashMap<u32, &'static Function>,
    pub code: Code,
    pub arena: (u32, u32),
    /// Bytes taken off the stack by calls through pointers, by the place of the call.
    pub pops: HashMap<u32, u32>,
    /// Values a function takes from the x87 stack and how many more or fewer there are afterwards.
    x87: HashMap<u32, Option<(u32, i32)>>,
    /// Places after calls, and whether the code there works with a value on the x87 stack that it has not put there.
    takes: HashMap<u32, bool>,
    /// Like `x87`, but found while answering one question: it depends on where that began.
    found: HashMap<u32, Option<(u32, i32)>>,
}

impl Cast {
    pub fn new(functions: HashMap<u32, &'static Function>, code: Code, arena: (u32, u32), pops: HashMap<u32, u32>) -> Cast { Cast { functions, code, arena, pops, x87: HashMap::new(), takes: HashMap::new(), found: HashMap::new() } }

    /// Writes down call number `n` and changes the machine as the callee might. The return address is at [esp].
    /// None if the stack pointer leads nowhere.
    /// `poison`: registers and flags that hold rubbish since a call through a pointer. `frame`: where the caller's return address is.
    /// `saved`: what no callee overwrites on the stack, as it does not belong to any variable: registers saved there and return addresses.
    pub fn play(&mut self, m: &mut Machine, case: &Case, n: usize, at: u32, to: u32, pointer: Option<Option<u32>>, enter: bool, own: Option<u32>, poison: &mut (u32, u32), dead: u32, frame: u32, saved: &[u32], side: usize, sorts: &HashMap<u32, Sort>) -> Option<Call> {
        let known = self.functions.get(&to).copied();
        let g = if pointer.is_none() { known } else { None };
        let (into, writes, wanted) = g.map_or((PASSED, CHANGED, RETURNED), |g| (g.into, g.writes, g.wanted));
        let (flags_in, flags_out) = g.map_or((0, 0), |g| (g.flags_in, g.flags_out));
        let (esp, before) = (m.r[ESP], State::of(m));
        let key = |k: u64| (n as u64 + 1) << 20 | k;
        // A jump leaves the arguments of the function itself.
        let pops = self.pops.get(&at).copied().or(known.and_then(|g| g.pops)).or(own).unwrap_or(0);
        if !m.memory.allowed(esp, 4 + pops, false) { return None; }
        let back = u32::from_le_bytes(m.memory.peek(esp));
        let word = |m: &Machine, k: u32| m.memory.read32(esp.wrapping_add(4 + 4 * k)).unwrap_or(0);
        let arguments: Vec<Word> = (0..(pops / 4).min(32)).map(|k| { let at = esp + 4 + 4 * k; (at, word(m, k), sorts.get(&at).copied().unwrap_or(Sort::Plain)) }).collect();
        let mut call = Call {
            at, to, pointer, enter, before, same: (into | 1 << ESP) & !poison.0, flags_in: flags_in & !poison.1, back, arguments, st: m.st, top: m.top, dead, after: [before; 2],
            changes: 0, spoiled: 0, writes: Vec::new(), drop: 0, push: Vec::new(), pops,
            stores: Vec::new(),
            last: !enter && g.is_some_and(|g| g.traits.contains('N')),
        };
        // One that never comes back changes nothing that anybody could see.
        if enter || call.last { return Some(call); }

        // Memory. More words than there may be arguments: the program does not notice.
        let count = if pops > 0 { pops / 4 } else { 5 };
        let mut pointers: Vec<u32> = (0..count.min(8)).filter(|k| esp + 4 + 4 * k < frame || esp == frame).map(|k| word(m, k)).collect();
        pointers.extend((0..3).filter(|r| into >> r & 1 != 0).map(|r| m.r[r]));
        let (inside, end) = (esp + 4 + pops, self.arena.0 + self.arena.1 - 64);
        let mut seen = HashSet::new();
        for (k, p) in pointers.into_iter().enumerate() {
            let h = case.number(key(0x100 + k as u64));
            let (likely, room) = if p >= inside && p < frame { (75, (frame - p) / 4) } else if p >= self.arena.0 && p < end { (30, 16) } else { continue };
            if h % 100 >= likely || !seen.insert(p) { continue; }
            for w in 0..(1 + (h >> 8) as u32 % 4).min(room) {
                // A variable can be a single byte right below what must stay.
                let at = p + 4 * w;
                let bytes = if p >= inside && p < frame { (0..4).find(|b| m.memory.read32((at + b) & !3).is_ok_and(|v| saved.contains(&v))).unwrap_or(4) } else { 4 };
                if bytes == 0 { break; }
                let number = call.writes.len();
                let from = Origin::Written(n as u16, number as u8);
                let v = case.changed(from, case.word(key(0x200 + number as u64), Want::Any, self.arena) as u64);
                let v = inputs::merge(m.memory.read32(at).unwrap_or(0) as u64, bytes as u8, v) as u32;
                if m.memory.write32(at, v, from).is_ok() { call.writes.push((at, v)); }
            }
        }

        // Registers.
        let (new, spoiled) = (writes & wanted & !(1 << ESP), writes & !wanted & !(1 << ESP));
        // ebx, ebp, esi and edi mostly come back as they were, though the translator does not always know.
        let h = case.number(key(0x52));
        let kept = new & 0xe8 & if case.seed & Case::CHANGED == 0 { !0 } else { h as u32 };
        for r in 0..8 {
            let from = Origin::Result(n as u16, r as u8);
            if kept >> r & 1 != 0 { continue; }
            if new >> r & 1 != 0 {
                let v = case.changed(from, case.word(key(r), Want::Any, self.arena) as u64) as u32;
                for a in &mut call.after { a.r[r as usize] = v; }
            }
            if new >> (8 + r) & 1 != 0 {
                let from = Origin::Result(n as u16, 8 + r as u8);
                for k in 0..4 {
                    let v = case.float(key(0x10 + r * 4 + k)).to_bits();
                    let v = if k == 0 { case.changed(from, v as u64) as u32 } else { v };
                    for a in &mut call.after { a.xmm[r as usize][k as usize * 4..][..4].copy_from_slice(&v.to_le_bytes()); }
                }
            }
            if new >> (16 + r) & 1 != 0 { for a in &mut call.after { a.mm[r as usize] = case.number(key(0x40 + r)).to_le_bytes(); } }
        }
        // The original's really come back as they were if the translator thinks that they may not but nobody cares.
        let restored = spoiled & 0xe8;
        for (side, a) in call.after.iter_mut().enumerate() {
            a.spoil(spoiled & !restored, case.number(key(0x50)), side);
            for r in (0..8).filter(|r| side == 1 && restored >> r & 1 != 0) { a.r[r] ^= case.number(key(0x53 + r as u64)) as u32 & 0x7f7f_7f7f | 0x0101_0101; }
            let h = case.number(key(0x51)) as u32;
            a.flags = h & flags_out | (if side == 0 { h >> 12 } else { !(h >> 12) }) & FLAGS & !flags_out;
            a.r[ESP] = esp.wrapping_add(4 + pops);
        }
        (call.changes, call.spoiled) = (new | spoiled | 1 << ESP, spoiled);
        // What a known function leaves is certain to mean nothing, so using it would be a mistake.
        *poison = if g.is_none() { (poison.0 & !new | spoiled, FLAGS) } else { (poison.0 & !writes, 0) };

        // The x87 stack. Most results are stored as `f32` next, which keeps the origin only if they came as one.
        let (needs, more) = match g.and_then(|_| self.uses(to)) {
            Some(f) if f.0 <= 3 && (-3..=2).contains(&f.1) => f,
            _ => (0, self.takes(call.back) as i32),
        };
        call.drop = needs;
        for k in 0..(needs as i32 + more).max(0) { call.push.push(inputs::wide(f32::from_bits(case.changed(Origin::Result(n as u16, 16), case.float(key(0x60 + k as u64)).to_bits() as u64) as u32) as f64)); }

        call.after[side].give(m, call.changes);
        for r in 0..8 {
            if (call.changes & !kept & if side == 0 { !restored } else { !0 }) >> r & 1 != 0 { m.from[r] = if new >> r & 1 != 0 { Origin::Result(n as u16, r as u8) } else { Origin::None }; }
            if call.changes >> (8 + r) & 1 != 0 { m.xmm_from[r] = if new >> (8 + r) & 1 != 0 { Origin::Result(n as u16, 8 + r as u8) } else { Origin::None }; }
        }
        m.top = m.top + call.drop & 7;
        for v in &call.push {
            m.top = m.top.wrapping_sub(1) & 7;
            m.st[m.top as usize] = *v;
            x87::mark(m, 0, Origin::Result(n as u16, 16), 4);
        }
        Some(call)
    }

    fn uses(&mut self, f: u32) -> Option<(u32, i32)> {
        if let Some(&known) = self.x87.get(&f) { return known; }
        self.found.clear();
        let found = self.floats(f, 0);
        self.x87.insert(f, found);
        found
    }
    fn takes(&mut self, back: u32) -> bool {
        if let Some(&known) = self.takes.get(&back) { return known; }
        self.found.clear();
        let found = self.takes_float(back, 0);
        self.takes.insert(back, found);
        found
    }
    /// Whether the code at `ip` works with a value on the x87 stack that it has not put there.
    fn takes_float(&mut self, ip: u32, level: u32) -> bool {
        let (mut open, mut seen) = (vec![(ip, 0i32)], HashSet::new());
        while let Some((mut ip, mut have)) = open.pop() {
            while seen.len() < 120 && seen.insert(ip) {
                let Some(op) = self.code.at(ip) else { break };
                let i = self.code.ops[op].i;
                let (needs, more) = x87_use(&i);
                if needs > have { return true; }
                have += more;
                ip = i.next_ip32();
                match i.flow_control() {
                    FlowControl::ConditionalBranch => open.push((i.near_branch32(), have)),
                    FlowControl::UnconditionalBranch => ip = i.near_branch32(),
                    FlowControl::Call if i.near_branch32() != ip => match self.floats(i.near_branch32(), level + 1) {
                        Some((needs, _)) if needs as i32 > have => return true,
                        Some((_, more)) => have += more,
                        None => break,
                    },
                    FlowControl::Next | FlowControl::Call => {}
                    _ => break,
                }
            }
        }
        false
    }
    /// How many values a function takes from the x87 stack, and how many more there are after it. None if that is not clear.
    fn floats(&mut self, f: u32, level: u32) -> Option<(u32, i32)> {
        if let Some(&known) = self.found.get(&f) { return known; }
        if level > 6 { return None; }
        // For functions that call themselves.
        self.found.insert(f, None);
        let (mut open, mut seen, mut lowest, mut end) = (vec![(f, 0i32)], HashSet::new(), 0, None);
        'ways: while let Some((mut ip, mut have)) = open.pop() {
            while seen.insert(ip) {
                if seen.len() > 3000 { break 'ways; }
                let Some(op) = self.code.at(ip) else { break };
                let i = self.code.ops[op].i;
                if i.mnemonic() == Mnemonic::Fninit { have = 0; }
                let (needs, more) = x87_use(&i);
                lowest = lowest.min(have - needs);
                have += more;
                ip = i.next_ip32();
                match i.flow_control() {
                    FlowControl::ConditionalBranch => open.push((i.near_branch32(), have)),
                    FlowControl::UnconditionalBranch => ip = i.near_branch32(),
                    FlowControl::Call if i.near_branch32() != ip => {
                        if self.functions.get(&i.near_branch32()).is_some_and(|g| g.traits.contains('N')) { break; }
                        match self.floats(i.near_branch32(), level + 1) { Some((needs, more)) => { lowest = lowest.min(have - needs as i32); have += more; } None => break }
                    }
                    FlowControl::IndirectCall => have += self.takes_float(ip, level + 1) as i32,
                    FlowControl::Next | FlowControl::Call => {}
                    // The ways seldom disagree; the first is as good as any.
                    FlowControl::Return => { end = end.or(Some(have)); break; }
                    _ => break,
                }
            }
        }
        let found = end.map(|more| (-lowest as u32, more));
        self.found.insert(f, found);
        found
    }
}

/// How many values an instruction needs on the x87 stack and how many it adds.
fn x87_use(i: &iced_x86::Instruction) -> (i32, i32) {
    use Mnemonic::*;
    let more = -i.fpu_stack_increment_info().increment();
    let named = (0..i.op_count()).filter(|&n| i.op_kind(n) == OpKind::Register && i.op_register(n).is_st()).map(|n| i.op_register(n) as i32 - Register::ST0 as i32 + 1).max().unwrap_or(0);
    let needs = match i.mnemonic() {
        Fld => named,
        Fild | Fld1 | Fldz | Fldpi | Fldl2e | Fldl2t | Fldlg2 | Fldln2 | Fldcw | Fnstcw | Fstcw | Fnstsw | Fstsw | Fninit | Finit | Fnclex | Fclex | Fnop | Wait | Ffree | Fldenv | Fnstenv | Fstenv | Fnsave | Fsave | Frstor | Fincstp | Fdecstp => 0,
        Fcompp | Fucompp | Fpatan | Fyl2x | Fyl2xp1 | Fprem | Fprem1 | Fscale => 2,
        _ if more != 0 || named != 0 || super::is_x87(i) => named.max(1),
        _ => 0,
    };
    (needs, more)
}

/// Answers translated code with what `play` wrote down.
pub struct Player<'a> {
    pub calls: &'a [Call],
    /// What must be in memory at each call.
    pub writes: &'a [Vec<Word>],
    pub n: usize,
    /// Give both sides the same rubbish after calls through pointers.
    pub alike: bool,
    pub diff: Option<Diff>,
    pub trace: bool,
    /// More calls than the original made are no mistake.
    pub open: bool,
}

impl Player<'_> {
    fn check(&self, c: &Cpu, e: Event) -> Result<(), Diff> {
        let (to, pointer) = match e { Event::Call { to, .. } => (to, None), Event::Indirect { to, from } => (to, Some(from)) };
        let k = self.calls.get(self.n).ok_or_else(|| Diff::new("call", format!("call {} to {to:08x} only in the translation", self.n)))?;
        let what = format!("call {} at {:08x} to {:08x}", self.n, k.at, k.to);
        if (to, pointer.is_some()) != (k.to, k.pointer.is_some()) || k.pointer.flatten().is_some() && pointer != k.pointer { return Err(Diff::new("call", format!("{what}: the translation goes to {to:08x} {pointer:x?} instead"))); }
        let now = State::of_cpu(c);
        if let Some(d) = report::registers(&k.before, &now, k.same, k.flags_in) { return Err(Diff::new("register at call", format!("{what}: {d}"))); }
        let word = |at: u32| unsafe { conquest_cpu::r32(at) };
        if word(now.r[ESP]) != k.back { return Err(Diff::new("return address", format!("{what}: {:08x} / {:08x}", k.back, word(now.r[ESP])))); }
        if let Some((at, v, w)) = report::words(&k.arguments, word) { return Err(Diff::word("argument", format!("{what}: number {}", (at - now.r[ESP]) / 4 - 1), at, v, w)); }
        if let Some((at, v, w)) = self.writes.get(self.n).and_then(|w| report::words(w, word)) { return Err(Diff::word("memory at call", format!("{what}: {at:08x}"), at, v, w)); }
        report::floats(k.top, &k.st, k.dead, c).map_or(Ok(()), |d| Err(Diff::new("x87 at call", format!("{what}: {d}"))))
    }
}

impl Engine for Player<'_> {
    fn event(&mut self, c: &mut Cpu, e: Event) -> Answer {
        if self.trace { println!("  translated: {e:x?}\n    {}", report::state(&State::of_cpu(c))); }
        if self.open && self.n == self.calls.len() { crate::native::quit(); return Answer::Done; }
        if let Err(d) = self.check(c, e) {
            self.diff = Some(d);
            crate::native::quit();
            return Answer::Done;
        }
        let k = &self.calls[self.n];
        self.n += 1;
        if k.enter { return Answer::Enter; }
        if k.last { crate::native::quit(); return Answer::Done; }
        k.after[1].give_cpu(c, k.changes);
        if self.alike && k.pointer.is_some() { k.after[0].give_cpu(c, k.spoiled); }
        for &(at, v) in &k.writes { unsafe { conquest_cpu::w32(at, v) }; }
        for _ in 0..k.drop { c.fpop(); }
        for v in &k.push { c.fpush(f80(*v)); }
        Answer::Done
    }
}
