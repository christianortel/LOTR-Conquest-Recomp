//! State and memory of the reference interpreter, which runs the game's
//! original code one instruction at a time. It shares nothing with the
//! translator or the `cpu` crate on purpose: a mistake there must not be
//! repeated here.
//!
//! Guest addresses are host addresses, as in the port. The interpreter reads
//! the process's real memory but writes only into copies of pages.

use iced_x86::{Instruction, OpKind, Register};
use std::collections::HashMap;

/// Where a value came from unchanged, so that the input generator can change it
/// there. Arithmetic loses the origin; moves, loads and stores keep it.
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug, Hash)]
pub enum Origin {
    #[default]
    None,
    /// A general register at the start, in the CPU's order (eax ecx edx ebx esp ebp esi edi).
    Register(u8),
    /// The low 32 bits of an xmm register at the start.
    Xmm(u8),
    /// Memory at this address, as it was at the start.
    Memory(u32),
    /// Register `1` (0-7 general, 8-15 xmm, 16 st0) after call number `0`.
    Result(u16, u8),
    /// Word number `1` that call number `0` wrote through a pointer.
    Written(u16, u8),
}

/// Why execution cannot go on.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Stop {
    /// Access to memory that is not there. `via`: origins of base and index register.
    Fault { at: u32, write: bool, via: [Origin; 2] },
    /// Division by zero or overflow, at this instruction.
    Divide(u32),
    /// `int3`, `hlt` or bytes that are no instruction.
    Trap(u32),
    /// Not modelled here.
    Unsupported(u32),
    /// Its result differs from run to run (rdtsc, cpuid).
    Unsteady(u32),
    /// Too many instructions.
    Fuel,
}
pub type Run<T> = Result<T, Stop>;

/// What an instruction does to the order of execution.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Flow {
    Next,
    Jump(u32),
    Branch { taken: bool, to: u32 },
    /// The return address is already pushed.
    Call(u32),
    /// The return address is already popped, and so are the arguments.
    Return(u32),
}

/// A comparison the program made, for the input generator.
#[derive(Clone, Copy, Debug)]
pub struct Compare {
    pub at: u32,
    pub kind: Kind,
    /// Bytes compared, 1 to 8.
    pub size: u8,
    pub a: (u64, Origin),
    pub b: (u64, Origin),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    /// cmp, sub, dec and the like, scas, cmps.
    Difference,
    /// test, and.
    Bits,
    /// Floating point; the bits are those of an f32 or f64 of this size.
    Float,
}

pub const PAGE: u32 = 4096;
pub struct Region { pub start: u32, pub end: u32, pub writable: bool }

/// The process's memory with the interpreter's writes on top.
#[derive(Default)]
pub struct Memory {
    pub regions: Vec<Region>,
    pub pages: HashMap<u32, Box<[u8; PAGE as usize]>>,
    /// Origins of unchanged words stored, by their address.
    pub stored: HashMap<u32, Origin>,
}

impl Memory {
    pub fn allowed(&self, at: u32, size: u32, write: bool) -> bool {
        let end = at as u64 + size as u64;
        self.regions.iter().any(|r| at >= r.start && end <= r.end as u64 && (r.writable || !write))
    }
    /// Reads without looking at origins; the caller adds `via` to a fault.
    pub fn read<const N: usize>(&self, at: u32) -> Run<[u8; N]> {
        if !self.allowed(at, N as u32, false) { return Err(Stop::Fault { at, write: false, via: [Origin::None; 2] }); }
        Ok(self.peek(at))
    }
    pub fn peek<const N: usize>(&self, at: u32) -> [u8; N] {
        let mut out = [0; N];
        let within = (at % PAGE) as usize;
        if within + N <= PAGE as usize {
            match self.pages.get(&(at / PAGE)) {
                Some(p) => out.copy_from_slice(&p[within..within + N]),
                None => out = unsafe { (at as *const [u8; N]).read_volatile() },
            }
        } else {
            for (n, b) in out.iter_mut().enumerate() { *b = self.peek::<1>(at + n as u32)[0]; }
        }
        out
    }
    pub fn write(&mut self, at: u32, data: &[u8]) -> Run<()> {
        if !self.allowed(at, data.len() as u32, true) { return Err(Stop::Fault { at, write: true, via: [Origin::None; 2] }); }
        for a in at.saturating_sub(3)..at + data.len() as u32 { self.stored.insert(a, Origin::None); }
        for (n, &b) in data.iter().enumerate() {
            let a = at + n as u32;
            let page = self.pages.entry(a / PAGE).or_insert_with(|| {
                let mut p = Box::new([0; PAGE as usize]);
                p.copy_from_slice(unsafe { std::slice::from_raw_parts((a / PAGE * PAGE) as *const u8, PAGE as usize) });
                p
            });
            page[(a % PAGE) as usize] = b;
        }
        Ok(())
    }
    /// Where the word at `at` came from.
    pub fn origin(&self, at: u32) -> Origin {
        self.stored.get(&at).copied().unwrap_or(Origin::Memory(at))
    }
    pub fn read32(&self, at: u32) -> Run<u32> { self.read(at).map(u32::from_le_bytes) }
    pub fn write32(&mut self, at: u32, v: u32, from: Origin) -> Run<()> {
        self.write(at, &v.to_le_bytes())?;
        self.stored.insert(at, from);
        Ok(())
    }
}

/// The x87 registers follow the port's simple model: eight slots and a top,
/// no tags. `st[(top + n) & 7]` is st(n).
pub struct Machine {
    /// eax ecx edx ebx esp ebp esi edi
    pub r: [u32; 8],
    pub from: [Origin; 8],
    pub cf: bool,
    pub pf: bool,
    pub af: bool,
    pub zf: bool,
    pub sf: bool,
    pub of: bool,
    pub df: bool,
    /// Bit 21 of EFLAGS.
    pub id: bool,
    pub xmm: [[u8; 16]; 8],
    /// Of the low 32 bits.
    pub xmm_from: [Origin; 8],
    /// Kept apart from the x87 registers, as in the port.
    pub mm: [[u8; 8]; 8],
    pub st: [[u8; 10]; 8],
    pub top: u32,
    /// C0 (0x100), C1 (0x200), C2 (0x400), C3 (0x4000) of the status word.
    pub fcc: u16,
    pub control: u16,
    pub mxcsr: u32,
    pub memory: Memory,
    /// Address of the thread's block, for fs:[...].
    pub teb: u32,
    pub compares: Vec<Compare>,
}

pub const ESP: usize = 4;

impl Machine {
    pub fn new(memory: Memory, teb: u32) -> Machine {
        Machine {
            r: [0; 8], from: [Origin::None; 8], cf: false, pf: false, af: false, zf: false, sf: false, of: false, df: false, id: false,
            xmm: [[0; 16]; 8], xmm_from: [Origin::None; 8], mm: [[0; 8]; 8], st: [[0; 10]; 8], top: 0, fcc: 0, control: 0x27f, mxcsr: 0x1f80, memory, teb, compares: Vec::new(),
        }
    }
    /// Reads a general register of any size; 8- and 16-bit ones are zero-extended.
    pub fn get(&self, r: Register) -> u32 {
        let full = self.r[number(r)];
        match r.size() { 4 => full, 2 => full & 0xffff, _ if high(r) => full >> 8 & 0xff, _ => full & 0xff }
    }
    /// Writes a general register of any size and forgets its origin.
    pub fn set(&mut self, r: Register, v: u32) {
        let n = number(r);
        let old = self.r[n];
        self.r[n] = match r.size() { 4 => v, 2 => old & !0xffff | v & 0xffff, _ if high(r) => old & !0xff00 | (v & 0xff) << 8, _ => old & !0xff | v & 0xff };
        self.from[n] = Origin::None;
    }
    /// Address of the memory operand.
    pub fn address(&self, i: &Instruction) -> u32 {
        let part = |r: Register| if r == Register::None { 0 } else { self.get(r) };
        let a = part(i.memory_base()).wrapping_add(part(i.memory_index()).wrapping_mul(i.memory_index_scale())).wrapping_add(i.memory_displacement32());
        if i.memory_segment() == Register::FS { a.wrapping_add(self.teb) } else { a }
    }
    /// Adds the origins of the address registers to a fault of this instruction.
    pub fn explain<T>(&self, i: &Instruction, r: Run<T>) -> Run<T> {
        let part = |r: Register| if r.is_gpr32() { self.from[number(r)] } else { Origin::None };
        r.map_err(|s| match s {
            Stop::Fault { at, write, via } if via == [Origin::None; 2] => Stop::Fault { at, write, via: [part(i.memory_base()), part(i.memory_index())] },
            s => s,
        })
    }
    /// Reads the memory operand of an instruction.
    pub fn load<const N: usize>(&self, i: &Instruction) -> Run<[u8; N]> {
        self.explain(i, self.memory.read(self.address(i)))
    }
    pub fn store(&mut self, i: &Instruction, data: &[u8]) -> Run<()> {
        let at = self.address(i);
        let r = self.memory.write(at, data);
        self.explain(i, r)
    }
    pub fn push(&mut self, v: u32, from: Origin) -> Run<()> {
        let at = self.r[ESP].wrapping_sub(4);
        self.memory.write32(at, v, from).map_err(|s| match s { Stop::Fault { at, write, .. } => Stop::Fault { at, write, via: [self.from[ESP], Origin::None] }, s => s })?;
        self.r[ESP] = at;
        Ok(())
    }
    pub fn pop(&mut self) -> Run<(u32, Origin)> {
        let at = self.r[ESP];
        let v = self.memory.read32(at).map_err(|s| match s { Stop::Fault { at, write, .. } => Stop::Fault { at, write, via: [self.from[ESP], Origin::None] }, s => s })?;
        self.r[ESP] = at.wrapping_add(4);
        Ok((v, self.memory.origin(at)))
    }
    pub fn st(&self, n: u32) -> [u8; 10] { self.st[((self.top + n) & 7) as usize] }
}

/// Number of the 32-bit register that `r` is or is part of.
pub fn number(r: Register) -> usize { r.full_register32() as usize - Register::EAX as usize }
fn high(r: Register) -> bool { matches!(r, Register::AH | Register::CH | Register::DH | Register::BH) }
/// Whether operand `n` is in memory (string instructions excepted).
pub fn in_memory(i: &Instruction, n: u32) -> bool { i.op_kind(n) == OpKind::Memory }
