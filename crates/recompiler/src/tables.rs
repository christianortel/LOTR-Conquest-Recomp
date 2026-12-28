//! Tables between the code that the translated program still looks up at run time.
//!
//! A `switch` with many cases first gets the number of its case from a table of
//! bytes, then jumps through a table of addresses. The second is resolved during
//! translation (`discover`), the first is read like any other memory. The port
//! brings these tables, so that the code of the player's own file is not needed
//! for anything. This finds them all, with proof of their length, and the few lists that
//! only Windows reads (`lists`).

use crate::discover::{Block, End, Function, Ways};
use crate::{Module, structure};
use iced_x86::{Instruction, MemorySize, Mnemonic, OpKind, Register};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
pub struct Tables {
    /// Place, and size in bytes.
    pub known: BTreeMap<u32, u32>,
    /// Instructions that name a place in the code in another way, with the function.
    pub odd: Vec<(u32, u32)>,
}

/// Looks at everything that was translated, also at data that was taken for code: a
/// table too many does no harm.
pub fn find(m: &Module) -> Tables {
    let mut out = Tables::default();
    for f in m.program.functions.values() {
        for b in f.blocks.values() {
            for i in &b.code {
                let memory = (0..i.op_count()).any(|o| i.op_kind(o) == OpKind::Memory);
                if !memory || !m.image.is_code(i.memory_displacement32()) || i.mnemonic() == Mnemonic::Nop { continue; }
                match size(m, f, b, i) {
                    Some((at, n)) => { let e = out.known.entry(at).or_default(); *e = (*e).max(n); }
                    None => out.odd.push((i.ip32(), f.entry)),
                }
            }
        }
    }
    out.odd.sort_unstable();
    out.odd.dedup_by_key(|o| o.0);
    out
}

/// Place and size of the table that an instruction reads; a size of 0 if none is read at run time.
fn size(m: &Module, f: &Function, b: &Block, i: &Instruction) -> Option<(u32, u32)> {
    let table = i.memory_displacement32();
    if i.mnemonic() == Mnemonic::Jmp {
        let End::Switch(targets, first) = &b.end else { return None };
        if structure::by_index(i, *first) { return Some((table, 0)); }
        return Some((table.wrapping_add_signed((*first)? * 4), targets.len() as u32 * 4));
    }
    let index = match (i.memory_base(), i.memory_index()) { (r, Register::None) => r, (Register::None, r) if i.memory_index_scale() == 1 => r, _ => return None };
    if i.mnemonic() != Mnemonic::Movzx || i.memory_size() != MemorySize::UInt8 || index == Register::None { return None; }
    let n = Ways::new(&m.image, &f.blocks, f.entry).most_at(i.ip32(), index)?;
    m.image.bytes(table, n as usize).map(|_| (table, n))
}

/// Lists between the code that pointers in the data lead to, by address with their sizes.
/// Not the translation reads them but Windows does: they are the lists of keys and buttons
/// that the game hands to DirectInput. What is no function and at least half zeros is one.
pub fn lists(m: &Module, functions: &BTreeSet<u32>) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (at, n, from) in rest(m, functions) {
        let mut starts: Vec<u32> = from.into_iter().filter(|&p| !m.image.is_code(p)).filter_map(|p| m.image.read_u32(p)).filter(|v| v % 4 == 0 && *v < at + n && !functions.contains(v)).collect();
        starts.sort_unstable();
        let Some(&start) = starts.first() else { continue };
        let size = at + n - start;
        if m.image.bytes(start, size as usize).is_some_and(|b| b.iter().filter(|&&b| b == 0).count() * 2 >= b.len()) { out.push((start, size)); }
    }
    out
}

/// Everything between the code that no function owns and that is not padding, with the
/// places that name an address in it.
fn rest(m: &Module, functions: &BTreeSet<u32>) -> Vec<(u32, u32, Vec<u32>)> {
    let base = m.image.base;
    let mut owned = vec![false; m.image.mapped.len()];
    let mut own = |at: u32, n: u32| for o in at.wrapping_sub(base)..at.wrapping_sub(base).saturating_add(n) { if let Some(b) = owned.get_mut(o as usize) { *b = true; } };
    let mut named: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for f in functions.iter().filter_map(|f| m.program.functions.get(f)) {
        for b in f.blocks.values() {
            for i in &b.code {
                own(i.ip32(), i.len() as u32);
                if let (Mnemonic::Jmp, End::Switch(targets, first)) = (i.mnemonic(), &b.end) {
                    own(i.memory_displacement32().wrapping_add_signed(first.unwrap_or(0) * 4), targets.len() as u32 * 4);
                }
                for o in 0..i.op_count() {
                    let v = match i.op_kind(o) { OpKind::Memory => i.memory_displacement32(), OpKind::Immediate32 => i.immediate32(), _ => continue };
                    if m.image.is_code(v) { named.entry(v).or_default().push(i.ip32()); }
                }
            }
        }
    }
    for (at, n) in find(m).known { own(at, n); }
    for s in m.image.sections.iter().filter(|s| !s.executable() && s.name != ".rsrc" && s.name != ".reloc") {
        for va in (base + s.rva..base + s.rva + s.raw_size.min(s.size())).step_by(4) {
            if let Some(v) = m.image.read_u32(va).filter(|&v| m.image.is_code(v)) { named.entry(v).or_default().push(va); }
        }
    }
    let mut out = Vec::new();
    for s in m.image.sections.iter().filter(|s| s.executable()) {
        let end = (s.rva + s.raw_size.min(s.size())) as usize;
        let mut o = s.rva as usize;
        while o < end {
            if owned[o] || matches!(m.image.mapped[o], 0xcc | 0x90 | 0) { o += 1; continue; }
            let from = o;
            while o < end && !owned[o] { o += 1; }
            let mut to = o;
            while matches!(m.image.mapped[to - 1], 0xcc | 0x90 | 0) { to -= 1; }
            // Zeros right behind it may belong to it.
            while to < o && to % 16 != 0 && m.image.mapped[to] == 0 { to += 1; }
            let (a, z) = (base + from as u32, base + to as u32);
            // It may begin with zeros.
            out.push((a, z - a, named.range(a & !15..z).flat_map(|n| n.1).copied().collect()));
        }
    }
    out
}

/// Whether a function that only pointers lead to looks like one.
fn plausible(m: &Module, f: &Function) -> bool {
    use Mnemonic::*;
    f.blocks.values().all(|b| !b.code.is_empty() && !matches!(b.end, End::Invalid) && b.code.iter().all(|i| {
        !matches!(i.mnemonic(), INVALID | In | Out | Hlt | Arpl | Bound | Aaa | Aad | Aam | Aas | Daa | Das | Insb | Insd | Outsb | Outsd | Les | Lds | Into | Iretd | Cli | Sti | Popad | Pushad | Retf | Salc | Int | Int1 | Enter)
            && m.image.read_u32(i.ip32()).is_some_and(|v| v as u16 != 0)
            && !(i.is_string_instruction() && i.segment_prefix() != Register::None)
    }))
}
/// All functions that are certainly or most likely some.
pub fn likely(m: &Module, real: BTreeSet<u32>) -> BTreeSet<u32> {
    let mut all = real;
    all.extend(m.program.functions.values().filter(|f| plausible(m, f)).map(|f| f.entry));
    all
}
