//! Tells the input generator what decides the program's jumps. Each record
//! reads "a compared with b", so that writing b's value where a came from (or
//! the other way round) makes them equal, and one more or less turns the order;
//! `Bits` asks whether they have a bit in common. An instruction whose flags are
//! looked at leaves at least one record, even of values from nowhere: otherwise
//! an older one would seem to decide. The last of several is the most useful.

use crate::{Value, alu};
use base::{Compare, Kind, Machine, Origin};
use iced_x86::{Decoder, DecoderOptions, FlowControl, Instruction, OpKind, RflagsBits};
use std::{cell::RefCell, collections::HashMap};

const SIGN: u32 = RflagsBits::SF;
const ZERO: u32 = RflagsBits::ZF;
const CARRY: u32 = RflagsBits::CF;
const OVER: u32 = RflagsBits::OF;
const ALL: u32 = SIGN | ZERO | CARRY | OVER | RflagsBits::AF | RflagsBits::PF;

pub fn record(m: &mut Machine, i: &Instruction, kind: Kind, s: u32, a: Value, b: Value) {
    m.compares.push(Compare { at: i.ip32(), kind, size: s as u8, a: (a.0 as u64, a.1), b: (b.0 as u64, b.1) });
}
/// Records those values that can be changed where they came from, each with the
/// number that turns the decision; if there is none, the first one all the same.
fn either(m: &mut Machine, i: &Instruction, kind: Kind, s: u32, list: [(Value, u32); 2]) {
    let open = list.map(|(v, _)| match v.1 { Origin::None => false, Origin::Memory(at) => m.memory.allowed(at, s, true), _ => true });
    for (n, (v, turn)) in list.into_iter().enumerate() {
        if open[n] || n == 0 && !open[1] { record(m, i, kind, s, v, (turn, Origin::None)); }
    }
}

/// cmp, sub, sbb.
pub fn minus(m: &mut Machine, i: &Instruction, s: u32, a: Value, b: Value, carry: bool) {
    // "sbb eax, eax" only spreads the carry.
    if i.op1_kind() == OpKind::Register && i.op0_kind() == OpKind::Register && i.op0_register() == i.op1_register() { return; }
    if !carry { return record(m, i, Kind::Difference, s, a, b); }
    either(m, i, Kind::Difference, s, [(a, b.0.wrapping_add(1) & alu::mask(s)), (b, a.0.wrapping_sub(1) & alu::mask(s))]);
}

/// add, adc, xadd: x + y is 0 where x is -y, and there the carry turns too.
pub fn sum(m: &mut Machine, i: &Instruction, s: u32, a: Value, b: Value, carry: bool) {
    if wanted(m, i) == 0 { return; }
    // Twice the same.
    if a == b && a.1 != Origin::None { return record(m, i, Kind::Difference, s, a, (0, Origin::None)); }
    let less = |v: u32| 0u32.wrapping_sub(v).wrapping_sub(carry as u32) & alu::mask(s);
    either(m, i, Kind::Difference, s, [(a, less(b.0)), (b, less(a.0))]);
}

/// and, or, xor, test.
pub fn logic(m: &mut Machine, i: &Instruction, s: u32, a: Value, b: Value, same: bool) {
    use iced_x86::Mnemonic::*;
    let (both, sign) = (matches!(i.mnemonic(), And | Test), 1 << (s * 8 - 1));
    let flags = if same { 0 } else { wanted(m, i) };
    match i.mnemonic() {
        // Always 0.
        Xor if same => {}
        // The sign alone. Last the one that decides: without a sign for "and", with one for "or".
        _ if flags & (SIGN | ZERO) == SIGN => either(m, i, Kind::Bits, s, if (a.0 & sign == 0) == both { [(b, sign), (a, sign)] } else { [(a, sign), (b, sign)] }),
        // Bits in one of them are no use as long as the other one is 0.
        And | Test if flags != 0 && (a.0, b.0) == (0, 0) => either(m, i, Kind::Bits, s, [(a, alu::mask(s)), (b, alu::mask(s))]),
        _ if both || same => record(m, i, Kind::Bits, s, a, b),
        _ if flags == 0 => {}
        // x ^ y is 0 where they are equal, x | y where both are 0: one that is not comes last.
        Xor => record(m, i, Kind::Difference, s, a, b),
        _ if [a, b].iter().all(|v| v.0 == 0 || v.1 != Origin::None) => either(m, i, Kind::Difference, s, if b.0 == 0 { [(b, 0), (a, 0)] } else { [(a, 0), (b, 0)] }),
        _ => record(m, i, Kind::Difference, s, (a.0 | b.0, Origin::None), (0, Origin::None)),
    }
}

/// shl, shr, sar: the last bit that falls out makes the carry, those that stay the rest.
pub fn shift(m: &mut Machine, i: &Instruction, s: u32, a: Value, n: u32) {
    use iced_x86::Mnemonic::*;
    let n = n & 31;
    let flags = if n == 0 { 0 } else { wanted(m, i) };
    if flags == 0 { return; }
    let (all, sign) = (alu::mask(s), 1 << (s * 8 - 1));
    let (out, stay) = match i.mnemonic() {
        Shl | Sal => ((1u64 << (s * 8) >> n) as u32, all >> n),
        Shr => (1 << (n - 1) & all, all >> n << n & all),
        _ => (if n < s * 8 { 1 << (n - 1) } else { sign }, all >> n << n & all | sign),
    };
    if flags & CARRY != 0 { record(m, i, Kind::Bits, s, a, (out, Origin::None)); }
    if flags & !CARRY != 0 { record(m, i, Kind::Bits, s, a, (stay, Origin::None)); }
}

/// mul, before "seto": too much for one register from some number on.
pub fn product(m: &mut Machine, i: &Instruction, s: u32, a: Value, b: Value) {
    if wanted(m, i) & (CARRY | OVER) == 0 { return; }
    let most = |v: u32| alu::mask(s).checked_div(v).unwrap_or(alu::mask(s));
    let (a, b) = ((a, most(b.0)), (b, most(a.0)));
    // Nothing turns it next to a 0.
    either(m, i, Kind::Difference, s, if b.0.0 == 0 { [a, b] } else { [b, a] });
}

thread_local! { static KNOWN: RefCell<HashMap<(u32, u64), u32>> = RefCell::default(); }

/// The flags, in iced's bits, that instructions after this one look at before
/// others change them, whichever way the jumps between go.
pub fn wanted(m: &Machine, i: &Instruction) -> u32 {
    let at = i.next_ip32();
    // Nothing known about the code: better one record too many.
    if !m.memory.allowed(at, 15, false) { return ALL; }
    let key = (at, u64::from_le_bytes(m.memory.peek(at)));
    if let Some(known) = KNOWN.with_borrow(|k| k.get(&key).copied()) { return known; }
    let (mut found, mut ways) = (0, vec![(at, ALL)]);
    for _ in 0..500 {
        let Some((at, open)) = ways.pop() else { break };
        if !m.memory.allowed(at, 15, false) { found |= open; continue; }
        let bytes = m.memory.peek::<15>(at);
        let next = Decoder::with_ip(32, &bytes, at as u64, DecoderOptions::NONE).decode();
        found |= next.rflags_read() & open;
        let open = open & !next.rflags_modified() & !found;
        if open == 0 || next.is_invalid() { continue; }
        let flow = next.flow_control();
        if matches!(flow, FlowControl::UnconditionalBranch | FlowControl::ConditionalBranch) && next.op0_kind() == OpKind::NearBranch32 { ways.push((next.near_branch32(), open)); }
        if matches!(flow, FlowControl::Next | FlowControl::ConditionalBranch) { ways.push((next.next_ip32(), open)); }
    }
    KNOWN.with_borrow_mut(|k| k.insert(key, found));
    found
}
