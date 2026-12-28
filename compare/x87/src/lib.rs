//! The x87 instructions of the reference interpreter, after Intel's manual.
//!
//! Each step puts its operands into the real unit, runs the instruction there
//! under the machine's control word and takes the result out, so results are
//! the CPU's own to the last bit. Whatever the real unit held before is put back
//! afterwards, exception flags included.
//!
//! What `Machine` does not say by itself:
//! - The low byte of `m.fcc` holds the sticky exception flags (IE DE ZE OE UE PE),
//!   as `fnstsw` shows them. 0 is a unit without any, as after `fnclex`.
//! - C1 follows the port, which updates it only where a program can want it: see `kept`.
//! - An exception that the control word does not mask ends the run with
//!   `Unsupported`; so does the next instruction if `fldcw` unmasked an old one.

use base::{Compare, Kind, Machine, Origin, Run, Stop};
use core::arch::asm;
use iced_x86::{Instruction, MemorySize, Mnemonic, OpKind, Register};

/// Condition bits C0, C1, C2 and C3 of the status word.
pub const CONDITIONS: u16 = 0x4700;
const C1: u16 = 0x200;
const C2: u16 = 0x400;
/// Exception flags of the status word and, in the same places, their masks in the control word.
pub const EXCEPTIONS: u16 = 0x3f;

/// Operands and results of one operation, and the unit's state before and around it.
#[repr(C, align(16))]
struct Unit {
    /// st(0) or the destination, and its result.
    x: [u8; 16],
    /// The other register, or the value pushed.
    y: [u8; 16],
    /// The operand in memory.
    z: [u8; 16],
    host: [u32; 7],
    /// Control, status and tag word to start with, then the places, which stay zero.
    start: [u32; 7],
    status: u16,
}

/// Runs `$op` in the empty unit, notes the status word, runs `$out` to take the results. Only the last
/// instruction of `$op` can raise anything. If that is an unmasked exception there is no result, and `fnclex` drops it.
macro_rules! fpu {
    ($u:expr, [$($op:expr),+], [$($out:expr),*]) => {
        // SAFETY: touches only the `Unit`, and leaves the x87 unit as it was.
        unsafe {
            asm!("fnstenv [{u} + 48]", "fldenv [{u} + 76]", $($op,)+ "fnstsw word ptr [{u} + 104]", "test byte ptr [{u} + 104], 0x80", "jz 3f", "fnclex", "jmp 4f", "3:", $($out,)* "4:", "fldenv [{u} + 48]", u = in(reg) &mut $u,
                out("st(0)") _, out("st(1)") _, out("st(2)") _, out("st(3)") _, out("st(4)") _, out("st(5)") _, out("st(6)") _, out("st(7)") _, options(nostack))
        }
    };
}
macro_rules! unary { ($u:expr, $op:literal) => { fpu!($u, ["fld tbyte ptr [{u}]", $op], ["fstp tbyte ptr [{u}]"]) }; }
/// st(0) is x, st(1) is y; the result is st(0).
macro_rules! binary { ($u:expr, $op:expr) => { fpu!($u, ["fld tbyte ptr [{u} + 16]", "fld tbyte ptr [{u}]", $op], ["fstp tbyte ptr [{u}]"]) }; }
macro_rules! constant { ($u:expr, $op:literal) => { fpu!($u, [$op], ["fstp tbyte ptr [{u}]"]) }; }
/// Replaces x and pushes y, but only if C2 says that the operand was in range.
macro_rules! two { ($u:expr, $op:literal) => { fpu!($u, ["fld tbyte ptr [{u}]", $op], ["test byte ptr [{u} + 105], 4", "jnz 2f", "fstp tbyte ptr [{u} + 16]", "2:", "fstp tbyte ptr [{u}]"]) }; }
/// x = x op operand, by what the operand is.
macro_rules! arithmetic {
    ($u:expr, $size:expr, $op:literal, $int:literal) => {
        match $size {
            MemorySize::Float32 => fpu!($u, ["fld tbyte ptr [{u}]", concat!($op, " dword ptr [{u} + 32]")], ["fstp tbyte ptr [{u}]"]),
            MemorySize::Float64 => fpu!($u, ["fld tbyte ptr [{u}]", concat!($op, " qword ptr [{u} + 32]")], ["fstp tbyte ptr [{u}]"]),
            MemorySize::Int16 => fpu!($u, ["fld tbyte ptr [{u}]", concat!($int, " word ptr [{u} + 32]")], ["fstp tbyte ptr [{u}]"]),
            MemorySize::Int32 => fpu!($u, ["fld tbyte ptr [{u}]", concat!($int, " dword ptr [{u} + 32]")], ["fstp tbyte ptr [{u}]"]),
            _ => binary!($u, concat!($op, " st(0), st(1)")),
        }
    };
}

impl Unit {
    fn new(control: u16, conditions: u16) -> Unit { Unit { x: [0; 16], y: [0; 16], z: [0; 16], host: [0; 7], start: [control as u32, (conditions & CONDITIONS) as u32, 0xffff, 0, 0, 0, 0], status: 0 } }
    fn value(&self) -> [u8; 10] { ten(&self.x) }
}
fn ten(v: &[u8; 16]) -> [u8; 10] { v[..10].try_into().expect("ten bytes") }
fn slot(m: &Machine, n: u32) -> usize { ((m.top + n) & 7) as usize }
fn pop(m: &mut Machine) { m.top = (m.top + 1) & 7; }
const NEW: (Origin, u8) = (Origin::None, 0);
/// Writes st(n); `from` as `origin` gives it, `NEW` for a result.
fn put(m: &mut Machine, n: u32, v: [u8; 10], from: (Origin, u8)) {
    let s = slot(m, n);
    m.st[s] = v;
    mark(m, n, from.0, from.1);
}
fn push(m: &mut Machine, v: [u8; 10], from: (Origin, u8)) {
    m.top = m.top.wrapping_sub(1) & 7;
    put(m, 0, v, from);
}

/// Origins of the registers live among those of memory, at addresses no
/// program can have: one for a value that was an f32 there, one for an f64.
fn key(m: &Machine, n: u32, size: u8) -> u32 { 0xffff_ff00 + slot(m, n) as u32 * 8 + (size as u32 & 4) }
/// Says that st(n) is the unchanged f32 or f64 (`size` 4 or 8) from `from`. For whoever puts
/// values into `m.st` from outside; without it the old value's origin stays, a wrong hint but nothing worse.
pub fn mark(m: &mut Machine, n: u32, from: Origin, size: u8) {
    for s in [4, 8] {
        let k = key(m, n, s);
        if s == size && from != Origin::None { m.memory.stored.insert(k, from); } else { m.memory.stored.remove(&k); }
    }
}
/// Where st(n) came from and its size there; 0 if unknown.
pub fn origin(m: &Machine, n: u32) -> (Origin, u8) {
    [4, 8].into_iter().find_map(|s| m.memory.stored.get(&key(m, n, s)).map(|&o| (o, s))).unwrap_or((Origin::None, 0))
}
/// The same for a value in memory. An f64 has one only if both halves belong together.
fn memory_origin(m: &Machine, at: u32, size: usize) -> (Origin, u8) {
    let first = m.memory.origin(at);
    match (size, first) {
        (_, Origin::None) => (Origin::None, 0),
        (4, _) => (first, 4),
        (8, Origin::Memory(a)) if m.memory.origin(at.wrapping_add(4)) == Origin::Memory(a.wrapping_add(4)) => (first, 8),
        _ => (Origin::None, 0),
    }
}

/// Condition bits that the port takes over from an instruction; it leaves the others alone,
/// also where the CPU clears C1 or sets it for a result rounded up. The game never looks at C1 then.
pub fn kept(op: Mnemonic) -> u16 {
    use Mnemonic::*;
    match op {
        Fcom | Fcomp | Fcompp | Fucom | Fucomp | Fucompp | Ficom | Ficomp | Ftst | Fxam | Fprem | Fprem1 | Fninit | Finit | Fldenv | Frstor | Fnsave | Fsave => CONDITIONS,
        Fsin | Fcos | Fsincos | Fptan => C1 | C2,
        Fsqrt | Frndint | F2xm1 | Fscale => C1,
        _ => 0,
    }
}

/// The status word as `fnstsw` stores it.
pub fn status(m: &Machine) -> u16 {
    let pending = m.fcc & !m.control & EXCEPTIONS != 0;
    m.fcc & (CONDITIONS | 0x7f) | (m.top as u16 & 7) << 11 | if pending { 0x8080 } else { 0 }
}
/// Sets top, condition bits and exception flags from a status word.
pub fn set_status(m: &mut Machine, v: u16) {
    m.top = (v >> 11 & 7) as u32;
    m.fcc = v & (CONDITIONS | 0x7f);
}
/// Reserved bits of a control word do not keep what is written: bit 6 is always set, 7 and 13-15 never.
fn control(v: u16) -> u16 { v & 0x1f3f | 0x40 }

/// Takes over exception flags and condition bits of an operation. Nothing else may have changed yet.
fn finish(m: &mut Machine, i: &Instruction, u: &Unit) -> Run<()> {
    let raised = u.status & EXCEPTIONS;
    // The summary bit. The unit ran with the program's own masks because a tiny but exact result raises UE only if that is unmasked.
    if u.status & 0x80 != 0 { return Err(Stop::Unsupported(i.ip32())); }
    let keep = kept(i.mnemonic());
    m.fcc = m.fcc & !keep | u.status & keep | raised;
    Ok(())
}

/// `v` as the bits of an f32 or f64.
fn narrow(v: [u8; 10], size: u8) -> u64 {
    let mut u = Unit::new(0x37f, 0);
    u.x[..10].copy_from_slice(&v);
    if size == 4 { fpu!(u, ["fld tbyte ptr [{u}]", "fst dword ptr [{u} + 32]"], []) } else { fpu!(u, ["fld tbyte ptr [{u}]", "fst qword ptr [{u} + 32]"], []) }
    u64::from_le_bytes(u.z[..8].try_into().expect("eight bytes"))
}

pub fn step(m: &mut Machine, i: &Instruction) -> Run<()> {
    use Mnemonic::*;
    let op = i.mnemonic();
    let unsupported = Err(Stop::Unsupported(i.ip32()));
    // All but these first raise what is pending.
    let quiet = matches!(op, Fnstsw | Fnstcw | Fnstenv | Fnsave | Fninit | Fnclex);
    if !quiet && m.fcc & !m.control & EXCEPTIONS != 0 { return unsupported; }
    let count = i.op_count();
    let memory = count > 0 && i.op_kind(0) == OpKind::Memory;
    let size = i.memory_size();
    let bytes = if memory { size.size() } else { 0 };
    // First and last register operand. `fcom` and the like name st(0) first, `fld` and `fst` only the other one.
    let register = |n: u32| if n < count && i.op_kind(n) == OpKind::Register && i.op_register(n).is_st() { i.op_register(n).number() as u32 } else { 0 };
    let (first, last) = (register(0), register(count.saturating_sub(1)));
    let mut u = Unit::new(m.control, m.fcc);
    u.x[..10].copy_from_slice(&m.st(0));
    // Not for what only stores: if the place is not there, that is a failed write.
    if memory && !matches!(op, Fst | Fstp | Fist | Fistp | Fisttp | Fbstp | Fnstsw | Fstsw | Fnstcw | Fstcw) {
        match bytes {
            2 => u.z[..2].copy_from_slice(&m.load::<2>(i)?),
            4 => u.z[..4].copy_from_slice(&m.load::<4>(i)?),
            8 => u.z[..8].copy_from_slice(&m.load::<8>(i)?),
            10 => u.z[..10].copy_from_slice(&m.load::<10>(i)?),
            // The environment, below.
            _ => {}
        }
    }
    match op {
        // Tags are not modelled.
        Wait | Fnop | Ffree => {}

        // ---- moves ----
        Fld if !memory => {
            let (v, from) = (m.st(last), origin(m, last));
            push(m, v, from);
        }
        Fld | Fild => {
            match size {
                MemorySize::Float32 => constant!(u, "fld dword ptr [{u} + 32]"),
                MemorySize::Float64 => constant!(u, "fld qword ptr [{u} + 32]"),
                // Loaded and stored as it is, whatever it is.
                MemorySize::Float80 => u.x = u.z,
                MemorySize::Int16 => constant!(u, "fild word ptr [{u} + 32]"),
                MemorySize::Int32 => constant!(u, "fild dword ptr [{u} + 32]"),
                MemorySize::Int64 => constant!(u, "fild qword ptr [{u} + 32]"),
                _ => return unsupported,
            }
            finish(m, i, &u)?;
            let from = if op == Fld { memory_origin(m, m.address(i), bytes) } else { NEW };
            push(m, u.value(), from);
        }
        Fst | Fstp if !memory => {
            let (v, from) = (m.st(0), origin(m, 0));
            put(m, last, v, from);
            if op == Fstp { pop(m); }
        }
        Fst | Fstp | Fist | Fistp | Fisttp => {
            match (op, size) {
                (_, MemorySize::Float32) => fpu!(u, ["fld tbyte ptr [{u}]", "fst dword ptr [{u} + 32]"], []),
                (_, MemorySize::Float64) => fpu!(u, ["fld tbyte ptr [{u}]", "fst qword ptr [{u} + 32]"], []),
                (_, MemorySize::Float80) => u.z = u.x,
                (Fisttp, MemorySize::Int16) => fpu!(u, ["fld tbyte ptr [{u}]", "fisttp word ptr [{u} + 32]"], []),
                (Fisttp, MemorySize::Int32) => fpu!(u, ["fld tbyte ptr [{u}]", "fisttp dword ptr [{u} + 32]"], []),
                (Fisttp, MemorySize::Int64) => fpu!(u, ["fld tbyte ptr [{u}]", "fisttp qword ptr [{u} + 32]"], []),
                (_, MemorySize::Int16) => fpu!(u, ["fld tbyte ptr [{u}]", "fist word ptr [{u} + 32]"], []),
                (_, MemorySize::Int32) => fpu!(u, ["fld tbyte ptr [{u}]", "fist dword ptr [{u} + 32]"], []),
                (_, MemorySize::Int64) => fpu!(u, ["fld tbyte ptr [{u}]", "fistp qword ptr [{u} + 32]"], []),
                _ => return unsupported,
            }
            let (at, before) = (m.address(i), m.fcc);
            finish(m, i, &u)?;
            if let Err(e) = m.store(i, &u.z[..bytes]) {
                m.fcc = before;
                return Err(e);
            }
            let (from, width) = origin(m, 0);
            if matches!(op, Fst | Fstp) && width as usize == bytes {
                // The halves of an f64 have origins of their own, if they are in memory.
                match (width, from) {
                    (8, Origin::Memory(a)) => m.memory.stored.extend([(at, from), (at.wrapping_add(4), Origin::Memory(a.wrapping_add(4)))]),
                    (4, _) => { m.memory.stored.insert(at, from); }
                    _ => {}
                }
            }
            if !matches!(op, Fst | Fist) { pop(m); }
        }
        Fxch => {
            let (a, b) = ((m.st(0), origin(m, 0)), (m.st(last), origin(m, last)));
            put(m, 0, b.0, b.1);
            put(m, last, a.0, a.1);
        }
        Fld1 | Fldz | Fldpi | Fldl2e | Fldl2t | Fldlg2 | Fldln2 => {
            match op {
                Fld1 => constant!(u, "fld1"),
                Fldz => constant!(u, "fldz"),
                Fldpi => constant!(u, "fldpi"),
                Fldl2e => constant!(u, "fldl2e"),
                Fldl2t => constant!(u, "fldl2t"),
                Fldlg2 => constant!(u, "fldlg2"),
                _ => constant!(u, "fldln2"),
            }
            push(m, u.value(), NEW);
        }

        // ---- arithmetic ----
        Fadd | Faddp | Fiadd | Fsub | Fsubp | Fisub | Fsubr | Fsubrp | Fisubr | Fmul | Fmulp | Fimul | Fdiv | Fdivp | Fidiv | Fdivr | Fdivrp | Fidivr => {
            // In memory forms `first` is 0.
            u.x[..10].copy_from_slice(&m.st(first));
            u.y[..10].copy_from_slice(&m.st(last));
            match op {
                Fadd | Faddp | Fiadd => arithmetic!(u, size, "fadd", "fiadd"),
                Fsub | Fsubp | Fisub => arithmetic!(u, size, "fsub", "fisub"),
                Fsubr | Fsubrp | Fisubr => arithmetic!(u, size, "fsubr", "fisubr"),
                Fmul | Fmulp | Fimul => arithmetic!(u, size, "fmul", "fimul"),
                Fdiv | Fdivp | Fidiv => arithmetic!(u, size, "fdiv", "fidiv"),
                _ => arithmetic!(u, size, "fdivr", "fidivr"),
            }
            finish(m, i, &u)?;
            put(m, first, u.value(), NEW);
            if matches!(op, Faddp | Fsubp | Fsubrp | Fmulp | Fdivp | Fdivrp) { pop(m); }
        }
        // The sign bit alone, whatever the value.
        Fchs | Fabs => {
            let mut v = m.st(0);
            if op == Fchs { v[9] ^= 0x80 } else { v[9] &= 0x7f }
            put(m, 0, v, NEW);
        }
        Fsqrt | Frndint | F2xm1 | Fsin | Fcos => {
            match op {
                Fsqrt => unary!(u, "fsqrt"),
                Frndint => unary!(u, "frndint"),
                F2xm1 => unary!(u, "f2xm1"),
                Fsin => unary!(u, "fsin"),
                _ => unary!(u, "fcos"),
            }
            finish(m, i, &u)?;
            put(m, 0, u.value(), NEW);
        }
        Fpatan | Fyl2x | Fyl2xp1 | Fprem | Fprem1 | Fscale => {
            u.y[..10].copy_from_slice(&m.st(1));
            match op {
                Fpatan => binary!(u, "fpatan"),
                Fyl2x => binary!(u, "fyl2x"),
                Fyl2xp1 => binary!(u, "fyl2xp1"),
                Fprem => binary!(u, "fprem"),
                Fprem1 => binary!(u, "fprem1"),
                _ => binary!(u, "fscale"),
            }
            finish(m, i, &u)?;
            // The first three pop and leave their result in what was st(1).
            if matches!(op, Fpatan | Fyl2x | Fyl2xp1) { pop(m); }
            put(m, 0, u.value(), NEW);
        }
        // Tangent, sine or exponent replaces st(0); one, cosine or significand goes on top.
        Fptan | Fsincos | Fxtract => {
            match op {
                Fptan => two!(u, "fptan"),
                Fsincos => two!(u, "fsincos"),
                _ => fpu!(u, ["fld tbyte ptr [{u}]", "fxtract"], ["fstp tbyte ptr [{u} + 16]", "fstp tbyte ptr [{u}]"]),
            }
            finish(m, i, &u)?;
            put(m, 0, u.value(), NEW);
            if op == Fxtract || u.status & C2 == 0 { push(m, ten(&u.y), NEW); }
        }
        Fincstp => pop(m),
        Fdecstp => m.top = m.top.wrapping_sub(1) & 7,

        // ---- comparisons ----
        Fcom | Fcomp | Fcompp | Fucom | Fucomp | Fucompp | Ficom | Ficomp | Fcomi | Fcomip | Fucomi | Fucomip | Ftst => {
            let other = if matches!(op, Fcompp | Fucompp) { 1 } else { last };
            u.y[..10].copy_from_slice(&if op == Ftst { [0; 10] } else { m.st(other) });
            match (op, size) {
                (_, MemorySize::Float32) => fpu!(u, ["fld tbyte ptr [{u}]", "fcom dword ptr [{u} + 32]"], []),
                (_, MemorySize::Float64) => fpu!(u, ["fld tbyte ptr [{u}]", "fcom qword ptr [{u} + 32]"], []),
                (_, MemorySize::Int16) => fpu!(u, ["fld tbyte ptr [{u}]", "ficom word ptr [{u} + 32]"], []),
                (_, MemorySize::Int32) => fpu!(u, ["fld tbyte ptr [{u}]", "ficom dword ptr [{u} + 32]"], []),
                (Ftst, _) => fpu!(u, ["fld tbyte ptr [{u}]", "ftst"], []),
                // Unlike the others these take a quiet NaN without an exception.
                (Fucom | Fucomp | Fucompp | Fucomi | Fucomip, _) => fpu!(u, ["fld tbyte ptr [{u} + 16]", "fld tbyte ptr [{u}]", "fucom st(1)"], []),
                _ => fpu!(u, ["fld tbyte ptr [{u} + 16]", "fld tbyte ptr [{u}]", "fcom st(1)"], []),
            }
            finish(m, i, &u)?;
            if matches!(op, Fcomi | Fcomip | Fucomi | Fucomip) {
                (m.cf, m.pf, m.zf) = (u.status & 0x100 != 0, u.status & 0x400 != 0, u.status & 0x4000 != 0);
                (m.of, m.sf, m.af) = (false, false, false);
            }
            note(m, i, &u, other, size);
            for _ in 0..match op { Fcompp | Fucompp => 2, Fcomp | Fucomp | Ficomp | Fcomip | Fucomip => 1, _ => 0 } { pop(m); }
        }
        Fxam => {
            fpu!(u, ["fld tbyte ptr [{u}]", "fxam"], []);
            finish(m, i, &u)?;
        }

        // ---- control and status ----
        Fnstsw | Fstsw => {
            let v = status(m);
            if memory { m.store(i, &v.to_le_bytes())?; } else { m.set(Register::AX, v as u32); }
        }
        Fnstcw | Fstcw => m.store(i, &m.control.to_le_bytes())?,
        Fldcw => m.control = control(u16::from_le_bytes([u.z[0], u.z[1]])),
        Fninit | Finit => initial(m),
        Fnclex | Fclex => m.fcc &= CONDITIONS,
        Fnstenv | Fstenv if size == MemorySize::FpuEnv28 => {
            m.store(i, &environment(m))?;
            m.control |= EXCEPTIONS;
        }
        Fldenv if size == MemorySize::FpuEnv28 => {
            let v = m.load::<28>(i)?;
            m.control = control(u16::from_le_bytes([v[0], v[1]]));
            set_status(m, u16::from_le_bytes([v[4], v[5]]));
        }
        Fnsave | Fsave if size == MemorySize::FpuState108 => {
            let mut v = environment(m).to_vec();
            for n in 0..8 { v.extend(m.st(n)); }
            m.store(i, &v)?;
            initial(m);
        }
        Frstor if size == MemorySize::FpuState108 => {
            let v = m.load::<108>(i)?;
            m.control = control(u16::from_le_bytes([v[0], v[1]]));
            set_status(m, u16::from_le_bytes([v[4], v[5]]));
            for n in 0..8 { put(m, n, v[28 + n as usize * 10..][..10].try_into().expect("ten bytes"), NEW); }
        }
        _ => return unsupported,
    }
    Ok(())
}

/// After `fninit`. The registers keep their contents.
fn initial(m: &mut Machine) { (m.control, m.fcc, m.top) = (0x37f, 0, 0); }

/// Control, status and tag words, then where the last instruction and its operand were. As in the
/// port the tags say "empty" and the places are zero; the game only changes the status word in it.
fn environment(m: &Machine) -> [u8; 28] {
    let mut v = [0; 28];
    for (n, w) in [0xffff_0000 | m.control as u32, 0xffff_0000 | status(m) as u32, 0xffff_ffff, 0, 0, 0, 0xffff_0000].into_iter().enumerate() { v[n * 4..n * 4 + 4].copy_from_slice(&w.to_le_bytes()); }
    v
}

/// Records a comparison of st(0) with st(other) or the operand in memory, both as numbers of the
/// size of the one that can be changed: a constant says nothing about how to decide it the other way.
fn note(m: &mut Machine, i: &Instruction, u: &Unit, other: u32, size: MemorySize) {
    let mut z = Unit::new(0x37f, 0);
    z.z = u.z;
    match size {
        MemorySize::Float32 => constant!(z, "fld dword ptr [{u} + 32]"),
        MemorySize::Float64 => constant!(z, "fld qword ptr [{u} + 32]"),
        MemorySize::Int16 => constant!(z, "fild word ptr [{u} + 32]"),
        MemorySize::Int32 => constant!(z, "fild dword ptr [{u} + 32]"),
        _ => z.x = u.y,
    }
    let theirs = match size {
        MemorySize::Float32 | MemorySize::Float64 => memory_origin(m, m.address(i), size.size()),
        // An integer cannot be replaced by the bits of a float.
        MemorySize::Int16 | MemorySize::Int32 => NEW,
        _ if i.mnemonic() == Mnemonic::Ftst => NEW,
        _ => origin(m, other),
    };
    let mine = origin(m, 0);
    let fixed = |(from, w): (Origin, u8)| match from { Origin::None => true, Origin::Memory(at) => !m.memory.allowed(at, w as u32, true), _ => false };
    let width = [theirs, mine].into_iter().find(|&o| !fixed(o)).map_or(if theirs.1 != 0 { theirs.1 } else { 8 }, |o| o.1);
    let only = |(from, w): (Origin, u8)| if w == width { from } else { Origin::None };
    let (a, b) = ((narrow(ten(&u.x), width), only(mine)), (narrow(z.value(), width), only(theirs)));
    m.compares.push(Compare { at: i.ip32(), kind: Kind::Float, size: width, a, b });
}
