//! Compares the interpreter's integer half with the CPU this runs on, one
//! instruction at a time from random states: `cpu [rounds] [mask of processors] [seed]`.
//! Instructions: those of generated/conformance.rs, every shape in the game's
//! modules, and all other forms the instruction set has. Then every count of
//! the shifts and the like, frames that do not fit, and sequences run at once,
//! which also show whether memory written is read again. Besides, whether the
//! hints for the input generator are true and good enough to turn every jump.

use base::{Compare, ESP, Flow, Kind, Machine, Memory, Origin, PAGE, Region, Stop};
use iced_x86::*;
use std::arch::naked_asm;
use std::collections::{BTreeMap, HashMap, HashSet};

#[unsafe(no_mangle)] static mut S_STATE: u32 = 0;
#[unsafe(no_mangle)] static mut S_EAX: u32 = 0;
#[unsafe(no_mangle)] static mut S_CODE: u32 = 0;
#[unsafe(no_mangle)] static mut S_BACK: u32 = 0;
/// 1: went on with the next instruction, 2: went to `TARGET`.
static mut HIT: u32 = 0;
/// Exception code and its first two parameters.
static mut RAISED: Option<[u32; 3]> = None;
static mut ACTIVE: bool = false;

#[repr(C)]
#[derive(Clone, Copy)]
struct Native { gpr: [u32; 8], eflags: u32, host_esp: u32 }

#[unsafe(naked)]
unsafe extern "C" fn run_native(_s: *mut Native) {
    naked_asm!(
        "pushad", "pushfd", "mov eax, [esp+40]", "mov [_S_STATE], eax", "mov [eax+36], esp",
        "lea ecx, [2f]", "mov [_S_BACK], ecx", "push dword ptr [eax+32]", "popfd",
        "mov ecx, [eax+4]", "mov edx, [eax+8]", "mov ebx, [eax+12]", "mov esp, [eax+16]", "mov ebp, [eax+20]", "mov esi, [eax+24]", "mov edi, [eax+28]",
        "mov eax, [eax]", "jmp dword ptr [_S_CODE]",
        "2:", "mov [_S_EAX], eax", "mov eax, [_S_STATE]",
        "mov [eax+4], ecx", "mov [eax+8], edx", "mov [eax+12], ebx", "mov [eax+16], esp", "mov [eax+20], ebp", "mov [eax+24], esi", "mov [eax+28], edi",
        "mov esp, [eax+36]", "pushfd", "pop dword ptr [eax+32]", "mov ecx, [_S_EAX]", "mov [eax], ecx",
        "cld", "popfd", "popad", "ret",
    )
}

unsafe extern "system" {
    fn VirtualAlloc(a: *mut u8, n: usize, t: u32, p: u32) -> *mut u8;
    fn VirtualProtect(a: *mut u8, n: usize, p: u32, old: *mut u32) -> i32;
    fn AddVectoredExceptionHandler(first: u32, f: unsafe extern "system" fn(*const [*mut u32; 2]) -> i32) -> *mut u8;
    fn SetThreadAffinityMask(thread: isize, mask: usize) -> usize;
}

/// Notes what the instruction raised and goes on behind it.
unsafe extern "system" fn raised(p: *const [*mut u32; 2]) -> i32 {
    unsafe {
        if !ACTIVE { return 0; }
        ACTIVE = false;
        let [record, context] = *p;
        RAISED = Some([*record, *record.add(5), *record.add(6)]);
        *context.byte_add(0xb8) = S_BACK;
        -1
    }
}

struct Rng(u64);
impl Rng {
    fn wide(&mut self) -> u64 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; self.0 }
    fn next(&mut self) -> u32 { (self.wide() >> 16) as u32 }
    fn below(&mut self, n: u32) -> u32 { self.next() % n }
    fn int(&mut self) -> u32 {
        const EDGE: [u32; 20] = [0, 1, 2, !0, !1, 0x8000_0000, 0x7fff_ffff, 0x80, 0x7f, 0xff, 0x100, 0x8000, 0x7fff, 0xffff, 0x1_0000, 31, 32, 0x0a0a_0a0a, 0x9999_9999, 0x8080_8080];
        match self.below(4) { 0 => EDGE[self.below(20) as usize], 1 => self.below(1024), 2 => 1 << self.below(32), _ => self.next() }
    }
}

const DATA: u32 = 0x4000;
/// Room in the thread's block for fs: accesses: slots for thread-local values that nobody uses here.
const SLOTS: u32 = 0xec0;
struct Place { code: u32, data: u32, locked: u32, stack: u32 }

/// The instructions this crate is for and that a test may run. No system calls,
/// no far jumps, nothing that loads a segment.
fn runnable(i: &Instruction) -> bool {
    use Mnemonic::*;
    if i.is_invalid() || (0..i.op_count()).any(|n| matches!(i.op_kind(n), OpKind::FarBranch16 | OpKind::FarBranch32 | OpKind::NearBranch16)) { return false; }
    if i.is_string_instruction() { return !i.is_privileged() && i.segment_prefix() != Register::GS && (0..i.op_count()).all(|n| !matches!(i.op_kind(n), OpKind::MemorySegSI | OpKind::MemorySegDI | OpKind::MemoryESDI)); }
    if matches!(i.segment_prefix(), Register::CS | Register::GS) || i.mnemonic() != Lea && (0..i.op_count()).any(|n| i.op_kind(n) == OpKind::Memory) && (i.memory_base().size() == 2 || i.memory_index().size() == 2) { return false; }
    let segment = |n: u32| i.op_count() > n && i.op_kind(n) == OpKind::Register && i.op_register(n).is_segment_register();
    match i.mnemonic() {
        Mov => !segment(0) && !i.is_privileged(),
        Pop => !segment(0),
        Jmp | Call => !i.is_jmp_far_indirect() && !i.is_call_far_indirect() && (i.op0_kind() == OpKind::NearBranch32 || i.op0_kind() == OpKind::Register && i.op0_register().is_gpr32() && i.op0_register() != Register::ESP || i.op0_kind() == OpKind::Memory && i.memory_size().size() == 4),
        Ret => matches!(i.code(), Code::Retnd | Code::Retnd_imm16),
        Enter => i.code() == Code::Enterd_imm16_imm8,
        Leave => i.code() == Code::Leaved,
        Nop | Pause | Movzx | Movsx | Lea | Xchg | Bswap | Xlatb | Cbw | Cwde | Cwd | Cdq | Lahf | Sahf | Salc | Add | Adc | Sub | Sbb | Cmp | And | Or | Xor | Test | Inc | Dec | Neg | Not
        | Shl | Sal | Shr | Sar | Rol | Ror | Rcl | Rcr | Shld | Shrd | Mul | Imul | Div | Idiv | Bt | Bts | Btr | Btc | Bsf | Bsr | Cmpxchg | Cmpxchg8b | Xadd | Aaa | Aas | Daa | Das | Aad | Aam | Arpl | Bound
        | Clc | Stc | Cmc | Cld | Std | Push | Pusha | Pushad | Popa | Popad | Pushf | Pushfd | Popf | Popfd | Loop | Loope | Loopne | Jecxz | Jcxz | Int1 | Int3 | Into | Ud2 | Hlt | Cli | Sti | In | Out => true,
        _ => i.is_jcc_short_or_near() || i.condition_code() != ConditionCode::None && i.op0_register().is_gpr() || i.condition_code() != ConditionCode::None && i.op_count() == 1 && i.op0_kind() == OpKind::Memory,
    }
}

/// The flags that the manual leaves undefined and that small cores set another way than big ones.
fn open(i: &Instruction) -> u32 {
    use Mnemonic::*;
    match i.mnemonic() { Shl | Sal | Shr | Sar | Rol | Ror | Rcl | Rcr | Shld | Shrd => 0x800, Mul | Imul => 0x40, _ => 0 }
}

/// Tells shapes apart: the exact form, its registers and prefixes, but not numbers.
fn shape(i: &Instruction) -> String {
    let mut s = format!("{:?}", i.code());
    for n in 0..i.op_count() {
        match i.op_kind(n) {
            OpKind::Register => s += &format!(" {:?}", i.op_register(n)),
            OpKind::Memory => s += &format!(" [{:?} {:?} {} {}]", i.memory_base(), i.memory_index(), i.memory_index_scale(), (i.memory_segment() == Register::FS) as u8),
            _ => s += " i",
        }
    }
    s + if i.has_lock_prefix() { " lock" } else if i.has_repne_prefix() { " repne" } else if i.has_rep_prefix() { " rep" } else { "" }
}

/// The part of a module that holds code, with its address.
fn text(path: &str) -> (u32, Vec<u8>) {
    let f = std::fs::read(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    let u = |at: usize| u32::from_le_bytes(f[at..at + 4].try_into().unwrap());
    let pe = u(0x3c) as usize;
    let table = pe + 24 + (u(pe + 20) & 0xffff) as usize;
    let s = (0..16).map(|n| table + n * 40).find(|&s| u(s + 36) & 0x2000_0000 != 0).unwrap();
    (u(pe + 52) + u(s + 12), f[u(s + 20) as usize..(u(s + 20) + u(s + 16).min(u(s + 8))) as usize].to_vec())
}

/// Every form of the instruction set that `runnable` knows, built from opcodes,
/// prefixes and a few operand bytes.
fn forms(rng: &mut Rng) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut taken: HashMap<String, u32> = HashMap::new();
    for prefix in [&[][..], &[0x66], &[0xf0], &[0xf2], &[0xf3], &[0x66, 0xf0], &[0x66, 0xf3], &[0x66, 0xf2], &[0x64], &[0x67]] {
        for op in (0..=255u32).chain(0x0f00..=0x0fff) {
            for operand in 0..=255u8 {
                // Registers, [esi+8], [ebx+disp32], and the byte with an index that follows.
                if operand < 0xc0 && !matches!(operand & 0xc7, 0x46 | 0x83 | 0x44) { continue; }
                for _ in 0..40 {
                    let mut b = prefix.to_vec();
                    if op > 255 { b.push(0x0f); }
                    b.push(op as u8);
                    b.push(operand);
                    // ecx*4+ebx, ebp+edi, eax+eax*8 ... or small numbers.
                    b.push([0x8b, 0x3d, 0xc0, 0x24, 0x52, 8][rng.below(6) as usize]);
                    if operand & 0xc7 == 0x46 { *b.last_mut().unwrap() = 8; }
                    b.extend([rng.int() as u8 & 0x7f, rng.below(3) as u8, 0, 0]);
                    if rng.below(3) == 0 { let n = b.len(); b[n - 3] = rng.next() as u8; b[n - 4] = rng.next() as u8; }
                    if operand >= 0xc0 && rng.below(2) == 0 { let n = b.len(); b[n - 5] = rng.below(40) as u8; }
                    b.extend(rng.int().to_le_bytes());
                    b.extend(rng.int().to_le_bytes());
                    let i = Decoder::with_ip(32, &b, 0, DecoderOptions::NONE).decode();
                    if !runnable(&i) { break; }
                    // Shift counts and the like deserve many values.
                    let count = i.op_count() > 1 && i.op_kind(i.op_count() - 1) == OpKind::Immediate8;
                    let kinds: Vec<OpKind> = (0..i.op_count()).map(|n| i.op_kind(n)).collect();
                    let n = taken.entry(format!("{:?} {kinds:?} {prefix:x?}", i.code())).or_default();
                    *n += 1;
                    if *n > if count { 90 } else { 30 } { break; }
                    out.push(b[..i.len()].to_vec());
                }
            }
        }
    }
    out
}

fn start(m: &mut Machine, g: [u32; 8], eflags: u32) {
    m.memory.pages.clear();
    m.memory.stored.clear();
    m.compares.clear();
    (m.r, m.from) = (g, std::array::from_fn(|n| Origin::Register(n as u8)));
    let f = |n: u32| eflags >> n & 1 != 0;
    (m.cf, m.pf, m.af, m.zf, m.sf, m.of, m.df, m.id) = (f(0), f(2), f(4), f(6), f(7), f(11), f(10), f(21));
}

/// A value said to come from somewhere must be the one that was there; of
/// several instructions, and of those that move less than 32 bits, only the
/// lowest byte counts. esp keeps its origin through pushes, for the faults.
fn origins(m: &Machine, i: &Instruction, g: [u32; 8], alone: bool) -> String {
    // Real memory still is as it was at the start.
    let was = |from: Origin| match from { Origin::Register(n) => (alone || n as usize != ESP).then(|| g[n as usize]), Origin::Memory(at) if m.memory.allowed(at, 4, false) => Some(unsafe { (at as *const u32).read_unaligned() }), Origin::Memory(at) if m.memory.allowed(at, 1, false) => Some(unsafe { *(at as *const u8) } as u32), Origin::Memory(_) => Some(!0), _ => None };
    let whole = alone && (0..i.op_count()).all(|n| match i.op_kind(n) { OpKind::Register => i.op_register(n).size() == 4, OpKind::Memory => i.memory_size().size() == 4, _ => true })
        && !i.is_string_instruction() && !matches!(i.mnemonic(), Mnemonic::Xlatb | Mnemonic::Cbw | Mnemonic::Cwde);
    for n in (0..8).filter(|&n| n != ESP) {
        if let Some(v) = was(m.from[n]) { if v as u8 != m.r[n] as u8 || whole && v != m.r[n] { return format!(" register {n} is {:x}, not {:x?}", m.r[n], m.from[n]); } }
    }
    for (&at, &from) in &m.memory.stored {
        if let Some(v) = was(from) { if v as u8 != m.memory.peek::<1>(at)[0] || whole && v.to_le_bytes() != m.memory.peek::<4>(at) { return format!(" memory {at:x} is {:x} ..., not {from:x?}", m.memory.peek::<1>(at)[0]); } }
    }
    String::new()
}

/// After a plain move it must be known exactly where the value was.
fn kept(m: &Machine, i: &Instruction, g: [u32; 8]) -> String {
    use Mnemonic::*;
    let mut old = Machine::new(Memory::default(), m.teb);
    old.r = g;
    // An address with esp counts from the new one.
    if i.mnemonic() == Pop { old.r[ESP] += 4; }
    let at = old.address(i);
    // ah and its like have no origin of their own.
    let whole = |r: Register| r.is_gpr() && !matches!(r, Register::AH | Register::BH | Register::CH | Register::DH);
    let was = |n: u32| match i.op_kind(n) { OpKind::Register if whole(i.op_register(n)) => Some(Origin::Register(base::number(i.op_register(n)) as u8)), OpKind::Memory => Some(Origin::Memory(at)), _ => None };
    let is = |n: u32| match i.op_kind(n) { OpKind::Register if whole(i.op_register(n)) => Some(m.from[base::number(i.op_register(n))]), OpKind::Memory => Some(m.memory.origin(at)), _ => None };
    let (source, target) = (Some(Origin::Memory(g[6])), Some(m.memory.origin(g[7])));
    let single = i.is_string_instruction() && !i.has_rep_prefix() && !i.has_repne_prefix() && i.memory_segment() != Register::FS;
    let moved = match i.mnemonic() {
        Mov | Movzx | Movsx => vec![(was(1), is(0))],
        Xchg => vec![(was(0), is(1)), (was(1), is(0))],
        Push if i.stack_pointer_increment() == -4 => vec![(was(0), Some(m.memory.origin(m.r[ESP])))],
        Pop if i.stack_pointer_increment() == 4 => vec![(Some(Origin::Memory(g[ESP])), is(0))],
        Lea if i.memory_index() == Register::None && i.memory_displacement32() == 0 && i.memory_base().is_gpr32() && i.op0_register().is_gpr32() => vec![(Some(Origin::Register(base::number(i.memory_base()) as u8)), is(0))],
        // Moved or not.
        _ if i.condition_code() != ConditionCode::None && i.op_count() == 2 => vec![(if is(0) == was(0) { was(0) } else { was(1) }, is(0))],
        Movsb | Movsw | Movsd if single => vec![(source, target)],
        Stosb | Stosw | Stosd if single => vec![(Some(Origin::Register(0)), target)],
        Lodsb | Lodsw | Lodsd if single => vec![(source, Some(m.from[0]))],
        _ => Vec::new(),
    };
    moved.into_iter().find(|(was, is)| was.is_some() && is.is_some() && was != is).map(|(was, is)| format!(" forgot that it was {was:x?}, says {is:x?}")).unwrap_or_default()
}

/// What an input generator does with a record: one side made equal to the
/// other, one more and one less, or the bits in question all turned.
fn tries(c: &Compare) -> Vec<(Origin, usize, u64)> {
    let mask = !0 >> (64 - 8 * c.size as u32);
    [(c.a, c.b), (c.b, c.a)].iter().filter(|(x, _)| x.1 != Origin::None).flat_map(|&((x, at), (y, other))| {
        match c.kind { Kind::Bits if at == other => vec![0, 1, mask & !(mask >> 1), mask], Kind::Bits => vec![x ^ y, x & !y, x | y, x ^ y & y.wrapping_neg()], _ => vec![y, y.wrapping_add(1), y.wrapping_sub(1)] }.into_iter().filter(move |v| (v ^ x) & mask != 0).map(move |v| (at, c.size as usize, v & mask))
    }).collect()
}
/// Registers and memory with such changes made; none if there is nothing to change there.
fn change(m: &mut Machine, mut g: [u32; 8], eflags: u32, list: &[(Origin, usize, u64)]) -> Option<()> {
    for &(at, n, v) in list { if let Origin::Register(k) = at { let n = n.min(4); let mut b = g[k as usize].to_le_bytes(); b[..n].copy_from_slice(&v.to_le_bytes()[..n]); g[k as usize] = u32::from_le_bytes(b); } }
    start(m, g, eflags);
    for &(at, n, v) in list { match at { Origin::Register(_) => {} Origin::Memory(at) => m.memory.write(at, &v.to_le_bytes()[..n]).ok()?, _ => return None } }
    m.memory.stored.clear();
    Some(())
}

struct Tester {
    place: Place,
    rng: Rng,
    before: Vec<u8>,
    m: Machine,
    /// Runs on one of the efficiency cores.
    small: bool,
    runs: u64,
    steered: u64,
    /// Faults whose cause was looked at.
    blamed: u64,
    raised: BTreeMap<String, u64>,
    /// Branches not taken and taken.
    taken: [u64; 2],
}

impl Tester {
    /// What follows the code: a jump by any condition to the next; mov dword ptr [HIT], n; jmp dword ptr [S_BACK]
    fn pad(&mut self, at: u32, n: u32) {
        let b = [&[0x70 | self.rng.below(16) as u8, 0, 0xc7, 5][..], &(&raw const HIT as u32).to_le_bytes(), &n.to_le_bytes(), &[0xff, 0x25], &(&raw const S_BACK as u32).to_le_bytes()].concat();
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), at as *mut u8, b.len()); }
    }

    /// Puts the instruction where it will run, with its memory and jumps
    /// redirected; none if that cannot be done.
    fn set(&mut self, code: &[u8]) -> Option<Instruction> {
        let p = &self.place;
        let mut i = Decoder::with_ip(32, code, p.code as u64, DecoderOptions::NONE).decode();
        // The segment behind fs is small.
        if !runnable(&i) || i.memory_segment() == Register::FS && (i.memory_base() == Register::ESP || matches!(i.mnemonic(), Mnemonic::Bt | Mnemonic::Bts | Mnemonic::Btr | Mnemonic::Btc)) { return None; }
        // A bit number that is also part of the address would lead anywhere.
        if i.op_count() == 2 && i.op0_kind() == OpKind::Memory && i.op1_kind() == OpKind::Register && matches!(i.mnemonic(), Mnemonic::Bt | Mnemonic::Bts | Mnemonic::Btr | Mnemonic::Btc) {
            let r = i.op1_register().full_register32();
            if r == i.memory_base() || r == i.memory_index() || r == Register::ESP { return None; }
        }
        let (original, mut again) = (code.to_vec(), false);
        if i.op_count() > 0 && i.op0_kind() == OpKind::NearBranch32 { i.set_near_branch32(p.code + 0x40); again = true; }
        if (0..i.op_count()).any(|n| i.op_kind(n) == OpKind::Memory) && !matches!(i.mnemonic(), Mnemonic::Lea | Mnemonic::Nop) {
            let fs = i.memory_segment() == Register::FS;
            if i.memory_base() == Register::None && i.memory_index() == Register::None { i.set_memory_displacement32(if fs { SLOTS + 8 } else { p.data + 0x2008 }); i.set_memory_displ_size(4); again = true; }
            if i.memory_base() == Register::ESP && i.memory_displacement32() as i32 as i64 != (i.memory_displacement32() as i32 % 0x100) as i64 { i.set_memory_displacement32(i.memory_displacement32() & 0x7c); again = true; }
        }
        let code = if again { let mut e = Encoder::new(32); e.encode(&i, p.code as u64).ok()?; e.take_buffer() } else { original };
        let at = p.code;
        let i = Decoder::with_ip(32, &code, at as u64, DecoderOptions::NONE).decode();
        if !runnable(&i) || i.len() != code.len() { return None; }
        unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len()); S_CODE = at; }
        self.pad(at + code.len() as u32, 1);
        self.pad(at + 0x40, 2);
        Some(i)
    }

    /// Follows the interpreter's own advice: with b's value put where a came
    /// from, the compared values must be equal. (The CPU has no part in this.)
    fn steer(&mut self, i: &Instruction, g: [u32; 8], eflags: u32) -> String {
        use Mnemonic::*;
        let m = &mut self.m;
        let repeat = i.is_string_instruction() && (i.has_rep_prefix() || i.has_repne_prefix());
        let shift = matches!(i.mnemonic(), Shl | Sal | Shr | Sar);
        let logic = matches!(i.mnemonic(), And | Or | Xor | Test);
        // Twice the same register: with the carry no number makes the sum 0, and both factors change.
        let twice = i.op_count() > 1 && i.op1_kind() == OpKind::Register && i.op0_register() == i.op1_register();
        if i.mnemonic() == Adc && twice || i.mnemonic() == Mul && i.op0_kind() == OpKind::Register && base::number(i.op0_register()) == 0 { return String::new(); }
        start(m, g, eflags);
        if int::step(m, i).is_err() { return String::new(); }
        let (list, left) = (std::mem::take(&mut m.compares), m.r[1]);
        let set = list.iter().filter(|c| c.a.0 != 0).count();
        // Of texts all that follows, but not beyond their end.
        if repeat && list.iter().any(|c| c.size as usize > (left as usize + 1) * i.memory_size().size()) { return " compares more than it reads".into(); }
        for &c in &list {
            // x | y needs both, and where only the sign counts, zero says nothing.
            if i.mnemonic() == Or && (list.len() < 2 || set > (c.a.0 != 0) as usize) || logic && c.kind == Kind::Bits && c.b == (1 << (c.size * 8 - 1), Origin::None) { continue; }
            for (x, y) in [(c.a, c.b), (c.b, c.a)] {
                let n = c.size as usize;
                match (x.1, y.1) {
                    (Origin::Memory(a), Origin::Memory(b)) if a.abs_diff(b) < if repeat { 0x100 } else { 8 } => continue,
                    (a, b) if a == b => continue,
                    // Not if it also makes the address, or is the count or what all were compared with.
                    (Origin::Register(k), _) if n > 4 || [i.memory_base(), i.memory_index()].iter().any(|&r| r != Register::None && base::number(r) == k as usize) || shift && i.op1_kind() == OpKind::Register && k == 1 || repeat && i.has_rep_prefix() => continue,
                    _ => {}
                }
                if change(m, g, eflags, &[(x.1, n, if c.kind == Kind::Bits { x.0 & !y.0 } else { y.0 })]).is_none() { continue; }
                let done = int::step(m, i);
                let equal = match (i.mnemonic(), done) {
                    (Bt | Bts | Btr | Btc | Mul, Ok(_)) => !m.cf,
                    (Loop | Loope | Loopne, Ok(Flow::Branch { taken, .. })) => !taken,
                    (Jecxz | Jcxz, Ok(Flow::Branch { taken, .. })) => taken,
                    // Equal so far, and on it goes, maybe to where nothing is.
                    (_, Err(_)) => repeat,
                    _ => m.zf || shift && !m.cf || repeat && m.r[1] < left,
                };
                self.steered += 1;
                if !equal { return format!(" advice {c:x?} was wrong"); }
            }
        }
        String::new()
    }

    /// Of every word that the instruction changes, or that reaches into what it changes, the old origin must be gone.
    fn stale(&mut self, i: &Instruction, g: [u32; 8], eflags: u32) -> String {
        let m = &mut self.m;
        start(m, g, eflags);
        if int::step(m, i).is_err() { return String::new(); }
        // The thread's block changes by itself: fs:[0] leads to the innermost exception handler.
        let changed: Vec<u32> = m.memory.pages.iter().filter(|p| *p.0 != m.teb / PAGE).flat_map(|(n, page)| {
            let at = n * PAGE;
            let old = unsafe { std::slice::from_raw_parts(at as *const u8, PAGE as usize) };
            page.iter().zip(old).enumerate().filter(|(_, (a, b))| a != b).map(move |(k, _)| at + k as u32)
        }).collect();
        let words = || changed.iter().flat_map(|at| (0..4).map(move |k| at - k));
        // Each has its own mark: a value that only moves takes its origin along.
        let mark = |at: u32| Origin::Written(at as u16, 9);
        start(m, g, eflags);
        // Now with the pages copied already, as after an earlier instruction.
        for &at in &changed { let b = m.memory.peek::<1>(at); let _ = m.memory.write(at, &b); }
        for at in words() { m.memory.stored.insert(at, mark(at)); }
        let _ = int::step(m, i);
        words().find(|&at| m.memory.origin(at) == mark(at)).map(|at| format!(" old origin of {at:x} stays")).unwrap_or_default()
    }

    /// A fault must move with the registers it is said to come from.
    fn blame(&mut self, i: &Instruction, g: [u32; 8], eflags: u32) -> String {
        let m = &mut self.m;
        let mut run = |g| { start(m, g, eflags); (int::step(m, i), m.r[1]) };
        let (Err(Stop::Fault { at, write, via }), left) = run(g) else { return String::new() };
        // Both at the same place, and both read.
        if g[6] == g[7] && matches!(i.mnemonic(), Mnemonic::Cmpsb | Mnemonic::Cmpsw | Mnemonic::Cmpsd) { return String::new(); }
        self.blamed += 1;
        // An absolute address has none, and what "enter" takes is a number.
        if via == [Origin::None; 2] { return if i.mnemonic() == Mnemonic::Enter || !i.is_string_instruction() && i.memory_base() == Register::None && i.memory_index() == Register::None { String::new() } else { format!(" fault at {at:x} from nowhere") }; }
        let repeat = i.is_string_instruction() && (i.has_rep_prefix() || i.has_repne_prefix());
        for (n, from) in via.into_iter().enumerate() {
            let Origin::Register(r) = from else { if from == Origin::None { continue } else { return format!(" fault from {from:x?}") } };
            let mut other = g;
            // The count: without the rounds from there on all is well.
            if repeat && n == 1 { other[1] = g[1] - left; } else { other[r as usize] = g[r as usize].wrapping_add(16); }
            match run(other) {
                (Err(Stop::Fault { at: now, write: w, .. }), rest) if (now, w) == (at, write) && (!repeat || n == 1 || rest == left) => return format!(" fault at {at:x} does not come from {via:x?}"),
                _ => {}
            }
        }
        if repeat && (via[1] == Origin::Register(1)) != (left != g[1]) { return format!(" fault after {} rounds has {via:x?}", g[1] - left); }
        String::new()
    }

    /// Registers and flags to start from, with memory filled for the instruction.
    fn state(&mut self, i: &Instruction) -> Option<([u32; 8], u32)> {
        use Mnemonic::*;
        let rng = &mut self.rng;
        let (p, target) = (&self.place, self.place.code + 0x40);
        let mut g: [u32; 8] = std::array::from_fn(|_| rng.int());
        // Low enough that some frames do not fit, high enough for the handler of the exception.
        let esp = p.stack + if i.mnemonic() == Enter && rng.below(2) == 0 { 0x3000 } else { 0x10000 } + rng.below(16) * if rng.below(8) == 0 { 1 } else { 4 };
        g[ESP] = esp;
        // New data now and then are enough: around the address it changes each time.
        if self.runs % 16 == 0 { for n in 0..DATA / 8 { unsafe { ((p.data + n * 8) as *mut u64).write(rng.wide()); } } }
        for n in 0..64 { unsafe { ((esp - 128 + n * 4) as *mut u32).write_unaligned(rng.int()); } }
        // Sometimes at the edge of what is mapped, or in read-only memory.
        let edge = rng.below(8) == 0;
        let fs = i.memory_segment() == Register::FS;
        let mut at = if fs { self.m.teb + SLOTS + rng.below(32) } else { match (edge, rng.below(3)) { (false, _) => p.data + 0x1800 + rng.below(0x1000), (_, 0) => p.data - 9 + rng.below(18), (_, 1) => p.data + DATA - 9 + rng.below(18), _ => p.locked + rng.below(0x1000) } };
        if i.is_string_instruction() {
            if i.has_rep_prefix() || i.has_repne_prefix() { g[1] = rng.below(24); }
            g[7] = at;
            g[6] = if edge && rng.below(2) == 0 { p.data + 0x1000 } else { p.data + 0x2000 + rng.below(0x800) };
            if rng.below(4) == 0 { g[6] = at.wrapping_add(rng.below(16)).wrapping_sub(8); }
            if edge && rng.below(2) == 0 { g.swap(6, 7); }
            // Equal and similar texts, so that comparisons run on.
            if !edge && !matches!(i.mnemonic(), Movsb | Movsw | Movsd | Stosb | Stosw | Stosd) {
                let fill = [g[0]; 64];
                unsafe { for r in [6, 7] { if (p.data + 0x200..p.data + DATA - 0x200).contains(&g[r]) { std::ptr::copy_nonoverlapping(fill.as_ptr() as *const u8, ((g[r] & !3) - 128) as *mut u8, 256); } } }
                if rng.below(4) != 0 { unsafe { ((at & !3) as *mut u8).offset(rng.below(48) as isize - 24).write(rng.next() as u8); } }
            }
            if fs { g[6] = SLOTS + rng.below(32); g[1] &= 7; if !(p.data..p.locked + 0x1000).contains(&g[7]) { g[7] = p.data + 0x800; } }
        }
        if matches!(i.mnemonic(), Shl | Sal | Shr | Sar | Rol | Ror | Rcl | Rcr | Shld | Shrd | Loop | Loope | Loopne | Jecxz | Jcxz) && rng.below(2) == 0 { g[1] = if rng.below(4) == 0 { rng.next() & 0x3f } else { rng.below(3) }; }
        // Digits at their limits.
        if matches!(i.mnemonic(), Daa | Das | Aaa | Aas) && rng.below(2) == 0 { g[0] = g[0] & !0xff | [0, 0x90, 0xf0][rng.below(3) as usize] + rng.below(16); }
        let mut divisor = None;
        if matches!(i.mnemonic(), Div | Idiv) {
            // Mostly results that fit.
            match rng.below(4) { 0 => {} 1 => g[2] = 0, 2 => g[2] = (g[0] as i32 >> 31) as u32, _ => { g[2] = rng.below(8); if rng.below(2) == 0 { g[2] = !g[2]; } } }
            if rng.below(2) == 0 { g[0] &= 0x7f; }
            // And quotients at the limits.
            if rng.below(2) == 0 {
                let bits = 8 * if i.op0_kind() == OpKind::Memory { i.memory_size().size() } else { i.op0_register().size() } as u32;
                let by = rng.int() & !0 >> (32 - bits);
                let (b, limit) = if i.mnemonic() == Idiv { (((by << (32 - bits)) as i32 >> (32 - bits)) as i128, (1 << (bits - 1)) * if rng.below(2) == 0 { -1 } else { 1 }) } else { (by as i128, 1 << bits) };
                let product = (limit + rng.below(3) as i128 - 1) * b;
                let a = product + product.signum() * if b == 0 { 0 } else { rng.next() as i128 % b.abs() };
                match bits { 8 => g[0] = g[0] & !0xffff | a as u16 as u32, 16 => { g[0] = g[0] & !0xffff | a as u16 as u32; g[2] = g[2] & !0xffff | (a >> 16) as u16 as u32; } _ => { g[0] = a as u32; g[2] = (a >> 32) as u32; } }
                divisor = Some(by);
            }
        }
        if matches!(i.mnemonic(), Leave | Enter) { g[5] = esp + rng.below(64); }
        let bits = i.op_count() == 2 && matches!(i.mnemonic(), Bt | Bts | Btr | Btc) && i.op0_kind() == OpKind::Memory && i.op1_kind() == OpKind::Register;
        if bits { let r = base::number(i.op1_register()); g[r] = rng.below(0x8000).wrapping_sub(0x4000); if i.op1_register().size() == 2 { g[r] ^= rng.next() << 16; } }
        if matches!(i.mnemonic(), Jmp | Call) && i.op0_kind() == OpKind::Register { g[base::number(i.op0_register())] = target; }
        let memory = (0..i.op_count()).any(|n| i.op_kind(n) == OpKind::Memory) && !matches!(i.mnemonic(), Lea | Nop);
        if memory {
            let (b, x, scale, d) = (i.memory_base(), i.memory_index(), i.memory_index_scale(), i.memory_displacement32());
            let teb = if fs { self.m.teb } else { 0 };
            let goal = at.wrapping_sub(d).wrapping_sub(teb);
            let n = |r: Register| base::number(r);
            match (b, x) {
                (Register::None, Register::None) => at = d.wrapping_add(teb),
                (Register::ESP, Register::None) => at = esp.wrapping_add(d),
                (Register::ESP, _) => { g[n(x)] = rng.below(64); at = esp.wrapping_add(g[n(x)] * scale).wrapping_add(d); }
                (_, Register::AL) => g[3] = goal.wrapping_sub(g[0] & 0xff),
                (_, Register::None) => g[n(b)] = goal,
                (Register::None, _) => { g[n(x)] = goal / scale; at = (goal / scale * scale).wrapping_add(d).wrapping_add(teb); }
                _ if b == x => {
                    // Odd factors have an inverse; twice a number is even.
                    g[n(b)] = match scale { 1 => goal / 2, 2 => goal.wrapping_mul(0xaaaa_aaab), 4 => goal.wrapping_mul(0xcccc_cccd), _ => goal.wrapping_mul(0x38e3_8e39) };
                    at = g[n(b)].wrapping_mul(scale + 1).wrapping_add(d).wrapping_add(teb);
                }
                _ => { if x.is_gpr32() { g[n(b)] = goal.wrapping_sub(g[n(x)].wrapping_mul(scale)); } }
            }
            let inside = |a: u32, n: u32| a >= p.data && a + n <= p.data + DATA || a >= p.stack && a + n <= p.stack + 0x20000 || fs;
            if inside(at, 8) {
                for n in 0..2 { unsafe { ((at + n * 4) as *mut u32).write_unaligned(rng.int()); } }
                if i.mnemonic() == Cmpxchg8b && rng.below(2) == 0 { unsafe { (at as *mut [u32; 2]).write_unaligned([g[0], g[2]]); } }
                if i.mnemonic() == Cmpxchg && rng.below(2) == 0 { unsafe { (at as *mut u32).write_unaligned(g[0]); } }
                if let Some(by) = divisor { unsafe { (at as *mut u32).write_unaligned(by); } }
                if i.mnemonic() == Bound && rng.below(2) == 0 { unsafe { (at as *mut [u32; 2]).write_unaligned([0x8000_0000, 0x7fff_ffff]); } }
            }
            // Never jump to what happens to be there.
            if matches!(i.mnemonic(), Jmp | Call) { if inside(at, 4) { unsafe { (at as *mut u32).write_unaligned(target); } } else if at.wrapping_add(4) > p.locked && at < p.locked + 0x1000 { return None; } }
        }
        if i.mnemonic() == Ret { unsafe { (esp as *mut u32).write_unaligned(target); } }
        if let Some(by) = divisor && i.op0_kind() == OpKind::Register { let mut m = Machine::new(Memory::default(), 0); m.r = g; m.set(i.op0_register(), by); g = m.r; }
        // What a wrong address could hit is only our own memory; esp must stay usable for exceptions.
        Some((g, 0x202 | rng.next() & 0x20_0cd5))
    }

    /// One instruction in one state; the difference if there is any.
    fn check(&mut self, i: &Instruction) -> Option<String> {
        let (g, mut eflags) = self.state(i)?;
        let mut why = String::new();
        // They leave out AF on purpose.
        if matches!(i.mnemonic(), Mnemonic::Pushf | Mnemonic::Pushfd) { eflags &= !0x10; }
        if matches!(i.mnemonic(), Mnemonic::Popf | Mnemonic::Popfd) {
            // Not with the trap, nested-task and alignment flags, which the interpreter has to refuse.
            let (at, no) = (g[ESP] as *mut u32, if i.mnemonic() == Mnemonic::Popf { 0x4100 } else { 0x4_4100 });
            let v = unsafe { at.read_unaligned() };
            start(&mut self.m, g, eflags);
            if v & no != 0 && int::step(&mut self.m, i) != Err(Stop::Unsupported(i.ip32())) { why += &format!(" took flags {v:x}"); }
            unsafe { at.write_unaligned(v & !no); }
        }
        match self.rng.below(8) { 0 | 1 => why += &self.steer(i, g, eflags), 2 => why += &self.stale(i, g, eflags), _ => {} }
        let ranges = [(self.place.data, DATA), (g[ESP] - 256, 1024), (self.m.teb + SLOTS, 64)];
        let (now, faulted) = self.both(&[*i], g, eflags, &ranges);
        why += &now;
        if faulted { why += &self.blame(i, g, eflags); }
        if why.is_empty() { None } else { Some(format!("{why}\n      from {g:x?} flags {eflags:x}")) }
    }

    /// A repeated instruction over many pages, both ways, onto itself, and out of what is there.
    fn long(&mut self, i: &Instruction) -> Option<String> {
        use Mnemonic::*;
        let (p, rng, s) = (&self.place, &mut self.rng, i.memory_size().size() as u32);
        let (copy, fill) = (matches!(i.mnemonic(), Movsb | Movsw | Movsd), matches!(i.mnemonic(), Stosb | Stosw | Stosd));
        // The upper part of the stack is free, and behind it nothing is mapped.
        let fields = [(p.data, DATA), (p.stack + 0x12000, 0xe000)];
        let mut g: [u32; 8] = std::array::from_fn(|_| rng.int());
        g[ESP] = p.stack + 0x10000;
        // Comparisons go on through equal texts with a few other bytes in them.
        let same = (rng.next() & 0xff) * 0x0101_0101;
        let equal = !copy && !fill && rng.below(8) != 0;
        for (at, n) in fields {
            for k in 0..n / 4 { unsafe { ((at + k * 4) as *mut u32).write(if equal { same } else { rng.next() }); } }
            for _ in 0..rng.below(4) { unsafe { ((at + rng.below(n)) as *mut u8).write(rng.next() as u8); } }
        }
        if rng.below(2) == 0 { g[0] = same; }
        let mut place = || { let (at, n) = fields[rng.below(2) as usize]; at + match rng.below(4) { 0 => rng.below(64), 1 => n - rng.below(64), _ => rng.below(n) } };
        (g[6], g[7]) = (place(), place());
        if rng.below(3) == 0 { g[7] = g[6].wrapping_add(rng.below(200)).wrapping_sub(100); }
        g[1] = match rng.below(4) { 0 => rng.below(70), 1 => rng.below(0x1000), _ => rng.below(0xc000) } / s;
        let eflags = 0x202 | rng.next() & 0x20_0cd5;
        let (mut why, faulted) = self.both(&[*i], g, eflags, &[fields[0], fields[1], (self.place.stack, 0x12000)]);
        let n = g[1] * s;
        if faulted { why += &self.blame(i, g, eflags); }
        else if (copy || fill) && n > 0 {
            let low = |at: u32| if eflags & 0x400 != 0 { at - (n - s) } else { at };
            let (from, to) = (low(g[6]), low(g[7]));
            // Every byte of a copy can be traced back.
            if copy && n <= 0x4000 && from.abs_diff(to) >= n { if let Some(k) = (0..n).find(|&k| self.m.memory.origin(to + k) != Origin::Memory(from + k)) { why += &format!(" byte {k:x} comes from {:x?}", self.m.memory.origin(to + k)); } }
            if fill && n <= 0x4000 && self.m.memory.origin(to) != Origin::Register(0) { why += " forgot what it was filled with"; }
            // And what was known about the place before is forgotten.
            start(&mut self.m, g, eflags);
            for _ in 0..9 { self.m.memory.stored.insert(to + self.rng.below(n), Origin::Result(1, 1)); }
            let _ = int::step(&mut self.m, i);
            if (0..n).any(|k| [Origin::Result(1, 1), Origin::Memory(to + k)].contains(&self.m.memory.origin(to + k))) { why += " old origins stay"; }
        }
        if why.is_empty() { None } else { Some(format!("{i}{why}\n      from {g:x?} flags {eflags:x}")) }
    }

    /// Several instructions which the CPU runs at once: what one leaves behind in
    /// registers, flags and memory has to be there for the next.
    fn row(&mut self, pools: &[Vec<Vec<u8>>; 2]) -> Option<String> {
        let (p, rng, m) = (&self.place, &mut self.rng, &mut self.m);
        let (esp, near) = (p.stack + 0x10000 + rng.below(16) * 4, p.data + 0x1000 + rng.below(0x2000));
        // Addresses close together, so that they meet.
        let mut any = || match rng.below(6) { 0 => rng.int(), 1 => rng.below(8), _ => near + rng.below(24) };
        let mut g: [u32; 8] = std::array::from_fn(|_| any());
        g[ESP] = esp;
        for n in 0..128 { unsafe { ((esp - 256 + n * 4) as *mut u32).write(any()); ((near - 256 + n * 4) as *mut u32).write_unaligned(any()); } }
        let eflags = 0x202 | rng.next() & 0x20_0cd5;
        start(m, g, eflags);
        let (mut list, mut at): (Vec<Instruction>, u32) = (Vec::new(), p.code);
        for _ in 0..40 {
            if list.len() == 8 { break; }
            let pool = &pools[(rng.below(4) != 0) as usize];
            let code = &pool[rng.below(pool.len() as u32) as usize];
            unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len()); }
            let i = Decoder::with_ip(32, code, at as u64, DecoderOptions::NONE).decode();
            // The next one might look at a flag that differs, and esp must not hang on one.
            if self.small && open(&i) != 0 || m.af && matches!(i.mnemonic(), Mnemonic::Pushf | Mnemonic::Pushfd) || i.condition_code() != ConditionCode::None && i.op0_register() == Register::ESP { continue; }
            let done = int::step(m, &i);
            if done == Ok(Flow::Next) && (p.stack + 0x4000..p.stack + 0x1c000).contains(&m.r[ESP]) || matches!(done, Err(Stop::Divide(_))) { list.push(i); at = i.next_ip32(); if done.is_err() { break } else { continue } }
            // Without it: all again.
            start(m, g, eflags);
            for i in &list { let _ = int::step(m, i); }
        }
        if list.is_empty() { return None; }
        self.pad(at, 1);
        unsafe { S_CODE = self.place.code; }
        let (why, _) = self.both(&list, g, eflags, &[(self.place.data, DATA), (self.place.stack, 0x20000)]);
        if why.is_empty() { None } else { Some(format!("{}{why}\n      from {g:x?} flags {eflags:x}", list.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("; "))) }
    }

    /// Runs the instructions here and then, all at once, on the CPU, and compares
    /// everything, of memory these ranges. The differences, and whether it was a fault.
    fn both(&mut self, list: &[Instruction], g: [u32; 8], eflags: u32, ranges: &[(u32, u32)]) -> (String, bool) {
        let (p, m, target) = (&self.place, &mut self.m, self.place.code + 0x40);
        // Where ah and its like come from is only guessed.
        let claims = list.len() == 1 || !list.iter().any(|i| (0..i.op_count()).any(|n| matches!(i.op_register(n), Register::AH | Register::BH | Register::CH | Register::DH)));
        // ---- the interpreter, which leaves memory alone ----
        let (mut why, mut i, mut done) = (String::new(), &list[0], Ok(Flow::Next));
        start(m, g, eflags);
        for next in list {
            if done != Ok(Flow::Next) { break; }
            i = next;
            done = int::step(m, i);
            // After a fault nobody asks any more.
            if why.is_empty() && claims && done.is_ok() { why += &origins(m, i, g, list.len() == 1); }
            if list.len() == 1 && done.is_ok() { why += &kept(m, i, g); }
        }
        self.before.clear();
        for &(at, n) in ranges { self.before.extend_from_slice(unsafe { std::slice::from_raw_parts(at as *const u8, n as usize) }); }

        // ---- the CPU ----
        let mut n = Native { gpr: g, eflags, host_esp: 0 };
        unsafe { HIT = 0; RAISED = None; ACTIVE = true; run_native(&mut n); ACTIVE = false; }
        self.runs += 1;

        // ---- compare ----
        let hit = unsafe { HIT };
        let raised = unsafe { RAISED };
        // An instruction that reads and writes back asks for a writable page at once.
        let changes = i.op_count() > 0 && i.op0_kind() == OpKind::Memory;
        let want = match (raised, done) {
            (None, Ok(Flow::Next)) => hit == 1,
            (None, Ok(Flow::Branch { taken, to })) => { self.taken[taken as usize] += 1; to == target && hit == 1 + taken as u32 }
            (None, Ok(Flow::Jump(to) | Flow::Call(to) | Flow::Return(to))) => to == target && hit == 2,
            // The CPU names the first byte that is not there.
            (Some([0xc000_0005, w, a]), Err(Stop::Fault { at, write, .. })) => (write == (w == 1) || changes && !write) && (a == at || a & 0xfff == 0 && a > at && a - at < 8),
            (Some([0xc000_0094 | 0xc000_0095, ..]), Err(Stop::Divide(at))) => at == i.ip32(),
            (Some([0x8000_0003 | 0x8000_0004 | 0xc000_001d | 0xc000_0096 | 0xc000_0095 | 0xc000_008c, ..]), Err(Stop::Trap(at))) => at == p.code,
            // Behind some prefixes Windows does not recognise these.
            (Some([0xc000_0005, 0, 0xffff_ffff]), Err(Stop::Trap(_))) => i.is_privileged(),
            _ => false,
        };
        if let Some([code, w, _]) = raised { *self.raised.entry(if code == 0xc000_0005 { format!("{code:x} {w}") } else { format!("{code:x}") }).or_default() += 1; }
        if !want { why += &format!(" ending ours {done:x?} cpu {hit} {raised:x?} (data {:x})", p.data); }
        if m.r != n.gpr { why += &format!(" registers ours {:x?} cpu {:x?}", m.r, n.gpr); }
        let ours = [(m.cf, 1), (m.pf, 4), (m.af, 0x10), (m.zf, 0x40), (m.sf, 0x80), (m.df, 0x400), (m.of, 0x800), (m.id, 0x20_0000)].iter().map(|&(f, b)| if f { b } else { 0 }).sum::<u32>();
        let defined = if self.small { 0x20_0cd5 & !open(i) } else { 0x20_0cd5 };
        if (ours ^ n.eflags) & defined != 0 { why += &format!(" flags ours {ours:x} cpu {:x} differ {:x}", n.eflags & 0x20_0cd5, (ours ^ n.eflags) & defined); }
        let mut k = 0;
        for &(start, len) in ranges {
            let now = unsafe { std::slice::from_raw_parts(start as *const u8, len as usize) };
            let ours = &mut self.before[k..k + len as usize];
            k += len as usize;
            for (n, page) in &m.memory.pages {
                let (from, to) = (start.max(n * 4096), (start + len).min(n * 4096 + 4096));
                if from < to { ours[(from - start) as usize..(to - start) as usize].copy_from_slice(&page[(from % 4096) as usize..][..(to - from) as usize]); }
            }
            // The handler's frame lies below esp, so the stack counts only without exceptions.
            if raised.is_some() && (start..start + len).contains(&g[ESP]) || now == ours { continue; }
            let at = now.iter().zip(ours.iter()).position(|(a, b)| a != b).unwrap() & !3;
            why += &format!(" memory {:x} ours {:x?} cpu {:x?}", start as usize + at, &ours[at..at + 4], &now[at..at + 4]);
        }
        (why, matches!(done, Err(Stop::Fault { .. })))
    }

    /// Whether one or two changes that the records name turn the jump behind the
    /// instruction, and whether any change of one or two values does.
    fn turn(&mut self, i: &Instruction, jump: &Instruction) -> Option<(bool, bool)> {
        let (g, eflags) = self.state(i)?;
        let (m, rng) = (&mut self.m, &mut self.rng);
        let mut run = |list: &[(Origin, usize, u64)]| -> Option<(bool, Vec<Compare>)> {
            change(m, g, eflags, list)?;
            int::step(m, i).ok()?;
            let compares = std::mem::take(&mut m.compares);
            match int::step(m, jump) { Ok(Flow::Branch { taken, .. }) => Some((taken, compares)), _ => None }
        };
        let (taken, compares) = run(&[])?;
        let first: Vec<_> = compares.last().into_iter().flat_map(tries).collect();
        let advised = first.iter().any(|&c| run(&[c]).is_some_and(|r| r.0 != taken || r.1.iter().rev().take(2).flat_map(tries).filter(|d| d.0 != c.0).take(3).any(|d| run(&[c, d]).is_some_and(|r| r.0 != taken))));
        // Not the address, and not the count of a shift or a repetition.
        let free: Vec<u8> = (0..8).filter(|&n| n != ESP as u8 && ![i.memory_base(), i.memory_index()].iter().any(|&r| r != Register::None && base::number(r) == n as usize) && !(n == 1 && (i.is_string_instruction() || i.op_count() > 1 && i.op1_register() == Register::CL))).collect();
        let memory = (0..i.op_count()).any(|n| i.op_kind(n) == OpKind::Memory).then(|| { let mut m = Machine::new(Memory::default(), 0); m.r = g; m.address(i) });
        let chance = (0..100).any(|_| {
            let list: Vec<_> = (0..=rng.below(2)).map(|_| (match memory { Some(at) if rng.below(2) == 0 => Origin::Memory(at), _ => Origin::Register(free[rng.below(free.len() as u32) as usize]) }, 4, rng.int() as u64)).collect();
            run(&list).is_some_and(|r| r.0 != taken)
        });
        Some((advised, chance))
    }
}

/// Compares of plain arithmetic are recorded only where something looks at the
/// flags, however far behind and whichever way a jump goes.
fn look_ahead(m: &mut Machine, code: u32) -> bool {
    // add eax, ebx, then: mov, mov, je; ret; xor eax, eax, je; jmp over int3 to je;
    // jecxz to je over xor eax, eax, ret; jecxz to the same as behind it; far away je
    let far = [&[1, 0xd8][..], &[0x90; 100], &[0x74, 0]].concat();
    let tests: [(&[u8], usize); 7] = [(&[1, 0xd8, 0x89, 0xd1, 0x8b, 0xc2, 0x74, 0], 2), (&[1, 0xd8, 0xc3], 0), (&[1, 0xd8, 0x31, 0xc0, 0x74, 0], 0), (&[1, 0xd8, 0xeb, 1, 0xcc, 0x74, 0], 2),
        (&[1, 0xd8, 0xe3, 3, 0x31, 0xc0, 0xc3, 0x74, 0], 2), (&[1, 0xd8, 0xe3, 3, 0x31, 0xc0, 0xc3, 0x31, 0xc0, 0xc3], 0), (&far, 2)];
    tests.iter().all(|(b, n)| {
        unsafe { std::ptr::copy_nonoverlapping(b.as_ptr(), code as *mut u8, b.len()); }
        start(m, [5; 8], 0x202);
        int::step(m, &Decoder::with_ip(32, b, code as u64, DecoderOptions::NONE).decode()) == Ok(Flow::Next) && m.compares.len() == *n
    })
}

/// ah of a word that was loaded comes from the byte behind its first one.
fn high_byte(m: &mut Machine, p: &Place) -> bool {
    // mov eax,[esi]; movzx edx,ah
    let code = [0x8b, 6, 0x0f, 0xb6, 0xd4];
    start(m, [p.data; 8], 0x202);
    Decoder::with_ip(32, &code, p.code as u64, DecoderOptions::NONE).iter().all(|i| int::step(m, &i) == Ok(Flow::Next)) && (m.from[0], m.from[2]) == (Origin::Memory(p.data), Origin::Memory(p.data + 1))
}

/// The shifts and the like by every number that fits, for a register and for memory.
fn counts() -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    for prefix in [&[][..], &[0x66]] {
        for n in 0..=255 {
            for (op, fields) in [(&[0xc0][..], 0..8), (&[0xc1], 0..8), (&[0x0f, 0xa4], 0..1), (&[0x0f, 0xac], 0..1), (&[0x0f, 0xba], 4..8)] {
                for f in fields { for place in [&[0xc3 | f << 3][..], &[0x43 | f << 3, 8]] { out.push([prefix, op, place, &[n]].concat()); } }
            }
            for op in [0xd4, 0xd5] { out.push([prefix, &[op, n]].concat()); }
        }
    }
    out
}

fn main() {
    let started = std::time::Instant::now();
    let mut args = std::env::args().skip(1);
    let rounds: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(40);
    let mask = args.next().and_then(|s| usize::from_str_radix(&s, 16).ok());
    let seed: u64 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    let top = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
    let (place, teb) = unsafe {
        if let Some(m) = mask { assert!(SetThreadAffinityMask(-2, m) != 0); }
        AddVectoredExceptionHandler(1, raised);
        let all = VirtualAlloc(std::ptr::null_mut(), 0x40000, 0x2000, 1) as u32;
        let code = VirtualAlloc(std::ptr::null_mut(), 0x1000, 0x3000, 0x40) as u32;
        let place = Place { code, data: all + 0x1000, locked: all + 0x8000, stack: all + 0x10000 };
        for (at, n) in [(place.data, DATA), (place.locked, 0x1000), (place.stack, 0x20000)] { assert!(!VirtualAlloc(at as *mut u8, n as usize, 0x1000, 4).is_null()); }
        for n in 0..0x400 { ((place.locked + n * 4) as *mut u32).write(n.wrapping_mul(0x9e37_79b9)); }
        assert!(VirtualProtect(place.locked as *mut u8, 0x1000, 2, &mut 0) != 0);
        let teb: u32;
        std::arch::asm!("mov {}, fs:[0x18]", out(reg) teb);
        (place, teb)
    };
    let regions = vec![Region { start: place.data, end: place.data + DATA, writable: true }, Region { start: place.locked, end: place.locked + 0x1000, writable: false }, Region { start: place.stack, end: place.stack + 0x20000, writable: true }, Region { start: place.code, end: place.code + 0x1000, writable: false }, Region { start: teb, end: teb + 0x1000, writable: true }];
    let kind = std::arch::x86::__cpuid_count(0x1a, 0).eax >> 24;
    let small = kind == 0x20;
    println!("processor core of kind {kind:x}{}", if small { " (small)" } else { "" });
    let mut rng = Rng(seed * 0x9e37_79b9_7f4a_7c15 | 1);

    // ---- which instructions ----
    let mut cases: Vec<(&str, Vec<u8>)> = Vec::new();
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let list = std::fs::read_to_string(format!("{top}/generated/conformance.rs")).expect("generated/conformance.rs");
    for line in list.lines().filter(|l| l.starts_with("Case ")) {
        let Some(code) = line.split("code: &[").nth(1).and_then(|s| s.split(']').next()) else { continue };
        let code: Vec<u8> = code.split(',').filter_map(|b| b.trim().parse().ok()).collect();
        // Sequences are taken apart.
        for i in Decoder::with_ip(32, &code, 0, DecoderOptions::NONE).iter() {
            let one = code[i.ip32() as usize..i.next_ip32() as usize].to_vec();
            if runnable(&i) && seen.insert(one.clone()) { cases.push(("conformance", one)); }
        }
    }
    let mut others: Vec<Instruction> = Vec::new();
    // What makes the flags that a jump looks at, by the shapes of both.
    let mut pairs: BTreeMap<String, Vec<(Vec<u8>, ConditionCode)>> = BTreeMap::new();
    for name in ["Conquest.exe", "binkw32.dll"] {
        let (start, bytes) = text(&format!("{top}/../The Lord of the Rings Conquest/{name}"));
        let mut shapes: HashMap<String, u32> = HashMap::new();
        let mut makes: [Option<Instruction>; 6] = [None; 6];
        for i in Decoder::with_ip(32, &bytes, start as u64, DecoderOptions::NONE).iter() {
            let at = (i.ip32() - start) as usize;
            let one = &bytes[at..at + i.len()];
            let of = |f: u32| (0..6).filter(move |n| f >> n & 1 != 0);
            if i.condition_code() != ConditionCode::None {
                let mut by = of(i.rflags_read()).map(|n| makes[n]);
                if let Some(Some(first)) = by.next() && by.all(|b| b == Some(first)) && runnable(&first) {
                    let same = first.op_count() == 2 && first.op0_kind() == OpKind::Register && first.op1_kind() == OpKind::Register && first.op0_register() == first.op1_register();
                    let list = pairs.entry(format!("{:?}{} {:?}", first.code(), if same { " same" } else { "" }, i.condition_code())).or_default();
                    let at = (first.ip32() - start) as usize;
                    if list.len() < 3 { list.push((bytes[at..at + first.len()].to_vec(), i.condition_code())); }
                }
            }
            for n in of(i.rflags_modified()) { makes[n] = Some(i); }
            if !matches!(i.flow_control(), FlowControl::Next | FlowControl::ConditionalBranch) { makes = [None; 6]; }
            if !runnable(&i) {
                use CpuidFeature::*;
                if i.cpuid_features().iter().all(|f| matches!(f, INTEL8086 | INTEL8086_ONLY | INTEL186 | INTEL286 | INTEL386 | INTEL486 | CX8 | CMOV | CPUID | TSC | PAUSE | MULTIBYTENOP | RDPMC)) { others.push(i); }
                continue;
            }
            let n = shapes.entry(shape(&i)).or_default();
            *n += 1;
            if *n <= 2 && seen.insert(one.to_vec()) { cases.push((name, one.to_vec())); }
        }
    }
    for f in forms(&mut rng) { if seen.insert(f.clone()) { cases.push(("forms", f)); } }
    for f in counts() { if seen.insert(f.clone()) { cases.push(("every count", f)); } }

    let mut t = Tester { place, rng, before: Vec::new(), m: Machine::new(Memory { regions, ..Default::default() }, teb), small, runs: 0, steered: 0, blamed: 0, raised: BTreeMap::new(), taken: [0; 2] };
    assert!(look_ahead(&mut t.m, t.place.code), "compares recorded where none belong, or none where one does");
    assert!(high_byte(&mut t.m, &t.place), "the origin of ah is wrong");
    let mut tested: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    let mut sources: BTreeMap<&str, [u32; 2]> = BTreeMap::new();
    let mut failed = 0;
    let mut told: HashMap<String, u32> = HashMap::new();
    let mut each: HashMap<Mnemonic, u32> = HashMap::new();
    for (_, code) in &cases { *each.entry(Decoder::with_ip(32, code, 0, DecoderOptions::NONE).decode().mnemonic()).or_default() += 1; }
    // For runs of several instructions: those with memory apart, and none that uses the thread's block.
    let mut pools = [Vec::new(), Vec::new()];
    println!("{} instructions to run", cases.len());
    for (n, (source, code)) in cases.iter().enumerate() {
        if std::env::var_os("SHOW").is_some() { eprintln!("{n} {:?} {code:x?}", started.elapsed()); }
        let Some(i) = t.set(code) else { sources.entry(source).or_default()[1] += 1; continue };
        sources.entry(source).or_default()[0] += 1;
        if *source != "every count" && i.segment_prefix() != Register::FS { pools[(i.is_stack_instruction() || i.is_string_instruction() || (0..i.op_count()).any(|n| i.op_kind(n) == OpKind::Memory)) as usize].push(unsafe { std::slice::from_raw_parts(t.place.code as *const u8, i.len()) }.to_vec()); }
        let (mut bad, mut first) = (0, String::new());
        // Those with few forms get more rounds.
        let rounds = if *source == "every count" { rounds / 4 + 1 } else { rounds * (400 / each[&i.mnemonic()]).clamp(1, 50) };
        for _ in 0..rounds { if let Some(why) = t.check(&i) { bad += 1; if first.is_empty() { first = why; } } }
        let e = tested.entry(format!("{:?}{}", i.mnemonic(), if i.is_string_instruction() { " string" } else { "" })).or_default();
        e.0 += 1;
        if bad > 0 {
            failed += 1;
            e.1 += 1;
            let n = told.entry(format!("{:?}", i.code())).or_default();
            *n += 1;
            if *n <= 2 { println!("FAIL {i} [{}] {bad}/{rounds}\n     {first}", code.iter().map(|b| format!("{b:02x}")).collect::<String>()); }
        }
    }
    for (s, [run, skipped]) in &sources { println!("{s}: {run} instructions, {skipped} could not be set up"); }
    println!("{} mnemonics, instructions each: {}", tested.len(), tested.iter().map(|(m, (n, bad))| if *bad > 0 { format!("{m} {n} ({bad} WRONG)") } else { format!("{m} {n}") }).collect::<Vec<_>>().join(", "));
    println!("{} compares steered to equality, {} faults traced to their registers", t.steered, t.blamed);
    println!("exceptions seen: {:?}; branches not taken/taken: {:?}; {:.0?}", t.raised, t.taken, started.elapsed());

    // ---- long runs and rows ----
    let mut tell = |what: &str, runs: u32, bad: Vec<String>| {
        println!("{runs} {what}, {} differ; {:.0?}", bad.len(), started.elapsed());
        for w in bad.iter().take(4) { println!("FAIL {w}"); }
        failed += bad.len() as u32;
    };
    let (mut runs, mut bad) = (0, Vec::new());
    for (_, code) in &cases {
        let i = Decoder::with_ip(32, code, 0, DecoderOptions::NONE).decode();
        if !i.is_string_instruction() || !i.has_rep_prefix() && !i.has_repne_prefix() || i.segment_prefix() != Register::None { continue; }
        let Some(i) = t.set(code) else { continue };
        for _ in 0..rounds * 5 { runs += 1; bad.extend(t.long(&i)); }
    }
    tell("long repeated string instructions", runs, bad);
    let (mut runs, mut bad) = (0, Vec::new());
    for _ in 0..rounds * 4000 { runs += 1; bad.extend(t.row(&pools)); }
    tell("rows of up to 8 instructions", runs, bad);

    // ---- are the records good enough ----
    let (mut runs, mut bad, mut turned) = (0, Vec::new(), [0u32; 2]);
    for (what, list) in &pairs {
        use {ConditionCode as C, Mnemonic::*};
        let (mut states, mut missed) = (0, 0);
        for (code, c) in list {
            // What compilers put together: parity is for comparisons of floating-point numbers, which are recorded
            // elsewhere, and overflow for products. Of ah and its like only memory has an origin.
            let i = Decoder::with_ip(32, code, 0, DecoderOptions::NONE).decode();
            if !matches!(i.mnemonic(), Cmp | Sub | Sbb | Add | Adc | And | Or | Xor | Test | Inc | Dec | Neg | Shl | Shr | Sar | Mul | Bt | Bts | Btr | Btc | Bsf | Bsr | Cmpxchg | Xadd) && !i.is_string_instruction() { continue; }
            if matches!(c, C::p | C::np) || matches!(c, C::o | C::no) && i.mnemonic() != Mul || (0..i.op_count()).any(|n| matches!(i.op_register(n), Register::AH | Register::BH | Register::CH | Register::DH)) { continue; }
            // Nor is a register worth changing that is part of the address.
            if (0..i.op_count()).any(|n| i.op_kind(n) == OpKind::Register && [i.memory_base(), i.memory_index()].contains(&i.op_register(n).full_register32())) { continue; }
            let Some(i) = t.set(code) else { continue };
            let at = i.next_ip32() as *mut u8;
            // iced's order of conditions is the CPU's, after "none".
            unsafe { at.write(0x70 | (*c as u8 - 1)); }
            let jump = Decoder::with_ip(32, unsafe { std::slice::from_raw_parts(at, 2) }, at as u64, DecoderOptions::NONE).decode();
            assert!(jump.condition_code() == *c);
            for _ in 0..rounds * 2 { if let Some((advised, chance)) = t.turn(&i, &jump) { states += 1; missed += (chance && !advised) as u32; turned[0] += (chance || advised) as u32; turned[1] += advised as u32; } }
        }
        runs += (states > 0) as u32;
        if missed * 20 > states { bad.push(format!("{what}: in {missed} of {states} states only chance turned the jump")); }
    }
    println!("jumps turned by the records in {} of {} states where that is possible", turned[1], turned[0]);
    tell("pairs of an instruction and a jump that looks at its flags", runs, bad);

    // ---- what the modules hold besides ----
    println!("Integer instructions in the modules' code sections that were not compared with the CPU, and what the interpreter does:");
    let mut by: BTreeMap<String, (u32, Vec<String>)> = BTreeMap::new();
    for i in &others {
        start(&mut t.m, [0; 8], 0x202);
        let what = match int::step(&mut t.m, i) { Err(s) => format!("{s:x?}"), Ok(f) => format!("{f:x?}") };
        let e = by.entry(format!("{}: {:?}{}", what.split(['(', ' ']).next().unwrap(), i.code(), if i.segment_prefix() == Register::None { String::new() } else { format!(" {:?}", i.segment_prefix()) })).or_default();
        e.0 += 1;
        if e.1.len() < 3 { e.1.push(format!("{:x}", i.ip32())); }
    }
    for (what, (n, places)) in by { println!("  {what}: {n} times, at {}", places.join(" ")); }
    println!("{} instructions, {} comparisons with the CPU, {failed} differ", sources.values().map(|s| s[0]).sum::<u32>(), t.runs);
    std::process::exit((failed != 0) as i32);
}
