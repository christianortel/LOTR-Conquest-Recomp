//! Which registers each function takes from its caller, changes and hands back.
//!
//! In generated code the guest's registers are local variables, so the compiler
//! can keep them in real ones. They pass through `Cpu` only where control
//! leaves a function, and then only those the other side looks at.

use crate::discover::{End, Function};
use crate::flags::{direct_call, successors};
use iced_x86::{FlowControl, Instruction, InstructionInfoFactory, OpAccess, OpKind, Register};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;

/// One bit each for eax, ecx, edx, ebx, esp, ebp, esi, edi, xmm0-7 and mm0-7.
pub type Set = u32;
const COUNT: u32 = 24;
const ESP: Set = 1 << 4;
const ALL: Set = 0xff_ffff;
/// What calls through pointers can pass and get back. Unlike direct calls,
/// which the linker may give rules of their own, these follow a convention.
const PASSED: Set = 0x07_07ff;
const RETURNED: Set = 0x01_01ff;

fn name(n: u32) -> String {
    match n {
        0..8 => ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"][n as usize].into(),
        8..16 => format!("x{}", n - 8),
        _ => format!("m{}", n - 16),
    }
}
fn field(n: u32) -> String {
    match n {
        0..8 => format!("c.{}", name(n)),
        8..16 => format!("c.xmm[{}]", n - 8),
        _ => format!("c.mm[{}]", n - 16),
    }
}
fn each(set: Set) -> impl Iterator<Item = u32> {
    (0..COUNT).filter(move |n| set >> n & 1 != 0)
}
pub fn describe(set: Set) -> String {
    each(set).map(name).collect::<Vec<_>>().join(" ")
}
/// Code that hands registers over, and that takes them back.
pub fn store(set: Set) -> String {
    each(set).fold(String::new(), |mut s, n| { let _ = write!(s, "{} = {}; ", field(n), name(n)); s })
}
pub fn load(set: Set) -> String {
    each(set).fold(String::new(), |mut s, n| { let _ = write!(s, "{} = {}; ", name(n), field(n)); s })
}
/// The registers among some words of generated code.
pub fn mentioned(words: &HashSet<&str>) -> Set {
    (0..COUNT).filter(|&n| words.contains(name(n).as_str())).fold(0, |s, n| s | 1 << n)
}
/// Declares registers, taking over those in `loaded`.
pub fn declare(set: Set, loaded: Set) -> String {
    each(set).fold(String::new(), |mut s, n| {
        let v = if loaded >> n & 1 != 0 { field(n) } else if n < 8 { "0".into() } else { "sse::zero()".into() };
        let _ = write!(s, "let mut {}{} = {v}; ", name(n), if n < 8 { ": u32" } else { "" });
        s
    })
}

fn bit(r: Register) -> Set {
    if r.is_gpr() { 1 << (r.full_register32() as u32 - Register::EAX as u32) }
    else if r.is_xmm() { 0x100 << r.number() }
    else if r.is_mm() { 0x1_0000 << r.number() }
    else { 0 }
}

#[derive(Default, Clone, Copy)]
struct Step {
    at: u32,
    reads: Set,
    writes: Set,
    /// Those of `writes` whose old value no longer matters.
    kills: Set,
    call: Option<Callee>,
}
#[derive(Clone, Copy, PartialEq)]
enum Callee {
    Direct(u32),
    /// Through a pointer.
    Unknown,
    /// An unresolved jump through a table, which may stay inside hand-written code.
    Anywhere,
}

impl Step {
    /// `merges` tells whether scalar operations count as reading the lanes of
    /// their destination that they leave alone.
    fn of(info: &mut InstructionInfoFactory, i: &Instruction, merges: bool) -> Step {
        let mut s = Step::default();
        for r in info.info(i).used_registers() {
            let b = bit(r.register());
            let whole = !(r.register().is_gpr() && r.register().size() < 4);
            use OpAccess::*;
            match r.access() {
                Read | CondRead => s.reads |= b,
                Write => { s.writes |= b; if whole { s.kills |= b } else { s.reads |= b } }
                CondWrite | ReadWrite | ReadCondWrite => { s.writes |= b; s.reads |= b }
                None | NoMemAccess => {}
            }
        }
        use iced_x86::Mnemonic::*;
        if !merges && matches!(i.mnemonic(), Cvtsi2ss | Cvtsi2sd | Cvtss2sd | Cvtsd2ss | Cvtpi2ps | Movss | Movsd | Sqrtss | Sqrtsd | Rcpss | Rsqrtss | Movlps | Movlpd) && i.op0_register().is_xmm() && i.op1_register() != i.op0_register() {
            s.reads &= !bit(i.op0_register());
            s.kills |= bit(i.op0_register());
        }
        // The x87 registers are kept apart from the MMX ones they share their
        // place with, so saving the x87 unit does not touch those.
        if matches!(i.mnemonic(), Fnsave | Fsave | Frstor) {
            for set in [&mut s.reads, &mut s.writes, &mut s.kills] { *set &= 0xffff }
        }
        // A register that is both an input and overwritten.
        s.kills &= !s.reads;
        s
    }
}

enum Leave { No, Return, Tail(Callee) }

struct Part { start: u32, steps: Vec<Step>, leave: Leave, next: Vec<usize> }

/// A function reduced to what matters here.
struct Shape { entry: u32, parts: Vec<Part>, segment_writes: usize }

impl Shape {
    fn of(f: &Function, known: &impl Fn(u32) -> bool, merges: bool) -> Shape {
        let callee = |t: u32| if known(t) { Callee::Direct(t) } else { Callee::Unknown };
        let index: HashMap<u32, usize> = f.blocks.keys().enumerate().map(|(n, &b)| (b, n)).collect();
        let mut info = InstructionInfoFactory::new();
        let mut segment_writes = 0;
        let mut parts = Vec::new();
        for (&start, b) in &f.blocks {
            let mut steps: Vec<Step> = Vec::new();
            for i in &b.code {
                let s = Step::of(&mut info, i, merges);
                if i.op_count() > 0 && i.op0_kind() == OpKind::Memory && i.memory_segment() == Register::FS && i.mnemonic() != iced_x86::Mnemonic::Push && i.mnemonic() != iced_x86::Mnemonic::Cmp {
                    segment_writes += 1;
                }
                match steps.last_mut() {
                    Some(l) if l.call.is_none() => {
                        l.reads |= s.reads & !l.kills;
                        l.writes |= s.writes;
                        l.kills |= s.kills & !l.reads;
                    }
                    _ => steps.push(Step { at: 0, ..s }),
                }
                let call = match i.flow_control() {
                    FlowControl::Call if i.near_branch32() == i.next_ip32() => None,
                    FlowControl::Call => Some(direct_call(i).map_or(Callee::Unknown, callee)),
                    FlowControl::IndirectCall => Some(Callee::Unknown),
                    _ => None,
                };
                if call.is_some() {
                    steps.push(Step { at: i.ip32(), call, ..Step::default() });
                }
            }
            let leave = match &b.end {
                End::Return => Leave::Return,
                End::TailCall(t) => Leave::Tail(callee(*t)),
                End::TailIndirect if b.code.last().is_some_and(|i| i.op0_kind() == OpKind::Memory && i.memory_index() != Register::None) => Leave::Tail(Callee::Anywhere),
                End::TailIndirect => Leave::Tail(Callee::Unknown),
                _ => Leave::No,
            };
            parts.push(Part { start, steps, leave, next: successors(&b.end).iter().map(|s| index[s]).collect() });
        }
        Shape { entry: f.entry, parts, segment_writes }
    }
    fn calls(&self) -> impl Iterator<Item = Callee> {
        self.parts.iter().flat_map(|p| p.steps.iter().filter_map(|s| s.call).chain(if let Leave::Tail(c) = p.leave { Some(c) } else { None }))
    }
}

/// What all functions together expect of each other.
pub struct Across {
    shapes: HashMap<u32, Shape>,
    into: HashMap<u32, Set>,
    writes: HashMap<u32, Set>,
    wanted: HashMap<u32, Set>,
    /// Assumed to be read by calls through pointers.
    passed: Set,
}

/// What one function must hand over and take back, and where.
pub struct Plan {
    pub entry: Set,
    /// By the address of each call.
    pub store: HashMap<u32, Set>,
    pub load: HashMap<u32, Set>,
    /// By the start of each block that leaves the function.
    pub leave: HashMap<u32, Set>,
    /// The frame must survive an exception in the function itself, so handlers
    /// have to know where its stack ends at all times.
    pub guarded: bool,
}

impl Across {
    fn into(&self, c: Callee) -> Set {
        match c { Callee::Direct(t) => self.into[&t], Callee::Unknown => self.passed, Callee::Anywhere => ALL }
    }
    fn writes(&self, c: Callee) -> Set {
        match c { Callee::Direct(t) => self.writes[&t], _ => ALL }
    }
    fn leaving(&self, f: u32, l: &Leave) -> Set {
        let back = self.wanted[&f] & self.writes[&f];
        ESP | match l {
            Leave::No => 0,
            Leave::Return => back,
            Leave::Tail(c) => self.into(*c) | (back & !self.writes(*c)),
        }
    }
    /// Walks back through a part from the registers needed after it.
    fn back(&self, p: &Part, mut live: Set, mut each: impl FnMut(&Step, Set)) -> Set {
        for s in p.steps.iter().rev() {
            each(s, live);
            live = ESP | match s.call {
                None => (live & !s.kills) | s.reads,
                Some(c) => (live & !self.writes(c)) | self.into(c),
            };
        }
        live
    }
    /// Registers needed at the start of each part.
    fn live(&self, f: &Shape) -> Vec<Set> {
        let mut live = vec![0; f.parts.len()];
        loop {
            let mut changed = false;
            for (n, p) in f.parts.iter().enumerate().rev() {
                let new = self.back(p, self.after(f, &live, p), |_, _| {});
                changed |= new != live[n];
                live[n] = new;
            }
            if !changed { return live; }
        }
    }
    fn after(&self, f: &Shape, live: &[Set], p: &Part) -> Set {
        p.next.iter().fold(self.leaving(f.entry, &p.leave), |a, &s| a | live[s])
    }
    fn entry_part(f: &Shape) -> usize {
        f.parts.iter().position(|p| p.start == f.entry).expect("a function has its first block")
    }

    /// `pointed` holds the functions whose address exists somewhere, which can
    /// be called from anywhere.
    pub fn find(functions: &BTreeMap<u32, Function>, pointed: &BTreeSet<u32>) -> Across {
        Self::solve(functions, pointed, true, PASSED, RETURNED)
    }
    /// What a function gets from its callers, and what may differ afterwards.
    /// The port's own code around it has to keep to the same.
    pub fn contract(&self, f: u32) -> String {
        format!("gets {}; may change {}", describe(self.into[&f]), describe(self.writes[&f]))
    }
    /// The same as sets, and what callers may look at afterwards.
    pub fn sets(&self, f: u32) -> [Set; 3] { [self.into[&f], self.writes[&f], self.wanted[&f]] }
    fn solve(functions: &BTreeMap<u32, Function>, pointed: &BTreeSet<u32>, merges: bool, passed: Set, returned: Set) -> Across {
        let known = |t: u32| functions.contains_key(&t);
        let list: Vec<&Function> = functions.values().collect();
        let shapes: HashMap<u32, Shape> = std::thread::scope(|s| {
            let jobs: Vec<_> = list.chunks(list.len() / 16 + 1).map(|c| s.spawn(move || c.iter().map(|f| (f.entry, Shape::of(f, &known, merges))).collect::<Vec<_>>())).collect();
            jobs.into_iter().flat_map(|j| j.join().expect("analysis panicked")).collect()
        });
        let mut callers: HashMap<u32, BTreeSet<u32>> = HashMap::new();
        let mut writes: HashMap<u32, Set> = HashMap::new();
        for (&e, f) in &shapes {
            let mut own = f.parts.iter().flat_map(|p| &p.steps).fold(ESP, |a, s| a | s.writes);
            for c in f.calls() {
                match c { Callee::Direct(t) => { callers.entry(t).or_default().insert(e); } _ => own = ALL }
            }
            writes.insert(e, own);
        }
        let mut work: Vec<u32> = shapes.keys().copied().collect();
        while let Some(f) = work.pop() {
            let w = writes[&f];
            for &c in callers.get(&f).into_iter().flatten() {
                let old = writes.get_mut(&c).expect("callers are functions");
                if w & !*old != 0 { *old |= w; work.push(c); }
            }
        }
        let wanted = shapes.keys().map(|&f| (f, ESP | if pointed.contains(&f) { returned } else { 0 })).collect();
        let into = shapes.keys().map(|&f| (f, ESP)).collect();
        let mut a = Across { shapes, into, writes, wanted, passed };
        // What callers of functions that end in an unresolved jump want back
        // is up to the unknown functions jumped to.
        let mut jumped: Set = 0;
        let mut work: BTreeSet<u32> = functions.keys().copied().collect();
        while let Some(e) = work.pop_first() {
            let f = &a.shapes[&e];
            let live = a.live(f);
            let mut asks: Vec<(u32, Set)> = Vec::new();
            let wanted = a.wanted[&e];
            let mut jumps = 0;
            for p in &f.parts {
                match p.leave {
                    Leave::Tail(Callee::Direct(t)) => asks.push((t, wanted)),
                    Leave::Tail(_) => jumps |= wanted,
                    _ => {}
                }
                a.back(p, a.after(f, &live, p), |s, l| if let Some(Callee::Direct(t)) = s.call { asks.push((t, l)) });
            }
            let need = live[Self::entry_part(f)];
            if need & !a.into[&e] != 0 {
                *a.into.get_mut(&e).expect("known") |= need;
                work.extend(callers.get(&e).into_iter().flatten());
            }
            if jumps & !jumped != 0 {
                jumped |= jumps;
                asks.extend(pointed.iter().filter(|p| known(**p)).map(|&p| (p, jumped)));
            }
            for (t, l) in asks {
                let l = l & a.writes[&t];
                let old = a.wanted.get_mut(&t).expect("known");
                if l & !*old != 0 { *old |= l; work.insert(t); }
            }
        }
        a
    }

    pub fn plan(&self, entry: u32) -> Plan {
        let f = &self.shapes[&entry];
        let live = self.live(f);
        let mut plan = Plan { entry: live[Self::entry_part(f)], store: HashMap::new(), load: HashMap::new(), leave: HashMap::new(), guarded: false };
        for p in &f.parts {
            self.back(p, self.after(f, &live, p), |s, l| if let Some(c) = s.call { plan.load.insert(s.at, l & self.writes(c) | ESP); });
        }
        // Forward: which local copies are newer than the ones in `Cpu`.
        let mut newer: Vec<Set> = vec![0; f.parts.len()];
        let mut work: BTreeSet<usize> = (0..f.parts.len()).collect();
        while let Some(n) = work.pop_first() {
            let p = &f.parts[n];
            let mut now = newer[n];
            for s in &p.steps {
                match s.call {
                    None => now |= s.writes,
                    Some(c) => {
                        plan.store.insert(s.at, now & self.into(c) | ESP);
                        now &= !(self.into(c) | self.writes(c));
                    }
                }
            }
            plan.leave.insert(p.start, now & self.leaving(entry, &p.leave) | ESP);
            for &s in &p.next {
                if now & !newer[s] != 0 { newer[s] |= now; work.insert(s); }
            }
        }
        // A helper that only installs or only removes a handler acts for its caller.
        plan.guarded = f.segment_writes > 0 || f.calls().any(|c| matches!(c, Callee::Direct(t) if self.shapes[&t].segment_writes == 1));
        plan
    }

    /// Functions that do not fit the conventions assumed for calls through
    /// pointers. Everything is worked out again without the harmless reads.
    pub fn odd(functions: &BTreeMap<u32, Function>, pointed: &BTreeSet<u32>) -> Vec<String> {
        let a = Self::solve(functions, pointed, false, PASSED & RETURNED, 0);
        let mut out = Vec::new();
        for &f in functions.keys() {
            let shape = &a.shapes[&f];
            let live = a.live(shape);
            let extra = live[Self::entry_part(shape)] & !PASSED;
            if extra != 0 && pointed.contains(&f) {
                out.push(format!("{f:08x} takes {}", describe(extra)));
            }
            for p in &shape.parts {
                a.back(p, a.after(shape, &live, p), |s, l| if s.call == Some(Callee::Unknown) && l & !RETURNED != 0 { out.push(format!("{f:08x} calls at {:08x} and then reads {}", s.at, describe(l & !RETURNED))); });
            }
        }
        out
    }
}
