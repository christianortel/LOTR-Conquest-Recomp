//! Runs instructions taken from the game on the real CPU and through their
//! Rust translation, from the same random state, and compares the results.
#![allow(clippy::all)]

use conquest_cpu::*;
use core::arch::naked_asm;

#[derive(Clone, Copy, Default)]
pub struct Flags { cf: bool, pf: bool, zf: bool, sf: bool, of: bool }

pub struct Case {
    name: &'static str,
    code: &'static [u8],
    run: unsafe fn(&mut Cpu, &mut Flags),
    /// Flags with a defined result.
    flags: u32,
    /// f = f32 lanes, d = f64 lanes, i = integers, x = x87, m = MMX
    kind: char,
    shift_by_cl: bool,
    divides: u8,
    /// Whether the x87 condition bits have a defined result.
    fcc: bool,
    /// Register that points at the test buffer.
    base: u8,
    /// Uses st(6) or st(7), so all eight slots must hold a value.
    deep: bool,
}

mod cases {
    #![allow(warnings)]
    use super::*;
    include!(concat!(env!("OUT_DIR"), "/cases.rs"));
}

#[repr(C, align(16))]
#[derive(Clone)]
struct Native { gpr: [u32; 8], eflags: u32, host_esp: u32, pad: [u32; 2], fx: [u8; 512] }

#[unsafe(no_mangle)] static mut T_STATE: u32 = 0;
#[unsafe(no_mangle)] static mut T_EAX: u32 = 0;
#[unsafe(no_mangle)] static mut T_CODE: u32 = 0;
#[unsafe(no_mangle)] static mut T_BACK: u32 = 0;

#[unsafe(naked)]
unsafe extern "C" fn run_native(_s: *mut Native) {
    naked_asm!(
        "pushad", "pushfd", "mov eax, [esp+40]", "mov [_T_STATE], eax", "mov [eax+36], esp",
        "lea ecx, [2f]", "mov [_T_BACK], ecx",
        "fxrstor [eax+48]", "push dword ptr [eax+32]", "popfd",
        "mov ecx, [eax+4]", "mov edx, [eax+8]", "mov ebx, [eax+12]", "mov esp, [eax+16]", "mov ebp, [eax+20]", "mov esi, [eax+24]", "mov edi, [eax+28]",
        "mov eax, [eax]", "jmp dword ptr [_T_CODE]",
        "2:", "mov [_T_EAX], eax", "mov eax, [_T_STATE]",
        "mov [eax+4], ecx", "mov [eax+8], edx", "mov [eax+12], ebx", "mov [eax+16], esp", "mov [eax+20], ebp", "mov [eax+24], esi", "mov [eax+28], edi",
        "mov esp, [eax+36]", "pushfd", "pop dword ptr [eax+32]", "mov ecx, [_T_EAX]", "mov [eax], ecx",
        "fxsave [eax+48]", "fninit", "cld", "popfd", "popad", "ret",
    )
}

unsafe extern "system" {
    fn VirtualAlloc(a: *mut u8, n: usize, t: u32, p: u32) -> *mut u8;
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13; self.0 ^= self.0 >> 7; self.0 ^= self.0 << 17;
        (self.0 >> 16) as u32
    }
    fn int(&mut self) -> u32 {
        const EDGE: [u32; 14] = [0, 1, 2, 0xffff_ffff, 0x8000_0000, 0x7fff_ffff, 0x80, 0x7f, 0xff, 0x8000, 0x7fff, 0xffff, 31, 32];
        match self.next() % 4 { 0 => EDGE[self.next() as usize % EDGE.len()], 1 => self.next() % 1024, _ => self.next() }
    }
    fn float(&mut self) -> f64 {
        const EDGE: [f64; 12] = [0.0, -0.0, 1.0, -1.0, 0.5, 1.5, 2.5, -2.5, 1e6, 3e9, f64::INFINITY, f64::NAN];
        match self.next() % 4 { 0 => EDGE[self.next() as usize % EDGE.len()], _ => (self.next() as i32 as f64) / f64::powi(2.0, (self.next() % 40) as i32) }
    }
    /// Half ordinary values, half that only fit the full 80 bits.
    fn f80(&mut self, finite: bool) -> F80 {
        loop {
            if self.next() % 2 == 0 {
                let v = self.float();
                if v.is_finite() || !finite { return F80::from_f64(v); }
                continue;
            }
            let exponent = match self.next() % 8 { 0 => self.next() % 0x8000, 1 => 0, 2 => 0x7ffe - self.next() % 4, _ => 0x3fff - 64 + self.next() % 128 };
            if finite && exponent == 0x7fff { continue; }
            let mut b = [0u8; 16];
            b[0..4].copy_from_slice(&self.next().to_le_bytes());
            // The top bit is explicit: clear only in denormals.
            let high = self.next();
            b[4..8].copy_from_slice(&(if exponent == 0 { high & 0x7fff_ffff } else { high | 0x8000_0000 }).to_le_bytes());
            b[8..10].copy_from_slice(&(exponent as u16 | ((self.next() & 1) << 15) as u16).to_le_bytes());
            return F80(b);
        }
    }
    fn lanes(&mut self, kind: char) -> [u32; 4] {
        if kind == 'q' {
            // Finite values only: NaN payloads would leak into integer registers.
            return loop {
                let v = match self.next() % 3 { 0 => self.lanes('f'), 1 => self.lanes('d'), _ => core::array::from_fn(|_| self.next() % 5000) };
                if v.iter().all(|&x| f32::from_bits(x).is_finite()) && [0, 2].iter().all(|&n| f64::from_bits(v[n] as u64 | (v[n + 1] as u64) << 32).is_finite()) { break v; }
            };
        }
        match kind {
            'd' => { let (a, b) = (self.float().to_bits(), self.float().to_bits()); [a as u32, (a >> 32) as u32, b as u32, (b >> 32) as u32] }
            'f' => core::array::from_fn(|_| (self.float() as f32).to_bits()),
            _ => core::array::from_fn(|_| self.int()),
        }
    }
}

fn same(kind: char, a: [u32; 4], b: [u32; 4]) -> bool {
    if a == b { return true; }
    let d = |v: [u32; 4], n: usize| f64::from_bits(v[n] as u64 | (v[n + 1] as u64) << 32);
    // Which NaN comes out of an operation on two NaNs is not part of the model.
    let f = (0..4).all(|n| a[n] == b[n] || (f32::from_bits(a[n]).is_nan() && f32::from_bits(b[n]).is_nan()));
    let g = [0, 2].iter().all(|&n| a[n..n + 2] == b[n..n + 2] || (d(a, n).is_nan() && d(b, n).is_nan()));
    match kind { 'f' | 'd' | 'q' => f || g, _ => false }
}

/// Control words: each precision, and each rounding mode.
const CONTROL: [u16; 6] = [0x027f, 0x007f, 0x037f, 0x0f7f, 0x067f, 0x0b7f];

fn is_nan(v: &F80) -> bool {
    let b = v.0;
    b[9] & 0x7f == 0x7f && b[8] == 0xff && (b[7] & 0x7f != 0 || b[..7].iter().any(|&x| x != 0))
}

fn main() {
    let rounds: usize = std::env::args().nth(1).and_then(|s| s.parse().ok()).unwrap_or(300);
    let code = unsafe { VirtualAlloc(core::ptr::null_mut(), 4096, 0x3000, 0x40) };
    let mem = unsafe { VirtualAlloc(core::ptr::null_mut(), 65536, 0x3000, 4) } as u32;
    assert!(!code.is_null() && mem != 0);
    let (mut failed, mut runs) = (0, 0u64);
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    for case in cases::CASES {
        unsafe {
            core::ptr::copy_nonoverlapping(case.code.as_ptr(), code, case.code.len());
            let tail = code.add(case.code.len());
            tail.write(0xff); tail.add(1).write(0x25);
            (tail.add(2) as *mut u32).write_unaligned(&raw const T_BACK as u32);
            T_CODE = code as u32;
        }
        let mut bad = 0;
        let mut first = String::new();
        for _ in 0..rounds {
            // ---- one random state, given to both sides ----
            let (data, stack) = (mem + 0x4000, mem + 0x8000);
            let mut before = [[0u32; 4]; 16];
            for v in before.iter_mut() { *v = rng.lanes(case.kind); }
            let mut gpr: [u32; 8] = core::array::from_fn(|_| rng.int());
            gpr[4] = stack;
            if case.kind == 'q' { gpr[case.base as usize] = data; } else { gpr[5] = stack + 32; gpr[6] = data; gpr[7] = data + 64; }
            if case.shift_by_cl && rng.next() % 2 == 0 { gpr[1] = rng.next() % 34; }
            if case.divides != 0 {
                // Keep the quotient in range: a fault is not a result.
                let small = rng.next() % 100;
                match case.divides { 32 => { gpr[2] = if rng.next() % 2 == 0 { 0 } else { small }; } 16 => { gpr[2] = 0; gpr[0] &= 0x7fff; } _ => { gpr[0] &= 0x7f; } }
                gpr[1] = (rng.next() | 0x4000_4040) & 0x7f7f_7f7f; gpr[3] = gpr[1]; gpr[5] = gpr[1]; gpr[7] = gpr[1];
                for v in before.iter_mut() { *v = [gpr[1]; 4]; }
            }
            let uses_rep = case.name.contains("rep");
            if uses_rep { gpr[1] = rng.next() % 12; }
            let xmm: [[u32; 4]; 8] = core::array::from_fn(|_| rng.lanes(case.kind));
            let small = case.name.starts_with("F2xm1");
            let st: [F80; 8] = core::array::from_fn(|_| if small { F80::from_f64((rng.float() % 1.0) * 0.99) } else { rng.f80(case.kind == 'q') });
            let control = CONTROL[rng.next() as usize % CONTROL.len()];
            let fl = Flags { cf: rng.next() & 1 != 0, pf: rng.next() & 1 != 0, zf: rng.next() & 1 != 0, sf: rng.next() & 1 != 0, of: rng.next() & 1 != 0 };
            let fill = |b: &[[u32; 4]; 16]| unsafe {
                core::ptr::copy_nonoverlapping(b.as_ptr() as *const u8, data as *mut u8, 256);
                core::ptr::copy_nonoverlapping(b.as_ptr() as *const u8, (stack - 128) as *mut u8, 256);
            };
            let grab = || unsafe { ((data as *const [u32; 64]).read(), ((stack - 128) as *const [u32; 64]).read()) };

            // ---- the real CPU ----
            let mut n = Native { gpr, eflags: 0x202 | fl.cf as u32 | (fl.pf as u32) << 2 | (fl.zf as u32) << 6 | (fl.sf as u32) << 7 | (fl.of as u32) << 11, host_esp: 0, pad: [0; 2], fx: [0; 512] };
            n.fx[0..2].copy_from_slice(&control.to_le_bytes());
            n.fx[24..28].copy_from_slice(&0x1f80u32.to_le_bytes());
            let depth = if case.deep { 8 } else { 6 };
            let mm: [u64; 8] = core::array::from_fn(|k| xmm[k][0] as u64 | (xmm[k][1] as u64) << 32);
            for k in 0..8 {
                if case.kind == 'm' {
                    n.fx[4] = 0xff;
                    n.fx[32 + k * 16..40 + k * 16].copy_from_slice(&mm[k].to_le_bytes());
                    n.fx[40 + k * 16..42 + k * 16].copy_from_slice(&[0xff, 0xff]);
                } else if matches!(case.kind, 'x' | 'q') && k < depth {
                    n.fx[4] |= 1 << ((k + 8 - depth) & 7);
                    n.fx[3] = ((8 - depth) << 3) as u8;
                    n.fx[32 + k * 16..42 + k * 16].copy_from_slice(&st[k].0[..10]);
                }
                for (l, v) in xmm[k].iter().enumerate() { n.fx[160 + k * 16 + l * 4..164 + k * 16 + l * 4].copy_from_slice(&v.to_le_bytes()); }
            }
            fill(&before);
            unsafe { run_native(&mut n) };
            let native_mem = grab();

            // ---- the translation ----
            let mut c = Cpu::new();
            [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi] = gpr;
            c.xmm = unsafe { core::mem::transmute(xmm) };
            if case.kind == 'm' { c.mm = mm.map(sse::low64); }
            for k in (0..depth).rev() { c.fpush(st[k]); }
            let mut out = fl;
            fill(&before);
            c.fnclex();
            c.set_fcw(control);
            unsafe { (case.run)(&mut c, &mut out) };
            let status = c.fsw();
            c.fnclex();
            c.set_fcw(0x027f);
            let our_mem = grab();

            // ---- compare ----
            runs += 1;
            let mut why = String::new();
            let ours = [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi];
            if ours != n.gpr { why += &format!(" gpr ours {ours:x?} cpu {:x?}", n.gpr); }
            let mut mask = case.flags;
            if case.shift_by_cl && gpr[1] & 31 != 1 { mask &= !0x800; }
            if case.shift_by_cl && gpr[1] & 31 >= 16 && case.name.contains("_rm8") | case.name.contains("_rm16") { mask &= !1; }
            let packed = out.cf as u32 | (out.pf as u32) << 2 | (out.zf as u32) << 6 | (out.sf as u32) << 7 | (out.of as u32) << 11;
            if (packed ^ n.eflags) & mask != 0 { why += &format!(" flags ours {:x} cpu {:x}", packed & mask, n.eflags & mask); }
            let ox: [[u32; 4]; 8] = unsafe { core::mem::transmute(c.xmm) };
            for k in 0..8 {
                let cpu: [u32; 4] = core::array::from_fn(|l| u32::from_le_bytes(n.fx[160 + k * 16 + l * 4..164 + k * 16 + l * 4].try_into().unwrap()));
                if !same(case.kind, ox[k], cpu) { why += &format!(" xmm{k} ours {:x?} cpu {cpu:x?}", ox[k]); }
                if case.kind == 'm' {
                    let cpu = u64::from_le_bytes(n.fx[32 + k * 16..40 + k * 16].try_into().unwrap());
                    let ours = sse::get64(c.mm[k]);
                    if ours != cpu { why += &format!(" mm{k} ours {ours:x} cpu {cpu:x}"); }
                }
            }
            if matches!(case.kind, 'x' | 'q') {
                let top = (n.fx[3] >> 3) & 7;
                // Both sides start with the same number of values pushed.
                if (status >> 11 & 7) as u8 != top { why += &format!(" top ours {} cpu {top}", status >> 11 & 7); }
                let cpu = u16::from_le_bytes([n.fx[2], n.fx[3]]);
                // Exception flags always, condition bits where they are defined.
                let mask = 0xff | if case.fcc { 0x4500 } else { 0 };
                if (status ^ cpu) & mask != 0 { why += &format!(" status ours {:x} cpu {:x}", status & mask, cpu & mask); }
                for k in 0..8u32 {
                    let slot = (top as u32 + k) & 7;
                    if n.fx[4] >> slot & 1 == 0 { continue; }
                    let cpu: [u8; 10] = n.fx[32 + k as usize * 16..42 + k as usize * 16].try_into().unwrap();
                    let ours = c.st(k);
                    let mut wide = F80::ZERO;
                    wide.0[..10].copy_from_slice(&cpu);
                    if ours.0[..10] != cpu && !(case.kind == 'q' && is_nan(&ours) && is_nan(&wide)) {
                        why += &format!(" st{k} ours {:x?} ({:e}) cpu {cpu:x?} ({:e}) control {control:x}", &ours.0[..10], ours.to_f64(), wide.to_f64());
                    }
                }
            }
            for (a, b, w) in [(our_mem.0, native_mem.0, "data"), (our_mem.1, native_mem.1, "stack")] {
                for k in 0..16 {
                    let (x, y): ([u32; 4], [u32; 4]) = (a[k * 4..k * 4 + 4].try_into().unwrap(), b[k * 4..k * 4 + 4].try_into().unwrap());
                    if !same(case.kind, x, y) { why += &format!(" {w}[{k}] ours {x:x?} cpu {y:x?}"); }
                }
            }
            if !why.is_empty() {
                bad += 1;
                if first.is_empty() { first = format!("{why}\n      in gpr {gpr:x?} flags {:x}", n.eflags); }
            }
        }
        if bad != 0 {
            failed += 1;
            println!("FAIL {} [{}] {bad}/{rounds}\n     {}", case.name, case.code.iter().map(|b| format!("{b:02x}")).collect::<String>(), &first[..first.len().min(500)]);
        }
    }
    println!("{} instruction cases, {runs} comparisons with the CPU, {failed} cases differ", cases::CASES.len());
    if cases::CASES.is_empty() {
        println!("no cases: run `conquest-recompiler conformance` first");
        std::process::exit(2);
    }
    std::process::exit((failed != 0) as i32);
}
