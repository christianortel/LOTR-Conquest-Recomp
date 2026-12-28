//! Runs each function in the interpreter, looks for inputs that lead through
//! all of it, runs the translation with the same inputs and compares.
//!
//! Lines written, separated by tabs (hex without prefix; "original / translation"):
//! - `DIFF va name kind case detail`: something differs. `case` is `seed:number`, for `--seed` and `--case`.
//! - `NOTE va name kind case detail`: the function uses a register that a function called through a pointer
//!   has left behind. It differs only if that function leaves different rubbish, so it says nothing about the translator.
//!   Kind `NaN`: only which of two NaNs came out differs. `not aligned`: the same after a 16-byte operand that is not aligned,
//!   where the original would crash. `read`: the translation leaves out a read at which the original faults and whose value changes nothing.
//!   Such cases do not count as compared.
//! - `TABLE va name how-often case detail`: the original mostly does not keep to functions.tsv or calls.tsv. Both sides believe those, so that
//!   is no difference. Either the bytes this function or one called by it takes off the stack are wrong there, or it lacks trait `D`.
//! - `UNSUPPORTED va name - case detail`: the interpreter does not know an instruction.
//! - `OK`, `PARTIAL` or `WRONG va covered/all proved cases compared name`: the function is done. All its edges between blocks
//!   were taken, or some were not, or something differs. `proved` edges were part of a run that was compared to its end,
//!   not only to a fault.
//! - `TOTAL part ...`: one per part of the work, for what this process did.
//!
//! Options: `--shard k/N --after va --only va --list file --all --seed n --execs n`, and for study `--trace [--case n] [--steps]`.

#[path = "inputs.rs"]
pub mod inputs;
#[path = "report.rs"]
pub mod report;
#[path = "standin.rs"]
pub mod standin;

use crate::native::{self, World};
use crate::{Ending, Function};
use base::{Compare, ESP, Flow, Kind, Machine, Origin, PAGE, Stop, number};
use conquest_cpu::Cpu;
use iced_x86::{ConditionCode, CpuidFeature, Decoder, DecoderOptions, FlowControl, Instruction, InstructionInfoFactory, MemorySize, Mnemonic, OpAccess, OpKind, Register, RflagsBits};
use inputs::{Case, Change, Sources, Taint, Want, mix};
use report::{Diff, Sort, Totals, Word};
use standin::{Call, Cast, FLAGS, Player, State};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::Ordering::Relaxed;

pub const NONE: u32 = u32::MAX;
/// The function's own return address. Nothing is there.
const BACK: u32 = 0xbeef;
const FUEL: u32 = 200_000;
/// For a function that has run out of it a few times.
const LESS: u32 = 20_000;
/// So many runs of a function that end properly are compared, even if fewer lead through all of it.
const MANY: u32 = 24;
/// Instructions spent on one function.
const PATIENCE: u64 = 4_000_000;
/// Bytes of the stack above the function's return address, where its caller would be.
const ABOVE: u32 = 0x2000;
const ARGUMENTS: u32 = 24;
/// Registers that functions give back as they were: ebx, ebp, esi, edi.
const SAVED: [usize; 4] = [3, 5, 6, 7];

// ---- code ----

#[derive(Clone, Copy, PartialEq)]
pub enum Part { Int, X87, Simd }

#[derive(Clone, Copy)]
pub struct Op {
    pub i: Instruction,
    pub part: Part,
    /// Registers read (but not those of an address) and written, as in register sets.
    pub reads: u32,
    pub writes: u32,
    /// Flags it sets, at their places in EFLAGS.
    pub sets: u32,
    /// A choice without a jump: `setcc`, `cmovcc`, `sbb`, `adc`.
    chooses: ConditionCode,
    pub loads: bool,
    pub stores: bool,
    /// Of the words it stores, if they are floats.
    sorts: &'static [Sort],
    /// Number of the next instruction, once known.
    next: u32,
    mark: Mark,
}
/// What an instruction means to the function being tested.
#[derive(Clone, Copy)]
struct Mark {
    own: bool,
    /// The start of the block that begins here.
    block: bool,
    /// A jump that counts as call and return; whether through a pointer.
    tail: Option<bool>,
    /// Number of targets of a jump table.
    table: u32,
    /// Edges for a jump that is taken and one that is not.
    edges: [u32; 2],
    /// How the flags stood here in compared cases: a bit for each way.
    stood: u32,
}
const PLAIN: Mark = Mark { own: false, block: false, tail: None, table: 0, edges: [NONE; 2], stood: 0 };

pub fn is_x87(i: &Instruction) -> bool {
    use CpuidFeature::*;
    i.mnemonic() != Mnemonic::Wait && i.cpuid_features().iter().any(|f| matches!(f, FPU | FPU287 | FPU287XL_ONLY | FPU387 | FPU387SL_ONLY)) || matches!(i.mnemonic(), Mnemonic::Fisttp)
}

/// Iced's bits for flags, moved to their places in EFLAGS.
fn flags(f: u32) -> u32 { [(RflagsBits::CF, 1), (RflagsBits::PF, 4), (RflagsBits::ZF, 0x40), (RflagsBits::SF, 0x80), (RflagsBits::OF, 0x800)].iter().filter(|b| f & b.0 != 0).map(|b| b.1).sum() }

fn chooses(i: &Instruction) -> ConditionCode {
    match i.mnemonic() { Mnemonic::Sbb | Mnemonic::Adc => ConditionCode::b, _ if i.flow_control() == FlowControl::Next => i.condition_code(), _ => ConditionCode::None }
}
fn holds(m: &Machine, c: ConditionCode) -> bool {
    use ConditionCode::*;
    match c {
        o => m.of, b => m.cf, e => m.zf, be => m.cf || m.zf, s => m.sf, p => m.pf, l => m.sf != m.of, le => m.zf || m.sf != m.of,
        no => !m.of, ae => !m.cf, ne => !m.zf, a => !m.cf && !m.zf, ns => !m.sf, np => !m.pf, ge => m.sf == m.of, g => !m.zf && m.sf == m.of,
        None => false,
    }
}

fn sorts(i: &Instruction) -> &'static [Sort] {
    use Sort::*;
    match i.memory_size() {
        MemorySize::Float32 => &[Float],
        MemorySize::Float64 => &[Low, High],
        MemorySize::Packed64_Float32 => &[Float; 2],
        MemorySize::Packed128_Float32 => &[Float; 4],
        MemorySize::Packed128_Float64 => &[Low, High, Low, High],
        _ => &[],
    }
}

/// The game's code, decoded as it is needed.
pub struct Code {
    images: Vec<(u32, Vec<u8>)>,
    pub ops: Vec<Op>,
    known: HashMap<u32, u32>,
    info: InstructionInfoFactory,
}
impl Code {
    pub fn new(images: Vec<(u32, Vec<u8>)>) -> Code { Code { images, ops: Vec::new(), known: HashMap::new(), info: InstructionInfoFactory::new() } }
    fn bytes(&self, at: u32) -> Option<&[u8]> { self.images.iter().find(|m| at >= m.0 && at - m.0 < m.1.len() as u32).map(|m| &m.1[(at - m.0) as usize..]) }
    fn word(&self, at: u32) -> Option<u32> { Some(u32::from_le_bytes(self.bytes(at)?.get(..4)?.try_into().ok()?)) }
    /// Number of the instruction at an address.
    pub fn at(&mut self, ip: u32) -> Option<usize> {
        if let Some(&n) = self.known.get(&ip) { return Some(n as usize); }
        let b = self.bytes(ip)?;
        let i = Decoder::with_ip(32, &b[..b.len().min(15)], ip as u64, DecoderOptions::NONE).decode();
        let part = if simd::owns(&i) { Part::Simd } else if is_x87(&i) { Part::X87 } else { Part::Int };
        let bit = |r: Register| if r.is_gpr() { 1 << number(r) } else if r.is_xmm() { 0x100 << r.number() } else if r.is_mm() { 0x1_0000 << r.number() } else { 0u32 };
        let (mut op, mut taken) = (Op { i, part, reads: 0, writes: 0, sets: flags(i.rflags_modified()), chooses: chooses(&i), loads: false, stores: false, sorts: sorts(&i), next: NONE, mark: PLAIN }, 0);
        let info = self.info.info(&i);
        for r in info.used_registers() {
            use OpAccess::*;
            if matches!(r.access(), Read | CondRead | ReadWrite | ReadCondWrite) { op.reads |= bit(r.register()); }
            if matches!(r.access(), Write | CondWrite | ReadWrite | ReadCondWrite) { op.writes |= bit(r.register()); }
        }
        for n in 0..i.op_count() {
            use OpAccess::*;
            let (reads, writes) = (matches!(info.op_access(n), Read | CondRead | ReadWrite | ReadCondWrite), matches!(info.op_access(n), Write | CondWrite | ReadWrite | ReadCondWrite));
            match i.op_kind(n) {
                OpKind::Memory => (op.loads, op.stores) = (reads, writes),
                OpKind::Register if reads => taken |= bit(i.op_register(n)),
                _ => {}
            }
        }
        if i.mnemonic() != Mnemonic::Lea { for r in [i.memory_base(), i.memory_index()] { op.reads &= !(bit(r) & !taken); } }
        self.ops.push(op);
        self.known.insert(ip, self.ops.len() as u32 - 1);
        Some(self.ops.len() - 1)
    }
    /// Forgets everything if it has become a lot.
    fn tidy(&mut self) { if self.ops.len() > 300_000 { self.ops.clear(); self.known.clear(); } }
}

/// The function being tested, seen as a graph.
struct Subject {
    f: &'static Function,
    marked: Vec<usize>,
    edges: HashMap<(u32, u32), u32>,
    /// Choices without a jump count as edges here, (address, 1 or 2), but not in the report.
    covered: Vec<bool>,
    left: usize,
    /// Edges in runs that were compared up to a proper end.
    proved: Vec<bool>,
    /// Edges of each jump table, by the jump.
    tables: HashMap<u32, Vec<u32>>,
}

/// Marks the function's instructions and counts its edges.
fn subject(cast: &mut Cast, f: &'static Function) -> Subject {
    let starts: HashSet<u32> = f.blocks.iter().map(|b| b.0).collect();
    let mut s = Subject { f, marked: Vec::new(), edges: HashMap::new(), covered: Vec::new(), left: 0, proved: Vec::new(), tables: HashMap::new() };
    s.edge(NONE, f.va);
    for &(start, end) in &f.blocks {
        let (mut ip, mut last) = (start, None);
        while ip < end {
            let Some(n) = cast.code.at(ip) else { break };
            cast.code.ops[n].mark.own = true;
            if ip == start { cast.code.ops[n].mark.block = true; }
            s.marked.push(n);
            if cast.code.ops[n].chooses != ConditionCode::None { cast.code.ops[n].mark.edges = [s.edge(ip, 1), s.edge(ip, 2)]; }
            last = Some(n);
            ip = cast.code.ops[n].i.next_ip32();
        }
        let Some(n) = last else { continue };
        let i = cast.code.ops[n].i;
        let (at, next) = (i.ip32(), i.next_ip32());
        let mut edge = |to: u32| if starts.contains(&to) { s.edge(start, to) } else { NONE };
        match i.flow_control() {
            FlowControl::ConditionalBranch => cast.code.ops[n].mark.edges = [edge(i.near_branch32()), edge(next)],
            FlowControl::UnconditionalBranch | FlowControl::IndirectBranch => {
                if let Some(t) = f.tails.iter().find(|t| t.0 == at) { cast.code.ops[n].mark.tail = Some(t.1.is_none()); }
                else if i.flow_control() == FlowControl::UnconditionalBranch { edge(i.near_branch32()); }
                else if let Some(&(_, count)) = f.tables.iter().find(|t| t.0 == at) {
                    cast.code.ops[n].mark.table = count;
                    // Most count from 0, those of the C library's copying from 1 or from below 0.
                    let slot = |k: i32| cast.code.word(i.memory_displacement32().wrapping_add_signed(k * 4)).filter(|t| starts.contains(t));
                    let first = [0, 1].into_iter().chain((1..=count as i32).map(|k| -k)).find(|&k| (k..k + count as i32).all(|k| slot(k).is_some()));
                    let all: Vec<u32> = first.into_iter().flat_map(|k| k..k + count as i32).filter_map(slot).collect();
                    let mut all: Vec<u32> = all.into_iter().map(edge).collect();
                    all.sort_unstable();
                    all.dedup();
                    s.tables.insert(at, all);
                }
            }
            FlowControl::Return | FlowControl::Interrupt | FlowControl::Exception => {}
            FlowControl::Call if cast.functions.get(&i.near_branch32()).is_some_and(|g| g.traits.contains('N')) => {}
            _ => { edge(next); }
        }
    }
    s
}
impl Subject {
    fn edge(&mut self, from: u32, to: u32) -> u32 {
        if let Some(&n) = self.edges.get(&(from, to)) { return n; }
        let n = self.covered.len() as u32;
        self.edges.insert((from, to), n);
        self.covered.push(false);
        self.proved.push(false);
        self.left += 1;
        n
    }
    fn open(&self, goal: u32) -> bool {
        if goal & TABLE != 0 && goal != NONE { self.tables.get(&(goal & !TABLE)).is_some_and(|t| t.iter().any(|&e| !self.covered[e as usize])) } else { self.covered.get(goal as usize).is_some_and(|c| !c) }
    }
}
/// Cases without a new edge until the search starts afresh.
const STUCK: u32 = 100;
/// A depth at which nothing is repaired any more.
const NEVER: u32 = 1000;
/// Marks a goal that is any missing edge of the table jump at this address.
const TABLE: u32 = 0x8000_0000;

// ---- the interpreter's side ----

#[derive(Clone, Copy, PartialEq, Debug)]
enum End {
    Returned(u32),
    Stopped(Stop),
    /// A call at this address to a function that never returns.
    NoReturn(u32),
    BadSwitch(u32),
    /// Control left the function's blocks: from, to.
    Away(u32, u32),
    /// The stack pointer or a return address was lost inside a function that really runs, or before a jump to another one.
    /// Translated code does not follow that, and the game does not do it.
    Lost(u32),
}

/// A decision whose other way has not been taken yet.
#[derive(Clone)]
struct Seen {
    goal: u32,
    /// The latest first.
    compares: Vec<Compare>,
    /// Of a table: its index, and how many there are.
    index: Option<(u32, Origin, u32)>,
    taint: Sources,
}
impl Seen {
    /// The comparison that decided it.
    fn main(&self) -> Option<&Compare> {
        // After `fcom` the status word is tested, which has no origin.
        let float = self.compares.iter().find(|c| c.kind == Kind::Float);
        match self.compares.first()? { c if c.kind == Kind::Bits && (c.a.1, c.b.1) == (Origin::None, Origin::None) => float.or(Some(c)), c => Some(c) }
    }
}

struct Trace {
    start: State,
    m: Machine,
    end: End,
    calls: Vec<Call>,
    edges: Vec<u32>,
    seen: Vec<Seen>,
    stored: Stored,
    steps: u32,
    /// Of the x87 stack.
    dead: u32,
    /// Registers and flags that still hold what a function called through a pointer has left.
    poison: (u32, u32),
    /// The last instruction.
    ip: u32,
    taint: Option<Box<Taint>>,
    /// How often each of `edges` was taken.
    counts: Vec<u32>,
    /// When studying: comparisons at decisions of all kinds, an even choice of them.
    turns: Vec<Compare>,
    /// The last comparisons before the end.
    recent: Vec<Compare>,
    /// The game would have crashed at a 16-byte operand, or a float was stored across two words: NaNs are not recognised there.
    odd: bool,
    /// It has worked with floats.
    floats: bool,
    /// Ways flags stood at a decision that no compared case has had yet: number of the instruction, flags.
    stands: Vec<(u32, u32)>,
    /// When studying: words where a store wrote what was there already. If the translation has forgotten it, that does not show.
    silent: Vec<u32>,
}
struct Frame { f: &'static Function, tail: bool, back: u32 }

pub struct Bench {
    world: World,
    cast: Cast,
    /// What arena and stack hold when no case has changed them.
    fill: Vec<(u32, Vec<u8>)>,
    s: Subject,
    trace: bool,
    steps: bool,
}

impl Bench {
    /// The stack pointer at the start.
    fn entry(&self, case: &Case) -> u32 { self.world.stack.0 + self.world.stack.1 - ABOVE - (case.seed >> 20 & 3) as u32 * 4 }
    /// The state at the start for one side: registers, x87 registers, and memory to change.
    fn begin(&self, case: &Case, side: usize) -> (State, [[u8; 10]; 8], Vec<(u32, Vec<u8>)>) {
        let (f, arena) = (self.s.f, self.cast.arena);
        let mut s = State::default();
        let esp = self.entry(case);
        for n in 0..8 {
            let want = if matches!(n, 0 | 2) { Want::Any } else { Want::Pointer };
            // Handlers of exceptions find their function's frame through ebp.
            let v = if n == 5 && case.number(5) % 4 != 0 { esp + 0x200 + (case.number(6) as u32 % 64) * 16 } else { case.word(n, want, arena) };
            s.r[n as usize] = case.changed(Origin::Register(n as u8), v as u64) as u32;
            for k in 0..4 {
                let v = case.float(0x20 + n * 4 + k).to_bits() as u64;
                let v = if k == 0 { case.changed(Origin::Xmm(n as u8), v) } else { v };
                s.xmm[n as usize][k as usize * 4..][..4].copy_from_slice(&(v as u32).to_le_bytes());
            }
            s.mm[n as usize] = case.number(0x40 + n).to_le_bytes();
        }
        let h = case.number(0x50);
        s.spoil(!f.into, h, side);
        s.flags = h as u32 & f.flags_in | (if side == 0 { h >> 32 } else { !h >> 32 }) as u32 & FLAGS & !f.flags_in;
        s.r[ESP] = esp;
        let st = core::array::from_fn(|n| inputs::wide(case.float(0x60 + n as u64) as f64));
        let mut words = BACK.to_le_bytes().to_vec();
        for k in 0..ARGUMENTS { words.extend(case.word(0x80 + k as u64, Want::Any, arena).to_le_bytes()); }
        let mut puts = vec![(esp, words)];
        for &(at, size, v) in &case.set { if let Origin::Memory(at) = at { puts.push((at, v.to_le_bytes()[..size as usize].to_vec())); } }
        (s, st, puts)
    }

    /// Runs the original with the rubbish of one side. `study` follows values through arithmetic.
    fn interpret(&mut self, case: &Case, study: bool, fuel: u32, side: usize) -> Trace {
        let f = self.s.f;
        let (start, st, puts) = self.begin(case, side);
        let mut m = Machine::new(self.world.memory(), self.world.teb);
        start.give(&mut m, !0);
        m.st = st;
        for n in 0..8 {
            if f.into >> n & 1 != 0 && n != ESP { m.from[n] = Origin::Register(n as u8); }
            if f.into >> (8 + n) & 1 != 0 { m.xmm_from[n] = Origin::Xmm(n as u8); }
        }
        for (at, data) in &puts { overlay(&mut m.memory, *at, data); }
        let entry = start.r[ESP];
        let mut t = Trace { start, m, end: End::Returned(0), calls: Vec::new(), edges: Vec::new(), seen: Vec::new(), stored: Stored::default(), steps: 0, dead: 0, poison: (0, 0), ip: f.va, taint: study.then(Box::default), counts: Vec::new(), turns: Vec::new(), recent: Vec::new(), odd: false, floats: false, stands: Vec::new(), silent: Vec::new() };
        let odd = simd::UNALIGNED.load(Relaxed);
        let mut frames: Vec<Frame> = Vec::new();
        let mut poison = (0, 0);
        let mut recent: VecDeque<(u32, Compare)> = VecDeque::new();
        // Values on the x87 stack, and the most there have been.
        let (mut depth, mut high) = (0i32, 0i32);
        let (mut block, mut turns) = (NONE, 0u64);
        let Some(mut pc) = self.cast.code.at(f.va) else { t.end = End::Away(NONE, f.va); return t };
        let m = &mut t.m;
        t.end = 'run: loop {
            let op = self.cast.code.ops[pc];
            let (i, ip, next) = (op.i, op.i.ip32(), op.i.next_ip32());
            t.ip = ip;
            t.steps += 1;
            if t.steps > fuel || t.calls.len() > 3000 { break End::Stopped(Stop::Fuel); }
            if frames.is_empty() && op.mark.block {
                let e = self.s.edge(block, ip);
                match t.edges.iter().position(|&x| x == e) { Some(n) => t.counts[n] += 1, None => { t.edges.push(e); t.counts.push(1); } }
                block = ip;
                if self.trace { println!("block {ip:08x}  {}", report::state(&State::of(m))); }
            }
            if self.steps && self.trace { println!("    {ip:08x} {i:<40} {}  st {}", report::state(&State::of(m)), report::hex(&m.st(0))); }
            if op.mark.table != 0 && frames.is_empty() && self.s.open(TABLE | ip) {
                let r = if i.memory_index() != Register::None { i.memory_index() } else { i.op0_register() };
                let mut taint = Sources::new();
                if let (Some(x), true) = (&t.taint, r.is_gpr32()) { taint = x.register(m, number(r)); taint.extend(x.flags.iter().copied()); }
                let index = r.is_gpr32().then(|| (m.r[number(r)], m.from[number(r)], op.mark.table));
                note(&mut t.seen, TABLE | ip, &recent, t.steps, 64, index, taint);
            }
            if op.mark.edges != [NONE; 2] && frames.is_empty() {
                let way = m.cf as u32 | (m.pf as u32) << 1 | (m.zf as u32) << 2 | (m.sf as u32) << 3 | (m.of as u32) << 4;
                if op.mark.stood >> way & 1 == 0 && !t.stands.contains(&(pc as u32, way)) { t.stands.push((pc as u32, way)); }
            }
            if op.chooses != ConditionCode::None && frames.is_empty() {
                let yes = holds(m, op.chooses);
                let (e, goal) = (op.mark.edges[!yes as usize], op.mark.edges[yes as usize]);
                match t.edges.iter().position(|&x| x == e) { Some(n) => t.counts[n] += 1, None => { t.edges.push(e); t.counts.push(1); } }
                if !self.s.covered[goal as usize] { let taint = t.taint.as_ref().map_or(Vec::new(), |x| x.flags.clone()); note(&mut t.seen, goal, &recent, t.steps, 14, None, taint); }
                if study { turns += 1; keep(&mut t.turns, turns, t.steps, &recent); }
                if let Some(x) = &mut t.taint { x.decide(); }
            }
            if let Some(x) = &mut t.taint { x.before(m, &op); }
            t.floats |= op.part != Part::Int;
            if op.stores { t.stored.add(m.address(&i), i.memory_size().size() as u32, op.sorts); }
            let (top, esp, edi) = (m.top, m.r[ESP], m.r[7]);
            let floats = (op.stores && !op.sorts.is_empty()).then(|| m.address(&i));
            let old: Vec<(u32, u32)> = if study && op.stores && t.silent.len() < 16 { words(m.address(&i), i.memory_size().size() as u32).take(4).filter_map(|w| Some((w, m.memory.read32(w).ok()?))).collect() } else { Vec::new() };
            let done = match op.part {
                Part::Int => int::step(m, &i),
                Part::X87 => x87::step(m, &i).map(|_| Flow::Next),
                Part::Simd => simd::step(m, &i).map(|_| Flow::Next),
            };
            let flow = match done { Ok(flow) => flow, Err(e) => { for c in m.compares.drain(..) { recent.push_front((t.steps, c)); } if let Stop::Divide(_) = e { note(&mut t.seen, NONE, &recent, t.steps, 1, None, Vec::new()); } break End::Stopped(e) } };
            if let Some(x) = &mut t.taint { x.after(m, &op); }
            for w in floats.into_iter().flat_map(|at| (0..op.sorts.len() as u32).map(move |n| at.wrapping_add(4 * n))) {
                if m.memory.read32(w).is_ok_and(report::nan32) { t.stored.nans.extend((0..4).map(|n| w.wrapping_add(n))); }
            }
            for (at, v) in old { if m.memory.read32(at) == Ok(v) && !t.silent.contains(&at) { t.silent.push(at); } }
            if m.r[ESP] < esp && i.is_stack_instruction() { let at = if i.mnemonic() == Mnemonic::Enter { esp - 4 } else { m.r[ESP] }; t.stored.add(at, esp - at, &[]); }
            if m.r[7] != edi && i.is_string_instruction() && op.i.op0_kind() == OpKind::MemoryESEDI {
                let size = i.memory_size().size() as u32;
                let (at, count) = if m.df { (m.r[7].wrapping_add(size), edi.wrapping_sub(m.r[7])) } else { (edi, m.r[7].wrapping_sub(edi)) };
                t.stored.add(at, count, &[]);
            }
            poison = (poison.0 & !(op.writes & !op.reads), poison.1 & !op.sets);
            if op.part == Part::X87 {
                let up = (top.wrapping_sub(m.top) & 7) as i32;
                depth += if up > 4 { up - 8 } else { up };
                high = high.max(depth);
                if matches!(i.mnemonic(), Mnemonic::Fninit | Mnemonic::Fnsave) { high = depth + 8; }
            }
            if !m.compares.is_empty() {
                for c in m.compares.drain(..) { recent.push_front((t.steps, c)); }
                recent.truncate(6);
            }

            // Where to go on.
            let (mut to, mut call) = (next, None);
            match flow {
                Flow::Next => {}
                Flow::Branch { taken, to: target } => {
                    if taken { to = target; }
                    if study { turns += 1; keep(&mut t.turns, turns, t.steps, &recent); }
                    if let Some(x) = &mut t.taint { x.decide(); }
                    let goal = op.mark.edges[taken as usize];
                    if frames.is_empty() && goal != NONE && !self.s.covered[goal as usize] {
                        let taint = t.taint.as_ref().map_or(Vec::new(), |x| x.flags.clone());
                        note(&mut t.seen, goal, &recent, t.steps, 14, None, taint);
                    }
                }
                Flow::Jump(target) => {
                    // The recompiler takes jump tables from the patched image.
                    let table = i.memory_index() != Register::None && i.memory_base() == Register::None;
                    let target = if table { self.cast.code.word(m.address(&i)).unwrap_or(target) } else { target };
                    let tail = match frames.last() { None => op.mark.tail, Some(fr) => fr.f.tails.iter().find(|t| t.0 == ip).map(|t| t.1.is_none()) };
                    match tail {
                        Some(pointer) => call = Some((target, pointer.then_some(Some(ip)), true)),
                        // An index can also be so large that the entry's address wraps around to a good one, which the translation does not follow.
                        None if op.mark.table != 0 && frames.is_empty() && (i.memory_index() != Register::None && (m.r[number(i.memory_index())] as i32).checked_mul(i.memory_index_scale() as i32).is_none()
                            || !self.cast.code.at(target).is_some_and(|n| self.cast.code.ops[n].mark.block)) => break End::BadSwitch(ip),
                        None => to = target,
                    }
                }
                // Reads its own address.
                Flow::Call(target) if target == next && i.op0_kind() == OpKind::NearBranch32 => {}
                Flow::Call(target) => call = Some((target, (i.op0_kind() != OpKind::NearBranch32 || !self.cast.functions.contains_key(&target)).then_some(None), false)),
                Flow::Return(target) => loop {
                    match frames.pop() { None => break 'run End::Returned(target), Some(fr) if fr.tail => {} Some(fr) if fr.back != target => break 'run End::Lost(ip), Some(_) => { to = target; break } }
                },
            }
            if let Some((target, pointer, tail)) = call {
                let g = self.cast.functions.get(&target).copied();
                // What a function that really runs calls runs too, but in every other case only if it has to: that leads further.
                let enter = g.is_some_and(|g| pointer.is_none() && g.traits.contains('D') || !frames.is_empty() && case.deep());
                let (n, dead) = (t.calls.len(), (high - depth).clamp(0, 8) as u32);
                let own = if tail && frames.is_empty() { f.pops } else { None };
                let stores = t.stored.take(m, self.world.stack);
                let saved: Vec<u32> = SAVED.iter().map(|&r| start.r[r]).chain(frames.iter().map(|f| f.back)).collect();
                let Some(mut c) = self.cast.play(m, case, n, ip, target, pointer, enter, own, &mut poison, dead, if tail { m.r[ESP] } else { entry }, &saved, side, &t.stored.sorts) else { break End::Lost(ip) };
                c.stores = stores;
                if self.trace {
                    println!("call {n} at {ip:08x} to {target:08x}{}{}  {}", if pointer.is_some() { " through a pointer" } else { "" }, if enter { ", entered" } else { "" }, report::state(&c.before));
                    if !enter { println!("  gives {}  pops {}, writes {:08x?}, x87 -{} +{}", report::state(&c.after[0]), c.pops, c.writes, c.drop, c.push.len()); }
                }
                depth += c.push.len() as i32 - c.drop as i32;
                high = high.max(depth);
                if let Some(x) = &mut t.taint { x.forget(c.changes); }
                to = c.back;
                t.calls.push(c);
                if enter {
                    frames.push(Frame { f: g.expect("entered functions are known"), tail, back: to });
                    to = target;
                } else if t.calls[n].last { break End::NoReturn(ip); }
                else if tail {
                    loop { match frames.pop() { None => break 'run End::Returned(to), Some(fr) if fr.tail => {} Some(_) => break } }
                }
            }
            let known = if to == next && op.next != NONE { Some(op.next as usize) } else { self.cast.code.at(to) };
            let Some(n) = known else { break if frames.is_empty() { End::Away(ip, to) } else { End::Lost(ip) } };
            if to == next { self.cast.code.ops[pc].next = n as u32; }
            if frames.is_empty() && !self.cast.code.ops[n].mark.own { break End::Away(ip, to); }
            pc = n;
        };
        t.recent = recent.into_iter().map(|c| c.1).collect();
        t.odd = t.stored.odd || simd::UNALIGNED.load(Relaxed) != odd;
        (t.dead, t.poison) = ((high - depth).clamp(0, 8) as u32, poison);
        if self.trace { println!("original ends with {:x?} after {} instructions  {}\n  {}", t.end, t.steps, report::state(&State::of(&t.m)), report::more_state(&State::of(&t.m))); }
        t
    }
}

/// What the original has stored.
#[derive(Default)]
struct Stored {
    /// Since the last call: address, bytes.
    places: Vec<(u32, u32)>,
    /// Words that hold floats.
    sorts: HashMap<u32, Sort>,
    /// A float lies across two words.
    odd: bool,
    /// Bytes of floats that were NaNs, unless other instructions have written there since.
    nans: HashSet<u32>,
    /// Words stored 16 bytes at a time. That is not volatile in the translation, so at a fault it may not have happened yet.
    wide: HashSet<u32>,
}
/// The words with bytes of a place; not more than anyone wants to look at.
fn words(at: u32, bytes: u32) -> impl Iterator<Item = u32> { (at / 4..=at.saturating_add(bytes.clamp(1, 0x4000) - 1) / 4).map(|w| w * 4) }
impl Stored {
    fn add(&mut self, at: u32, bytes: u32, sorts: &[Sort]) {
        self.places.push((at, bytes));
        if !self.sorts.is_empty() { for w in words(at, bytes) { self.sorts.remove(&w); } }
        if bytes == 16 { self.wide.extend(words(at, 16)); } else if !self.wide.is_empty() { for w in words(at, bytes) { self.wide.remove(&w); } }
        if sorts.is_empty() && !self.nans.is_empty() { for n in 0..bytes.min(0x4000) { self.nans.remove(&at.wrapping_add(n)); } }
        self.odd |= at % 4 != 0 && !sorts.is_empty();
        if at % 4 == 0 { for (n, &s) in sorts.iter().enumerate() { self.sorts.insert(at.wrapping_add(4 * n as u32), s); } }
    }
    fn sort(&self, at: u32) -> Sort { self.sorts.get(&at).copied().unwrap_or(Sort::Plain) }
    /// The words stored since the last call, as they are now. What lies below the stack pointer is dead.
    fn take(&mut self, m: &Machine, stack: (u32, u32)) -> Vec<Word> {
        let mut all: Vec<u32> = self.places.drain(..).flat_map(|(at, n)| words(at, n)).collect();
        all.sort_unstable();
        all.dedup();
        all.retain(|&at| !(at >= stack.0 && at < m.r[ESP]) && at / PAGE != m.teb / PAGE);
        all.truncate(0x1000);
        all.into_iter().filter_map(|at| Some((at, m.memory.read32(at).ok()?, self.sort(at)))).collect()
    }
}
/// Keeps an even choice of all decisions.
fn keep(turns: &mut Vec<Compare>, n: u64, now: u32, recent: &VecDeque<(u32, Compare)>) {
    let Some(c) = recent.front().filter(|c| now - c.0 < 14 && (c.1.a.1, c.1.b.1) != (Origin::None, Origin::None)) else { return };
    if turns.len() < 100 { turns.push(c.1); } else if let Some(old) = turns.get_mut((mix(n, 0) % n) as usize) { *old = c.1; }
}

/// Keeps the first and the last time a decision was made.
fn note(seen: &mut Vec<Seen>, goal: u32, recent: &VecDeque<(u32, Compare)>, now: u32, within: u32, index: Option<(u32, Origin, u32)>, taint: Sources) {
    let compares = recent.iter().take_while(|c| now - c.0 <= within).map(|c| c.1).collect();
    let new = Seen { goal, compares, index, taint };
    match seen.iter().enumerate().filter(|s| s.1.goal == goal).map(|s| s.0).nth(1) { Some(last) => seen[last] = new, None => seen.push(new) }
}

/// Changes memory for the interpreter without anyone noticing that it was changed.
fn overlay(m: &mut base::Memory, at: u32, data: &[u8]) {
    for (n, &b) in data.iter().enumerate() {
        let a = at.wrapping_add(n as u32);
        let page = m.pages.entry(a / PAGE).or_insert_with(|| {
            let mut p = Box::new([0; PAGE as usize]);
            p.copy_from_slice(real(a / PAGE));
            p
        });
        page[(a % PAGE) as usize] = b;
    }
}
fn real(page: u32) -> &'static [u8] { unsafe { core::slice::from_raw_parts((page * PAGE) as *const u8, PAGE as usize) } }

// ---- the translation's side ----

type Pages = HashMap<u32, Box<[u8; PAGE as usize]>>;

/// The original stopped at a read that the translation has left out.
const UNREAD: &str = "read that nothing needs";
/// Both stopped, but the compiler has moved a 16-byte access.
const MOVED: &str = "fault, reads in another order";

enum Outcome { Same(&'static str), Differs(Diff), Skipped(&'static str) }

impl Bench {
    /// Runs the translation for a case that the interpreter has run, and compares.
    fn compare(&mut self, case: &Case, t: &Trace, alike: bool) -> Outcome {
        match t.end {
            End::Stopped(Stop::Fuel) => return Outcome::Skipped("ran too long"),
            End::Lost(_) => return Outcome::Skipped("lost its stack"),
            End::Stopped(Stop::Unsupported(_)) => return Outcome::Skipped("unsupported instruction"),
            End::Stopped(Stop::Unsteady(_)) => return Outcome::Skipped("differs from run to run"),
            End::Stopped(Stop::Fault { at, write, .. }) if !self.world.absent(at, write) || !self.world.absent(at.wrapping_add(15), write) => return Outcome::Skipped("would use memory of this program"),
            _ => {}
        }
        // What the original has written before each call. Rubbish may differ: that is what is not the same with other rubbish.
        let (mut writes, mut other): (Vec<Vec<Word>>, _) = (Vec::new(), None);
        if !matches!(t.end, End::Returned(_)) || t.calls.iter().any(|c| !c.stores.is_empty()) {
            let trace = std::mem::replace(&mut self.trace, false);
            let b = self.interpret(case, false, FUEL, 1);
            self.trace = trace;
            for (a, b) in t.calls.iter().zip(&b.calls) {
                if (a.at, a.to, a.before.r[ESP]) != (b.at, b.to, b.before.r[ESP]) { break; }
                let known: HashSet<&Word> = b.stores.iter().collect();
                writes.push(a.stores.iter().filter(|w| known.contains(w)).copied().collect());
            }
            if !matches!(t.end, End::Returned(_)) { other = Some(b.m.memory.pages); }
        }
        let f = self.s.f;
        let (start, st, puts) = self.begin(case, 1);
        for (at, data) in &puts { self.world.put(*at, data); }
        let mut c = Cpu::new();
        start.give_cpu(&mut c, !0);
        for v in st.iter().rev() { c.fpush(standin::f80(*v)); }
        // The compiler leaves out reads whose result nothing needs, so the translation may get past them.
        let reads = matches!(t.end, End::Stopped(Stop::Fault { write: false, .. })) && self.cast.code.at(t.ip).is_some_and(|n| !self.cast.code.ops[n].stores);
        let mut player = Player { calls: &t.calls, writes: &writes, n: 0, alike, diff: None, trace: self.trace, open: reads };
        let ending = self.world.run(f.run, &mut c, &mut player, 1000);
        let (n, diff) = (player.n, player.diff);
        let dirty = self.world.dirty();
        if self.trace { println!("translation ends with {ending:x?} after {n} calls  {}\n  {}", report::state(&State::of_cpu(&c)), report::more_state(&State::of_cpu(&c))); }
        let r = match diff { Some(d) => Err(d), None => self.compare_end(t, &start, &c, ending, n, reads) };
        let r = r.and_then(|how| if how == UNREAD { Ok(how) } else { self.compare_memory(t, other.as_ref()).map_or(Ok(how), Err) });
        // Pages only the translation changed: only now is their old content back.
        let copies: Vec<(u32, Vec<u8>)> = if r.as_ref().is_ok_and(|&how| how != UNREAD) { dirty.iter().filter(|p| !t.m.memory.pages.contains_key(p)).map(|&p| (p, real(p).to_vec())).collect() } else { Vec::new() };
        self.world.reset();
        for p in dirty.iter().copied().chain(puts.iter().flat_map(|p| p.0 / PAGE..=(p.0 + p.1.len() as u32 - 1) / PAGE)) { self.refill(p); }
        let mut late = None;
        for (p, new) in copies {
            let mut before = real(p).to_vec();
            for (at, data) in &puts { for (n, &b) in data.iter().enumerate() { let a = at + n as u32; if a / PAGE == p { before[(a % PAGE) as usize] = b; } } }
            late = late.or_else(|| self.differs(t, p, &before, &new, None));
        }
        if let Ok(UNREAD) = r { return Outcome::Skipped(UNREAD); }
        match (r, late) { (Err(d), _) | (Ok(_), Some(d)) => Outcome::Differs(d), (Ok(how), None) => Outcome::Same(how) }
    }
    fn refill(&self, page: u32) {
        for (start, data) in &self.fill {
            let at = (page * PAGE).wrapping_sub(*start) as usize;
            if at < data.len() { unsafe { core::ptr::copy_nonoverlapping(data[at..].as_ptr(), (page * PAGE) as *mut u8, PAGE as usize) }; }
        }
    }

    fn compare_end(&mut self, t: &Trace, start: &State, c: &Cpu, ending: Ending, calls: usize, reads: bool) -> Result<&'static str, Diff> {
        let (f, m) = (self.s.f, &t.m);
        // The compiler splits operands of more than four bytes.
        let size = self.cast.code.at(t.ip).map_or(1, |n| self.cast.code.ops[n].i.memory_size().size() as u32);
        let near = |a: u32, b: u32| a.wrapping_sub(b) < 16 || b.wrapping_sub(a) < 16;
        let how = match (t.end, ending) {
            (End::Returned(_), Ending::Returned) => "return",
            (End::Stopped(Stop::Fault { at, write, .. }), Ending::Fault { at: a, write: w }) if calls == t.calls.len() => {
                // For the processor `add [x], y` is a write from the start, and at the end of the address space all is one.
                let same = if at >= !15 { near(at, a) } else { a.wrapping_sub(at) < if size > 4 { size } else { 1 } && (write == w || !write && !reads) };
                // Which of its two operands `cmps` reads first does not matter.
                let other = self.cast.code.at(t.ip).is_some_and(|n| matches!(self.cast.code.ops[n].i.mnemonic(), Mnemonic::Cmpsb | Mnemonic::Cmpsw | Mnemonic::Cmpsd)) && !w && (m.r[6] == a || m.r[7] == a);
                if same || other { "fault" } else if self.moved(t, a) { MOVED } else if reads && self.unneeded(t) { UNREAD }
                else { return Err(Diff::new("ending", format!("{:x?} at {:08x} / {ending:x?}, both after {calls} calls", t.end, t.ip))); }
            }
            // An operand of 16 bytes that is not aligned is an access violation without an address.
            (End::Stopped(Stop::Fault { at, .. }), Ending::Other(0xc000_0005)) if (at >= !15 || size == 16 && at % 16 != 0) && calls == t.calls.len() => "fault",
            (End::Stopped(Stop::Fault { .. }), _) if reads && calls == t.calls.len() && self.unneeded(t) => return Ok(UNREAD),
            (End::Stopped(Stop::Divide(_)), Ending::Divide) => "division",
            (End::Stopped(Stop::Trap(at)), Ending::Stop(a) | Ending::Unsupported(a)) if near(at, a) => "trap",
            (End::NoReturn(_), Ending::Quit) => "no return",
            // An index can lead so far away that there is no table to read.
            (End::BadSwitch(at), Ending::BadSwitch(a)) if at == a => "bad switch",
            (End::Stopped(Stop::Fault { .. }), Ending::BadSwitch(a)) if t.ip == a => "bad switch",
            _ => return Err(Diff::new("ending", format!("{:x?} at {:08x} after {} calls / {ending:x?} after {calls}", t.end, t.ip, t.calls.len()))),
        };
        if calls != t.calls.len() { return Err(Diff::new("call", format!("{} calls / {calls}", t.calls.len()))); }
        if how != "return" { return Ok(how); }
        let (a, b) = (State::of(m), State::of_cpu(c));
        let check = |kind, d: Option<String>| d.map_or(Ok(()), |d| Err(Diff::new(kind, d)));
        check("register", report::registers(&a, &b, f.writes & f.wanted & !t.poison.0 | 1 << ESP, f.flags_out & !t.poison.1))?;
        let kept = !f.writes & !(1 << ESP);
        check("register changed", report::registers(&t.start, &a, kept, 0).map(|d| format!("before / after the original: {d}")))?;
        check("register changed", report::registers(start, &b, kept, 0).map(|d| format!("before / after the translation: {d}")))?;
        check("x87", report::floats(m.top, &m.st, t.dead, c))?;
        let (u, chain) = (self.world.after, u32::from_le_bytes(m.memory.peek(self.world.teb)));
        let same = |what: &str, a: u32, b: u32| if a == b { Ok(()) } else { Err(Diff::new("control", format!("{what} {a:x} / {b:x}"))) };
        same("control word", m.control as u32 & 0xf3f, u.control as u32 & 0xf3f)?;
        same("mxcsr", m.mxcsr & 0xffc0, u.mxcsr & 0xffc0)?;
        same("direction flag", m.df as u32, c.df as u32)?;
        same("id flag", m.id as u32, (c.id_flag != 0) as u32)?;
        same("fs:[0]", chain, u.chain)?;
        Ok(how)
    }
    /// Whether an access soon after the one that stopped the original leads to `a`, and one of the two is of 16 bytes.
    /// Those are not volatile in the translation, so the compiler may change their order.
    fn moved(&mut self, t: &Trace, a: u32) -> bool {
        let mut m = Machine::new(self.world.memory(), self.world.teb);
        m.memory.pages = t.m.memory.pages.clone();
        State::of(&t.m).give(&mut m, !0);
        let (mut ip, mut first, mut lost) = (t.ip, None, 0);
        for _ in 0..80 {
            let Some(op) = self.cast.code.at(ip).map(|n| self.cast.code.ops[n]) else { return false };
            let size = if op.loads || op.stores { op.i.memory_size().size() as u32 } else { 0 };
            if (*first.get_or_insert(size == 16) || size == 16) && a.wrapping_sub(m.address(&op.i)) < size { return true; }
            // What was not read is not known.
            let base = [op.i.memory_base(), op.i.memory_index()].into_iter().filter(|r| r.is_gpr32()).fold(0, |all, r| all | 1 << number(r));
            if (op.loads || op.stores) && base & lost != 0 { return false; }
            lost = if op.reads & lost != 0 { lost | op.writes } else { lost & !op.writes };
            let done = match op.part { Part::Int => int::step(&mut m, &op.i), Part::X87 => Ok(Flow::Next), Part::Simd => simd::step(&mut m, &op.i).map(|_| Flow::Next) };
            ip = match done { Ok(Flow::Next) => op.i.next_ip32(), Ok(Flow::Branch { taken: true, to }) => to, Ok(Flow::Branch { .. }) => op.i.next_ip32(), Ok(Flow::Jump(to)) if op.mark.tail.is_none() => to, Err(Stop::Fault { .. }) => { lost |= op.writes; op.i.next_ip32() } _ => return false };
        }
        false
    }
    /// Whether nothing looks at what this instruction reads: the recompiler and the compiler leave such reads out.
    fn unneeded(&mut self, t: &Trace) -> bool {
        let mut ip = t.ip;
        // Whatever is there, `and` with 0 gives 0. The compiler makes a branch of that, although the read is volatile.
        if self.cast.code.at(ip).map(|n| self.cast.code.ops[n].i).is_some_and(|i| i.mnemonic() == Mnemonic::And && i.op0_register().is_gpr32() && t.m.r[number(i.op0_register())] == 0) { return true; }
        // The compiler also leaves out all that is only worked out from 16 bytes that nothing needs.
        let (mut values, mut flags, mut wide) = (None, 0, false);
        for _ in 0..200 {
            let Some(op) = self.cast.code.at(ip).map(|n| self.cast.code.ops[n]) else { return false };
            let i = op.i;
            if let Some(v) = &mut values {
                let used = [i.memory_base(), i.memory_index()].into_iter().filter(|r| r.is_gpr32()).fold(op.reads, |all, r| all | 1 << number(r));
                // `xor eax, eax`
                let clears = matches!(i.mnemonic(), Mnemonic::Xor | Mnemonic::Sub | Mnemonic::Xorps | Mnemonic::Pxor) && i.op1_kind() == OpKind::Register && i.op0_register() == i.op1_register();
                if self::flags(i.rflags_read()) & flags != 0 { return false; }
                if used & *v != 0 && !clears {
                    if !wide || op.stores || op.part == Part::X87 || i.flow_control() != FlowControl::Next { return false; }
                    *v |= op.writes;
                    flags |= op.sets;
                    ip = i.next_ip32();
                    continue;
                }
                *v &= !op.writes;
                flags &= !op.sets;
            } else if op.writes | op.sets != 0 && op.part != Part::X87 && i.flow_control() == FlowControl::Next && !i.is_string_instruction() && !op.stores { (values, flags, wide) = (Some(op.writes), op.sets, i.memory_size().size() == 16); }
            else { return false; }
            if values == Some(0) && flags == 0 { return true; }
            match i.flow_control() {
                FlowControl::Next | FlowControl::ConditionalBranch => ip = i.next_ip32(),
                FlowControl::UnconditionalBranch => ip = i.near_branch32(),
                // No function gives flags back that way.
                FlowControl::Return if wide => return values.is_some_and(|v| v & (self.s.f.wanted & self.s.f.writes | 1 << ESP) == 0),
                FlowControl::Return | FlowControl::Call | FlowControl::IndirectCall => return values == Some(0),
                _ => return false,
            }
        }
        false
    }
    /// Everything the interpreter wrote, against what is really there now. `other`: its pages with other rubbish. Before the
    /// function returns there may still be rubbish in its frame, and that is what is not the same in both.
    fn compare_memory(&self, t: &Trace, other: Option<&Pages>) -> Option<Diff> {
        let mut pages: Vec<u32> = t.m.memory.pages.keys().copied().filter(|&p| p != self.world.teb / PAGE).collect();
        pages.sort_unstable();
        pages.into_iter().find_map(|p| self.differs(t, p, &t.m.memory.pages[&p][..], real(p), other))
    }
    fn differs(&self, t: &Trace, page: u32, a: &[u8], b: &[u8], other: Option<&Pages>) -> Option<Diff> {
        if a == b { return None; }
        let dead = self.world.stack.0..t.m.r[ESP];
        let word = |v: &[u8], at: u32| v.chunks_exact(4).nth(at.wrapping_sub(page * PAGE) as usize / 4).map_or(0, |w| u32::from_le_bytes(w.try_into().expect("four bytes")));
        let near = |at: u32| (word(a, at), word(b, at));
        let late = |at: u32| matches!(t.end, End::Stopped(Stop::Fault { .. })) && t.stored.wide.contains(&at);
        let rubbish = |at: u32| other.is_some_and(|o| o.get(&page).is_none_or(|o| word(&o[..], at) != word(a, at)));
        let at = (0..PAGE / 4).filter(|&n| a[n as usize * 4..][..4] != b[n as usize * 4..][..4]).map(|n| page * PAGE + n * 4)
            .find(|&at| !dead.contains(&at) && !report::same(near(at).0, near(at).1, t.stored.sort(at), |d| near(at.wrapping_add_signed(d))) && !late(at) && !rubbish(at))?;
        let (entry, arena) = (t.start.r[ESP], self.cast.arena);
        let place = if at >= self.world.stack.0 && at < self.world.stack.0 + self.world.stack.1 { format!("stack, return address {:+#x}", at.wrapping_sub(entry) as i32) } else if at.wrapping_sub(arena.0) < arena.1 { "arena".into() } else { "global".into() };
        Some(Diff::word("memory", format!("{at:08x} ({place})"), at, near(at).0, near(at).1))
    }
}

// ---- the search for inputs ----

#[derive(Default)]
struct Try {
    case: Case,
    goal: u32,
    /// Repairs so far, and at which instructions.
    depth: u32,
    at: Vec<u32>,
    probe: Option<Probe>,
    /// To be compared in any case.
    check: bool,
}
/// Finds out how a value moves a comparison: the value at `from` was `old` and is now `tried`.
struct Probe { from: Origin, old: u64, tried: u64, before: Compare, many: u32 }
/// A case worth going on from. `decides`: what its decisions depend on, `leads`: its addresses. `proper`: it does not end with a fault. `floats`: it works with them.
struct Kept { case: Case, studied: bool, proper: bool, floats: bool, edges: Vec<u32>, origins: Sources, hot: Sources, decides: Sources, leads: Sources, turns: Vec<Compare> }

#[derive(Default)]
struct Hunt {
    seed: u64,
    /// Repairs of faults and answers of probes; the last one first.
    fixes: Vec<Try>,
    /// Repairs at places that have been repaired again and again: probably a loop.
    later: VecDeque<Try>,
    /// Tries for edges not taken yet; the least tried edge first.
    ways: Vec<Try>,
    kept: Vec<Kept>,
    /// Those from before it started afresh.
    past: Vec<Kept>,
    /// Edges reached since the search last started afresh, and how many cases were made from nothing since.
    known: HashSet<u32>,
    fresh: u32,
    done: HashSet<u64>,
    /// Per goal: tries thought of, tries made.
    tries: HashMap<u32, (u32, u32)>,
    faults: HashMap<(u32, Origin), u32>,
    /// Ways that ended with a fault, as a number made of all that happened.
    ends: HashMap<u64, u32>,
    cases: u32,
    /// Since a new edge was found or the search started afresh.
    idle: u32,
    compared: u32,
    returned: u32,
    steps: u64,
    /// Edges with a rough number of times they were taken in one run.
    rounds: HashSet<(u32, u32)>,
    /// Runs that did not end.
    long: u32,
    kinds: HashMap<&'static str, u32>,
    /// Edges of the run made last, and whether it came to a proper end.
    last: (Vec<u32>, bool),
    /// Kinds of `NOTE` lines.
    noted: HashSet<&'static str>,
    /// Runs that came back, how many of them did not do what the tables say, and the first of those.
    back: u32,
    strays: u32,
    stray: Option<(u32, String)>,
    /// With `--trace`: all cases by number, and which one to show.
    list: HashMap<u32, Case>,
    show: Option<u32>,
}
impl Hunt {
    fn note(&mut self, o: &Options, f: &Function, n: u32, kind: &'static str, detail: &str) {
        if self.noted.insert(kind) { println!("NOTE\t{:08x}\t{}\t{kind}\t{}:{n}\t{detail}", f.va, f.name, o.seed); }
    }
    /// Another start gets further than more of the same. What has been reached stays reached.
    fn afresh(&mut self) {
        self.seed = mix(self.seed, 0xf5e5);
        self.fixes.clear();
        self.later.clear();
        self.ways.clear();
        self.past.append(&mut self.kept);
        self.known.clear();
        self.tries.clear();
        self.faults.clear();
        self.ends.clear();
        self.rounds.clear();
        (self.fresh, self.idle) = (0, 0);
    }
}

struct Options { shard: (u32, u32), after: u32, only: Vec<u32>, all: bool, seed: u64, execs: u32, trace: bool, steps: bool, case: Option<u32> }

fn options(args: &[String]) -> Result<Options, String> {
    let mut o = Options { shard: (0, 1), after: 0, only: Vec::new(), all: false, seed: 1, execs: 300, trace: false, steps: false, case: None };
    let mut args = args.iter();
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or(format!("{a} needs a value"));
        let hex = |s: &str| u32::from_str_radix(s.trim().trim_start_matches("0x"), 16).map_err(|_| format!("not an address: {s}"));
        fn decimal<T: std::str::FromStr>(s: &str) -> Result<T, String> { s.parse().map_err(|_| format!("not a number: {s}")) }
        match a.as_str() {
            "--shard" => { let v = value()?; let (k, n) = v.split_once('/').ok_or("--shard needs k/N")?; o.shard = (decimal(k)?, decimal::<u32>(n)?.max(1)); }
            "--after" => o.after = hex(value()?)?,
            "--only" => for v in value()?.split(',') { o.only.push(hex(v)?) },
            "--list" => {
                let path = value()?;
                let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
                for w in text.lines().filter_map(|l| l.split_whitespace().next()) { o.only.push(hex(w)?); }
            }
            "--all" => o.all = true,
            "--seed" => o.seed = decimal(value()?)?,
            "--execs" => o.execs = decimal(value()?)?,
            "--trace" => o.trace = true,
            "--steps" => (o.trace, o.steps) = (true, true),
            "--case" => o.case = Some(decimal(value()?)?),
            _ => return Err(format!("unknown option {a}")),
        }
    }
    Ok(o)
}

impl Bench {
    /// Whether a value can be changed there: not in what is read-only, the thread's block or the return address.
    fn usable(&self, at: Origin, size: u8, entry: u32) -> bool {
        match at {
            Origin::None => false,
            Origin::Memory(at) => {
                let end = at as u64 + size as u64;
                self.world.regions.iter().any(|r| r.2 && at >= r.0 && end <= r.1 as u64) && at / PAGE != self.world.teb / PAGE && !(at < entry + 4 && end > entry as u64)
            }
            _ => true,
        }
    }

    fn attempt(&mut self, o: &Options, h: &mut Hunt, totals: &mut Totals, t: Try) {
        let key = t.case.set.iter().fold(mix(t.case.seed, t.case.salt), |k, c| {
            let (sort, place) = match c.0 { Origin::None => (0, 0), Origin::Register(n) => (1, n as u64), Origin::Xmm(n) => (2, n as u64), Origin::Memory(a) => (3, a as u64), Origin::Result(n, r) => (4, (n as u64) << 8 | r as u64), Origin::Written(n, w) => (5, (n as u64) << 8 | w as u64) };
            k.wrapping_add(mix(mix(sort << 40 | place, c.1 as u64), c.2))
        });
        if !h.done.insert(key) { h.idle += 1; return; }
        let (n, r) = (h.cases, self.interpret(&t.case, false, if h.long < 4 { FUEL } else { LESS }, 0));
        h.long += (r.end == End::Stopped(Stop::Fuel)) as u32;
        h.cases += 1;
        h.idle += 1;
        h.steps += r.steps as u64;
        if o.trace {
            println!("case {n} for {:x} depth {}: {:x?} at {:08x}, {} edges, last {:x?}", t.goal, t.depth, r.end, r.ip, r.edges.len(), t.case.set.last());
            h.list.insert(n, t.case.clone());
        }
        // With changed registers after calls a function may well lose its way.
        if let (End::Returned(to), 0) = (r.end, t.case.seed & Case::CHANGED) {
            h.back += 1;
            if let Some(d) = self.stray(&r, to) { h.strays += 1; h.stray.get_or_insert((n, d)); }
        }
        let proper = matches!(r.end, End::Returned(_) | End::NoReturn(_) | End::BadSwitch(_) | End::Away(..) | End::Stopped(Stop::Divide(_) | Stop::Trap(_)));
        let mut new = false;
        for &e in &r.edges { if !std::mem::replace(&mut self.s.covered[e as usize], true) { self.s.left -= 1; } new |= h.known.insert(e); }
        // Going round a loop twice or more often is something new too, but not as important.
        let mut more = false;
        for (&e, &n) in r.edges.iter().zip(&r.counts) { if n > 1 { more |= h.rounds.insert((e, if n > 8 { 9 } else if n > 3 { 4 } else { n })); } }
        if new { h.idle = 0; h.faults.clear(); }
        if new || more && h.kept.len() < 200 { h.kept.push(Kept { case: t.case.clone(), studied: false, proper, floats: r.floats, edges: r.edges.clone(), origins: Vec::new(), hot: Vec::new(), decides: Vec::new(), leads: Vec::new(), turns: Vec::new() }); }
        let entry = r.start.r[ESP];
        for s in &r.seen {
            // A division by zero.
            if s.goal == NONE {
                for c in s.compares.iter().flat_map(inputs::flips).filter(|c| self.usable(c.0, c.1, entry)).take(2) { if t.depth < 20 { h.fixes.push(Try { case: t.case.with(&[c]), goal: NONE, depth: t.depth + 5, ..Try::default() }); } }
            } else if self.s.open(s.goal) && (new || !h.tries.contains_key(&s.goal)) { self.steer(h, &t.case, s, entry); }
        }
        if let Some(p) = &t.probe { if self.s.open(t.goal) { if let Some(c) = r.seen.iter().find(|s| s.goal == t.goal).and_then(|s| subject_of(s, t.goal)) { self.answer(h, &t, p, &c); } } }
        if let End::Stopped(Stop::Fault { at, via, .. }) = r.end {
            // Not if the goal was within reach, and not twice for what goes the same way.
            let missed = t.goal != NONE && !new && r.seen.iter().any(|s| s.goal == t.goal);
            let way = r.edges.iter().zip(&r.counts).fold(mix(r.ip as u64, r.calls.len() as u64), |k, (&e, &n)| mix(k, (e as u64) << 32 | n as u64));
            let count = h.ends.entry(way).or_default();
            *count += 1;
            if t.depth < 60 && !missed && (new || *count <= 3) { self.mend(h, &t, &r, at, via); }
        }

        if new || t.check || !r.stands.is_empty() || n % 7 == 3 || h.returned < MANY || proper && r.edges.iter().any(|&e| !self.s.proved[e as usize]) { self.verify(o, h, totals, n, &t.case, &r); }
        h.last = (r.edges, proper);
    }

    /// What the function has done to its caller that the tables do not know of.
    fn stray(&self, r: &Trace, to: u32) -> Option<String> {
        let (f, a, b) = (self.s.f, &r.start.r, &r.m.r);
        // Pieces of functions, which are entered with an open frame, are marked in the tables: their `pops` is unknown.
        if to != BACK { return f.pops.map(|_| format!("returns to {to:08x}")); }
        let took = b[ESP].wrapping_sub(a[ESP] + 4) as i32;
        if f.pops.map_or(took < 0 && !f.traits.contains('D'), |n| n as i32 != took) { return Some(format!("takes {took} bytes off the stack and not {}", f.pops.map_or("?".into(), |n| n.to_string()))); }
        let changed: Vec<String> = SAVED.iter().filter(|&&r| a[r] != b[r]).map(|&r| report::name(r)).collect();
        (!changed.is_empty() && !f.traits.contains('D')).then(|| format!("does not give back {}", changed.join(" ")))
    }

    /// Cases that take the other way at a decision.
    fn steer(&self, h: &mut Hunt, case: &Case, s: &Seen, entry: u32) {
        let used = &mut h.tries.entry(s.goal).or_default().0;
        if s.goal & TABLE == 0 && *used > 24 { return; }
        let mut add = |c: Change| if self.usable(c.0, c.1, entry) { h.ways.push(Try { case: case.with(&[c]), goal: s.goal, depth: 0, ..Try::default() }); *used += 1; };
        if s.goal & TABLE != 0 {
            let main = s.main().filter(|c| c.kind == Kind::Difference && c.b.1 == Origin::None && c.b.0 <= 1024 && self.usable(c.a.1, c.size, entry));
            match (main, s.index) {
                (Some(c), _) => for v in 0..=c.b.0 { add((c.a.1, c.size, v)) },
                (None, Some((_, from, count))) => for v in 0..count as u64 { add((from, 4, v)) },
                _ => {}
            }
            return;
        }
        let main = s.main().copied();
        for c in main.iter().chain(s.compares.iter().filter(|c| main.is_none_or(|m| m.at != c.at))).take(3) { for c in inputs::flips(c) { add(c); } }
    }

    /// Gives a pointer to what was used as one and is none.
    fn mend(&mut self, h: &mut Hunt, t: &Try, r: &Trace, at: u32, via: [Origin; 2]) {
        let entry = r.start.r[ESP];
        let count = h.faults.entry((r.ip, via[0])).or_default();
        *count += 1;
        if *count > 6 { return; }
        let Some(n) = self.cast.code.at(r.ip) else { return };
        let i = self.cast.code.ops[n].i;
        let base = if !i.is_string_instruction() { i.memory_base() } else if at == r.m.r[7] { Register::EDI } else { Register::ESI };
        let index = i.memory_index();
        // Where the base and the index come from, and what was there.
        let value = |g: Register| if g.is_gpr32() { r.m.r[number(g)] as u64 } else { 0 };
        let mut sources = [vec![(via[0], value(base))], vec![(via[1], value(index))]];
        let fits = base.is_gpr32() && r.m.memory.allowed(r.m.r[number(base)], 1, false);
        let known = via.map(|v| self.usable(v, 4, entry));
        if known == [false; 2] || base.is_gpr32() && !fits && !known[0] {
            let study = self.interpret(&t.case, true, LESS, 0);
            h.cases += 1;
            h.steps += study.steps as u64;
            if let (Some(x), true) = (&study.taint, study.ip == r.ip) {
                for ((s, r), known) in sources.iter_mut().zip([base, index]).zip(known) { if r.is_gpr32() && !known { *s = x.register(&study.m, number(r)); } }
            }
        }
        let mut path = t.at.clone();
        path.push(r.ip);
        let again = t.at.iter().filter(|&&a| a == r.ip).count();
        let mut add = |from: Origin, v: u32| if self.usable(from, 4, entry) {
            let new = Try { case: t.case.with(&[(from, 4, v as u64)]), goal: NONE, depth: t.depth + 1, at: path.clone(), ..Try::default() };
            if again < 3 { h.fixes.push(new) } else { h.later.push_back(new) }
        };

        let number = h.cases as u64;
        let place = |k: usize| t.case.place(0x7000 + number * 8 + k as u64, self.cast.arena);
        // Things larger than the arena, too, have the part in it that is used here.
        let fresh = |k: usize, old: u64| { let (p, far) = (place(k), at.wrapping_sub(old as u32) as i32); if (-0x800..0x4000).contains(&far) { p } else { p.wrapping_sub(far as u32) } };
        // The last one is tried first.
        let alone = base == Register::None && i.memory_index_scale() == 1;
        // `[edi+eax]`: either may be the pointer.
        if !fits && !alone && i.memory_index_scale() == 1 { for (k, &(s, old)) in sources[1].iter().take(2).enumerate().rev() { add(s, fresh(6 + k, old)); } }
        if fits { for (k, &(s, old)) in sources[0].iter().take(2).enumerate().rev() { add(s, fresh(k, old)); } }
        for (k, &(s, old)) in sources[1].iter().take(2).enumerate().rev() { add(s, if alone { fresh(2 + k, old) } else { t.case.number(0x7100 + k as u64) as u32 % 4 }); }
        if !fits { for (k, &(s, old)) in sources[0].iter().take(3).enumerate().rev() { add(s, fresh(4 + k, old)); } }
        // In a loop: what ends it.
        if again > 1 { for c in r.recent.iter().take(3).flat_map(inputs::flips).filter(|c| c.1 == 4) { add(c.0, c.2 as u32); } }
        // An index into a table that is made of several values: all of them small.
        if base == Register::None && sources[1].len() > 1 {
            let small: Vec<Change> = sources[1].iter().enumerate().filter(|s| self.usable(s.1.0, 4, entry)).map(|(k, s)| (s.0, 4, t.case.number(0x7200 + number * 8 + k as u64) % 4)).collect();
            h.fixes.push(Try { case: t.case.with(&small), goal: NONE, depth: t.depth + 1, at: path.clone(), ..Try::default() });
        }
    }

    /// Runs one of the kept cases again to see what its open decisions depend on. False if there is none left.
    fn think(&mut self, h: &mut Hunt) -> bool {
        let Some(k) = h.kept.iter().rposition(|k| !k.studied) else { return false };
        self.study(h, k);
        true
    }
    fn study(&mut self, h: &mut Hunt, k: usize) {
        h.kept[k].studied = true;
        let case = h.kept[k].case.clone();
        let r = self.interpret(&case, true, LESS, 0);
        h.cases += 1;
        h.steps += r.steps as u64;
        let entry = r.start.r[ESP];
        for s in r.seen.iter().filter(|s| s.goal != NONE && self.s.open(s.goal)) {
            let Some(before) = subject_of(s, s.goal) else { continue };
            let many = if s.goal & TABLE != 0 { if before.b.1 == Origin::None && before.b.0 != 0 { before.b.0.min(1024) as u32 } else { s.index.map_or(0, |i| i.2) } } else { 0 };
            for (n, &(from, old)) in s.taint.iter().filter(|s| self.usable(s.0, 4, entry)).take(6).enumerate() {
                if h.kept[k].hot.iter().all(|x| x.0 != from) { h.kept[k].hot.push((from, old)); }
                let tried = if before.kind == Kind::Float { ((f32::from_bits(old as u32) + 1.0).to_bits()) as u64 } else { (old as u32).wrapping_add(1) as u64 };
                h.ways.push(Try { case: case.with(&[(from, 4, tried)]), goal: s.goal, depth: 0, probe: Some(Probe { from, old, tried, before, many }), ..Try::default() });
                if n > 2 { continue; }
                for v in [0, 1, !0, case.place(0x7200 + n as u64, self.cast.arena)] { h.ways.push(Try { case: case.with(&[(from, 4, v as u64)]), goal: s.goal, depth: 0, ..Try::default() }); }
            }
        }
        let loud: Vec<Change> = r.silent.iter().filter(|&&w| self.usable(Origin::Memory(w), 4, entry)).filter_map(|&w| Some((Origin::Memory(w), 4, !r.m.memory.read32(w).ok()? as u64))).collect();
        if !loud.is_empty() { h.fixes.push(Try { case: case.with(&loud), goal: NONE, check: true, ..Try::default() }); }
        h.kept[k].turns = r.turns.into_iter().filter(|c| self.usable(c.a.1, c.size, entry) || self.usable(c.b.1, c.size, entry)).collect();
        let Some(x) = r.taint else { return };
        h.kept[k].origins = x.all.iter().copied().filter(|s| self.usable(s.0, 4, entry)).collect();
        (h.kept[k].decides, h.kept[k].leads) = (x.decides, x.leads);
    }
    /// A probe came back: works out which value turns the decision.
    fn answer(&self, h: &mut Hunt, t: &Try, p: &Probe, after: &Compare) {
        let mut add = |v: u64, first: bool| {
            let t = Try { case: t.case.with(&[(p.from, 4, v)]), goal: t.goal, depth: 0, ..Try::default() };
            if first { h.fixes.push(t) } else { h.ways.push(t) }
        };
        if p.many == 0 { for c in inputs::solve(&p.before, after, p.old, p.tried).into_iter().rev() { add(c.2, true); } return; }
        for v in 0..=p.many as u64 {
            let (mut a, mut b) = (p.before, *after);
            (a.kind, b.kind, a.b.0, b.b.0) = (Kind::Difference, Kind::Difference, v, v);
            if let Some(c) = inputs::solve(&a, &b, p.old, p.tried).first() { add(c.2, false); }
        }
    }

    /// The next try for an edge: one that has had the fewest so far.
    fn way(&self, h: &mut Hunt) -> Option<Try> {
        h.ways.retain(|t| self.s.open(t.goal));
        let made = |t: &Try| h.tries.get(&t.goal).map_or(0, |n| n.1);
        let n = (0..h.ways.len()).min_by_key(|&n| (made(&h.ways[n]), n))?;
        let t = h.ways.remove(n);
        h.tries.entry(t.goal).or_default().1 += 1;
        Some(t)
    }
    /// Any decision of a run the other way, by a single change.
    fn turn(&self, k: &Kept, x: u64) -> Option<Case> {
        if k.turns.is_empty() { return None; }
        let entry = self.entry(&k.case);
        let all: Vec<Change> = inputs::flips(&k.turns[(x >> 8) as usize % k.turns.len()]).into_iter().filter(|c| self.usable(c.0, c.1, entry)).collect();
        if all.is_empty() { None } else { Some(k.case.with(&[all[(x >> 20) as usize % all.len()]])) }
    }
    /// Something else: a kept case with a few values changed at random, or a new one.
    fn wild(&self, h: &Hunt) -> Case {
        let x = mix(h.seed, 0x31d ^ (h.cases as u64) << 16 ^ h.idle as u64);
        if h.kept.is_empty() || x % 5 == 0 { return Case::fresh(h.seed, 0x4000_0000 + (x >> 8) as u32 % 0x1000_0000); }
        let k = &h.kept[(x >> 8) as usize % h.kept.len()];
        // For loops that must end sooner or later.
        if x >> 32 & 1 != 0 { if let Some(case) = self.turn(k, x >> 33) { return case; } }
        let mut case = k.case.clone();
        for n in 0..1 + (x >> 40) % 3 {
            let y = mix(x, n);
            let from = if y % 3 != 0 && !k.hot.is_empty() { &k.hot } else { &k.origins };
            if from.is_empty() { case.salt = case.salt.wrapping_add(y); continue; }
            let (at, old) = from[(y >> 8) as usize % from.len()];
            let v = match y >> 32 & 7 { 0 => old.wrapping_add(1), 1 => old.wrapping_sub(1), 2 => old ^ 1 << (y >> 40 & 31), _ => Case::new(y).word(1, if y >> 35 & 3 == 0 { Want::Pointer } else { Want::Number }, self.cast.arena) as u64 };
            case = case.with(&[(at, 4, v & 0xffff_ffff)]);
        }
        case
    }

    /// When all ways are known, or given up: other values along them. A single look at each is not enough, as the two sides
    /// may agree by chance: many variables are 0, and few comparisons overflow by themselves.
    fn harden(&mut self, o: &Options, h: &mut Hunt, totals: &mut Totals) {
        let (cases, steps) = (h.cases + o.execs / 2, h.steps + PATIENCE / 2);
        let enough = |h: &Hunt| h.cases >= cases || h.steps >= steps || h.kinds.values().any(|&n| n >= 3);
        let past = std::mem::take(&mut h.past);
        h.kept.extend(past);
        // Cases that go all the way first, and long ways. `seen`: how often each edge was gone with other values, and with negative ones.
        let mut order: Vec<usize> = (0..h.kept.len()).collect();
        order.sort_by_key(|&k| (!h.kept[k].proper, usize::MAX - h.kept[k].edges.len()));
        let mut seen: HashMap<u32, [u32; 2]> = HashMap::new();
        for &k in &order {
            if enough(h) { break; }
            let often = if h.kept[k].floats { 4 } else { 2 };
            for n in 0..often * 2 + 1 {
                let low = n as usize % 2;
                if !h.kept[k].edges.iter().any(|e| seen.get(e).is_none_or(|s| s[low] < if low == 1 { 1 } else { often as u32 })) { continue; }
                if enough(h) { break; }
                if !h.kept[k].studied { self.study(h, k); }
                let case = self.shake(&h.kept[k], mix(h.seed, (k as u64) << 8 | n), low == 1);
                self.attempt(o, h, totals, Try { case, goal: NONE, depth: NEVER, check: true, ..Try::default() });
                // A fault may come before anything can be seen.
                if h.last.1 || !h.kept[k].proper { for &e in &h.last.0 { seen.entry(e).or_default()[low] += 1; } }
            }
        }
        // Every comparison: equal, a little more and less, and what overflows.
        let mut done: HashSet<(u32, u8)> = HashSet::new();
        for &k in &order {
            if enough(h) { break; }
            if !h.kept[k].studied { self.study(h, k); }
            let entry = self.entry(&h.kept[k].case);
            for c in h.kept[k].turns.clone() {
                for (sort, changes) in inputs::corners(&c) {
                    if enough(h) || changes.iter().any(|x| !self.usable(x.0, x.1, entry)) || !done.insert((c.at, sort)) { continue; }
                    self.attempt(o, h, totals, Try { case: h.kept[k].case.with(&changes), goal: NONE, depth: NEVER, check: true, ..Try::default() });
                }
            }
        }
    }
    /// The same case with other values, except those that addresses came from and mostly what decisions depend on. `low`: with the upper bit of every byte set.
    fn shake(&self, k: &Kept, x: u64, low: bool) -> Case {
        let pointer = |v: u32| self.world.regions.iter().any(|r| v >= r.0 && v < r.1);
        let changes: Vec<Change> = k.origins.iter().enumerate().filter_map(|(n, &(at, old))| {
            let y = mix(x, n as u64);
            (!(pointer(old as u32) && (y >> 50 & 1 == 0 || k.leads.iter().any(|d| d.0 == at))) && (y % 8 == 0 || k.decides.iter().all(|d| d.0 != at))).then(|| (at, 4, if low { inputs::low(old as u32, y >> 3) } else { inputs::another(old as u32, y >> 3, k.floats) } as u64))
        }).collect();
        k.case.with(&changes)
    }

    fn verify(&mut self, o: &Options, h: &mut Hunt, totals: &mut Totals, n: u32, case: &Case, r: &Trace) {
        let f = self.s.f;
        let (mut outcome, mut alike) = (self.compare(case, r, false), false);
        if matches!(outcome, Outcome::Differs(_)) && r.calls.iter().any(|c| c.pointer.is_some() && c.spoiled != 0) {
            // Does it go away if functions called through pointers leave the same rubbish on both sides?
            let again = self.compare(case, r, true);
            if let (Outcome::Differs(d), false) = (&outcome, matches!(again, Outcome::Differs(_))) { h.note(o, f, n, d.kind, &d.detail); }
            (outcome, alike) = (again, true);
        }
        // Which of two NaNs comes out of an addition is up to the compiler, and copies of it cannot be told from numbers.
        // Does it go away if there is only one?
        if let (Outcome::Differs(d), true) = (&outcome, r.floats) {
            let calm = case.calm();
            let t = self.interpret(&calm, false, FUEL, 0);
            let like = t.edges == r.edges && t.calls.len() == r.calls.len() && std::mem::discriminant(&t.end) == std::mem::discriminant(&r.end);
            let nans = match self.compare(&calm, &t, alike) { Outcome::Same(_) if like => true, Outcome::Differs(e) if like => d.nans() && e.nans(), _ => d.nans() };
            // Or are they bytes of one that lies across two words, or of which another byte has been overwritten?
            let nans = nans || d.word.is_some_and(|(at, a, b)| (r.odd || report::nan32(a) && report::nan32(b)) && (0..4).all(|n| (a ^ b) >> (8 * n) & 0xff == 0 || r.stored.nans.contains(&(at + n))));
            // Where a 16-byte operand is not aligned the game would have crashed.
            if nans { h.note(o, f, n, if r.odd { "not aligned" } else { "NaN" }, &format!("{}: {}", d.kind, d.detail)); outcome = Outcome::Skipped("two different NaNs"); }
        }
        match outcome {
            Outcome::Same(how) => {
                if how != "fault" && how != MOVED { for &e in &r.edges { self.s.proved[e as usize] = true; } }
                for &(op, way) in &r.stands { self.cast.code.ops[op as usize].mark.stood |= 1 << way; }
                h.compared += 1; h.returned += (how == "return") as u32; *totals.endings.entry(how).or_default() += 1; }
            Outcome::Skipped(why) => {
                *totals.skipped.entry(why.into()).or_default() += 1;
                if let (UNREAD, Some(i)) = (why, self.cast.code.at(r.ip).map(|n| self.cast.code.ops[n].i)) { h.note(o, f, n, "read", &format!("the translation has left out the one at {:08x}: {i}", r.ip)); }
                if let (End::Stopped(Stop::Unsupported(at)), false) = (r.end, h.kinds.contains_key("unsupported")) {
                    h.kinds.insert("unsupported", 0);
                    let i = self.cast.code.at(at).map(|n| self.cast.code.ops[n].i.to_string());
                    println!("UNSUPPORTED\t{:08x}\t{}\t-\t{}:{n}\t{at:08x} {}", f.va, f.name, o.seed, i.unwrap_or_default());
                }
            }
            Outcome::Differs(d) => {
                h.compared += 1;
                *h.kinds.entry(d.kind).or_default() += 1;
                if h.show.is_none() { h.show = Some(n); }
                println!("DIFF\t{:08x}\t{}\t{}\t{}:{n}\t{}", f.va, f.name, d.kind, o.seed, d.detail);
            }
        }
    }

    /// Tests one function. Returns whether something differs.
    fn test(&mut self, o: &Options, totals: &mut Totals, f: &'static Function) -> bool {
        self.cast.code.tidy();
        self.s = subject(&mut self.cast, f);
        let mut h = Hunt { seed: mix(o.seed, f.va as u64), ..Default::default() };
        let enough = |h: &Hunt| h.kinds.values().any(|&n| n >= 3) || h.steps > PATIENCE || h.cases >= o.execs;
        let mut more = 0;
        while !enough(&h) {
            // All ways are known: the same ones again with other values.
            let done = self.s.left == 0;
            if done && (h.returned >= MANY || more >= 5 * MANY) { break; }
            if !done && h.idle > STUCK { h.afresh(); }
            // Repairs come first, but not only them.
            let other = h.idle > 30 && h.idle % 3 == 0 && !h.ways.is_empty();
            let t = if let Some(t) = if other { None } else { h.fixes.pop() } { t }
                else if h.fresh < 4 { h.fresh += 1; Try { case: Case::fresh(h.seed, h.fresh), goal: NONE, ..Try::default() } }
                else if done {
                    more += 1;
                    if more % 4 == 1 { self.think(&mut h); }
                    let x = mix(h.seed, 0x3000 + more as u64);
                    let k = if h.kept.is_empty() { None } else { Some(&h.kept[(x & 0xffff) as usize % h.kept.len()]) };
                    let case = match (more % 4, k) {
                        (0, _) | (_, None) => Case::fresh(h.seed, 0x3000 + more / 4),
                        (1, Some(k)) => Case { salt: more as u64, ..k.case.clone() },
                        (_, Some(k)) => self.turn(k, x).unwrap_or_else(|| self.wild(&h)),
                    };
                    Try { case, goal: NONE, ..Try::default() }
                }
                else if let Some(t) = self.way(&mut h) { t }
                else if let Some(t) = if h.idle % 2 == 0 { h.later.pop_front() } else { None } { t }
                else if self.think(&mut h) { continue }
                else if let Some(t) = h.later.pop_front() { t }
                else if h.idle < 60 { Try { case: self.wild(&h), goal: NONE, ..Try::default() } }
                else { h.afresh(); continue };
            self.attempt(o, &mut h, totals, t);
        }
        self.harden(o, &mut h, totals);
        let real: Vec<usize> = self.s.edges.iter().filter(|e| e.0.1 > 2).map(|e| *e.1 as usize).collect();
        let count = |v: &[bool]| real.iter().filter(|&&e| v[e]).count();
        let (all, covered, proved, wrong) = (real.len(), count(&self.s.covered), count(&self.s.proved), h.kinds.values().any(|&n| n > 0));
        let complete = covered == all && h.compared > 0;
        // Now and then strange inputs make a function overwrite its own stack.
        // `Unwind@` blocks are run only by exceptions, and change registers on purpose.
        if let Some((n, d)) = h.stray.as_ref().filter(|_| h.strays * 2 > h.back && !f.name.starts_with("Unwind@")) {
            println!("TABLE\t{:08x}\t{}\t{} of {}\t{}:{n}\t{d}", f.va, f.name, h.strays, h.back, o.seed);
            totals.strays += 1;
        }
        println!("{}\t{:08x}\t{covered}/{all}\t{proved}\t{}\t{}\t{}", if wrong { "WRONG" } else if complete { "OK" } else { "PARTIAL" }, f.va, h.cases, h.compared, f.name);
        totals.proved += proved as u64;
        totals.functions += 1;
        totals.complete += complete as u32;
        totals.different += wrong as u32;
        (totals.edges, totals.covered, totals.cases, totals.compared, totals.steps) = (totals.edges + all as u64, totals.covered + covered as u64, totals.cases + h.cases as u64, totals.compared + h.compared as u64, totals.steps + h.steps);
        if o.trace { self.show_open(&h); self.show(o, &h); }
        for n in std::mem::take(&mut self.s.marked) { self.cast.code.ops[n].mark = PLAIN; }
        wrong
    }

    /// Prints the decisions that were reached but never went one of their ways.
    fn show_open(&mut self, h: &Hunt) {
        let names: HashMap<u32, (u32, u32)> = self.s.edges.iter().map(|(e, n)| (*n, *e)).collect();
        let mut known: HashMap<u32, Seen> = HashMap::new();
        for k in &h.kept { for s in self.interpret(&k.case, true, LESS, 0).seen { if s.goal != NONE && self.s.open(s.goal) { known.insert(s.goal, s); } } }
        let mut known: Vec<_> = known.into_iter().collect();
        known.sort_by_key(|k| k.0);
        for (goal, s) in known {
            let what = if goal & TABLE != 0 { format!("table {:x}", goal & !TABLE) } else { format!("{:x}>{:x}", names[&goal].0, names[&goal].1) };
            println!("OPEN\t{:08x}\t{what}\ttried {:?}\t{:x?}\t{:x?}", self.s.f.va, h.tries.get(&goal).unwrap_or(&(0, 0)), s.main().map(|c| (c.at, c.kind, c.size, c.a, c.b)), s.taint);
        }
    }
    /// Prints one case step by step: the one asked for, the first that differs, or the first.
    fn show(&mut self, o: &Options, h: &Hunt) {
        let n = o.case.or(h.show).unwrap_or(0);
        let mut missing: Vec<String> = self.s.edges.iter().filter(|e| e.0.1 > 2 && !self.s.proved[*e.1 as usize]).map(|(e, n)| format!("{:x}>{:x}{}", e.0, e.1, if self.s.covered[*n as usize] { " (seen)" } else { "" })).collect();
        missing.sort();
        println!("edges not proved: {}", missing.join(", "));
        let Some(case) = h.list.get(&n).cloned() else { println!("there is no case {n}"); return };
        println!("case {n}: seed {:x} salt {:x}", case.seed, case.salt);
        for (at, size, v) in &case.set { println!("  {at:x?} = {v:x} ({size} bytes)"); }
        (self.trace, self.steps) = (true, o.steps);
        let r = self.interpret(&case, false, FUEL, 0);
        match self.compare(&case, &r, false) {
            Outcome::Same(how) => println!("the same: {how}"),
            Outcome::Skipped(why) => println!("not compared: {why}"),
            Outcome::Differs(d) => println!("differs in {}: {}", d.kind, d.detail),
        }
        (self.trace, self.steps) = (false, false);
    }
}

/// What a probe watches: the comparison, or the index of a table.
fn subject_of(s: &Seen, goal: u32) -> Option<Compare> {
    let main = s.main().copied();
    if goal & TABLE == 0 { return main; }
    main.filter(|c| c.kind == Kind::Difference && c.b.1 == Origin::None && c.b.0 <= 1024).or(s.index.map(|(v, from, _)| Compare { at: goal & !TABLE, kind: Kind::Difference, size: 4, a: (v as u64, from), b: (0, Origin::None) }))
}

/// Works through this process's part of the functions. Returns 1 if something differs, 2 for a wrong option.
pub fn shard(mut world: World, args: &[String]) -> i32 {
    let o = match options(args) { Ok(o) => o, Err(e) => { eprintln!("{e}"); return 2; } };
    let functions: &'static [Function] = Vec::leak(std::mem::take(&mut world.functions));
    let known: HashMap<u32, &'static Function> = functions.iter().map(|f| (f.va, f)).collect();
    // How much calls through pointers take off the stack: address, number, how sure.
    let calls = std::env::args().nth(1).map(|d| std::path::Path::new(&d).join("calls.tsv"));
    let pops = calls.and_then(|p| std::fs::read_to_string(p).ok()).unwrap_or_default().lines()
        .filter_map(|l| { let mut w = l.split('\t'); Some((u32::from_str_radix(w.next()?, 16).ok()?, w.next()?.parse::<i32>().ok()?)) })
        .filter(|&(_, n)| (0..0x400).contains(&n)).map(|(at, n)| (at, n as u32)).collect();
    let only: HashSet<u32> = o.only.iter().copied().collect();
    let mut work: Vec<&'static Function> = functions.iter().filter(|f| if only.is_empty() { o.all || f.traits.contains('R') } else { only.contains(&f.va) }).collect();
    work.sort_by_key(|f| f.va);
    for va in only.iter().filter(|va| !known.contains_key(va)) { eprintln!("there is no function {va:08x}"); }

    let (arena, stack) = (world.arena, world.stack);
    let fill = |(start, size): (u32, u32), what: &dyn Fn(u32) -> u32| (start, (0..size / 4).flat_map(|n| what(n * 4).to_le_bytes()).collect::<Vec<u8>>());
    let mut fill = vec![fill(arena, &|at| inputs::content(at, arena)), fill(stack, &|at| inputs::rubbish(at, arena))];
    // Global variables that are zero at the start, where there are many of them: something to tell them apart by.
    for &(start, end, _) in world.regions.iter().filter(|r| r.2 && ![arena.0, stack.0, world.teb / PAGE * PAGE].contains(&r.0)) {
        let mut data: Vec<u8> = (start / PAGE..end.div_ceil(PAGE)).flat_map(|p| real(p).to_vec()).collect();
        let zero: Vec<bool> = data.chunks(4).map(|w| w == [0; 4]).collect();
        let mut n = 0;
        for run in zero.chunk_by(|a, b| a == b) {
            if run[0] && run.len() >= 16 { for k in n + 4..n + run.len() - 4 { data[k * 4..k * 4 + 4].copy_from_slice(&inputs::global(start / PAGE * PAGE + k as u32 * 4, arena).to_le_bytes()); } }
            n += run.len();
        }
        fill.push((start / PAGE * PAGE, data));
    }
    let code = Code::new(std::mem::take(&mut world.code));
    let Some(&first) = work.first() else { println!("nothing to do"); return 0 };
    let mut b = Bench { world, cast: Cast::new(known, code, arena, pops), fill, s: Subject { f: first, marked: Vec::new(), edges: HashMap::new(), covered: Vec::new(), left: 0, proved: Vec::new(), tables: HashMap::new() }, trace: false, steps: false };
    // `World` clears these pages itself after every run; what it does not know of is put back after that.
    for n in 0..b.fill.len() { let (at, data) = b.fill[n].clone(); b.world.put(at, &data); }
    b.world.reset();
    for n in 0..b.fill.len() { for p in 0..b.fill[n].1.len() as u32 / PAGE { b.refill(b.fill[n].0 / PAGE + p); } }

    let (mut totals, mut wrong) = (Totals::default(), false);
    for (n, f) in work.into_iter().enumerate() {
        if n as u32 % o.shard.1 != o.shard.0 || f.va <= o.after { continue; }
        native::announce(f.va);
        wrong |= b.test(&o, &mut totals, f);
    }
    totals.print(&format!("{}/{}", o.shard.0, o.shard.1));
    wrong as i32
}
