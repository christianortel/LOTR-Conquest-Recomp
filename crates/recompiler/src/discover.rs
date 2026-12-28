//! Finds every function and basic block reachable in the game's code.
//!
//! Works by recursive descent from known entry points. New entry points come
//! from direct calls, code addresses stored in data (vtables, callbacks), code
//! addresses used as immediates, and an optional list exported from Ghidra.

use conquest_pe::Image;
use iced_x86::{ConditionCode, Code, Decoder, DecoderOptions, FlowControl, Instruction, Mnemonic, OpKind, Register};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, PartialEq)]
pub enum End {
    /// Falls through or jumps unconditionally to one block.
    Jump(u32),
    /// Conditional: (taken, not taken).
    Branch(u32, u32),
    /// Resolved jump table. With the index of the first target, they are in
    /// table order without gaps; otherwise only the set of targets is known.
    Switch(Vec<u32>, Option<i32>),
    /// Leaves the function through another function's entry.
    TailCall(u32),
    /// `jmp reg/mem` that is not a jump table: an indirect tail call.
    TailIndirect,
    Return,
    /// Execution cannot continue (int3, ud2, or a call that never returns).
    Stop,
    /// The bytes here do not decode.
    Invalid,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub start: u32,
    pub code: Vec<Instruction>,
    pub end: End,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub entry: u32,
    pub blocks: BTreeMap<u32, Block>,
}

#[derive(Default)]
pub struct Seeds {
    pub entries: BTreeSet<u32>,
    pub noreturn: HashSet<u32>,
    pub names: HashMap<u32, String>,
    pub switches: HashMap<u32, Vec<u32>>,
    /// Places inside functions that execution can come back to (see `eh`).
    /// Each is translated as a function, but jumps to it stay ordinary jumps.
    pub resume: BTreeSet<u32>,
}

pub struct Program {
    pub functions: BTreeMap<u32, Function>,
    /// Indirect jumps with no table and no Ghidra targets.
    pub unresolved_jumps: Vec<u32>,
}

pub fn decode(image: &Image, va: u32) -> Option<Instruction> {
    if !image.is_code(va) {
        return None;
    }
    let n = (image.end() - va).min(15) as usize;
    let bytes = image.bytes(va, n)?;
    let i = Decoder::with_ip(32, bytes, va as u64, DecoderOptions::NONE).decode();
    (!i.is_invalid()).then_some(i)
}

fn near_target(i: &Instruction) -> Option<u32> {
    matches!(i.op0_kind(), OpKind::NearBranch32 | OpKind::NearBranch16).then(|| i.near_branch32())
}

fn decodes_cleanly(image: &Image, va: u32) -> bool {
    let mut p = va;
    for _ in 0..6 {
        let Some(i) = decode(image, p) else { return false };
        match i.flow_control() {
            FlowControl::Next | FlowControl::Call | FlowControl::IndirectCall | FlowControl::ConditionalBranch => {}
            FlowControl::Interrupt | FlowControl::Exception => return false,
            _ => return true,
        }
        if matches!(i.mnemonic(), Mnemonic::In | Mnemonic::Out | Mnemonic::Hlt | Mnemonic::Arpl | Mnemonic::Bound) {
            return false;
        }
        p = i.next_ip32();
    }
    true
}

/// Whether a function surely returns: it reaches a `ret` and calls nothing.
/// Ghidra marks some of the C library's helpers wrongly.
fn returns(image: &Image, entry: u32) -> bool {
    let (mut open, mut seen, mut found) = (vec![entry], HashSet::new(), false);
    while let Some(va) = open.pop() {
        if !seen.insert(va) {
            continue;
        }
        let Some(i) = decode(image, va).filter(|_| seen.len() < 1000) else { return false };
        match i.flow_control() {
            FlowControl::Next => open.push(i.next_ip32()),
            FlowControl::Return => found = true,
            FlowControl::UnconditionalBranch | FlowControl::ConditionalBranch => {
                let Some(t) = near_target(&i) else { return false };
                open.push(t);
                if i.flow_control() == FlowControl::ConditionalBranch { open.push(i.next_ip32()); }
            }
            _ => return false,
        }
    }
    found
}

/// Code addresses stored in data sections: vtables, callbacks, constructors.
/// Jump tables live in .text, so nearly every such pointer is a function, even
/// where functions are packed without padding between them.
fn pointers_in_data(image: &Image) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    for s in image.sections.iter().filter(|s| s.name == ".rdata" || s.name == ".data") {
        let start = image.base + s.rva;
        let len = s.raw_size.min(s.size());
        for va in (start..start + len.saturating_sub(3)).step_by(4) {
            if let Some(p) = image.read_u32(va) {
                if image.is_code(p) && decodes_cleanly(image, p) {
                    out.insert(p);
                }
            }
        }
    }
    out
}

struct Walk<'a> {
    image: &'a Image,
    entries: BTreeSet<u32>,
    noreturn: HashSet<u32>,
    resume: &'a BTreeSet<u32>,
    ghidra_switches: &'a HashMap<u32, Vec<u32>>,
    unresolved: BTreeSet<u32>,
}

pub fn run(image: &Image, seeds: &Seeds) -> Program {
    let mut w = Walk {
        image,
        entries: seeds.entries.iter().copied().filter(|&e| image.is_code(e)).collect(),
        noreturn: seeds.noreturn.iter().copied().filter(|&f| !returns(image, f)).collect(),
        resume: &seeds.resume,
        ghidra_switches: &seeds.switches,
        unresolved: BTreeSet::new(),
    };
    w.entries.extend(image.exports.iter().map(|e| e.va).filter(|&v| image.is_code(v)));
    w.entries.extend(pointers_in_data(image));
    w.entries.extend(seeds.resume.iter());

    // First pass: grow the set of entry points until nothing new appears.
    let mut queue: VecDeque<u32> = w.entries.iter().copied().collect();
    let mut seen: HashSet<u32> = HashSet::new();
    while let Some(e) = queue.pop_front() {
        if !seen.insert(e) {
            continue;
        }
        let (_, found) = w.function(e);
        for f in found {
            if w.entries.insert(f) {
                queue.push_back(f);
            }
        }
    }
    // Second pass: with every entry known, tail calls can be told from jumps.
    w.unresolved.clear();
    let entries: Vec<u32> = w.entries.iter().copied().collect();
    let functions = entries.iter().map(|&e| (e, w.function(e).0)).collect();
    Program { functions, unresolved_jumps: w.unresolved.iter().copied().collect() }
}

impl Walk<'_> {
    fn function(&mut self, entry: u32) -> (Function, Vec<u32>) {
        let mut found = Vec::new();
        let mut leaders: BTreeSet<u32> = BTreeSet::from([entry]);
        let mut decoded: BTreeMap<u32, Instruction> = BTreeMap::new();
        let mut ends: HashMap<u32, End> = HashMap::new();
        let mut work = vec![entry];
        let mut invalid: HashSet<u32> = HashSet::new();
        let mut jumps: BTreeSet<u32> = BTreeSet::new();

        let blocks = loop {
        while let Some(start) = work.pop() {
            let mut va = start;
            loop {
                if decoded.contains_key(&va) {
                    leaders.insert(va);
                    break;
                }
                let Some(i) = decode(self.image, va) else {
                    invalid.insert(va);
                    leaders.insert(va);
                    break;
                };
                decoded.insert(va, i);
                let next = i.next_ip32();
                self.address_immediates(&i, &mut found);
                let end = match i.flow_control() {
                    FlowControl::Next => None,
                    FlowControl::Call => match near_target(&i) {
                        Some(t) if self.image.is_code(t) => {
                            // `call next; pop reg` is position-independent code.
                            if t != next {
                                found.push(t);
                            }
                            self.noreturn.contains(&t).then_some(End::Stop)
                        }
                        _ => None,
                    },
                    FlowControl::IndirectCall => None,
                    FlowControl::UnconditionalBranch => match near_target(&i) {
                        Some(t) if t != entry && self.entries.contains(&t) && !self.resume.contains(&t) => {
                            found.push(t);
                            Some(End::TailCall(t))
                        }
                        Some(t) if self.image.is_code(t) => Some(End::Jump(t)),
                        _ => Some(End::Invalid),
                    },
                    FlowControl::ConditionalBranch | FlowControl::XbeginXabortXend => match near_target(&i) {
                        Some(t) if self.image.is_code(t) => Some(End::Branch(t, next)),
                        _ => Some(End::Invalid),
                    },
                    FlowControl::IndirectBranch => {
                        jumps.insert(va);
                        Some(End::TailIndirect)
                    }
                    FlowControl::Return => Some(End::Return),
                    FlowControl::Interrupt | FlowControl::Exception => Some(End::Stop),
                };
                if let Some(end) = end {
                    match &end {
                        End::Jump(t) => {
                            leaders.insert(*t);
                            work.push(*t);
                        }
                        End::Branch(a, b) => {
                            leaders.extend([*a, *b]);
                            work.extend([*a, *b]);
                        }
                        _ => {}
                    }
                    ends.insert(va, end);
                    break;
                }
                va = next;
            }
        }

        let blocks = blocks_of(&leaders, &decoded, &ends, &invalid);
        // What a table's cases do can open another way to a table jump, so
        // this goes on until nothing new turns up.
        let mut changed = false;
        for &va in &jumps {
            let i = decoded[&va];
            let (targets, first) = self.jump_table(&i, &blocks, entry, &decoded, &jumps);
            if targets.is_empty() {
                let import = i.op0_kind() == OpKind::Memory && i.memory_base() == Register::None && i.memory_index() == Register::None;
                if !import { self.unresolved.insert(va); }
                continue;
            }
            self.unresolved.remove(&va);
            for &t in &targets {
                changed |= leaders.insert(t);
                if !decoded.contains_key(&t) && !invalid.contains(&t) { work.push(t); }
            }
            let end = End::Switch(targets, first);
            if ends.get(&va) != Some(&end) {
                ends.insert(va, end);
                changed = true;
            }
        }
        if !changed { break blocks; }
        };
        (Function { entry, blocks }, found)
    }


    /// Immediates such as `push offset callback` or `mov [x], offset fn`.
    fn address_immediates(&self, i: &Instruction, found: &mut Vec<u32>) {
        for op in 0..i.op_count() {
            let k = i.op_kind(op);
            if matches!(k, OpKind::Immediate32) {
                let v = i.immediate32();
                // Some are only numbers; translating those does no harm, while
                // a missing function would stop the game.
                if self.image.is_code(v) && (self.entries.contains(&v) || decodes_cleanly(self.image, v)) {
                    found.push(v);
                }
            }
        }
    }

    /// Resolves `jmp [index*4 + table]`.
    fn jump_table(&self, i: &Instruction, blocks: &BTreeMap<u32, Block>, entry: u32, decoded: &BTreeMap<u32, Instruction>, jumps: &BTreeSet<u32>) -> (Vec<u32>, Option<i32>) {
        let from_ghidra = || (self.ghidra_switches.get(&i.ip32()).cloned().unwrap_or_default(), None);
        if i.code() != Code::Jmp_rm32 || i.op0_kind() != OpKind::Memory || i.memory_index_scale() != 4 {
            return from_ghidra();
        }
        let table = i.memory_displacement32();
        let index = i.memory_index().full_register32();
        if !self.image.is_code(table) && self.image.section_at(table).is_none() {
            return (Vec::new(), None);
        }
        let limit = Ways::new(self.image, blocks, entry).most_at(i.ip32(), index);
        let other = |slot: u32| slot != table && jumps.iter().any(|j| decoded[j].memory_index_scale() == 4 && decoded[j].memory_displacement32() == slot);
        let entry = |n: i32| {
            let slot = table.wrapping_add_signed(n * 4);
            // Tables sit in .text; running into code means the table ended.
            // So does the start of another; downwards, that is the last entry.
            if limit.is_none() && (decoded.contains_key(&slot) || other(if n < 0 { slot + 4 } else { slot })) {
                return None;
            }
            self.image.read_u32(slot).filter(|&t| self.image.is_code(t) && t.abs_diff(i.ip32()) < 0x4_0000)
        };
        if let Some(n) = limit {
            let out: Vec<u32> = (0..n.min(4096) as i32).map_while(entry).collect();
            return if out.is_empty() { from_ghidra() } else { (out, Some(0)) };
        }
        // The C library's copy routines count from 1, or up to -1 or 0.
        let below: Vec<u32> = (1..64).map_while(|n| entry(-n)).collect();
        let start = if entry(0).is_some() { 0 } else { 1 };
        let above: Vec<u32> = (start..1024).map_while(entry).collect();
        let first = match (below.len() as i32, above.is_empty()) {
            (0, true) => return from_ghidra(),
            (0, false) => Some(start),
            (n, _) if start == 0 || above.is_empty() => Some(-n),
            _ => None,
        };
        (below.into_iter().rev().chain(above).collect(), first)
    }

}

/// The blocks between the given starting points.
fn blocks_of(leaders: &BTreeSet<u32>, decoded: &BTreeMap<u32, Instruction>, ends: &HashMap<u32, End>, invalid: &HashSet<u32>) -> BTreeMap<u32, Block> {
    let mut blocks = BTreeMap::new();
    for &start in leaders {
        if invalid.contains(&start) {
            blocks.insert(start, Block { start, code: Vec::new(), end: End::Invalid });
            continue;
        }
        let mut code = Vec::new();
        let mut va = start;
        let end = loop {
            let Some(i) = decoded.get(&va) else { break End::Invalid };
            code.push(*i);
            if let Some(e) = ends.get(&va) {
                break e.clone();
            }
            va = i.next_ip32();
            if leaders.contains(&va) {
                break End::Jump(va);
            }
        };
        blocks.insert(start, Block { start, code, end });
    }
    blocks
}

/// Follows a function backwards to learn how large a table's index can be.
pub struct Ways<'a> {
    image: &'a Image,
    blocks: &'a BTreeMap<u32, Block>,
    entry: u32,
    before: HashMap<u32, Vec<u32>>,
}

impl<'a> Ways<'a> {
    pub fn new(image: &'a Image, blocks: &'a BTreeMap<u32, Block>, entry: u32) -> Self {
        let mut before: HashMap<u32, Vec<u32>> = HashMap::new();
        for (&from, b) in blocks {
            match &b.end {
                End::Jump(t) => before.entry(*t).or_default().push(from),
                End::Branch(x, y) => for t in [x, y] { before.entry(*t).or_default().push(from) },
                End::Switch(ts, _) => for t in ts { before.entry(*t).or_default().push(from) },
                _ => {}
            }
        }
        Ways { image, blocks, entry, before }
    }

    /// One more than the largest value of `index` at the instruction `va`, if
    /// every way there passes a check.
    pub fn most_at(&self, va: u32, index: Register) -> Option<u32> {
        let (_, b) = self.blocks.range(..=va).next_back()?;
        let at = b.code.iter().position(|i| i.ip32() == va)?;
        self.most(b, at, index, &mut HashSet::new()).filter(|&n| n > 0)
    }

    fn most(&self, b: &Block, upto: usize, want: Register, seen: &mut HashSet<(u32, Register)>) -> Option<u32> {
        for (at, i) in b.code[..upto].iter().enumerate().rev() {
            if !changes(i, want) {
                continue;
            }
            return match i.mnemonic() {
                // The number of a case is looked up in a table of bytes first.
                Mnemonic::Movzx if i.op1_kind() == OpKind::Memory && i.memory_size() == iced_x86::MemorySize::UInt8 => {
                    let inner = if i.memory_base() != Register::None { i.memory_base() } else { i.memory_index() };
                    if inner == Register::None { return None }
                    let n = self.most(b, at, inner, &mut HashSet::new())?;
                    self.image.bytes(i.memory_displacement32(), n as usize)?.iter().max().map(|&m| m as u32 + 1)
                }
                Mnemonic::Mov | Mnemonic::Movzx if i.op1_kind() == OpKind::Register => self.most(b, at, i.op1_register().full_register32(), &mut HashSet::new()),
                _ => None,
            };
        }
        let from = self.before.get(&b.start).filter(|_| b.start != self.entry && seen.len() < 500)?;
        let mut most = 0;
        for p in from {
            let p = &self.blocks[p];
            let n = match check(p, b.start, want) {
                Some(n) => n,
                // A loop back to here adds no value the other ways lack.
                None if !seen.insert((p.start, want)) => continue,
                None => self.most(p, p.code.len(), want, seen)?,
            };
            most = most.max(n);
        }
        Some(most)
    }
}

/// Whether an instruction may change a register, calls included.
fn changes(i: &Instruction, r: Register) -> bool {
    if matches!(i.flow_control(), FlowControl::Call | FlowControl::IndirectCall) {
        return matches!(r, Register::EAX | Register::ECX | Register::EDX);
    }
    use iced_x86::OpAccess::*;
    iced_x86::InstructionInfoFactory::new().info(i).used_registers().iter().any(|u| u.register().full_register32() == r && matches!(u.access(), Write | CondWrite | ReadWrite | ReadCondWrite))
}

/// One more than the largest value `want` can have on the way from block `b`
/// to `to`, if `b` ends with a comparison that limits it.
fn check(b: &Block, to: u32, want: Register) -> Option<u32> {
    let End::Branch(taken, next) = b.end else { return None };
    let (jump, rest) = b.code.split_last()?;
    if taken == next {
        return None;
    }
    let mut compare = None;
    for i in rest.iter().rev() {
        if changes(i, want) {
            return None;
        }
        if i.rflags_modified() != 0 {
            compare = Some(i);
            break;
        }
    }
    let i = compare.filter(|i| i.mnemonic() == Mnemonic::Cmp && i.op0_kind() == OpKind::Register && i.op0_register().full_register32() == want)?;
    let bound = match i.op1_kind() {
        OpKind::Immediate8 => i.immediate8() as u32,
        OpKind::Immediate8to32 => i.immediate8to32() as u32,
        OpKind::Immediate32 => i.immediate32(),
        _ => return None,
    };
    if bound > 4095 {
        return None;
    }
    use ConditionCode as C;
    match (jump.condition_code(), to == taken) {
        (C::a | C::g, false) | (C::be | C::le, true) | (C::e, true) | (C::ne, false) => Some(bound + 1),
        (C::ae | C::ge, false) | (C::b | C::l, true) => Some(bound),
        _ => None,
    }
}
