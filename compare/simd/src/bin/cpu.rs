//! Compares `simd::step` with the real CPU: every MMX, SSE and SSE2 encoding of
//! 32-bit code with random values and at the ends of memory, the instructions of
//! the game that `conformance` uses and, given the folder `conquest-recompiler
//! compare` writes, every different encoding in the game's functions. Registers,
//! flags, mxcsr and memory must be equal to the last bit, and the CPU must raise
//! an exception exactly where `step` stops or counts an unaligned operand.
//!
//! cpu [rounds for each encoding, by default 2000; for one of the game less] [conformance.rs] [folder]
//! cpu list: prints the instructions known

use base::{Compare, Kind, Machine, Memory, Origin, Region, Run, Stop, number};
use iced_x86::*;
use std::arch::naked_asm;
use std::collections::BTreeSet;
use std::sync::atomic::Ordering::Relaxed;

#[repr(C, align(16))]
struct Native { gpr: [u32; 8], eflags: u32, host_esp: u32, host_mxcsr: u32, pad: u32, fx: [u8; 512] }

#[unsafe(no_mangle)] static mut T_STATE: u32 = 0;
#[unsafe(no_mangle)] static mut T_EAX: u32 = 0;
#[unsafe(no_mangle)] static mut T_CODE: u32 = 0;
#[unsafe(no_mangle)] static mut T_BACK: u32 = 0;
/// Whether test code is running, and the exception it raised: code, 1 for a write, address.
static mut ACTIVE: bool = false;
static mut RAISED: [u32; 3] = [0; 3];
/// What a general protection exception looks like.
const GENERAL: [u32; 3] = [0xc000_0005, 0, !0];

#[unsafe(naked)]
unsafe extern "C" fn run_native(_s: *mut Native) {
    naked_asm!(
        "pushad", "pushfd", "mov eax, [esp+40]", "mov [_T_STATE], eax", "mov [eax+36], esp", "stmxcsr [eax+40]",
        "lea ecx, [2f]", "mov [_T_BACK], ecx",
        "fxrstor [eax+48]", "push dword ptr [eax+32]", "popfd",
        "mov ecx, [eax+4]", "mov edx, [eax+8]", "mov ebx, [eax+12]", "mov esp, [eax+16]", "mov ebp, [eax+20]", "mov esi, [eax+24]", "mov edi, [eax+28]",
        "mov eax, [eax]", "jmp dword ptr [_T_CODE]",
        "2:", "mov [_T_EAX], eax", "mov eax, [_T_STATE]",
        "mov [eax+4], ecx", "mov [eax+8], edx", "mov [eax+12], ebx", "mov [eax+16], esp", "mov [eax+20], ebp", "mov [eax+24], esi", "mov [eax+28], edi",
        "mov esp, [eax+36]", "pushfd", "pop dword ptr [eax+32]", "mov ecx, [_T_EAX]", "mov [eax], ecx",
        "fxsave [eax+48]", "ldmxcsr [eax+40]", "fninit", "cld", "popfd", "popad", "ret",
    )
}

unsafe extern "system" {
    fn VirtualAlloc(a: *mut u8, n: usize, t: u32, p: u32) -> *mut u8;
    fn VirtualProtect(a: *mut u8, n: usize, p: u32, old: *mut u32) -> i32;
    fn AddVectoredExceptionHandler(first: u32, f: unsafe extern "system" fn(*const [u32; 2]) -> i32) -> *mut u8;
}
/// Leaves the test code where it raised an exception.
unsafe extern "system" fn caught(p: *const [u32; 2]) -> i32 {
    unsafe {
        if !ACTIVE { return 0; }
        ACTIVE = false;
        let [record, context] = *p;
        let record = record as *const u32;
        RAISED = [*record, *record.add(5), *record.add(6)];
        *((context + 0xb8) as *mut u32) = T_BACK; // eip
    }
    -1
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn below(&mut self, n: u32) -> u32 { self.next() % n }
    fn of<T: Copy>(&mut self, all: &[T]) -> T { all[self.next() as usize % all.len()] }
    fn int(&mut self) -> u32 {
        const EDGE: [u32; 20] = [0, 1, 2, !0, !0 - 1, 0x8000_0000, 0x8000_0001, 0x7fff_ffff, 0x80, 0x7f, 0xff, 0x8000, 0x7fff, 0xffff, 0x7fff_8000, 0x8000_7fff, 0x7f80_8000, 0x8080_7f7f, 0x00ff_ff00, 0x8000_8000];
        match self.below(4) { 0 => self.of(&EDGE), 1 => self.below(1024), _ => self.next() }
    }
    fn f32(&mut self) -> u32 {
        const EDGE: [u32; 24] = [
            0, 0x8000_0000, 0x3f80_0000, 0xbf80_0000, 0x7f80_0000, 0xff80_0000, // 0 1 infinity
            0x7fc0_0000, 0xffc0_0000, 0x7fc1_2345, 0xffd4_3210, 0x7f80_0001, 0xffa0_0123, // NaNs, the last two signalling
            1, 0x8000_0001, 0x007f_ffff, 0x0040_0000, 0x0080_0000, 0x7f7f_ffff, // denormals, smallest and largest normal
            0x4f00_0000, 0xcf00_0000, 0x4eff_ffff, 0xcf00_0001, 0x3f00_0000, 0x3eff_ffff, // 2^31, a half
        ];
        match self.below(6) {
            0 | 1 => self.of(&EDGE),
            2 => (self.below(4000) as f32 / 2.0 - 1000.0).to_bits(),
            3 => ((self.next() as i32 as f64 / f64::powi(2.0, self.below(40) as i32)) as f32).to_bits(),
            4 => self.next() & 0x807f_ffff | (0x7f - 4 + self.below(8)) << 23,
            _ => self.next(),
        }
    }
    fn f64(&mut self) -> u64 {
        const EDGE: [f64; 24] = [
            0.0, -0.0, 1.0, -1.0, f64::INFINITY, f64::NEG_INFINITY, 5e-324, -5e-324, 2.2250738585072011e-308, f64::MIN_POSITIVE, f64::MAX, f64::MIN,
            2147483647.0, 2147483647.5, 2147483648.0, -2147483648.0, -2147483648.5, -2147483649.0, 0.5, 1.5, 2.5, 3.402823669e38, 1.2e-38, 1e-45,
        ];
        const NAN: [u64; 4] = [0x7ff8_0000_0000_0000, 0xfff8_1234_5678_9abc, 0x7ff0_0000_0000_0001, 0xfff4_0000_0000_4321];
        match self.below(8) {
            0 | 1 => self.of(&EDGE).to_bits(),
            2 => self.of(&NAN),
            3 => (self.next() as i32 as f64 / 2.0).to_bits(),
            4 => (self.next() as i32 as f64 / f64::powi(2.0, self.below(40) as i32)).to_bits(),
            5 => (f32::from_bits(self.f32()) as f64).to_bits(),
            6 => (self.next() as u64) << 32 & 0x800f_ffff_0000_0000 | self.next() as u64 | (0x3ff - 160 + self.below(320) as u64) << 52,
            _ => (self.next() as u64) << 32 | self.next() as u64,
        }
    }
    /// Shift counts, up to and beyond every width.
    fn count(&mut self) -> u32 { if self.below(2) == 0 { self.of(&[0, 1, 7, 8, 15, 16, 17, 31, 32, 33, 63, 64, 65, 255]) } else { self.below(140) } }
    fn lanes(&mut self) -> [u8; 16] {
        let two = |a: u64, b: u64| (a as u128 | (b as u128) << 64).to_le_bytes();
        let four = |v: [u32; 4]| two(v[0] as u64 | (v[1] as u64) << 32, v[2] as u64 | (v[3] as u64) << 32);
        match self.below(8) {
            0..=2 => four(std::array::from_fn(|_| self.f32())),
            3..=5 => two(self.f64(), self.f64()),
            // Shift counts, rarely of more than 32 bits.
            6 if self.below(2) == 0 => two(self.count() as u64 | if self.below(8) == 0 { 1 << (32 + self.below(32)) } else { 0 }, self.next() as u64),
            _ => four(std::array::from_fn(|_| self.int())),
        }
    }
}

const FLAGS: u32 = 0x8d5;
const NAMES: [&str; 8] = ["eax", "ecx", "edx", "ebx", "esp", "ebp", "esi", "edi"];

/// Registers before or after a run.
#[derive(Clone, PartialEq)]
struct State { gpr: [u32; 8], xmm: [[u8; 16]; 8], mm: [[u8; 8]; 8], mxcsr: u32, flags: u32 }

impl State {
    /// Mostly with all exceptions masked; any rounding, any flags raised before, flushing and denormals as zero at times.
    fn random(rng: &mut Rng, esp: u32) -> State {
        let mut gpr = std::array::from_fn(|_| if rng.below(2) == 0 { rng.f32() } else { rng.int() });
        gpr[4] = esp;
        let mut xmm: [[u8; 16]; 8] = std::array::from_fn(|_| rng.lanes());
        if rng.below(4) == 0 { xmm[rng.below(8) as usize] = xmm[rng.below(8) as usize]; }
        let mut mxcsr = rng.next() & 0x603f | 0x1f80;
        if rng.below(4) == 0 { mxcsr |= rng.next() & 0x8040; }
        if rng.below(16) == 0 { mxcsr &= !(rng.next() & 0x1f80); }
        State { gpr, xmm, mm: std::array::from_fn(|_| rng.lanes()[..8].try_into().unwrap()), mxcsr, flags: rng.next() & FLAGS }
    }
    fn machine(&self, regions: Vec<Region>) -> Machine {
        let mut m = Machine::new(Memory { regions, ..Default::default() }, 0);
        (m.r, m.xmm, m.mm, m.mxcsr) = (self.gpr, self.xmm, self.mm, self.mxcsr);
        let flag = |n: u32| self.flags >> n & 1 != 0;
        (m.cf, m.pf, m.af, m.zf, m.sf, m.of) = (flag(0), flag(2), flag(4), flag(6), flag(7), flag(11));
        (m.from, m.xmm_from) = (std::array::from_fn(|n| Origin::Register(n as u8)), std::array::from_fn(|n| Origin::Xmm(n as u8)));
        m
    }
    fn of(m: &Machine) -> State {
        let flags = m.cf as u32 | (m.pf as u32) << 2 | (m.af as u32) << 4 | (m.zf as u32) << 6 | (m.sf as u32) << 7 | (m.of as u32) << 11;
        State { gpr: m.r, xmm: m.xmm, mm: m.mm, mxcsr: m.mxcsr, flags }
    }
    /// Runs `code` on the CPU, at address `place`: what is left, and the exception if there was one.
    fn cpu(&self, place: u32, code: &[u8]) -> (State, [u32; 3]) {
        let mut n = Native { gpr: self.gpr, eflags: 0x202 | self.flags, host_esp: 0, host_mxcsr: 0, pad: 0, fx: [0; 512] };
        n.fx[0..2].copy_from_slice(&0x27fu16.to_le_bytes());
        n.fx[4] = 0xff;
        n.fx[24..28].copy_from_slice(&self.mxcsr.to_le_bytes());
        for k in 0..8 {
            n.fx[32 + k * 16..40 + k * 16].copy_from_slice(&self.mm[k]);
            n.fx[40 + k * 16..42 + k * 16].copy_from_slice(&[0xff, 0xff]);
            n.fx[160 + k * 16..176 + k * 16].copy_from_slice(&self.xmm[k]);
        }
        let raised = unsafe {
            std::ptr::copy_nonoverlapping(code.as_ptr(), place as *mut u8, code.len());
            // jmp dword ptr [T_BACK]
            let tail = place + code.len() as u32;
            (tail as *mut [u8; 2]).write_volatile([0xff, 0x25]);
            ((tail + 2) as *mut u32).write_unaligned(&raw const T_BACK as u32);
            T_CODE = place;
            RAISED = [0; 3];
            ACTIVE = true;
            run_native(&mut n);
            ACTIVE = false;
            RAISED
        };
        let part = |at: usize| n.fx[at..at + 16].try_into().unwrap();
        (State {
            gpr: n.gpr, xmm: std::array::from_fn(|k| part(160 + k * 16)), mm: std::array::from_fn(|k| part(32 + k * 16)[..8].try_into().unwrap()),
            mxcsr: u32::from_le_bytes(part(24)[..4].try_into().unwrap()), flags: n.eflags & FLAGS,
        }, raised)
    }
    fn differences(&self, cpu: &State) -> String {
        let mut why = String::new();
        let mut differ = |what: &str, ours: u128, cpu: u128| if ours != cpu { why += &format!(" {what} ours {ours:x} cpu {cpu:x}"); };
        for k in 0..8 {
            differ(NAMES[k], self.gpr[k] as u128, cpu.gpr[k] as u128);
            differ(&format!("xmm{k}"), u128::from_le_bytes(self.xmm[k]), u128::from_le_bytes(cpu.xmm[k]));
            differ(&format!("mm{k}"), u64::from_le_bytes(self.mm[k]) as u128, u64::from_le_bytes(cpu.mm[k]) as u128);
        }
        differ("flags", self.flags as u128, cpu.flags as u128);
        differ("mxcsr", self.mxcsr as u128, cpu.mxcsr as u128);
        why
    }
}

/// Whether the CPU ended a run as `step` did.
fn same_end(end: Run<()>, unaligned: bool, raised: [u32; 3]) -> bool {
    // What `step` lets pass comes before everything after it, also in the same instruction.
    if unaligned { return raised == GENERAL; }
    match end {
        Ok(()) => raised[0] == 0,
        Err(Stop::Fault { at: 0xffff_ffff, write: false, .. }) => raised == GENERAL,
        // `at` is where the operand starts, the CPU names a byte that is missing. Of an operand that is unaligned, too, it says that first.
        Err(Stop::Fault { at, write, .. }) => raised[0] == 0xc000_0005 && (at % 16 != 0 && raised == GENERAL || raised[1] == write as u32 && raised[2].wrapping_sub(at) < 16),
        Err(Stop::Unsupported(_)) => matches!(raised[0], 0xc000_02b4 | 0xc000_02b5),
        Err(_) => false,
    }
}

fn word(b: &[u8]) -> u32 { u32::from_le_bytes(b[..4].try_into().unwrap()) }
/// Origins that are wrong because another value was there at the start.
fn lies(m: &Machine, s: &State, start: u32, before: &[u8]) -> String {
    let mut why = String::new();
    let mut check = |what: String, from: Origin, v: u32| {
        let old = match from { Origin::Register(n) => s.gpr[n as usize], Origin::Xmm(n) => word(&s.xmm[n as usize]), Origin::Memory(at) => word(&before[(at - start) as usize..]), _ => return };
        if old != v { why += &format!(" {what} is {v:x} but {from:x?} was {old:x}"); }
    };
    for n in 0..8 {
        check(NAMES[n].into(), m.from[n], m.r[n]);
        check(format!("xmm{n}"), m.xmm_from[n], word(&m.xmm[n]));
    }
    for (&at, &from) in m.memory.stored.iter().filter(|s| *s.1 != Origin::None) { check(format!("[{at:x}]"), from, u32::from_le_bytes(m.memory.peek(at))); }
    why
}

/// Makes the memory operand of `i` lie at `at`, by a register or, without a base register, by the displacement in `code`.
fn aim(code: &mut [u8], i: &Instruction, gpr: &mut [u32; 8], at: u32) {
    if i.op0_kind() == OpKind::MemorySegEDI { gpr[7] = at; }
    if (0..i.op_count()).all(|n| i.op_kind(n) != OpKind::Memory) { return; }
    let (base, index, scale) = (i.memory_base(), i.memory_index(), i.memory_index_scale());
    // The stack pointer has to stay in its memory.
    if base == Register::ESP && index != Register::None { gpr[number(index)] &= 0xff; }
    let rest = at.wrapping_sub(if index == Register::None || index == base { 0 } else { gpr[number(index)].wrapping_mul(scale) });
    if base == Register::None {
        let n = { let mut d = Decoder::with_ip(32, code, 0, DecoderOptions::NONE); let i = d.decode(); d.get_constant_offsets(&i).displacement_offset() };
        return code[n..n + 4].copy_from_slice(&rest.to_le_bytes());
    }
    let rest = rest.wrapping_sub(i.memory_displacement32());
    // Counted twice, a register must be a half (perhaps one byte further), a third, a fifth or a ninth.
    gpr[number(base)] = if index != base { rest } else if scale == 1 { rest.div_ceil(2) } else {
        let inverse = (0..5).fold(1u32, |x, _| x.wrapping_mul(2u32.wrapping_sub(x.wrapping_mul(scale + 1))));
        rest.wrapping_mul(inverse)
    };
}

fn decode(code: &[u8]) -> Vec<Instruction> { Decoder::with_ip(32, code, 0x40_1000, DecoderOptions::NONE).iter().collect() }

const WINDOW: u32 = 512;
/// `code`, one page. `window`: memory for the runs, across the end of a page, with plenty on both sides, because the
/// system puts something on the stack when an exception is raised. `ends`: two pages that can be written and one that
/// can only be read, with nothing before and after them.
struct Bench { rng: Rng, code: u32, window: u32, ends: u32, runs: u64, unaligned: u64, stopped: u64, failed: u32 }

impl Bench {
    /// Runs `code` on both sides and says what is not the same. Only `start..start + size` can be written.
    fn both(&mut self, code: &[u8], decoded: &[Instruction], s: &State, regions: Vec<Region>, start: u32, size: u32) -> Result<(), String> {
        let real = || unsafe { std::slice::from_raw_parts(start as *const u8, size as usize) }.to_vec();
        let before = real();
        let mut m = s.machine(regions);
        let counted = simd::UNALIGNED.load(Relaxed);
        let end = decoded.iter().try_for_each(|i| simd::step(&mut m, i));
        let unaligned = simd::UNALIGNED.load(Relaxed) != counted;
        let ours: Vec<u8> = (start..start + size).step_by(16).flat_map(|at| m.memory.peek::<16>(at)).collect();
        let (cpu, raised) = s.cpu(self.code, code);
        self.runs += 1;
        self.unaligned += unaligned as u64;
        self.stopped += end.is_err() as u64;
        let mut why = String::new();
        if !same_end(end, unaligned, raised) {
            why = format!(" {end:x?}, unaligned {unaligned}; the CPU's exception {raised:x?}");
        } else if end.is_err() {
            if decoded.len() == 1 && (State::of(&m) != *s || !m.memory.pages.is_empty() || !m.compares.is_empty()) { why = format!(" {end:x?} but something is changed"); }
        } else if raised[0] == 0 {
            why = State::of(&m).differences(&cpu);
            for (n, (ours, cpu)) in ours.chunks(16).zip(real().chunks(16)).enumerate() { if ours != cpu { why += &format!(" memory+{:x} ours {ours:x?} cpu {cpu:x?}", n * 16); } }
            why += &lies(&m, s, start, &before);
        }
        if why.is_empty() { return Ok(()); }
        Err(format!("{}:{why}\n      gpr {:x?}\n      xmm {}\n      mm {:x?}\n      mxcsr {:x} flags {:x}", decoded[0], s.gpr, s.xmm.iter().map(|x| format!("{:032x} ", u128::from_le_bytes(*x))).collect::<String>(), s.mm.map(u64::from_le_bytes), s.mxcsr, s.flags))
    }

    /// Runs `code` once from a random state.
    fn trial(&mut self, code: &[u8]) -> Result<(), String> {
        let (rng, window) = (&mut self.rng, self.window);
        let (mut code, mut decoded) = (code.to_vec(), decode(code));
        for at in (window..window + WINDOW).step_by(16) { unsafe { (at as *mut [u8; 16]).write(rng.lanes()) }; }
        let off = if rng.below(8) == 0 { rng.below(16) } else { 0 };
        let mut s = State::random(rng, window + 128 + off);
        if let [i] = decoded[..] {
            aim(&mut code, &i, &mut s.gpr, window + 16 * rng.below(WINDOW / 16 - 1) + off);
            decoded = decode(&code);
        } else {
            for i in &decoded {
                if i.memory_index() != Register::None { s.gpr[number(i.memory_index())] = 16 * rng.below(3); }
                if i.memory_base() != Register::None { s.gpr[number(i.memory_base())] = window + 256 + off; }
            }
            s.gpr[4] = window + 128 + off;
        }
        self.both(&code, &decoded, &s, vec![Region { start: window, end: window + WINDOW, writable: true }], window, WINDOW)
    }

    /// Tries what `code` makes `rounds` times and prints the first difference.
    fn check(&mut self, name: &str, rounds: u32, mut code: impl FnMut(&mut Rng) -> Vec<u8>) {
        let (mut bad, mut first) = (0, String::new());
        for _ in 0..rounds {
            let bytes = code(&mut self.rng);
            if let Err(why) = self.trial(&bytes) {
                bad += 1;
                if first.is_empty() { first = format!("[{}] {why}", bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()); }
            }
        }
        if bad != 0 { self.failed += 1; println!("FAIL {name} {bad}/{rounds}\n     {first}"); }
    }

    /// Runs `form` with its operand at every place near the ends of memory, of a page and of what can be written.
    fn at_ends(&mut self, form: Code) {
        let (rng, ends) = (&mut self.rng, self.ends);
        let mut i = make(form, rng, true);
        while i.memory_base() == Register::ESP { i = make(form, rng, true); }
        if (0..i.op_count()).all(|n| !matches!(i.op_kind(n), OpKind::Memory | OpKind::MemorySegEDI)) { return; }
        let first: Vec<[u8; 16]> = (0..0x200).map(|_| rng.lanes()).collect();
        let (mut bad, mut why) = (0, String::new());
        for at in (0..4).flat_map(|n| (0..=34).map(move |k| ends + n * 0x1000 + k - 17)) {
            unsafe { std::ptr::copy_nonoverlapping(first.as_ptr(), ends as *mut [u8; 16], first.len()) };
            let mut s = State::random(&mut self.rng, self.window);
            let mut code = encode(&i);
            aim(&mut code, &i, &mut s.gpr, at);
            let regions = vec![Region { start: ends, end: ends + 0x3000, writable: false }, Region { start: ends, end: ends + 0x2000, writable: true }];
            if let Err(e) = self.both(&code, &decode(&code), &s, regions, ends, 0x3000) { bad += 1; if why.is_empty() { why = format!("at {:x}: {e}", at.wrapping_sub(ends)); } }
        }
        if bad != 0 { self.failed += 1; println!("FAIL {form:?} at the ends of memory {bad}/140\n     {why}"); }
    }
    /// Prints what has been counted since the last call.
    fn report(&mut self, what: &str) {
        println!("{what}: {} runs, {} with an unaligned operand, {} that stopped", self.runs, self.unaligned, self.stopped);
        (self.runs, self.unaligned, self.stopped) = (0, 0, 0);
    }
}

/// An instruction of this encoding with random operands, one of them in memory if that is wanted and possible.
fn make(code: Code, rng: &mut Rng, memory: bool) -> Instruction {
    let any = |rng: &mut Rng, first: Register| first + rng.below(8);
    let mut i = Instruction::default();
    i.set_code(code);
    for n in 0..code.op_code().op_count() {
        use OpCodeOperandKind::*;
        let kind = code.op_code().op_kind(n);
        let mut register = |r| { i.set_op_kind(n, OpKind::Register); i.set_op_register(n, r); };
        match kind {
            xmm_reg | xmm_rm => register(any(rng, Register::XMM0)),
            mm_reg | mm_rm => register(any(rng, Register::MM0)),
            r32_reg | r32_rm => register(any(rng, Register::EAX)),
            xmm_or_mem if !memory => register(any(rng, Register::XMM0)),
            mm_or_mem if !memory => register(any(rng, Register::MM0)),
            r32_or_mem if !memory => register(any(rng, Register::EAX)),
            mem | xmm_or_mem | mm_or_mem | r32_or_mem => {
                let (base, index) = (if rng.below(8) == 0 { Register::None } else { any(rng, Register::EAX) }, any(rng, Register::EAX));
                i.set_op_kind(n, OpKind::Memory);
                i.set_memory_base(base);
                if rng.below(3) == 0 && index != Register::ESP { i.set_memory_index(index); i.set_memory_index_scale(rng.of(&[1, 2, 4, 8])); }
                let far = match rng.below(3) { 0 => 0, 1 => rng.below(256) as i8 as u32, _ if base == Register::ESP => rng.below(4096), _ => rng.next() };
                i.set_memory_displacement32(far);
                i.set_memory_displ_size(if base == Register::None { 4 } else { (far != 0) as u32 });
            }
            imm8 => { i.set_op_kind(n, OpKind::Immediate8); i.set_immediate8(if rng.below(2) == 0 { rng.below(256) } else { rng.count() } as u8); }
            seg_rDI => i.set_op_kind(n, OpKind::MemorySegEDI),
            other => panic!("{code:?} has an operand {other:?}"),
        }
    }
    i
}
fn encode(i: &Instruction) -> Vec<u8> {
    let mut e = Encoder::new(32);
    e.encode(i, 0).unwrap_or_else(|e| panic!("{i}: {e}"));
    let bytes = e.take_buffer();
    assert_eq!(decode(&bytes).iter().map(|d| d.code()).collect::<Vec<_>>(), [i.code()], "{bytes:x?}");
    bytes
}

/// The bytes of all cases in conformance.rs; each is `code: &[1, 2, 3]`.
fn cases(path: &str) -> Vec<(String, Vec<u8>)> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"));
    text.lines().filter(|l| l.starts_with("Case {")).map(|l| {
        let part = |from: &str, to: &str| { let l = &l[l.find(from).unwrap() + from.len()..]; l[..l.find(to).unwrap()].to_string() };
        (part("name: \"", "\""), part("code: &[", "]").split(", ").map(|b| b.parse().unwrap()).collect())
    }).collect()
}
/// Every different instruction of this part in the blocks of the game's real functions.
fn game(folder: &str) -> BTreeSet<Vec<u8>> {
    let read = |name: &str| std::fs::read(format!("{folder}/{name}")).unwrap_or_else(|e| panic!("{folder}/{name}: {e}"));
    // The game and binkw32.dll, where the port loads them.
    let images = [(0x40_0000, read("image-0.bin")), (0x1800_0000, read("image-1.bin"))];
    let mut all = BTreeSet::new();
    for line in String::from_utf8(read("functions.tsv")).expect("text").lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if !f[8].contains('R') { continue; }
        let (base, image) = &images[f[1].parse::<usize>().expect("module")];
        for block in f[10].split(',').filter(|b| !b.is_empty()) {
            let (from, to) = block.split_once('-').expect("from-to");
            let code = &image[usize::from_str_radix(from, 16).expect("hex") - base..usize::from_str_radix(to, 16).expect("hex") - base];
            let mut d = Decoder::with_ip(32, code, 0, DecoderOptions::NONE);
            while d.can_decode() { let i = d.decode(); if simd::owns(&i) { all.insert(code[i.ip() as usize..i.next_ip() as usize].to_vec()); } }
        }
    }
    all
}

/// Origins and recorded comparisons, which a CPU does not have.
fn origins(window: u32) {
    use Code::*;
    use Register::*;
    let at = |n: i64| MemoryOperand::with_base_displ(ESI, n);
    let two = |c: Code, a: Register, b: Register| Instruction::with2(c, a, b).unwrap();
    let load = |c: Code, a: Register, n: i64| Instruction::with2(c, a, at(n)).unwrap();
    let store = |c: Code, n: i64, b: Register| Instruction::with2(c, at(n), b).unwrap();
    let three = |c: Code, a: Register, b: Register, n: i32| Instruction::with3(c, a, b, n).unwrap();
    unsafe { ((window + 4) as *mut u32).write_volatile(0x1234_5678) };
    let run = |all: &[Instruction]| {
        let mut gpr = [0; 8];
        gpr[6] = window;
        let s = State { gpr, xmm: std::array::from_fn(|n| std::array::from_fn(|k| (n * 16 + k) as u8)), mm: [[0xff; 8]; 8], mxcsr: 0x1f80, flags: 0 };
        let mut m = s.machine(vec![Region { start: window, end: window + WINDOW, writable: true }]);
        let end = all.iter().enumerate().try_for_each(|(n, i)| { let mut i = *i; i.set_ip32(0x1000 + n as u32); simd::step(&mut m, &i) });
        (m, end)
    };
    let (memory, x, none) = (|n: u32| Origin::Memory(window + n), Origin::Xmm, Origin::None);
    let check = |what: &str, ours: &[Origin], good: &[Origin]| assert_eq!(ours, good, "origins of {what}");
    let (m, _) = run(&[load(Movss_xmm_xmmm32, XMM0, 4), load(Movsd_xmm_xmmm64, XMM1, 8), load(Movaps_xmm_xmmm128, XMM2, 16), load(Movd_xmm_rm32, XMM3, 20), two(Movd_xmm_rm32, XMM4, EAX), load(Movq_xmm_xmmm64, XMM5, 24), two(Addss_xmm_xmmm32, XMM6, XMM0)]);
    check("loads", &m.xmm_from, &[memory(4), memory(8), memory(16), memory(20), Origin::Register(0), memory(24), none, x(7)]);
    let (m, _) = run(&[two(Movss_xmm_xmmm32, XMM0, XMM7), two(Movaps_xmm_xmmm128, XMM1, XMM7), two(Movsd_xmm_xmmm64, XMM2, XMM7), two(Movd_rm32_xmm, ECX, XMM7), three(Shufps_xmm_xmmm128_imm8, XMM3, XMM7, 0xc4), three(Shufps_xmm_xmmm128_imm8, XMM4, XMM7, 1), three(Pshufd_xmm_xmmm128_imm8, XMM5, XMM7, 0), two(Unpcklps_xmm_xmmm128, XMM6, XMM7), two(Movmskps_r32_xmm, EDX, XMM7)]);
    check("moves", &m.xmm_from, &[x(7), x(7), x(7), x(3), none, x(7), x(6), x(7)]);
    check("general registers", &m.from[..3], &[Origin::Register(0), x(7), none]);
    let (m, _) = run(&[store(Movaps_xmmm128_xmm, 0, XMM1), store(Movss_xmmm32_xmm, 32, XMM2), store(Movsd_xmmm64_xmm, 40, XMM3), store(Movd_rm32_xmm, 48, XMM4), load(Movss_xmm_xmmm32, XMM5, 0), load(Movss_xmm_xmmm32, XMM6, 4), store(Movhps_m64_xmm, 56, XMM7)]);
    check("stores", &[0, 4, 32, 40, 44, 48, 52, 56].map(|n| m.memory.origin(window + n)), &[x(1), none, x(2), x(3), none, x(4), memory(52), none]);
    check("loads of stored words", &m.xmm_from[5..7], &[x(1), none]);
    let (m, _) = run(&[load(Comiss_xmm_xmmm32, XMM1, 4), two(Ucomisd_xmm_xmmm64, XMM2, XMM3), three(Cmpss_xmm_xmmm32_imm8, XMM4, XMM5, 1)]);
    let seen: Vec<_> = m.compares.iter().map(|&Compare { at, kind, size, a, b }| { assert_eq!(kind, Kind::Float); (at, size, a, b) }).collect();
    assert_eq!(seen, [(0x1000, 4, (0x1312_1110, x(1)), (0x1234_5678, memory(4))), (0x1001, 8, (0x2726_2524_2322_2120, x(2)), (0x3736_3534_3332_3130, x(3))), (0x1002, 4, (0x4342_4140, x(4)), (0x5352_5150, x(5)))]);
    // Faults name the registers of the address and change nothing.
    let far = MemoryOperand::with_base_index_scale_displ_size(ESI, EAX, 2, 0x200, 4);
    let (m, end) = run(&[Instruction::with2(Movaps_xmm_xmmm128, XMM0, far).unwrap()]);
    assert_eq!(end, Err(Stop::Fault { at: window + 0x200, write: false, via: [Origin::Register(6), Origin::Register(0)] }));
    assert_eq!(m.xmm_from[0], x(0));
    let (_, end) = run(&[Instruction::with_movsd(32, Register::None, RepPrefixKind::None).unwrap()]);
    assert_eq!(end, Err(Stop::Unsupported(0x1000)));
    let (_, end) = run(&[Instruction::with_maskmovq(32, MM0, MM1, Register::None).unwrap()]);
    assert_eq!(end, Err(Stop::Fault { at: 0, write: true, via: [Origin::Register(7), none] }));
    println!("origins, comparisons and faults are recorded as they should be");
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let forms: Vec<Code> = Code::values().filter(|c| { let mut i = Instruction::default(); i.set_code(*c); c.op_code().mode32() && simd::owns(&i) }).collect();
    if args.first().is_some_and(|a| a == "list") {
        let names: BTreeSet<String> = forms.iter().map(|c| format!("{:?}", c.mnemonic())).collect();
        return println!("{}", names.into_iter().collect::<Vec<_>>().join("\n"));
    }
    let rounds: u32 = args.first().and_then(|a| a.parse().ok()).unwrap_or(2000);
    let path = args.get(1).cloned().unwrap_or(concat!(env!("CARGO_MANIFEST_DIR"), "/../../generated/conformance.rs").into());
    let take = |at: u32, size: u32, how: u32, protection: u32| { let p = unsafe { VirtualAlloc(at as *mut u8, size as usize, how, protection) }; assert!(!p.is_null()); p as u32 };
    let (code, space, ends) = (take(0, 0x1000, 0x3000, 0x40), take(0, 0x4_0000, 0x3000, 4), take(0, 0x5000, 0x2000, 4) + 0x1000);
    take(ends, 0x3000, 0x1000, 4);
    let mut bench = Bench { rng: Rng(0x9e37_79b9_7f4a_7c15), code, window: space + 0x3_8000 - 288, ends, runs: 0, unaligned: 0, stopped: 0, failed: 0 };
    unsafe {
        for at in (ends..ends + 0x3000).step_by(16) { (at as *mut [u8; 16]).write(bench.rng.lanes()); }
        assert!(VirtualProtect((ends + 0x2000) as *mut u8, 0x1000, 2, &mut 0) != 0);
        AddVectoredExceptionHandler(1, caught);
    }
    origins(bench.window);

    for &form in &forms { bench.check(&format!("{form:?}"), rounds, |rng| { let memory = rng.below(2) == 0; encode(&make(form, rng, memory)) }); }
    bench.report(&format!("{} encodings", forms.len()));
    for &form in &forms { for _ in 0..rounds.div_ceil(500) { bench.at_ends(form); } }
    bench.report("at the ends of memory");
    let (mut count, mut instructions) = (0, 0);
    for (name, bytes) in cases(&path) {
        let decoded = decode(&bytes);
        if !decoded.iter().all(simd::owns) { continue; }
        (count, instructions) = (count + 1, instructions + decoded.len());
        bench.check(&name, rounds.div_ceil(10), |_| bytes.clone());
    }
    bench.report(&format!("{count} cases of `conformance` with {instructions} instructions"));
    if let Some(folder) = args.get(2) {
        let all = game(folder);
        for bytes in &all { bench.check("in the game", rounds.div_ceil(50), |_| bytes.clone()); }
        bench.report(&format!("{} different instructions of the game", all.len()));
    }
    println!("{} differ", bench.failed);
    std::process::exit((bench.failed != 0) as i32);
}
