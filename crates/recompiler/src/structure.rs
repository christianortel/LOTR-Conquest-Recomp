//! Turns a function's control-flow graph into structured Rust.
//!
//! Reducible graphs become nested labelled blocks and loops, following
//! Ramsey's "Beyond Relooper": a block with several forward predecessors is
//! placed after a labelled block that its predecessors break out of. Anything
//! irreducible becomes a loop around a `match` on the current block address.

use crate::discover::{Block, End, Function};
use crate::emit;
use crate::flags::{self, Liveness};
use crate::regs;
use iced_x86::{FlowControl, Instruction, Mnemonic, OpKind, Register};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;

const MAX_DEPTH: usize = 90;

#[derive(Default)]
pub struct Stats {
    pub functions: usize,
    pub dispatch_form: usize,
    pub instructions: usize,
    /// (address, function) of each of them.
    pub unsupported_at: Vec<(u32, u32)>,
    pub unsupported: BTreeMap<String, u32>,
    pub calls_to_unknown: BTreeSet<u32>,
}

pub struct Context<'a> {
    pub functions: &'a BTreeMap<u32, Function>,
    /// Functions whose frame execution can come back to.
    pub resumable: &'a BTreeSet<u32>,
    pub across: &'a flags::Across,
    pub regs: &'a regs::Across,
    /// Functions the port replaces; the original goes by `o_` instead of `f_`.
    pub wrapped: &'a BTreeSet<u32>,
}

struct Emitter<'a> {
    f: &'a Function,
    cx: &'a Context<'a>,
    live: &'a Liveness,
    plan: &'a regs::Plan,
    order: HashMap<u32, usize>,
    children: HashMap<u32, Vec<u32>>,
    merges: HashSet<u32>,
    loops: HashSet<u32>,
    called: &'a mut BTreeSet<u32>,
    stats: &'a mut Stats,
    out: String,
    deepest: usize,
}

/// Emits one function. `called` collects the functions it refers to.
pub fn function(f: &Function, cx: &Context, called: &mut BTreeSet<u32>, stats: &mut Stats) -> String {
    let live = flags::analyse(f, cx.across, true);
    let plan = cx.regs.plan(f.entry);
    stats.functions += 1;
    let take = load_flags(cx.across.into(f.entry));

    let postorder = postorder(f);
    let count = postorder.len();
    let order: HashMap<u32, usize> = postorder.iter().enumerate().map(|(n, &b)| (b, count - 1 - n)).collect();
    let mut rpo: Vec<u32> = postorder;
    rpo.reverse();
    let idom = dominators(f, &rpo, &order);

    let mut forward: HashMap<u32, usize> = HashMap::new();
    let mut loops = HashSet::new();
    let mut reducible = true;
    for &b in &rpo {
        for s in flags::successors(&f.blocks[&b].end) {
            if order[&s] <= order[&b] {
                loops.insert(s);
                reducible &= dominates(&idom, s, b);
            } else {
                *forward.entry(s).or_default() += 1;
            }
        }
    }
    let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
    for &b in rpo.iter().skip(1) {
        children.entry(idom[&b]).or_default().push(b);
    }
    let merges = forward.into_iter().filter(|&(_, n)| n > 1).map(|(b, _)| b).collect();

    let mut e = Emitter { f, cx, live: &live, plan: &plan, order, children, merges, loops, called, stats, out: String::new(), deepest: 0 };

    let mut body = None;
    if reducible {
        let (instructions, unsupported) = (e.stats.instructions, e.stats.unsupported.clone());
        e.tree(f.entry, 1);
        if e.deepest <= MAX_DEPTH {
            body = Some(std::mem::take(&mut e.out));
        } else {
            e.out.clear();
            e.stats.instructions = instructions;
            e.stats.unsupported = unsupported;
        }
    }
    let name = format!("{}_{:08x}", if cx.wrapped.contains(&f.entry) { "o" } else { "f" }, f.entry);
    let used = |body: &str| {
        let words = words(body);
        let mut s = regs::declare(regs::mentioned(&words), plan.entry);
        for n in NAMES.iter().filter(|n| words.contains(n.1) || take.contains(n.1)) {
            let _ = write!(s, "let mut {} = false; ", n.1);
        }
        s + &take
    };
    // The wrapper keeps a frame that execution can come back to.
    let head = if cx.resumable.contains(&f.entry) {
        format!("#[unsafe(no_mangle)]\npub unsafe fn {name}(c: &mut Cpu) {{ resumable(c, {0:#x}, b_{0:08x}) }}\nunsafe fn b_{0:08x}(c: &mut Cpu) {{\nc.enter({0:#x});", f.entry)
    } else {
        format!("#[unsafe(no_mangle)]\npub unsafe fn {name}(c: &mut Cpu) {{\nc.enter({:#x});", f.entry)
    };
    match body {
        Some(body) => format!("{head} {}\n{body}}}\n", used(&body)),
        None => {
            e.stats.dispatch_form += 1;
            e.dispatch(&rpo);
            let body = std::mem::take(&mut e.out);
            format!("{head} let mut pc = {:#x}u32; {}\n{body}}}\n", f.entry, used(&body))
        }
    }
}

/// The names in a piece of generated code.
pub fn words(text: &str) -> HashSet<&str> {
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_').filter(|w| w.len() < 4).collect()
}

fn postorder(f: &Function) -> Vec<u32> {
    let mut out = Vec::new();
    let mut seen = HashSet::from([f.entry]);
    let mut stack = vec![(f.entry, flags::successors(&f.blocks[&f.entry].end), 0usize)];
    while let Some((b, succ, n)) = stack.last_mut() {
        if let Some(&s) = succ.get(*n) {
            *n += 1;
            if seen.insert(s) {
                stack.push((s, flags::successors(&f.blocks[&s].end), 0));
            }
        } else {
            out.push(*b);
            stack.pop();
        }
    }
    out
}

/// Cooper, Harvey and Kennedy's iterative dominator algorithm.
fn dominators(f: &Function, rpo: &[u32], order: &HashMap<u32, usize>) -> HashMap<u32, u32> {
    let mut preds: Vec<Vec<usize>> = vec![Vec::new(); rpo.len()];
    for &b in rpo {
        for s in flags::successors(&f.blocks[&b].end) {
            preds[order[&s]].push(order[&b]);
        }
    }
    let none = usize::MAX;
    let mut idom = vec![none; rpo.len()];
    idom[0] = 0;
    loop {
        let mut changed = false;
        for n in 1..rpo.len() {
            let mut new = none;
            for &p in &preds[n] {
                if idom[p] == none {
                    continue;
                }
                if new == none {
                    new = p;
                    continue;
                }
                let (mut a, mut b) = (new, p);
                while a != b {
                    while a > b { a = idom[a]; }
                    while b > a { b = idom[b]; }
                }
                new = a;
            }
            if idom[n] != new {
                idom[n] = new;
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    rpo.iter().enumerate().map(|(n, &b)| (b, rpo[idom[n]])).collect()
}

fn dominates(idom: &HashMap<u32, u32>, a: u32, mut b: u32) -> bool {
    loop {
        if a == b {
            return true;
        }
        let up = idom[&b];
        if up == b {
            return false;
        }
        b = up;
    }
}

const NAMES: [(u32, &str, u32); 5] = [(flags::CF, "cf", 0), (flags::PF, "pf", 2), (flags::ZF, "zf", 6), (flags::SF, "sf", 7), (flags::OF, "of", 11)];

/// Hands flags to another function through the machine state.
fn store_flags(which: u32) -> String {
    let list: Vec<String> = NAMES.iter().filter(|n| which & n.0 != 0).map(|n| format!("({} as u32) << {}", n.1, n.2)).collect();
    if list.is_empty() { String::new() } else { format!("c.flags = {}; ", list.join(" | ")) }
}
fn load_flags(which: u32) -> String {
    NAMES.iter().filter(|n| which & n.0 != 0).map(|n| format!("{} = c.flags >> {} & 1 != 0; ", n.1, n.2)).collect()
}

impl Emitter<'_> {
    fn tree(&mut self, b: u32, depth: usize) {
        self.deepest = self.deepest.max(depth);
        if self.deepest > MAX_DEPTH {
            return;
        }
        let mut after: Vec<u32> = self.children.get(&b).into_iter().flatten().copied().filter(|x| self.merges.contains(x)).collect();
        after.sort_by_key(|x| self.order[x]);
        let looping = self.loops.contains(&b);
        if looping {
            let _ = writeln!(self.out, "'l_{b:x}: loop {{");
        }
        // The latest block sits outermost, so open labels from last to first.
        for m in after.iter().rev() {
            let _ = writeln!(self.out, "'b_{m:x}: {{");
        }
        let inner = depth + after.len() + looping as usize;
        self.deepest = self.deepest.max(inner);
        self.block(b, inner);
        for (n, &m) in after.iter().enumerate() {
            self.out.push_str("}\n");
            self.tree(m, inner - n - 1);
        }
        if looping {
            self.out.push_str("}\n");
        }
    }

    fn go(&mut self, from: u32, to: u32, depth: usize) {
        if self.order[&to] <= self.order[&from] {
            let _ = write!(self.out, "continue 'l_{to:x};");
        } else if self.merges.contains(&to) {
            let _ = write!(self.out, "break 'b_{to:x};");
        } else {
            self.tree(to, depth);
        }
    }
    fn is_jump_only(&self, from: u32, to: u32) -> bool {
        self.order[&to] <= self.order[&from] || self.merges.contains(&to)
    }

    fn block(&mut self, b: u32, depth: usize) {
        let f = self.f;
        let block = &f.blocks[&b];
        self.straight(block);
        match &block.end {
            End::Jump(t) => {
                self.go(b, *t, depth);
                self.out.push('\n');
            }
            End::Branch(taken, next) => {
                let Some(cond) = self.condition(block) else { return };
                // Put the simpler side in the `if` so nesting stays shallow.
                let (cond, first, second) = if !self.is_jump_only(b, *taken) && self.is_jump_only(b, *next) {
                    (format!("!({cond})"), *next, *taken)
                } else {
                    (cond, *taken, *next)
                };
                let _ = write!(self.out, "if {cond} {{ ");
                self.go(b, first, depth + 1);
                self.out.push_str(" }\n");
                self.go(b, second, depth);
                self.out.push('\n');
            }
            End::Switch(targets, first) => {
                self.switch_head(block, *first);
                for (arms, t) in switch_arms(block, targets, *first) {
                    let _ = write!(self.out, "{arms} => {{ ");
                    self.go(b, t, depth + 2);
                    self.out.push_str(" }\n");
                }
                let _ = writeln!(self.out, "_ => bad_switch({:#x}) }}", last_va(block));
            }
            _ => self.leave(block),
        }
    }

    fn dispatch(&mut self, rpo: &[u32]) {
        let f = self.f;
        self.out.push_str("loop { match pc {\n");
        for &b in rpo {
            let block = &f.blocks[&b];
            let _ = writeln!(self.out, "{b:#x} => {{");
            self.straight(block);
            match &block.end {
                End::Jump(t) => { let _ = writeln!(self.out, "pc = {t:#x};"); }
                End::Branch(a, n) => {
                    if let Some(c) = self.condition(block) {
                        let _ = writeln!(self.out, "pc = if {c} {{ {a:#x} }} else {{ {n:#x} }};");
                    }
                }
                End::Switch(targets, first) => {
                    self.switch_head(block, *first);
                    for (arms, t) in switch_arms(block, targets, *first) {
                        let _ = writeln!(self.out, "{arms} => pc = {t:#x},");
                    }
                    let _ = writeln!(self.out, "_ => bad_switch({:#x}) }}", last_va(block));
                }
                _ => self.leave(block),
            }
            self.out.push_str("}\n");
        }
        let _ = writeln!(self.out, "_ => bad_switch(pc) }} }}");
    }

    fn condition(&mut self, block: &Block) -> Option<String> {
        let last = block.code.last()?;
        match emit::branch(last) {
            Some((before, cond)) => {
                self.out.push_str(&before);
                Some(cond)
            }
            None => {
                self.unsupported(last);
                None
            }
        }
    }

    fn switch_head(&mut self, block: &Block, first: Option<i32>) {
        let last = block.code.last().expect("a switch block ends in its jump");
        if by_index(last, first) {
            let _ = writeln!(self.out, "match {} {{", emit::full(last.memory_index()));
        } else {
            let t = self.jump_operand(last);
            let _ = writeln!(self.out, "match {t} {{");
        }
    }

    fn jump_operand(&self, i: &Instruction) -> String {
        match i.op0_kind() {
            OpKind::Register => emit::read_reg(i.op0_register()),
            _ => format!("r32({})", emit::address(i)),
        }
    }

    /// Everything but the instruction that ends the block.
    fn straight(&mut self, block: &Block) {
        let falls = matches!(block.end, End::Jump(_)) && block.code.last().is_some_and(|i| i.flow_control() != FlowControl::UnconditionalBranch);
        let whole = falls || matches!(block.end, End::Invalid) || (matches!(block.end, End::Stop) && block.code.last().is_some_and(|i| i.flow_control() == FlowControl::Call));
        let n = if whole { block.code.len() } else { block.code.len().saturating_sub(1) };
        for i in &block.code[..n] {
            self.instruction(i);
        }
        if !whole {
            self.stats.instructions += 1;
        }
    }

    fn instruction(&mut self, i: &Instruction) {
        self.stats.instructions += 1;
        let next = i.next_ip32();
        match i.flow_control() {
            FlowControl::Call => {
                let t = i.near_branch32();
                let _ = write!(self.out, "esp = esp.wrapping_sub(4); w32(esp, {next:#x}); ");
                if t == next {
                    // Reads its own address; the pushed value is popped next.
                    if self.plan.guarded { self.out.push_str("c.esp = esp;"); }
                } else {
                    let (store, load) = (regs::store(self.plan.store[&i.ip32()]), regs::load(self.plan.load[&i.ip32()]));
                    if self.cx.functions.contains_key(&t) {
                        self.called.insert(t);
                        let _ = write!(self.out, "{store}{}f_{t:08x}(c); {load}{}", store_flags(self.cx.across.into(t)), load_flags(self.cx.across.out(t)));
                    } else {
                        self.stats.calls_to_unknown.insert(t);
                        let _ = write!(self.out, "{store}call_indirect(c, {t:#x}); {load}");
                    }
                }
                self.out.push('\n');
            }
            FlowControl::IndirectCall => {
                let t = if i.op0_kind() == OpKind::Memory && i.memory_segment() == Register::FS { format!("fs_r32({})", emit::address(i)) } else { self.jump_operand(i) };
                let (store, load) = (regs::store(self.plan.store[&i.ip32()]), regs::load(self.plan.load[&i.ip32()]));
                let _ = writeln!(self.out, "{{ let t = {t}; esp = esp.wrapping_sub(4); w32(esp, {next:#x}); {store}call_indirect(c, t); {load}}}");
            }
            _ => {
                let live = self.live.after.get(&i.ip32()).copied().unwrap_or(0);
                let mark = self.out.len();
                if emit::instruction(i, live, &mut self.out) {
                    if self.plan.guarded && self.out[mark..].contains("esp = ") {
                        self.out.push_str(" c.esp = esp;");
                    }
                    if self.out.len() != mark {
                        self.out.push('\n');
                    }
                } else {
                    self.out.truncate(mark);
                    self.unsupported(i);
                }
            }
        }
    }

    fn unsupported(&mut self, i: &Instruction) {
        *self.stats.unsupported.entry(format!("{:?}", i.code())).or_default() += 1;
        self.stats.unsupported_at.push((i.ip32(), self.f.entry));
        let _ = writeln!(self.out, "unsupported({:#x});", i.ip32());
    }

    /// Ends that leave the function.
    fn leave(&mut self, block: &Block) {
        let last = block.code.last();
        let store = regs::store(self.plan.leave[&block.start]);
        match &block.end {
            End::Return => {
                let i = last.expect("a return block ends in ret");
                let extra = if i.op_count() == 1 { i.immediate16() as u32 } else { 0 };
                if matches!(i.mnemonic(), Mnemonic::Ret) {
                    let _ = writeln!(self.out, "{}esp = esp.wrapping_add({:#x}); {store}return;", store_flags(self.cx.across.out(self.f.entry)), 4 + extra);
                } else {
                    self.unsupported(i);
                }
            }
            End::TailCall(t) => {
                self.called.insert(*t);
                let _ = writeln!(self.out, "{store}{}f_{t:08x}(c); return;", store_flags(self.cx.across.into(*t)));
            }
            End::TailIndirect => {
                let i = last.expect("an indirect jump ends its block");
                let t = self.jump_operand(i);
                let _ = writeln!(self.out, "{{ let t = {t}; {store}jump_indirect(c, t, {:#x}); return; }}", i.ip32());
            }
            End::Stop if last.is_some_and(|i| i.flow_control() == FlowControl::Call) => {
                let _ = writeln!(self.out, "returned_from_noreturn({:#x});", last_va(block));
            }
            _ => {
                let _ = writeln!(self.out, "stop({:#x});", last.map_or(block.start, |i| i.ip32()));
            }
        }
    }
}

fn last_va(block: &Block) -> u32 {
    block.code.last().map_or(block.start, |i| i.ip32())
}

/// Tables indexed as `[reg*4 + table]` switch on the register itself.
pub fn by_index(i: &Instruction, first: Option<i32>) -> bool {
    first.is_some() && i.op0_kind() == OpKind::Memory && i.memory_base() == Register::None && i.memory_index() != Register::None
}

fn switch_arms(block: &Block, targets: &[u32], first: Option<i32>) -> Vec<(String, u32)> {
    let last = block.code.last().expect("a switch block ends in its jump");
    let mut by_target: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (n, &t) in targets.iter().enumerate() {
        by_target.entry(t).or_default().push(first.unwrap_or(0).wrapping_add(n as i32) as u32);
    }
    by_target
        .into_iter()
        .map(|(t, idx)| {
            if by_index(last, first) {
                (idx.iter().map(u32::to_string).collect::<Vec<_>>().join(" | "), t)
            } else {
                (format!("{t:#x}"), t)
            }
        })
        .collect()
}
