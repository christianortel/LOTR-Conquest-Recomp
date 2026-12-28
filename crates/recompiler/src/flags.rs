//! Which arithmetic flags each instruction must compute.
//!
//! Most flag results are never read. Walking backwards from the readers leaves
//! only the ones that matter, which keeps the generated Rust small.

use crate::discover::{End, Function};
use iced_x86::{FlowControl, Instruction, Mnemonic, OpKind, RflagsBits};
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub const CF: u32 = RflagsBits::CF;
pub const PF: u32 = RflagsBits::PF;
pub const ZF: u32 = RflagsBits::ZF;
pub const SF: u32 = RflagsBits::SF;
pub const OF: u32 = RflagsBits::OF;
pub const ALL: u32 = CF | PF | ZF | SF | OF;

pub struct Liveness {
    /// Flags needed after the instruction at this address.
    pub after: HashMap<u32, u32>,
    /// Flags read before being written: the function takes them from its caller.
    pub at_entry: u32,
    /// Calls after which flags are read without being set again.
    pub across_calls: Vec<u32>,
}

/// Flags that cross between functions. Compiled code never does this, but the
/// C runtime's hand-written maths helpers do. Saving all flags with `pushfd`
/// does not count: what it saves is put back, not looked at.
#[derive(Default)]
pub struct Across {
    /// Flags a function takes from its caller.
    pub into: HashMap<u32, u32>,
    /// Flags a function leaves for its caller.
    pub out: HashMap<u32, u32>,
}

impl Across {
    pub fn into(&self, f: u32) -> u32 {
        self.into.get(&f).copied().unwrap_or(0)
    }
    pub fn out(&self, f: u32) -> u32 {
        self.out.get(&f).copied().unwrap_or(0)
    }

    pub fn find(functions: &BTreeMap<u32, Function>) -> Across {
        let mut callers: HashMap<u32, BTreeSet<u32>> = HashMap::new();
        for f in functions.values() {
            for b in f.blocks.values() {
                for t in b.code.iter().filter_map(direct_call).chain(if let End::TailCall(t) = b.end { Some(t) } else { None }) {
                    callers.entry(t).or_default().insert(f.entry);
                }
            }
        }
        let mut a = Across::default();
        let mut work: BTreeSet<u32> = functions.keys().copied().collect();
        while let Some(entry) = work.pop_first() {
            let f = &functions[&entry];
            let live = analyse(f, &a, false);
            let grow = |map: &mut HashMap<u32, u32>, key: u32, v: u32| {
                let old = map.entry(key).or_default();
                let more = v & !*old != 0;
                *old |= v;
                more
            };
            if live.at_entry != 0 && grow(&mut a.into, entry, live.at_entry) {
                work.extend(callers.get(&entry).into_iter().flatten());
            }
            for b in f.blocks.values() {
                for i in &b.code {
                    if let (Some(t), Some(&v)) = (direct_call(i), live.after.get(&i.ip32())) {
                        if functions.contains_key(&t) && grow(&mut a.out, t, v) {
                            work.insert(t);
                        }
                    }
                }
                if let End::TailCall(t) = b.end {
                    let v = a.out(entry);
                    if v != 0 && functions.contains_key(&t) && grow(&mut a.out, t, v) {
                        work.insert(t);
                    }
                }
            }
        }
        a
    }
}

/// Target of a direct call. A call to the next instruction only reads its own
/// address, so it does not count.
pub fn direct_call(i: &Instruction) -> Option<u32> {
    (i.flow_control() == FlowControl::Call && i.op0_kind() == OpKind::NearBranch32 && i.near_branch32() != i.next_ip32()).then(|| i.near_branch32())
}

/// Flags read by an instruction. Repeated compares with a zero count leave
/// flags alone and shifts by CL may do so too, so those also count as reads.
fn reads(i: &Instruction, live: u32) -> u32 {
    let mut r = i.rflags_read() & ALL;
    if may_keep_flags(i) {
        r |= live & written(i);
    }
    r
}

fn written(i: &Instruction) -> u32 {
    i.rflags_modified() & ALL
}

pub fn may_keep_flags(i: &Instruction) -> bool {
    use Mnemonic::*;
    match i.mnemonic() {
        Shl | Sal | Shr | Sar | Rol | Ror | Rcl | Rcr => i.op1_kind() == iced_x86::OpKind::Register,
        Shld | Shrd => i.op2_kind() == iced_x86::OpKind::Register,
        Cmpsb | Cmpsw | Cmpsd | Scasb | Scasw | Scasd => i.has_rep_prefix() || i.has_repne_prefix(),
        _ => false,
    }
}

fn is_call(i: &Instruction) -> bool {
    matches!(i.flow_control(), FlowControl::Call | FlowControl::IndirectCall)
}

pub fn successors(end: &End) -> Vec<u32> {
    match end {
        End::Jump(t) => vec![*t],
        End::Branch(a, b) => vec![*a, *b],
        End::Switch(ts, _) => {
            let mut v = ts.clone();
            v.sort_unstable();
            v.dedup();
            v
        }
        _ => Vec::new(),
    }
}

/// `saves` tells whether `pushfd` counts as reading the flags.
pub fn analyse(f: &Function, across: &Across, saves: bool) -> Liveness {
    let mut live_in: HashMap<u32, u32> = f.blocks.keys().map(|&b| (b, 0)).collect();
    let leaving = |end: &End| match end {
        End::Return => across.out(f.entry),
        End::TailCall(t) => across.into(*t),
        _ => 0,
    };
    let flow = |code: &[Instruction], mut live: u32, mut each: Option<&mut dyn FnMut(&Instruction, u32)>| {
        for i in code.iter().rev() {
            if let Some(each) = each.as_mut() {
                each(i, live);
            }
            live = if is_call(i) { direct_call(i).map_or(0, |t| across.into(t)) }
                else if !saves && i.mnemonic() == Mnemonic::Pushfd { live }
                else { (live & !written(i)) | reads(i, live) };
        }
        live
    };
    loop {
        let mut changed = false;
        for (&start, b) in f.blocks.iter().rev() {
            let out = successors(&b.end).iter().fold(leaving(&b.end), |a, s| a | live_in.get(s).copied().unwrap_or(0));
            let new = flow(&b.code, out, None);
            if live_in[&start] != new {
                live_in.insert(start, new);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    let mut after = HashMap::new();
    let mut across_calls = Vec::new();
    for b in f.blocks.values() {
        let out = successors(&b.end).iter().fold(leaving(&b.end), |a, s| a | live_in.get(s).copied().unwrap_or(0));
        flow(&b.code, out, Some(&mut |i: &Instruction, live: u32| {
            if is_call(i) && live != 0 {
                across_calls.push(i.ip32());
            }
            if live != 0 {
                after.insert(i.ip32(), live);
            }
        }));
    }
    Liveness { after, at_entry: live_in[&f.entry], across_calls }
}
