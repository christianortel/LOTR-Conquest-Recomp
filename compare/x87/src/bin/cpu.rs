//! Compares `x87::step` with the CPU: `cpu [rounds] [threads]`, run in the folder that holds `generated`.
//!
//! - every x87 encoding (D8-DF with every register and memory form), alone;
//! - the x87 instructions of `generated/conformance.rs`, which come from the game, alone and
//!   in the runs of consecutive ones found there;
//! - random runs of up to 20 of all encodings, with those that change control word, tags or the whole state;
//! - every memory operand where there is no memory, at the end of it, and where it is read-only.
//! Each with random and special operands, tops, precisions, rounding modes, masks and flags. Where `step` stops
//! for an exception that is not masked, the CPU must have raised one there and none before.

use base::{Kind, Machine, Memory, Origin, Region, Stop};
use core::arch::{asm, naked_asm};
use iced_x86::{Decoder, DecoderOptions, Instruction, Mnemonic, OpKind};
use std::cell::Cell;
use std::collections::BTreeMap;
use std::fmt::Write;

/// Every x87 instruction in the game and its video library (`conquest-recompiler scan`).
const GAME: &str = "Fld Fstp Fmul Fadd Fxch Fild Fnstsw Fldz Fmulp Fst Fsub Fld1 Fcomip Faddp Fcomp Fcom Fdiv Fdivrp Fabs Fsubp Fchs Fistp Fsubrp Fcomi Fcompp Fdivp Fldcw Fdivr Fsubr Fnstcw Fucomip Fimul \
    Wait Fsqrt Fucomp Fucompp Fidiv Fiadd Fyl2x Fcos Fptan Fsin Fldlg2 Fprem Fucom Fpatan Fidivr Fprem1 Fscale Fldpi Frndint Fisub Fxam Fisttp Fldenv Fldln2 Fnclex Fnstenv F2xm1 Ffree Ficomp Fnsave Frstor";

#[repr(C, align(16))]
struct Native { fx: [u8; 512], eax: u32, flags: u32, code: u32, data: u32 }

/// Runs `code`, which ends in `ret`, with this state. x87 instructions change no register but ax.
#[unsafe(naked)]
unsafe extern "C" fn native(_n: *mut Native) {
    naked_asm!(
        "push ebx", "push ebp", "push esi", "push edi", "mov ecx, [esp+20]", "fxrstor [ecx]",
        "mov esi, [ecx+524]", "mov edi, esi", "mov ebx, esi", "mov ebp, esi", "mov edx, [ecx+520]", "mov eax, [ecx+512]",
        "push dword ptr [ecx+516]", "popfd", "call edx", "pushfd", "pop dword ptr [ecx+516]", "mov [ecx+512], eax",
        "fxsave [ecx]", "fninit", "cld", "pop edi", "pop esi", "pop ebp", "pop ebx", "ret",
    )
}

/// An exception in the code under test.
#[derive(Clone, Copy, Debug)]
struct Caught { code: u32, write: bool, at: u32, ip: u32 }
thread_local! {
    static INSIDE: Cell<bool> = const { Cell::new(false) };
    static CAUGHT: Cell<Option<Caught>> = const { Cell::new(None) };
}
#[repr(C)]
struct ExceptionRecord { code: u32, flags: u32, next: u32, address: u32, count: u32, info: [u32; 15] }
/// Notes the exception and returns from the code under test, which has nothing on the stack.
unsafe extern "system" fn on_exception(p: *const (*const ExceptionRecord, *mut u32)) -> i32 {
    const EIP: usize = 0xb8 / 4;
    const ESP: usize = 0xc4 / 4;
    if !INSIDE.get() { return 0; }
    unsafe {
        let (r, x) = (&*(*p).0, (*p).1);
        CAUGHT.set(Some(Caught { code: r.code, write: r.info[0] == 1, at: r.info[1], ip: *x.add(EIP) }));
        *x.add(EIP) = *(*x.add(ESP) as *const u32);
        *x.add(ESP) += 4;
    }
    -1
}
unsafe extern "system" {
    fn VirtualAlloc(a: u32, n: usize, t: u32, p: u32) -> u32;
    fn AddVectoredExceptionHandler(first: u32, f: unsafe extern "system" fn(*const (*const ExceptionRecord, *mut u32)) -> i32) -> u32;
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 { self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17; (self.0 >> 16) as u32 }
    fn below(&mut self, n: usize) -> usize { self.next() as usize % n }
    fn wide(&mut self) -> u64 { (self.next() as u64) << 32 | self.next() as u64 }
    fn f64(&mut self) -> f64 {
        const EDGE: [f64; 34] = [
            0.0, -0.0, 1.0, -1.0, 0.5, -0.5, 1.5, 2.5, -2.5, 3.0, 1e6, 3e9, f64::INFINITY, f64::NEG_INFINITY, f64::NAN, -f64::NAN, f64::MAX, f64::MIN_POSITIVE, 5e-324, -5e-324,
            32767.0, 32767.5, -32768.5, 65536.0, 2147483647.0, 2147483647.5, -2147483648.5, 9223372036854775808.0, -9223372036854775808.0, std::f64::consts::PI, std::f64::consts::FRAC_PI_2, 3.4028236692093846e38, 1e-45, 0.29289321881345254,
        ];
        match self.below(6) {
            0 | 1 => EDGE[self.below(EDGE.len())],
            // Signalling NaN, and any bits at all.
            2 => f64::from_bits(if self.below(4) == 0 { 0x7ff0_0000_0000_0001 | (self.next() as u64) << 32 & 0x8007_0000_0000_0000 } else { self.wide() }),
            3 => (self.next() as i32 as f64) / f64::powi(2.0, self.below(40) as i32),
            4 => (self.below(2000) as f64 - 1000.0) / 4.0,
            _ => self.next() as i32 as f64 / 2147483648.0,
        }
    }
    fn f32(&mut self) -> f32 {
        match self.below(6) { 0 => f32::from_bits(self.next()), 1 => f32::from_bits(0x7f80_0001 | self.next() & 0x8020_0000), 2 => f32::from_bits(self.next() & 0x8000_ffff), _ => self.f64() as f32 }
    }
    fn f80(&mut self) -> [u8; 10] {
        let mut b = [0u8; 10];
        let exponent = match self.below(8) {
            // An f64 or f32 widened, as most values in the game are.
            0..=2 => { let v = self.f64(); unsafe { asm!("fld qword ptr [{v}]", "fstp tbyte ptr [{b}]", v = in(reg) &v, b = in(reg) &mut b) }; return b; }
            3 => { let v = self.f32(); unsafe { asm!("fld dword ptr [{v}]", "fstp tbyte ptr [{b}]", v = in(reg) &v, b = in(reg) &mut b) }; return b; }
            4 => [0, 1, 0x7ffe, 0x7fff, 0x3fff, 0x403e, 0x401e, 0x400e, 0x3bcd, 0x43fe, 0x3f69, 0x407e][self.below(12)],
            5 => self.next() & 0x7fff,
            _ => 0x3fff - 70 + self.next() % 140,
        };
        let mantissa = match self.below(5) { 0 => 1 << 63, 1 => (1 << 63) - 1, 2 => u64::MAX, _ => self.wide() };
        // One in eight breaks the rule for the explicit top bit: formats the unit calls unsupported, and pseudo-denormals.
        let mantissa = if self.below(8) == 0 { mantissa } else if exponent == 0 { mantissa & !(1 << 63) } else { mantissa | 1 << 63 };
        b[..8].copy_from_slice(&mantissa.to_le_bytes());
        b[8..].copy_from_slice(&(exponent as u16 | (self.next() as u16 & 1) << 15).to_le_bytes());
        b
    }
    /// Sixteen bytes that hold something useful for every operand size.
    fn operand(&mut self, i: Option<&Instruction>) -> [u8; 16] {
        use iced_x86::MemorySize::*;
        const EDGE: [u64; 12] = [0, 1, u64::MAX, 0x7fff, 0x8000, 0x7fff_ffff, 0x8000_0000, 0xffff_ffff, i64::MAX as u64, 1 << 63, 1 << 53, (1 << 63) + 1];
        let mut b = [0u8; 16];
        match i.map_or([Float32, Float64, Float80, Int64, Unknown][self.below(5)], |i| i.memory_size()) {
            Float32 => b[..4].copy_from_slice(&self.f32().to_le_bytes()),
            Float64 => b[..8].copy_from_slice(&self.f64().to_le_bytes()),
            Float80 => b[..10].copy_from_slice(&self.f80()),
            Int16 | Int32 | Int64 => b[..8].copy_from_slice(&(if self.below(3) == 0 { EDGE[self.below(12)] } else { self.wide() >> self.below(64) }).to_le_bytes()),
            _ => return [self.wide(), self.wide()].map(u64::to_le_bytes).as_flattened().try_into().unwrap(),
        }
        b
    }
    /// A control word with any precision and rounding, and all exceptions masked or only some.
    fn control(&mut self, masked: bool) -> u16 {
        let v = (self.below(4) as u16) << 8 | (self.below(4) as u16) << 10 | 0x7f | if self.below(16) == 0 { 0x1000 } else { 0 };
        if masked { v } else { v & !(self.next() as u16 & 0x3f) }
    }
}

fn in_memory(i: &Instruction) -> bool { i.op_count() > 0 && i.op_kind(0) == OpKind::Memory }
/// The first `n` registers, as bits.
fn full(n: u32) -> u8 { (0xffu16 >> (8 - n)) as u8 }
/// Which registers are in use (bit n: st(n)) after an instruction, as the CPU's tags say. None if they make it a stack
/// fault there, which `step` does not know. `turned`: how many values it has really pushed; `fptan` may push none.
fn tags(i: &Instruction, now: u8, turned: Option<i32>) -> Option<u8> {
    use Mnemonic::*;
    let op = i.mnemonic();
    let other = (0..i.op_count()).filter(|&o| i.op_kind(o) == OpKind::Register && i.op_register(o).is_st()).map(|o| 1u8 << i.op_register(o).number()).max().unwrap_or(1);
    let push = matches!(op, Fld | Fild | Fld1 | Fldz | Fldpi | Fldl2e | Fldl2t | Fldlg2 | Fldln2 | Fptan | Fsincos | Fxtract);
    let needs = match op {
        Fild | Fld1 | Fldz | Fldpi | Fldl2e | Fldl2t | Fldlg2 | Fldln2 | Fnstsw | Fnstcw | Fldcw | Fninit | Fnclex | Fnstenv | Fldenv | Fnsave | Frstor | Fincstp | Fdecstp | Ffree | Fnop | Wait => 0,
        Fld => if in_memory(i) { 0 } else { other },
        Fst | Fstp => 1,
        Fcompp | Fucompp | Fpatan | Fyl2x | Fyl2xp1 | Fprem | Fprem1 | Fscale => 3,
        _ => 1 | other,
    };
    if now & needs != needs || push && now & 0x80 != 0 { return None; }
    let now = if matches!(op, Fst | Fstp) { now | other } else { now };
    Some(match op {
        Fincstp => now.rotate_right(1),
        Fdecstp => now.rotate_left(1),
        Ffree => now & !other,
        Fninit | Fnsave => 0,
        _ => match turned.unwrap_or(-i.fpu_stack_increment_info().increment()) { n @ 0.. => now << n | full(n as u32), n => now >> -n },
    })
}

/// After these the port has the CPU's C1 (crates/cpu/src/x87.rs), after others that change it the old one.
/// The game looks at C1 only after `fxam` and `fprem`.
const WITH_C1: &str = "F2xm1 Fcom Fcomp Fcompp Fcos Ficom Ficomp Fldenv Fninit Fnsave Fprem Fprem1 Fptan Frndint Frstor Fscale Fsin Fsincos Fsqrt Ftst Fucom Fucomp Fucompp Fxam";
/// Whether `step` has the CPU's C1 after this instruction. `before`: whether it had before.
fn has_c1(op: Mnemonic, before: bool) -> bool {
    use Mnemonic::*;
    match op { Fnstsw | Fnstcw | Fldcw | Fnclex | Fnstenv | Wait | Fnop => before, _ => x87::kept(op) & C1 != 0 }
}

struct Case { name: String, bytes: Vec<u8>, code: Vec<Instruction> }
impl Case {
    fn new(name: String, bytes: &[u8]) -> Case {
        Case { name, bytes: bytes.to_vec(), code: Decoder::with_ip(32, bytes, 0x1000, DecoderOptions::NONE).into_iter().collect() }
    }
    /// How many registers may be in use at the start.
    fn depths(&self) -> Vec<u32> { (0..=8).filter(|&n| self.code.iter().try_fold(full(n), |t, i| tags(i, t, None)).is_some()).collect() }
}

fn is_x87(i: &Instruction) -> bool { i.mnemonic() == Mnemonic::Wait || format!("{:?}", i.mnemonic()).starts_with('F') && !matches!(i.mnemonic(), Mnemonic::Femms | Mnemonic::Fxsave | Mnemonic::Fxrstor) }

/// The code of the cases in conformance.rs. That file is Rust, but only its bytes are wanted.
fn conformance(text: &str) -> Vec<(String, Vec<u8>)> {
    text.lines().filter_map(|l| l.strip_prefix("Case { name: \"")).filter_map(|l| {
        let (name, rest) = l.split_once("\", code: &[")?;
        Some((name.to_string(), rest.split_once(']')?.0.split(", ").map(|b| b.parse().ok()).collect::<Option<Vec<u8>>>()?))
    }).collect()
}

/// `stopped`: ended by an exception that is not masked; `late`: by an old one that has just lost its mask.
#[derive(Default)]
struct Tally { runs: u64, instructions: u64, stopped: u64, late: u64, failed: BTreeMap<String, (u64, String)>, used: BTreeMap<Mnemonic, u64> }

/// The state before a case, the same for both. Bit n of `tags`: st(n) is in use.
struct Start { memory: [u8; BUFFER], st: [[u8; 10]; 8], tags: u8, top: u32, control: u16, status: u16, eax: u32, flags: u32 }

struct Bench { code: u32, data: u32, rng: Rng, n: Box<Native>, tally: Tally }
/// Of the buffer the operands lie in the middle; the save area is 108 bytes long.
const BUFFER: usize = 512;
const FLAGS: u32 = 0x8d5;
const C1: u16 = 0x200;
/// What `fnstenv` stores at `at` and `step` does not know: tags, and where code and operand were.
fn places(at: usize) -> impl Iterator<Item = (usize, u32)> { (2..7).map(move |n| (at + n * 4, !0)) }

impl Bench {
    fn new(seed: u64) -> Bench {
        let (code, data) = unsafe { (VirtualAlloc(0, 4096, 0x3000, 0x40), VirtualAlloc(0, 8192, 0x3000, 4)) };
        assert!(code != 0 && data != 0);
        // Across a page border, so that both pages of an operand get copied.
        Bench { code, data: data + 4096 - 24, rng: Rng(seed), n: Box::new(Native { fx: [0; 512], eax: 0, flags: 0, code, data: 0 }), tally: Tally::default() }
    }
    fn empty(&self) -> Machine {
        Machine::new(Memory { regions: vec![Region { start: self.data & !4095, end: (self.data & !4095) + 8192, writable: true }], ..Memory::default() }, 0)
    }
    /// Anything. `masked`: all exceptions are. If not, those of the past are pending only if `pending` allows it.
    fn start(&mut self, tags: u8, masked: bool, pending: bool) -> Start {
        let rng = &mut self.rng;
        let mut memory = [0u8; BUFFER];
        for b in memory.as_chunks_mut::<16>().0 { *b = rng.operand(None); }
        let mut st: [[u8; 10]; 8] = std::array::from_fn(|_| rng.f80());
        if rng.below(4) == 0 {
            // Close to each other, to cancel and to compare equal.
            st[1] = st[0];
            match rng.below(4) { 0 => st[1][0] ^= 1, 1 => st[1][9] ^= 0x80, 2 => st[1][8] ^= 1, _ => {} }
        }
        let control = rng.control(masked);
        let old = if rng.below(2) == 0 { rng.next() as u16 & if pending { 0x7f } else { control & 0x3f | 0x40 } } else { 0 };
        let status = rng.next() as u16 & 0x4700 | old | if old & !control & 0x3f != 0 { 0x8080 } else { 0 };
        Start { memory, st, tags, top: rng.below(8) as u32, control, status, eax: rng.next(), flags: 0x202 | rng.next() & FLAGS }
    }
    /// The interpreter's machine in this state. What is in memory it finds in the real one.
    fn machine(&self, s: &Start) -> Machine {
        unsafe { std::ptr::copy_nonoverlapping(s.memory.as_ptr(), (self.data - 128) as *mut u8, BUFFER) };
        let mut m = self.empty();
        (m.r, m.control) = ([s.eax, 11, 22, self.data, 44, self.data, self.data, self.data], s.control);
        x87::set_status(&mut m, s.status | (s.top as u16) << 11);
        for (k, v) in s.st.iter().enumerate() { m.st[(s.top as usize + k) & 7] = *v; }
        let f = |n: u32| s.flags >> n & 1 != 0;
        (m.cf, m.pf, m.af, m.zf, m.sf, m.of) = (f(0), f(2), f(4), f(6), f(7), f(11));
        m
    }
    /// Runs the code on the CPU with `base` in the address registers. Leaves everything but the memory in `n`.
    fn cpu(&mut self, code: &[u8], s: &Start, base: u32) -> [u8; BUFFER] {
        let start = self.data - 128;
        unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), self.code as *mut u8, code.len());
            *((self.code as usize + code.len()) as *mut u8) = 0xc3;
            std::ptr::copy_nonoverlapping(s.memory.as_ptr(), start as *mut u8, BUFFER);
        }
        let n = &mut *self.n;
        n.fx = [0; 512];
        n.fx[0..2].copy_from_slice(&s.control.to_le_bytes());
        n.fx[2..4].copy_from_slice(&(s.status | (s.top as u16) << 11).to_le_bytes());
        for k in 0..8 { n.fx[4] |= (s.tags >> k & 1) << ((s.top + k) & 7); }
        n.fx[24..28].copy_from_slice(&0x1f80u32.to_le_bytes());
        for (k, v) in s.st.iter().enumerate() { n.fx[32 + k * 16..42 + k * 16].copy_from_slice(v); }
        (n.eax, n.flags, n.code, n.data) = (s.eax, s.flags, self.code, base);
        CAUGHT.set(None);
        INSIDE.set(true);
        unsafe { native(n) };
        INSIDE.set(false);
        unsafe { *(start as *const [u8; BUFFER]) }
    }
    fn status(&self) -> u16 { u16::from_le_bytes([self.n.fx[2], self.n.fx[3]]) }
    /// Compares the machine with what the CPU has left, also registers no longer in use. `exact` and `ax`: bits of the
    /// status word and of eax that count. `apart`: words in the buffer of which some bits do not.
    fn differences(&self, m: &Machine, after: &[u8; BUFFER], exact: u16, ax: u32, apart: &[(usize, u32)]) -> String {
        let (n, mut why) = (&self.n, String::new());
        if let Some(c) = CAUGHT.get() { let _ = write!(why, " the CPU has raised {c:x?}"); }
        let (ours, sw) = (x87::status(m), self.status());
        if (ours ^ sw) & exact != 0 { let _ = write!(why, " status ours {ours:04x} cpu {sw:04x}"); }
        let cw = u16::from_le_bytes([n.fx[0], n.fx[1]]);
        if m.control != cw { let _ = write!(why, " control ours {:04x} cpu {cw:04x}", m.control); }
        if (m.r[0] ^ n.eax) & ax != 0 || m.r[1..] != [11, 22, self.data, 44, self.data, self.data, self.data] { let _ = write!(why, " registers ours {:x?}, eax cpu {:x}", m.r, n.eax); }
        let packed = m.cf as u32 | (m.pf as u32) << 2 | (m.af as u32) << 4 | (m.zf as u32) << 6 | (m.sf as u32) << 7 | (m.of as u32) << 11;
        if packed != n.flags & FLAGS { let _ = write!(why, " flags ours {packed:x} cpu {:x}", n.flags & FLAGS); }
        for k in 0..8 {
            let cpu: [u8; 10] = n.fx[32 + k * 16..42 + k * 16].try_into().unwrap();
            if m.st(k as u32) != cpu { let _ = write!(why, " st{k} ours {:02x?} cpu {cpu:02x?}", m.st(k as u32)); }
        }
        let mut ours: [u8; BUFFER] = std::array::from_fn(|k| m.memory.peek::<1>(self.data - 128 + k as u32)[0]);
        for &(at, not) in apart { for (k, b) in not.to_le_bytes().into_iter().enumerate() { ours[at + k] = ours[at + k] & !b | after[at + k] & b; } }
        if let Some(k) = (0..BUFFER).find(|&k| ours[k] != after[k]) { let k = (k & !3).min(BUFFER - 12); let _ = write!(why, " memory[{}] ours {:02x?} cpu {:02x?}", k as i32 - 128, &ours[k..k + 12], &after[k..k + 12]); }
        why
    }
    fn report(&mut self, name: &str, why: String, code: &[Instruction], s: &Start) {
        if why.is_empty() { return; }
        let shown = code.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("; ");
        let text = format!("{why}\n      {shown}\n      control {:04x} status {:04x} top {} in use {:08b} st0 {:02x?} st1 {:02x?}", s.control, s.status, s.top, s.tags, s.st[0], s.st[1]);
        self.tally.failed.entry(name.to_string()).or_insert((0, text)).0 += 1;
    }

    /// One case, a single instruction or a run that is in the game, again and again.
    fn run(&mut self, case: &Case, rounds: usize) {
        let depths = case.depths();
        if depths.is_empty() { return; }
        let single = case.code.len() == 1;
        let op = case.code[0].mnemonic();
        let place = |i: &Instruction| (128 + i.memory_displacement32() as i32) as usize;
        let apart: Vec<_> = case.code.iter().filter(|i| matches!(i.mnemonic(), Mnemonic::Fnstenv | Mnemonic::Fnsave)).flat_map(|i| places(place(i))).collect();
        for _ in 0..rounds {
            let depth = depths[self.rng.below(depths.len())];
            let masked = !single || self.rng.below(4) != 0;
            let mut s = self.start(full(depth), masked, false);
            for i in case.code.iter().filter(|i| in_memory(i)) { s.memory[place(i)..][..16].copy_from_slice(&self.rng.operand(Some(i))); }
            let mut m = self.machine(&s);
            let result = case.code.iter().try_for_each(|i| x87::step(&mut m, i));
            let after = self.cpu(&case.bytes, &s, self.data);
            let sw = self.status();
            self.tally.runs += 1;
            self.tally.instructions += case.code.len() as u64;
            // An unmasked exception was raised: the interpreter must have stopped, and nothing else counts. `fldcw` and `fldenv` only make one pending.
            let raised = sw & 0x80 != 0 && !matches!(op, Mnemonic::Fldcw | Mnemonic::Fldenv | Mnemonic::Frstor);
            let why = if raised || result.is_err() {
                self.tally.stopped += 1;
                if raised && result == Err(Stop::Unsupported(0x1000)) { String::new() } else { format!(" ended {result:?}, status of the CPU {sw:x}") }
            } else {
                let fresh = case.code.iter().fold(true, |f, i| has_c1(i.mnemonic(), f));
                let mut why = self.differences(&m, &after, if fresh { !0 } else { !C1 }, !0, &apart);
                if single && !fresh && (x87::status(&m) ^ s.status) & C1 != 0 { why += " C1 is neither the CPU's nor the old one"; }
                why
            };
            self.report(&case.name, why, &case.code, &s);
        }
    }

    /// A random run of any instructions. Each is chosen while the interpreter runs, so that the CPU has no stack fault.
    fn wander(&mut self, pool: &[[u8; 3]]) {
        use Mnemonic::*;
        // Places from [esi]: for `fnsave`, control words, operands (from 0 on, they may overlap), for `fnstenv` and `fnstsw`.
        const SAVE: i8 = -128;
        const WORDS: i8 = -20;
        const PLACE: i8 = 96;
        const STATUS: i8 = 124;
        let at = |d: i8| (128 + d as i32) as usize;
        let (kind, depth) = (self.rng.below(10), self.rng.below(9));
        let used = if kind == 0 { self.rng.next() as u8 } else { full(depth as u32) };
        let mut s = self.start(used, kind < 6, kind == 9);
        for k in 0..10 { let w = self.rng.control(k < 7); s.memory[at(WORDS) + 2 * k..][..2].copy_from_slice(&w.to_le_bytes()); }
        let mut m = self.machine(&s);
        let (mut bytes, mut code, mut used) = (Vec::new(), Vec::new(), s.tags);
        // `has_c1` for the unit, and for its copies in ax and at STATUS.
        let (mut fresh, mut ax, mut word) = (true, true, true);
        // Of what is saved: the registers in use then, and whether C1 is the CPU's.
        let (mut place, mut save) = (None, None);
        let mut stopped = None;
        for _ in 0..1 + self.rng.below(20) {
            let mut b = pool[self.rng.below(pool.len())];
            let i = Decoder::with_ip(32, &b, 0x1000 + bytes.len() as u64, DecoderOptions::NONE).decode();
            let op = i.mnemonic();
            if tags(&i, used, None).is_none() || op == Fldenv && place.is_none() || op == Frstor && save.is_none() { continue; }
            if in_memory(&i) {
                b[2] = match op {
                    Fnsave | Frstor => SAVE,
                    Fnstenv | Fldenv => PLACE,
                    Fldcw if self.rng.below(8) != 0 => WORDS + 2 * self.rng.below(10) as i8,
                    Fnstsw if !fresh => STATUS,
                    _ => self.rng.below(PLACE as usize - 9) as i8,
                } as u8;
            }
            let b = &b[..i.len()];
            let i = Decoder::with_ip(32, b, i.ip(), DecoderOptions::NONE).decode();
            let (top, old) = (m.top, used);
            match x87::step(&mut m, &i) {
                Ok(()) => {}
                Err(Stop::Unsupported(ip)) if ip == i.ip32() => { stopped = Some(i); bytes.extend(b); break; }
                Err(e) => return self.report("random run", format!(" ended {e:?} at {i}"), &code, &s),
            }
            bytes.extend(b);
            code.push(i);
            *self.tally.used.entry(op).or_default() += 1;
            let turned = (top.wrapping_sub(m.top).wrapping_add(3) & 7) as i32 - 3;
            used = tags(&i, old, Some(turned)).unwrap_or(0);
            match op {
                Fnstsw if !in_memory(&i) => ax = fresh,
                Fnstsw if b[2] as i8 == STATUS => word = fresh,
                Fnstenv => place = Some((old, fresh)),
                Fnsave => (save, fresh) = (Some((old, fresh)), true),
                Fldenv => (used, fresh) = place.expect("looked at before"),
                Frstor => (used, fresh) = save.expect("looked at before"),
                _ => fresh = has_c1(op, fresh),
            }
        }
        self.tally.runs += 1;
        self.tally.instructions += code.len() as u64;
        let done = code.last().map_or(0, |i: &Instruction| i.next_ip32() as usize - 0x1000);
        let after = self.cpu(&bytes[..done], &s, self.data);
        let mut apart = Vec::new();
        for (d, what) in [(PLACE, place), (SAVE, save)] {
            let Some((_, fresh)) = what else { continue };
            apart.extend(places(at(d)));
            if !fresh { apart.push((at(d) + 4, C1 as u32)); }
        }
        if !word { apart.push((at(STATUS), C1 as u32)); }
        let mut why = self.differences(&m, &after, if fresh { !0 } else { !C1 }, if ax { !0 } else { !(C1 as u32) }, &apart);
        let held = (0..8).fold(0, |t, k| t | (used >> k & 1) << ((m.top + k) & 7));
        if held != self.n.fx[4] { let _ = write!(why, " in use expected {held:08b} cpu {:08b}", self.n.fx[4]); }
        if let (Some(i), true) = (stopped, why.is_empty()) {
            // Now with the instruction that ends it.
            let old = m.fcc & !m.control & 0x3f != 0;
            self.cpu(&bytes, &s, self.data);
            code.push(i);
            let (caught, sw) = (CAUGHT.get(), self.status());
            if old {
                self.tally.late += 1;
                if !caught.is_some_and(|c| (0xc000_008d..=0xc000_0093).contains(&c.code) && c.ip == self.code + done as u32) { let _ = write!(why, " stopped for an old exception, the CPU: {caught:x?}"); }
            } else {
                self.tally.stopped += 1;
                if caught.is_some() || sw & 0x80 == 0 { let _ = write!(why, " stopped, the CPU: {caught:x?}, status {sw:x}"); }
            }
        }
        self.report("random run", why, &code, &s);
    }
}

/// Operands that are not there or read-only: both must fail, as a read or as a write, and leave everything as it was,
/// or neither. `step` names the operand's start, the CPU the first byte missing. Returns the number of tries.
fn faults(cases: &[Case]) -> usize {
    // Usable, nothing, read-only, nothing.
    let pages = unsafe { VirtualAlloc(0, 0x4000, 0x2000, 4) };
    assert!(unsafe { VirtualAlloc(pages, 0x1000, 0x1000, 4) != 0 && VirtualAlloc(pages + 0x2000, 0x1000, 0x1000, 2) != 0 });
    let mut b = Bench::new(1);
    let mut count = 0;
    for case in cases.iter().filter(|c| c.code.len() == 1 && in_memory(&c.code[0])) {
        let i = &case.code[0];
        let size = i.memory_size().size() as u32;
        for at in [0x10, pages + 0x1040, pages + 0xfff, pages + 0x1000 - size / 2, pages + 0x1000 - size, pages + 0x2040, pages + 0x2fff, pages + 0x3000 - size] {
            let s = b.start(1, true, false);
            let mut m = b.machine(&s);
            m.memory.regions = vec![Region { start: pages, end: pages + 0x1000, writable: true }, Region { start: pages + 0x2000, end: pages + 0x3000, writable: false }];
            (m.r[6], m.from[6]) = (at.wrapping_sub(i.memory_displacement32()), Origin::Register(6));
            let state = |m: &Machine| (m.st, m.top, m.fcc, m.control, m.r, m.memory.pages.len());
            let (before, base) = (state(&m), m.r[6]);
            let ours = x87::step(&mut m, i);
            b.cpu(&case.bytes, &s, base);
            let same = match (ours, CAUGHT.get()) {
                (Ok(()), None) => true,
                (Err(Stop::Fault { at: a, write, via }), Some(c)) => (a, c.code, write) == (at, 0xc000_0005, c.write) && c.at.wrapping_sub(a) < size && via == [Origin::Register(6), Origin::None] && state(&m) == before,
                _ => false,
            };
            assert!(same, "{i} at {at:x}: {ours:x?}, the CPU: {:x?}", CAUGHT.get());
            count += 1;
        }
    }
    count
}

/// What the CPU cannot tell: origins, recorded comparisons, what is as in the port, and that the unit is left alone.
fn checks(b: &Bench) {
    let one = |v: f64| { let mut r = [0u8; 10]; unsafe { asm!("fld qword ptr [{v}]", "fstp tbyte ptr [{r}]", v = in(reg) &v, r = in(reg) &mut r) }; r };
    let run = |m: &mut Machine, code: &[u8]| Decoder::with_ip(32, code, 0x1000, DecoderOptions::NONE).into_iter().for_each(|i| x87::step(m, &i).unwrap());
    let d = b.data;
    // [esi]: 1.5 and 2.5 as f32, 0.1 and 7.0 as f64, 9 as an integer.
    unsafe { (d as *mut [f32; 2]).write_unaligned([1.5, 2.5]); ((d + 8) as *mut [f64; 2]).write_unaligned([0.1, 7.0]); ((d + 24) as *mut u32).write_unaligned(9); }
    let fresh = |writable: bool| { let mut m = b.empty(); m.r[6] = d; m.memory.regions[0].writable = writable; m };
    let (f, g, v, result, none) = (Origin::Memory(d), Origin::Memory(d + 4), Origin::Memory(d + 8), Origin::Result(3, 16), Origin::None);

    // Where st(0) comes from after each of these: moves keep that, everything else ends it.
    for (code, from) in [
        (&[0xd9, 0x06][..], (f, 4)),                                                     // fld dword [esi]
        (&[0xd9, 0x06, 0xd9, 0x5e, 32, 0xd9, 0x46, 32], (f, 4)),                         // the same, fstp dword [esi+32], fld dword [esi+32]
        (&[0xdd, 0x46, 8, 0xdd, 0x5e, 32, 0xdd, 0x46, 32], (v, 8)),                      // fld qword [esi+8], fstp qword [esi+32], fld qword [esi+32]
        (&[0xd9, 0x06, 0xdd, 0xd3, 0xd9, 0xc3], (f, 4)),                                 // ..., fst st(3), fld st(3)
        (&[0xd9, 0x06, 0xdd, 0x46, 8, 0xdd, 0xd9], (v, 8)),                              // ..., fld qword [esi+8], fstp st(1)
        (&[0xd9, 0x06, 0xdd, 0x46, 8, 0xd9, 0xc9], (f, 4)),                              // ..., fxch
        (&[0xd9, 0x06, 0xdd, 0x46, 8, 0xd9, 0xc9, 0xd9, 0xc9], (v, 8)),                  // ..., fxch, fxch
        (&[0xd9, 0x46, 4, 0xd9, 0x5e, 32, 0xd9, 0x06, 0xd9, 0x5e, 36, 0xdd, 0x46, 32], (none, 0)), // two f32 as an f64
        (&[0xdd, 0x46, 8, 0xd9, 0x5e, 32, 0xd9, 0x46, 32], (none, 0)),                   // an f64 stored as an f32
        (&[0xd9, 0x06, 0xdd, 0x5e, 32, 0xd9, 0x46, 32], (none, 0)),                      // an f32 stored as an f64, half of it
        (&[0xdb, 0x46, 24], (none, 0)),                                                  // fild dword [esi+24]
        (&[0xd9, 0x06, 0xdd, 0xd8, 0xd9, 0xe8], (none, 0)),                              // ..., fstp st(0), fld1
        (&[0xd9, 0x06, 0xd8, 0xc0], (none, 0)),                                          // ..., fadd st, st(0)
        (&[0xd9, 0x06, 0xd9, 0xe0], (none, 0)),                                          // ..., fchs
        (&[0xd9, 0x06, 0xdd, 0x76, 64, 0xdd, 0x66, 64], (none, 0)),                      // ..., fnsave [esi+64], frstor [esi+64]
    ] { let mut m = fresh(true); run(&mut m, code); assert!(x87::origin(&m, 0) == from, "{code:02x?}: {:x?}", x87::origin(&m, 0)); }

    // Comparisons, each the last instruction: size, and value and origin of both sides. Of [esi] only what can be
    // written counts (`true`); st(1) is 0.75, an f64 or f32 from a call.
    let (s, l) = (|v: f32, from: Origin| (v.to_bits() as u64, from), |v: f64, from: Origin| (v.to_bits(), from));
    for (writable, size, code, a, b) in [
        (true, 4, &[0xd9, 0x06, 0xd8, 0x56, 4][..], s(1.5, f), s(2.5, g)),               // fld dword [esi], fcom dword [esi+4]
        (true, 8, &[0xd9, 0x06, 0xdc, 0x5e, 8], l(1.5, none), l(0.1, v)),                // ..., fcomp qword [esi+8]
        (true, 4, &[0xd9, 0x06, 0xde, 0x56, 24], s(1.5, f), s(9.0, none)),               // ..., ficom word [esi+24]
        (true, 8, &[0xdd, 0x46, 8, 0xda, 0x5e, 24], l(0.1, v), l(9.0, none)),            // fld qword [esi+8], ficomp dword [esi+24]
        (true, 8, &[0xdd, 0x46, 8, 0xd9, 0xe4], l(0.1, v), l(0.0, none)),                // ..., ftst
        (true, 8, &[0xdd, 0x46, 8, 0xdd, 0xe1], l(0.1, v), l(0.75, result)),             // ..., fucom st(1)
        (true, 8, &[0xd9, 0x06, 0xdf, 0xe9], l(1.5, none), l(0.75, result)),             // fld dword [esi], fucomip st, st(1)
        (true, 4, &[0xd9, 0x06, 0xd9, 0xee, 0xde, 0xd9], s(0.0, none), s(1.5, f)),       // ..., fldz, fcompp
        // What cannot be changed does not decide about the size, wherever it is.
        (false, 4, &[0xd9, 0xee, 0xd8, 0x16], s(0.0, none), s(1.5, f)),                 // fldz, fcom dword [esi]
        (false, 8, &[0xd9, 0xc0, 0xd8, 0x16], l(0.75, result), l(1.5, none)),            // fld st(0), fcom dword [esi]
        (false, 8, &[0xd9, 0x06, 0xdf, 0xf1], l(1.5, none), l(0.75, result)),            // fld dword [esi], fcomip st, st(1)
        (false, 8, &[0xd9, 0x06, 0xdc, 0x56, 8], l(1.5, none), l(0.1, v)),               // fld dword [esi], fcom qword [esi+8]
    ] {
        let mut m = fresh(writable);
        m.st = [one(0.75); 8];
        x87::mark(&mut m, 0, result, 8);
        run(&mut m, code);
        let c = m.compares.pop().expect("a comparison");
        assert!((c.kind, c.size, c.a, c.b) == (Kind::Float, size, a, b) && c.at > 0x1000 && m.compares.is_empty(), "{code:02x?}: {c:x?}");
    }
    let mut m = fresh(false);
    m.st = [one(0.75); 8];
    x87::mark(&mut m, 0, result, 4);
    run(&mut m, &[0xdc, 0x56, 8]); // fcom qword [esi+8]
    let c = m.compares.pop().expect("a comparison");
    assert!((c.size, c.a, c.b) == (4, s(0.75, result), s(0.1, none)), "{c:x?}");

    // `fnstenv` as in the port: tags of an empty unit, and no places.
    let mut m = fresh(true);
    run(&mut m, &[0xd9, 0xe8, 0xd9, 0x76, 64]); // fld1, fnstenv [esi+64]
    assert_eq!([0, 1, 2, 3, 4, 5, 6].map(|n| u32::from_le_bytes(m.memory.peek(d + 64 + n * 4))), [0xffff_027f, 0xffff_3800, !0, 0, 0, 0, 0xffff_0000]);

    // The real unit keeps the control word and flags of whoever had it before.
    let environment = || { let mut v = [0u32; 7]; unsafe { asm!("fnstenv [{v}]", "fldenv [{v}]", v = in(reg) &mut v) }; (v[0] as u16, v[1] as u16, v[2] as u16) };
    let word = 0x0a7fu16;
    unsafe { asm!("fninit", "fldcw word ptr [{c}]", "fld1", "fldpi", "fdivp st(1), st", "fstp st(0)", c = in(reg) &word) };
    let before = environment();
    // fsqrt, fadd qword [esi+8], fptan, fistp qword [esi+64], fprem1, fcom dword [esi]
    run(&mut m, &[0xd9, 0xfa, 0xdc, 0x46, 8, 0xd9, 0xf2, 0xdf, 0x7e, 64, 0xd9, 0xf5, 0xd8, 0x16]);
    // One that is not masked, too: 0 / 0.
    (m.control, m.fcc, m.st) = (0x37e, 0, [[0; 10]; 8]);
    assert_eq!(x87::step(&mut m, &Decoder::with_ip(32, &[0xd8, 0xf1], 0x1000, DecoderOptions::NONE).decode()), Err(Stop::Unsupported(0x1000)));
    assert_eq!(before, environment());
    assert!(before.0 == word && before.1 & 0x20 != 0 && before.2 == 0xffff);
    unsafe { asm!("fninit") };
}

fn main() {
    let number = |n: usize, d: usize| std::env::args().nth(n).and_then(|s| s.parse().ok()).unwrap_or(d);
    let (rounds, threads) = (number(1, 2000), number(2, 8).clamp(1, 8));
    unsafe { AddVectoredExceptionHandler(1, on_exception) };
    // ---- every encoding, with [esi+16] for memory ----
    let mut cases = Vec::new();
    let (mut handled, mut refused) = (std::collections::BTreeSet::new(), std::collections::BTreeSet::new());
    let probe = Bench::new(1);
    for (a, b) in (0xd8..=0xdfu8).flat_map(|a| (0..=0xffu8).map(move |b| (a, b))).chain([(0x9b, 0x90)]) {
        let memory = b < 0xc0;
        if memory && b & 0xc7 != 0x46 && a != 0x9b { continue; }
        let bytes = if a == 0x9b { vec![a] } else if memory { vec![a, b, 16] } else { vec![a, b] };
        let case = Case::new(format!("{:02x?}", bytes), &bytes);
        let i = case.code[0];
        if i.is_invalid() { continue; }
        // Whether `step` knows it.
        let mut m = probe.empty();
        (m.r[6], m.st) = (probe.data, [[0; 10]; 8]);
        if matches!(x87::step(&mut m, &i), Err(Stop::Unsupported(_))) { refused.insert(format!("{:?}", i.mnemonic())); continue; }
        handled.insert(format!("{:?}", i.mnemonic()));
        cases.push(case);
    }
    let missing: Vec<&str> = GAME.split_whitespace().filter(|m| !handled.contains(*m)).collect();
    println!("{} encodings of {} instructions handled; refused: {refused:?}", cases.len(), handled.len());
    println!("of the {} x87 instructions in the game not handled: {missing:?}", GAME.split_whitespace().count());
    let with: std::collections::BTreeSet<String> = cases.iter().map(|c| c.code[0].mnemonic()).filter(|&op| x87::kept(op) & C1 != 0).map(|op| format!("{op:?}")).collect();
    assert!(with.iter().map(|s| s.as_str()).eq(WITH_C1.split_whitespace()), "C1 is not taken over where the port does: {with:?}");
    checks(&probe);
    println!("origins, comparisons and the unit's own state: right; {} tries of operands that are missing or read-only: as on the CPU", faults(&cases));
    // `wait` has one byte, the forms in memory three.
    let pool: Vec<[u8; 3]> = cases.iter().map(|c| std::array::from_fn(|k| c.bytes.get(k).copied().unwrap_or(0x90))).collect();
    // ---- the game's own ----
    let text = std::fs::read_to_string("generated/conformance.rs").or_else(|_| std::fs::read_to_string("../generated/conformance.rs")).unwrap_or_default();
    let (mut own, mut runs) = (0, 0);
    let mut seen = std::collections::HashSet::new();
    for (name, bytes) in conformance(&text) {
        let all = Case::new(name.clone(), &bytes);
        // Maximal runs of x87 instructions; those from sequences use one of four base registers, which are all equal here.
        for part in all.code.chunk_by(|a, b| is_x87(a) && is_x87(b)) {
            if !is_x87(&part[0]) { continue; }
            let (from, to) = (part[0].ip32() as usize - 0x1000, part[part.len() - 1].next_ip32() as usize - 0x1000);
            if !seen.insert(bytes[from..to].to_vec()) { continue; }
            if part.len() == 1 { own += 1 } else { runs += 1 }
            cases.push(Case::new(name.clone(), &bytes[from..to]));
        }
    }
    if text.is_empty() { println!("generated/conformance.rs is not there"); }
    println!("{own} single instructions and {runs} runs of {} cases in generated/conformance.rs", conformance(&text).len());
    let skipped: Vec<_> = cases.iter().filter(|c| c.depths().is_empty()).map(|c| c.code.iter().map(|i| i.to_string()).collect::<Vec<_>>().join("; ")).collect();
    println!("{} of these cannot run without a stack fault: {}", skipped.len(), skipped.join(" | "));

    let share = |k: usize| {
        let mut b = Bench::new(0x9e37_79b9_7f4a_7c15u64.wrapping_mul(k as u64 * 2 + 1));
        for case in cases.iter().skip(k).step_by(threads) { b.run(case, rounds); }
        for _ in 0..rounds * 4000 / threads { b.wander(&pool); }
        b.tally
    };
    let started = std::time::Instant::now();
    let tallies: Vec<Tally> = std::thread::scope(|s| { let share = &share; let jobs: Vec<_> = (0..threads).map(|k| s.spawn(move || share(k))).collect(); jobs.into_iter().map(|j| j.join().unwrap()).collect() });
    let mut all = Tally::default();
    for t in tallies {
        (all.runs, all.instructions, all.stopped, all.late) = (all.runs + t.runs, all.instructions + t.instructions, all.stopped + t.stopped, all.late + t.late);
        for (k, (n, w)) in t.failed { all.failed.entry(k).or_insert((0, w)).0 += n; }
        for (k, v) in t.used { *all.used.entry(k).or_default() += v; }
    }
    for (name, (n, why)) in all.failed.iter().take(40) { println!("FAIL {name}: {n} times\n     {why}"); }
    let rare = all.used.iter().min_by_key(|u| u.1).map(|(k, n)| format!("{n} times {k:?}"));
    println!("random runs use {} instructions, each at least {}", all.used.len(), rare.unwrap_or_default());
    println!("{} runs of {} instructions compared with the CPU, {} ended by an unmasked exception on both sides, {} by an old one, {} cases differ, {:.1} s", all.runs, all.instructions, all.stopped, all.late, all.failed.len(), started.elapsed().as_secs_f32());
    std::process::exit((!all.failed.is_empty() || !missing.is_empty() || text.is_empty()) as i32);
}
