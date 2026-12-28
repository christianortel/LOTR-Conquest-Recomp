//! String instructions, alone and repeated.

use crate::{Value, alu, part, put};
use base::{Compare, Flow, Kind, Machine, Origin, PAGE, Run, Stop};
use iced_x86::{Instruction, Mnemonic, OpKind, Register};

const ECX: usize = 1;
const ESI: usize = 6;
const EDI: usize = 7;
/// The most bytes that one instruction writes with their origins kept. The
/// game copies and fills more only when the numbers are nonsense.
const KNOWN: u32 = 0x4000;

pub fn step(m: &mut Machine, i: &Instruction) -> Run<Flow> {
    use Mnemonic::*;
    if i.segment_prefix() == Register::GS || (0..i.op_count()).any(|n| matches!(i.op_kind(n), OpKind::MemorySegSI | OpKind::MemorySegDI | OpKind::MemoryESDI)) { return Err(Stop::Unsupported(i.ip32())); }
    let s = i.memory_size().size() as u32;
    let by = if m.df { s.wrapping_neg() } else { s };
    let acc = match s { 1 => Register::AL, 2 => Register::AX, _ => Register::EAX };
    // Only the source can be in another segment.
    let away = if i.memory_segment() == Register::FS { m.teb } else { 0 };
    let repeat = i.has_rep_prefix() || i.has_repne_prefix();
    let (copy, fill) = (matches!(i.mnemonic(), Movsb | Movsw | Movsd), matches!(i.mnemonic(), Stosb | Stosw | Stosd));
    let (compare, load_only) = (matches!(i.mnemonic(), Cmpsb | Cmpsw | Cmpsd), matches!(i.mnemonic(), Lodsb | Lodsw | Lodsd));
    let whole = if repeat && (copy || fill) { origins(m, if copy { Some(m.r[ESI].wrapping_add(away)) } else { None }, s, part(m, acc).1) } else { Vec::new() };
    let (start, before, flags) = (m.r[EDI], m.from, alu::flags(m));
    let mut rounds = 0u32;
    let mut last = None;
    let mut done = Ok(Flow::Next);
    while !repeat || m.r[ECX] != 0 {
        let (from, to) = (m.r[ESI].wrapping_add(away), m.r[EDI]);
        let mut stop = !repeat;
        let mut n = if repeat && (copy || fill) { many(m, if copy { Some(from) } else { None }, to, s) } else { 0 };
        if n == 0 {
            n = 1;
            let r = (|| {
                match i.mnemonic() {
                    Movsb | Movsw | Movsd => { let v = load(m, from, s)?; store(m, to, s, v)?; }
                    Stosb | Stosw | Stosd => { let v = part(m, acc); store(m, to, s, v)?; }
                    Lodsb | Lodsw | Lodsd => { let v = load(m, from, s)?; put(m, acc, v); }
                    _ => {
                        // The CPU reads at edi first.
                        let b = load(m, to, s)?;
                        let a = if compare { load(m, from, s)? } else { part(m, acc) };
                        alu::sub(m, a.0, b.0, false, s);
                        stop |= m.zf != i.has_rep_prefix();
                        last = Some((a, b, from, to));
                    }
                }
                Ok(())
            })();
            if let Err(e) = r {
                // The pointer, and after some rounds the number, which was too large.
                let r = if matches!(e, Stop::Fault { at, write, .. } if write || at == to && !copy && !load_only) { EDI } else { ESI };
                let via = [before[r], if rounds > 0 { before[ECX] } else { Origin::None }];
                done = Err(match e { Stop::Fault { at, write, .. } => Stop::Fault { at, write, via }, e => e });
                break;
            }
        }
        if copy || compare || load_only { advance(m, ESI, by, n); }
        if !load_only { advance(m, EDI, by, n); }
        if repeat { advance(m, ECX, 1u32.wrapping_neg(), n); }
        rounds += n;
        if stop { break; }
    }
    // A fault undoes the flags of the rounds before it.
    if done.is_err() { alu::set_flags(m, flags); return done; }
    if repeat && (copy || fill) && rounds > 0 {
        let low = if m.df { m.r[EDI].wrapping_add(s) } else { start };
        for n in 0..rounds * s { m.memory.stored.insert(low + n, whole.get(n as usize).copied().unwrap_or_default()); }
        // Words that begin before it are no longer whole.
        for n in 1..4 { m.memory.stored.insert(low.wrapping_sub(n), Origin::None); }
    }
    if let Some((a, b, from, to)) = last {
        // If they differ, all that follows as far as it is of one piece: then one change makes up to eight bytes equal.
        let n = if compare && repeat && !m.zf && !m.df { let left = (m.r[ECX].min(8) + 1) * s; piece(m, from, left.min(8)).min(piece(m, to, left.min(8))).max(s) } else { s };
        let (a, b) = if n > s { ((word(m, from, n), a.1), (word(m, to, n), b.1)) } else { ((a.0 as u64, a.1), (b.0 as u64, b.1)) };
        m.compares.push(Compare { at: i.ip32(), kind: Kind::Difference, size: n as u8, a, b });
    }
    done
}

fn advance(m: &mut Machine, r: usize, by: u32, n: u32) { m.r[r] = m.r[r].wrapping_add(by.wrapping_mul(n)); m.from[r] = Origin::None; }

/// Many rounds of a copy or fill at once: as far as neither side leaves its page
/// and nothing is read that they have written. Returns how many.
fn many(m: &mut Machine, from: Option<u32>, to: u32, s: u32) -> u32 {
    let back = m.df;
    let room = |at: u32| if back { if at % PAGE + s > PAGE { 0 } else { at % PAGE / s + 1 } } else { (PAGE - at % PAGE) / s };
    let mut n = m.r[ECX].min(room(to));
    if let Some(from) = from {
        let apart = if back { from.wrapping_sub(to) } else { to.wrapping_sub(from) };
        n = n.min(room(from)).min(if apart == 0 { n } else { apart / s });
    }
    if n < 8 { return 0; }
    let low = |at: u32| if back { at - (n - 1) * s } else { at };
    let size = (n * s) as usize;
    let mut data = [0; PAGE as usize];
    match from.map(low) {
        Some(at) => {
            if !m.memory.allowed(at, n * s, false) { return 0; }
            match m.memory.pages.get(&(at / PAGE)) {
                Some(p) => data[..size].copy_from_slice(&p[(at % PAGE) as usize..][..size]),
                None => unsafe { std::ptr::copy_nonoverlapping(at as *const u8, data.as_mut_ptr(), size) },
            }
        }
        None => for w in data[..size].chunks_exact_mut(s as usize) { w.copy_from_slice(&m.r[0].to_le_bytes()[..s as usize]); },
    }
    let at = low(to);
    if !m.memory.allowed(at, n * s, true) { return 0; }
    // The first byte makes the copy of the page.
    if !m.memory.pages.contains_key(&(at / PAGE)) { let b = m.memory.peek::<1>(at); if m.memory.write(at, &b).is_err() { return 0; } }
    let Some(page) = m.memory.pages.get_mut(&(at / PAGE)) else { return 0 };
    page[(at % PAGE) as usize..][..size].copy_from_slice(&data[..size]);
    n
}

/// Where every single byte that a repeated instruction writes comes from, the
/// lowest first, so that a copied text can still be steered byte by byte.
/// Nothing for too many, or a copy onto itself.
fn origins(m: &Machine, from: Option<u32>, s: u32, value: Origin) -> Vec<Origin> {
    let n = m.r[ECX].saturating_mul(s);
    let low = |at: u32| if m.df { at.wrapping_sub(n).wrapping_add(s) } else { at };
    let (from, to) = (from.map(low), low(m.r[EDI]));
    // What does not fit ends with a fault, and then nobody asks.
    if n > KNOWN || !m.memory.allowed(to, n, true) || from.is_some_and(|at| !m.memory.allowed(at, n, false)) { return Vec::new(); }
    match from {
        None => (0..n).map(|k| if k % s == 0 { value } else { Origin::None }).collect(),
        Some(from) if from < to + n && to < from + n => Vec::new(),
        Some(from) => (from..from + n).map(|at| m.memory.origin(at)).collect(),
    }
}

/// How many bytes from `at` on, at most `most`, are there and come one after the other from the same place.
fn piece(m: &Machine, at: u32, most: u32) -> u32 {
    let start = m.memory.origin(at);
    let more = |k: u32| m.memory.allowed(at, k + 1, false) && match (start, m.memory.origin(at.wrapping_add(k))) {
        (Origin::None, _) => true,
        (Origin::Memory(x), Origin::Memory(y)) => y == x.wrapping_add(k),
        // Within a word stored as a whole.
        (_, Origin::None) => k % 4 != 0,
        _ => false,
    };
    (1..most).find(|&k| !more(k)).unwrap_or(most)
}
fn word(m: &Machine, at: u32, n: u32) -> u64 { (0..n).fold(0, |v, k| v | (m.memory.peek::<1>(at.wrapping_add(k))[0] as u64) << (8 * k)) }

fn load(m: &Machine, at: u32, s: u32) -> Run<Value> {
    let v = match s { 1 => m.memory.read::<1>(at)?[0] as u32, 2 => u16::from_le_bytes(m.memory.read(at)?) as u32, _ => m.memory.read32(at)? };
    Ok((v, m.memory.origin(at)))
}
fn store(m: &mut Machine, at: u32, s: u32, v: Value) -> Run<()> {
    m.memory.write(at, &v.0.to_le_bytes()[..s as usize])?;
    m.memory.stored.insert(at, v.1);
    Ok(())
}
