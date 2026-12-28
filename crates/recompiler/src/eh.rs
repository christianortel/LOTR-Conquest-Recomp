//! Finds the places where execution can re-enter a function part way through.
//!
//! That happens after a C++ `catch`, in an `__except` block, and when `setjmp`
//! returns for the second time. The addresses come from the tables the
//! compiler left for the C++ and SEH runtime, which is part of the game.

use crate::discover::{End, Program, Seeds};
use conquest_pe::Image;
use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// Where execution can resume, and the functions whose frame it resumes in.
pub type Resume = BTreeMap<u32, BTreeSet<u32>>;

#[derive(Default, Debug)]
pub struct Report {
    pub cpp_functions: usize,
    pub cpp_handlers: usize,
    pub seh_functions: usize,
    pub seh_blocks: usize,
    pub setjmp_calls: usize,
    pub odd: Vec<String>,
}

struct CppInfo {
    handlers: Vec<u32>,
}

/// Reads one FuncInfo structure if there is a plausible one at `va`.
fn func_info(image: &Image, va: u32) -> Option<CppInfo> {
    if !(0x1993_0520..=0x1993_0522).contains(&image.read_u32(va)?) {
        return None;
    }
    let (states, unwind, tries, map) = (image.read_u32(va + 4)?, image.read_u32(va + 8)?, image.read_u32(va + 12)?, image.read_u32(va + 16)?);
    if states > 0x1_0000 || tries > 0x1000 || (states != 0 && image.section_at(unwind).is_none()) {
        return None;
    }
    let mut handlers = Vec::new();
    for t in 0..tries {
        let (count, array) = (image.read_u32(map + t * 20 + 12)?, image.read_u32(map + t * 20 + 16)?);
        for h in 0..count.min(64) {
            handlers.push(image.read_u32(array + h * 16 + 12)?);
        }
    }
    Some(CppInfo { handlers })
}

fn immediates(i: &Instruction) -> impl Iterator<Item = u32> + '_ {
    (0..i.op_count()).filter(|&o| i.op_kind(o) == OpKind::Immediate32).map(|_| i.immediate32())
}

/// Handler blocks of an SEH scope table: (filter, handler) per level.
fn scope_table(image: &Image, table: u32, header: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for n in 0..64 {
        let at = table + header + n * 12;
        let (Some(outer), Some(filter), Some(handler)) = (image.read_u32(at), image.read_u32(at + 4), image.read_u32(at + 8)) else { break };
        let level = outer as i32;
        if !(level < 0 && level >= -2 || level >= 0 && (level as u32) < n) || !image.is_code(handler) || (filter != 0 && !image.is_code(filter)) {
            break;
        }
        out.push((filter, handler));
    }
    out
}

/// Handler stubs named only by a function's prologue: `mov eax, table; jmp`
/// to the C++ runtime, possibly after a stack cookie check.
pub fn stubs(image: &Image, program: &Program) -> BTreeSet<u32> {
    let mut out = BTreeSet::new();
    let mut seen = BTreeSet::new();
    for i in program.functions.values().flat_map(|f| f.blocks.values()).flat_map(|b| &b.code) {
        for v in immediates(i).filter(|&v| image.is_code(v)) {
            if !seen.insert(v) {
                continue;
            }
            let mut at = v;
            for _ in 0..12 {
                let Some(i) = crate::discover::decode(image, at) else { break };
                if i.mnemonic() == Mnemonic::Mov && i.op0_register() == Register::EAX && immediates(&i).any(|t| func_info(image, t).is_some()) {
                    out.insert(v);
                }
                if !matches!(i.flow_control(), iced_x86::FlowControl::Next | iced_x86::FlowControl::Call) { break }
                at = i.next_ip32();
            }
        }
    }
    out
}

/// `program` must have been discovered without resume points.
pub fn find(image: &Image, program: &Program, seeds: &Seeds) -> (Resume, Report) {
    let mut resume = Resume::new();
    let mut report = Report::default();
    let named = |n: &str| seeds.names.iter().filter(move |(_, v)| v.trim_start_matches('_') == n).map(|(&a, _)| a).collect::<Vec<u32>>();
    let setjmp = named("setjmp3");
    let prolog4: Vec<u32> = named("SEH_prolog4").into_iter().chain(named("SEH_prolog4_GS")).collect();
    let prolog3 = named("SEH_prolog");
    let handler3: Vec<u32> = named("except_handler3").into_iter().chain(named("except_handler2")).collect();
    let handler4 = named("except_handler4");

    // Every immediate in the code, so tables can be traced to their users.
    let mut users: HashMap<u32, BTreeSet<u32>> = HashMap::new();
    let interesting: Vec<u32> = image.sections.iter().filter(|s| s.name == ".rdata" || s.name == ".data").flat_map(|s| {
        let start = image.base + s.rva;
        (start..start + s.raw_size.min(s.size()).saturating_sub(19)).step_by(4)
    }).filter(|&va| func_info(image, va).is_some()).collect();
    for f in program.functions.values() {
        for i in f.blocks.values().flat_map(|b| &b.code) {
            for v in immediates(i) {
                if image.is_code(v) || interesting.binary_search(&v).is_ok() {
                    users.entry(v).or_default().insert(f.entry);
                }
            }
        }
    }

    for &info in &interesting {
        let cpp = func_info(image, info).expect("checked above");
        if cpp.handlers.is_empty() {
            continue;
        }
        report.cpp_functions += 1;
        report.cpp_handlers += cpp.handlers.len();
        // The table is named by a stub, and the stub by the function's prologue.
        let stubs = users.get(&info).cloned().unwrap_or_default();
        let owners: BTreeSet<u32> = stubs.iter().flat_map(|s| users.get(s).into_iter().flatten()).copied().collect();
        if owners.is_empty() {
            report.odd.push(format!("no function uses the handler table at {info:#x} (stubs {stubs:x?})"));
        }
        for &h in &cpp.handlers {
            // A catch block returns the address to continue at.
            let mut found = false;
            for b in program.functions.get(&h).iter().flat_map(|f| f.blocks.values()).filter(|b| matches!(b.end, End::Return)) {
                let last = b.code.iter().rev().find(|i| i.op0_kind() == OpKind::Register && i.op0_register() == Register::EAX && i.mnemonic() == Mnemonic::Mov);
                match last.filter(|i| i.op1_kind() == OpKind::Immediate32 && image.is_code(i.immediate32())) {
                    Some(i) => {
                        resume.entry(i.immediate32()).or_default().extend(&owners);
                        found = true;
                    }
                    None => report.odd.push(format!("catch block {h:#x}: the return at {:#x} has no known target", b.code.last().map_or(b.start, |i| i.ip32()))),
                }
            }
            if !found && program.functions.get(&h).is_some_and(|f| f.blocks.values().any(|b| matches!(b.end, End::Return))) {
                report.odd.push(format!("catch block {h:#x} never names where to continue"));
            }
            if !program.functions.contains_key(&h) {
                report.odd.push(format!("catch block {h:#x} was not discovered"));
            }
        }
    }

    for f in program.functions.values() {
        for b in f.blocks.values() {
            for (n, i) in b.code.iter().enumerate() {
                let target = matches!(i.op0_kind(), OpKind::NearBranch32).then(|| i.near_branch32());
                let calls = |list: &[u32]| i.mnemonic() == Mnemonic::Call && target.is_some_and(|t| list.contains(&t));
                if calls(&setjmp) {
                    report.setjmp_calls += 1;
                    resume.entry(i.next_ip32()).or_default().insert(f.entry);
                }
                // `push table; call __SEH_prolog4`, or a handler pushed directly
                // after its table.
                let direct = |list: &[u32]| i.mnemonic() == Mnemonic::Push && immediates(i).any(|v| list.contains(&v));
                let header = if calls(&prolog4) || direct(&handler4) { 16 } else if calls(&prolog3) || direct(&handler3) { 0 } else { continue };
                let table = b.code[..n].iter().rev().take(4).find(|i| i.mnemonic() == Mnemonic::Push && immediates(i).any(|v| image.section_at(v).is_some() && !image.is_code(v))).map(|i| i.immediate32());
                // The push may sit in the block before this one.
                let before = image.bytes(i.ip32() - 5, 5).filter(|b| b[0] == 0x68).and_then(|_| image.read_u32(i.ip32() - 4)).filter(|&v| image.section_at(v).is_some() && !image.is_code(v));
                let Some(table) = table.or(before) else {
                    // The prologue helper itself names the handler too.
                    if !prolog4.contains(&f.entry) && !prolog3.contains(&f.entry) {
                        report.odd.push(format!("no scope table found for the prologue at {:#x}", i.ip32()));
                    }
                    continue;
                };
                report.seh_functions += 1;
                for (filter, handler) in scope_table(image, table, header) {
                    // Without a filter it is a `__finally` block, which is called.
                    if filter != 0 {
                        report.seh_blocks += 1;
                        resume.entry(handler).or_default().insert(f.entry);
                    }
                }
            }
        }
    }
    (resume, report)
}
