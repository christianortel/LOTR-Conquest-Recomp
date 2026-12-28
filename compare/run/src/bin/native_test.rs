//! Tests of `run::native` with hand-written "translated" functions.
//!
//! `native_test.exe prepare <new folder> <game folder>` writes the files that the recompiler would,
//! `native_test.exe check <that folder> <game folder>` tests everything (exit code 0 if all is right),
//! `native_test.exe <that folder> <game folder> [--jobs N] [--crash] [--time] [--stress] [--talk]` one thing. The program must not lie in
//! the game's address range: link it with /BASE:0x10000000 /DYNAMICBASE:NO /FIXED /LARGEADDRESSAWARE.

#![allow(unreachable_code, unconditional_recursion)]

use conquest_cpu::*;
use core::arch::asm;
use run::native::{self, World};
use run::{Answer, Ending, Engine, Event};
use std::time::Instant;

const ARENA: u32 = 0x1a10_0000;
const TEXT: u32 = 0x40_1000;
const DATA: u32 = 0xa2_c000;
const BINK: u32 = 0x1802_d000;
const BINK_END: u32 = 0x1803_7000;
const ABSENT: u32 = 0x1a40_0000 - 0x1000;

unsafe fn ret(c: &mut Cpu) { c.esp = c.esp.wrapping_add(4) }
macro_rules! guest { ($($name:ident($c:ident) $body:block)+) => {$( unsafe fn $name($c: &mut Cpu) { unsafe { $body; ret($c) } } )+}; }
guest! {
    small(c) { c.push(c.ebp); c.ebp = c.esp; c.eax = r32(c.ecx).wrapping_add(r32(c.ebp + 8)); w32(c.ecx + 4, c.eax); c.ebp = c.pop() }
    nothing(c) { c.eax = 1 }
    read_null(c) { c.eax = r32(8) }
    read_eax(c) { c.ecx = r32(c.eax) }
    write_eax(c) { w32(c.eax, 5) }
    add_eax(c) { asm!("add dword ptr [{}], 1", in(reg) c.eax) }
    // The compiler makes one instruction of these, which the CPU counts as a write even where the read already fails.
    dec_eax(c) { w32(c.eax, r32(c.eax).wrapping_sub(1)) }
    or8_eax(c) { w8(c.eax, r8(c.eax) | 4) }
    and16_eax(c) { w16(c.eax, r16(c.eax) & 0xfff0) }
    xchg_eax(c) { c.ecx = xchg32(c.eax, 1) }
    xadd_eax(c) { c.ecx = xadd32(c.eax, 1) }
    cas_eax(c) { c.ecx = cas32(c.eax, 1, 2) }
    cas64_eax(c) { c.ecx = cmpxchg64(c.eax, 1, 2) as u32 }
    float_eax(c) { c.xmm[0] = sse::load64(c.eax) }
    float_to_eax(c) { sse::store64(c.eax, c.xmm[0]) }
    vector_eax(c) { c.xmm[0] = r128(c.eax) }
    vector_to_eax(c) { w128(c.eax, c.xmm[0]) }
    long_double_to_eax(c) { c.fldz(); c.fst80(c.eax) }
    push_eax(c) { c.esp = c.eax.wrapping_add(4); c.push(1) }
    copy(c) { movsd(c.eax, c.edx, 0x100, false) }
    copy_bytes(c) { movsb(c.eax, c.edx, 0x400, false) }
    fill_back(c) { stosd(c.eax, 7, 0x100, true) }
    bad_mxcsr(c) { ldmxcsr(0xffff_0000) }
    aligned_eax(c) { asm!("movaps xmm0, [{}]", in(reg) c.eax, out("xmm0") _) }
    backwards(c) { movsd(c.eax, c.eax, 0x10_0000, true) }
    unit_then_fault(c) { asm!("fld1", "fld1", "fld1", "fstp dword ptr [{}]", in(reg) 0u32) }
    settings(c) { c.set_fcw(0x7f); ldmxcsr(0x9fc0); fs_w32(0, 0x1234); c.fld1(); c.eax = c.fcw() as u32 }
    settings_and_fault(c) { c.set_fcw(0x7f); ldmxcsr(0x9fc0); fs_w32(0, c.esp); w32(0, 0) }
    unmasked(c) { c.set_fcw(0x360); c.fldz(); c.fld1(); c.fdiv(1, 0); c.fldz(); c.fdiv(1, 0) }
    // A third is not exact, which sets flag 20h; then a call, then the status word.
    flags_kept(c) { w32(c.ecx, 3); c.fld1(); c.fdiv_i32(c.ecx); c.push(0); via(c, 0x42, nothing); c.eax = c.fsw() as u32; c.push(0); via(c, 0x42, nothing); c.ebx = c.eax; c.eax = c.edi }
    // Division by zero while that is masked, then unmasked: the next x87 instruction raises it, and nothing before.
    unmasked_late(c) { c.fld1(); c.fldz(); c.fdiv(1, 0); c.set_fcw(0x27b); c.push(0); via(c, 0x42, nothing); if c.edx != 0 { c.fld1() } }
    unmasked_early(c) { c.set_fcw(0x27b); c.push(0); via(c, 0x42, nothing); c.fld1() }
    unmasked_sse(c) { ldmxcsr(0x1d80); c.push(0); via(c, 0x42, nothing); asm!("divss {a}, {b}", a = inout(xmm_reg) 1f32 => _, b = in(xmm_reg) 0f32) }
    stack_limit(c) { c.eax = r32(fs_r32(0x18) + 8) }
    divide(c) { c.eax = idiv32(0, 1, c.ecx).0 }
    overflow(c) { c.eax = idiv32(0x8000_0000, 0, 1).0 }
    divide8(c) { c.eax = div8(0x1234, c.ecx as u8).0 as u32 }
    endless(c) { while r32(c.eax) != 0x55 { w32(c.eax + 4, 1) } }
    endless_fill(c) { loop { std::hint::black_box(core::slice::from_raw_parts_mut(c.eax as *mut u8, 0x8000)).fill(c.ecx as u8) } }
    endless_events_3(c) { for _ in 0..3 { c.push(0); via(c, 0x42, nothing) } }
    endless_events(c) { loop { c.push(0); via(c, 0x42, nothing) } }
    // About ten milliseconds, then an end that depends on edx.
    spin(c) { for _ in 0..c.ebx { w32(c.eax, r32(c.eax) + 1) } match c.edx { 0 => {} 1 => w32(0, 0), 2 => conquest_link::stop(5), _ => for _ in 0..c.edx { c.push(0); via(c, 0x42, nothing) } } }
    calls(c) { c.push(0x111); via(c, 0x2003, nothing); c.ebx = c.eax; c.push(0x222); conquest_link::call_indirect(c, 0x2003); c.esi = c.eax; c.push(0x333); conquest_link::jump_indirect(c, 0x1234_5678, 0x99); c.edi = c.eax }
    nested(c) { w32(c.ecx, 77); c.push(0); via(c, 0x2005, calls) }
    recursion(c) { let mut a = [0u32; 64]; a[c.eax as usize & 63] = c.ecx; std::hint::black_box(&mut a); c.push(0); recursion(c); c.eax = a[3] }
    ends(c) { match c.eax { 0 => conquest_link::stop(0x11), 1 => conquest_link::bad_switch(0x22), 2 => conquest_link::unsupported(0x33), 3 => conquest_link::returned_from_noreturn(0x44), 4 => conquest_link::resumable(c, 0, small), 5 => asm!("int3"), 6 => asm!("ud2"), _ => asm!("hlt") } }
    scatter(c) { for a in [DATA, DATA + 0x46_9ffc, 0xea_a000, BINK, ARENA + 0xf_fffc, 0x1a30_0000] { w32(a, r32(a) ^ 0x5a5a) } }
    many(c) { for n in 0..200 { w32(DATA + n * 0x2000, n + 0x7000_0000) } }
}
unsafe extern "Rust" { fn on_call(c: &mut Cpu, va: u32, f: GuestFn); }
unsafe fn via(c: &mut Cpu, va: u32, f: GuestFn) { unsafe { on_call(c, va, f) } }

static FUNCTIONS: &[(u32, GuestFn)] = &[
    (0x2001, small), (0x2003, nothing), (0x2005, calls), (0x2007, nested), (0x2009, endless),
    (0x3001, read_null), (0x3003, scatter), (0x3005, recursion),
];

/// Answers with `answers`, one after the other; notes the events, and the exception handlers' records at the last one.
struct Script { answers: Vec<Answer>, seen: Vec<(Event, u32)>, quit_at: usize, panic: bool, chain: Vec<u32> }
fn script(answers: Vec<Answer>) -> Script { Script { answers, seen: Vec::new(), quit_at: usize::MAX, panic: false, chain: Vec::new() } }
impl Engine for Script {
    fn event(&mut self, c: &mut Cpu, e: Event) -> Answer {
        if self.panic { panic!("on purpose") }
        self.chain = std::iter::successors(Some(unsafe { fs_r32(0) }), |&r| (r != !0).then(|| unsafe { r32(r) })).collect();
        self.seen.push((e, unsafe { r32(c.esp) }));
        if self.seen.len() > self.quit_at { native::quit() }
        let a = if self.answers.is_empty() { Answer::Done } else { self.answers.remove(0) };
        if let Answer::Done = a { c.eax = 0x900 + self.seen.len() as u32; c.esp += 4 }
        a
    }
}
struct Silent;
impl Engine for Silent { fn event(&mut self, c: &mut Cpu, _: Event) -> Answer { c.esp += 4; Answer::Done } }

/// Calculates on the x87 and the SSE unit, so that every exception flag gets set.
struct Busy(u32);
impl Engine for Busy {
    fn event(&mut self, c: &mut Cpu, _: Event) -> Answer {
        unsafe { asm!("fld1", "fldz", "fdivp st(1), st", "fstp st(0)", "fldz", "fldz", "fdivp st(1), st", "fstp st(0)", "fldpi", "fld1", "faddp st(1), st", "fstp st(0)", "divss {x}, {x}", x = inout(xmm_reg) 0f32 => _) };
        self.0 += 1;
        c.esp += 4;
        Answer::Done
    }
}
/// Waits longer than any run may take, without doing anything.
struct Sleeper;
impl Engine for Sleeper { fn event(&mut self, c: &mut Cpu, _: Event) -> Answer { std::thread::sleep(std::time::Duration::from_millis(400)); c.esp += 4; Answer::Done } }

struct Tests { good: u32, bad: u32 }
impl Tests {
    fn is<T: PartialEq + std::fmt::Debug>(&mut self, what: &str, found: T, wanted: T) {
        if found == wanted { self.good += 1 } else { self.bad += 1; println!("WRONG {what}: {found:x?} instead of {wanted:x?}") }
    }
}
fn cpu(w: &World) -> Cpu {
    let mut c = Cpu::new();
    c.esp = w.stack.0 + w.stack.1 - 0x1000;
    c.ecx = w.arena.0 + 0x100;
    c
}

fn tests(w: &mut World) -> Tests {
    let mut t = Tests { good: 0, bad: 0 };
    let (sp, ar) = (cpu(w).esp, w.arena.0);
    let stack_page = (sp - 4) / 4096;
    // The process: what the interpreter may do and what the CPU allows are the same.
    t.is("arena", ar, ARENA);
    let m = w.memory();
    let mut different = 0;
    for page in (0x400..0xeab).chain(0x1_8000..0x1_8037).chain(0x1_a000..0x1_a400) {
        for write in [false, true] { different += (m.allowed(page * 4096, 4096, write) == w.absent(page * 4096, write)) as u32; }
    }
    t.is("pages with other rights than stated", different, 0);
    t.is("nothing after binkw32", w.absent(BINK_END, false), true);
    t.is("fs:[0] for the interpreter", m.read32(w.teb), Ok(!0));
    t.is("fs:[18h] for the interpreter", m.read32(w.teb + 0x18), Ok(w.teb));
    // Such a write would really happen in the translation, and Windows could not even report the next fault. The engine asks `absent`.
    t.is("the rest of the thread's block", [(0, 4, true), (0x3c, 4, false), (2, 4, true), (4, 4, true), (0x10, 4, true), (0x40, 4, false), (0xffc, 4, false)].map(|(at, n, write)| m.allowed(w.teb + at, n, write)), [true, true, false, false, false, false, false]);
    t.is("which is not absent", [4, 0x40, 0xffc].map(|at| w.absent(w.teb + at, true)), [false; 3]);
    let mut values: Vec<u32> = w.imports.iter().map(|i| i.1).collect();
    values.sort(); values.dedup();
    t.is("distinct imports", values.len(), w.imports.len());
    t.is("import slots", w.imports.iter().filter(|i| unsafe { r32(i.0) } == i.1 && w.absent(i.1, false)).count(), w.imports.len());
    t.is("there are imports", w.imports.len() > 100, true);
    t.is("functions", w.functions.iter().map(|f| f.va).collect::<Vec<_>>(), vec![0x2001, 0x2003, 0x2005, 0x2007, 0x2009, 0x3001, 0x3003, 0x3005]);
    let f = &w.functions[0];
    t.is("fields", (f.module, f.into, f.writes, f.wanted, f.flags_in, f.flags_out, f.pops), (0, 0x12, 7, 1, 0, 0x8d5, Some(8)));
    t.is("texts", (f.traits.as_str(), f.name.as_str()), ("RP", "small thing"));
    t.is("lists", (f.blocks.clone(), f.tails.clone(), f.tables.clone()), (vec![(0x2001, 0x2010), (0x2010, 0x2020)], vec![(0x2005, Some(0x3000)), (0x2006, None)], vec![(0x2007, 0x1c)]));
    t.is("empty lists", (w.functions[1].pops, w.functions[1].blocks.len(), w.functions[1].tails.len(), w.functions[1].tables.len()), (None, 0, 0, 0));
    t.is("code", (w.code[0].0, w.code[0].1.len(), w.code[1].0, w.code[1].1.len()), (0x40_0000, 0xaa_aa00, 0x1800_0000, 0x3_7000));

    // Returning, memory.
    w.put(ar + 0x100, &5u32.to_le_bytes());
    w.put(sp, &[1, 0, 0, 0, 7, 0, 0, 0]);
    let mut c = cpu(w);
    t.is("small", w.run(small, &mut c, &mut Silent, 100), Ending::Returned);
    t.is("its result", (c.eax, unsafe { r32(ar + 0x104) }, c.esp), (12, 12, sp + 4));
    t.is("its pages", w.dirty(), vec![ar / 4096, stack_page]);
    t.is("no pages twice", w.dirty(), vec![]);
    w.put(ar + 0x3ffe, &[1, 2, 3, 4]);
    t.is("put does not count", w.dirty(), vec![]);
    t.is("nothing", w.run(nothing, &mut cpu(w), &mut Silent, 100), Ending::Returned);
    t.is("put still does not count", w.dirty(), vec![]);
    t.is("put is there", unsafe { r32(ar + 0x3ffe) }, 0x0403_0201);
    w.reset();
    t.is("reset", unsafe { (r32(ar + 0x100), r32(ar + 0x104), r32(ar + 0x3ffe), r32(sp), r32(sp + 4)) }, (0, 0, 0, 0, 0));
    t.is("nothing after reset", w.dirty(), vec![]);
    let places = [DATA, DATA + 0x46_9ffc, 0xea_a000, BINK, ar + 0xf_fffc, w.stack.0];
    let before: Vec<u32> = places.iter().map(|&a| unsafe { r32(a) }).collect();
    w.put(DATA + 8, &[9]);
    t.is("scatter", w.run(scatter, &mut cpu(w), &mut Silent, 100), Ending::Returned);
    let mut pages: Vec<u32> = places.iter().map(|a| a / 4096).collect();
    pages.sort();
    // A change by hand after the run must not hide what the run did.
    w.put(DATA + 16, &[9]);
    t.is("scattered pages", w.dirty(), pages);
    w.reset();
    t.is("scattered pages after reset", places.iter().map(|&a| unsafe { r32(a) }).collect::<Vec<_>>(), before);
    t.is("many", w.run(many, &mut cpu(w), &mut Silent, 100), Ending::Returned);
    t.is("many pages", w.dirty(), (0..200).map(|n| (DATA + n * 0x2000) / 4096).collect());
    w.run(many, &mut cpu(w), &mut Silent, 100);
    w.reset();
    t.is("many after reset", w.areas_differ(), 0);
    t.is("none after reset", { w.run(nothing, &mut cpu(w), &mut Silent, 100); w.dirty() }, vec![]);

    // Faults.
    let at = |eax: u32| { let mut c = Cpu::new(); (c.esp, c.eax) = (sp, eax); c };
    let mut fault = |what: &str, f: GuestFn, eax: u32, e: Ending| t.is(what, w.run(f, &mut at(eax), &mut Silent, 100), e);
    fault("read null", read_null, 0, Ending::Fault { at: 8, write: false });
    fault("read outside", read_eax, ABSENT, Ending::Fault { at: ABSENT, write: false });
    fault("write outside", write_eax, ABSENT, Ending::Fault { at: ABSENT, write: true });
    fault("write code", write_eax, TEXT, Ending::Fault { at: TEXT, write: true });
    fault("write constants", write_eax, 0x97_0010, Ending::Fault { at: 0x97_0010, write: true });
    fault("write headers", write_eax, 0x40_0000, Ending::Fault { at: 0x40_0000, write: true });
    fault("write above 2 GB", write_eax, 0xffff_fff0, Ending::Fault { at: 0xffff_fff0, write: true });
    fault("misaligned", aligned_eax, ar + 4, Ending::Other(0xc000_0005));
    fault("wrong mxcsr", bad_mxcsr, 0, Ending::Other(0xc000_0005));
    // As the interpreter would say it: at the operand's first byte, and what reads before it writes fails with the read.
    let (end, absent) = (ar + 0x10_0000, ABSENT);
    let far = [0, 8, absent, !15, !14, !7, !3, !2, !1, !0];
    for (name, f, size) in [("add", add_eax as GuestFn, 4), ("dec", dec_eax, 4), ("or byte", or8_eax, 1), ("and word", and16_eax, 2), ("xchg", xchg_eax, 4), ("xadd", xadd_eax, 4), ("cmpxchg", cas_eax, 4), ("cmpxchg8b", cas64_eax, 8)] {
        for a in far.into_iter().chain((1..size).map(|n| end - n)) { fault(&format!("{name} at {a:x}"), f, a, Ending::Fault { at: a, write: false }); }
        for a in [TEXT, 0x97_0010, 0x40_0000] { fault(&format!("{name} at {a:x}"), f, a, Ending::Fault { at: a, write: true }); }
        // From a page that can be read into one that cannot, and from one that can be written into one that can only be read.
        for a in (1..size).map(|n| BINK_END - n) { fault(&format!("{name} at {a:x}"), f, a, Ending::Fault { at: a, write: false }); }
        for a in (1..size).map(|n| 0xe9_6000 - n) { fault(&format!("{name} at {a:x}"), f, a, Ending::Fault { at: a, write: true }); }
        fault(&format!("{name} in the arena"), f, ar + 0x2000, Ending::Returned);
    }
    for (name, f, size, write) in [("read", read_eax as GuestFn, 4, false), ("write", write_eax, 4, true), ("read double", float_eax, 8, false), ("write double", float_to_eax, 8, true),
        ("read vector", vector_eax, 16, false), ("write vector", vector_to_eax, 16, true), ("fstp tbyte", long_double_to_eax, 10, true), ("push", push_eax, 4, true)] {
        for a in far.into_iter().chain((1..size).map(|n| end - n)) { fault(&format!("{name} at {a:x}"), f, a, Ending::Fault { at: a, write }); }
        for a in (1..size).map(|n| BINK_END - n) { fault(&format!("{name} at {a:x}"), f, a, Ending::Fault { at: a, write }); }
        for a in [TEXT].into_iter().chain((1..size).map(|n| 0xe9_6000 - n)) { fault(&format!("{name} at {a:x}"), f, a, if write { Ending::Fault { at: a, write } } else { Ending::Returned }); }
    }
    fault("copy from nowhere to nowhere", copy, absent, Ending::Fault { at: absent, write: false });
    fault("copy to nowhere", copy, ar, Ending::Fault { at: 0, write: true });
    fault("copy of the arena's end", |c| unsafe { c.edx = 0x1a30_0000; copy(c) }, end - 0x21, Ending::Fault { at: end - 1, write: false });
    fault("copy of the arena's end, bytes", |c| unsafe { c.edx = 0x1a30_0000; copy_bytes(c) }, end - 0x105, Ending::Fault { at: end, write: false });
    fault("copy beyond the arena", |c| unsafe { c.edx = 0x1a20_0000 - 0x22; copy(c) }, 0x1a30_0000, Ending::Fault { at: end - 2, write: true });
    fault("fill backwards", fill_back, ar + 0x42, Ending::Fault { at: ar - 2, write: true });
    fault("below the stack, backwards", backwards, 0x1a30_0000, Ending::Fault { at: 0x1a2f_fffc, write: false });
    fault("divide", divide, 0, Ending::Divide);
    fault("overflow", overflow, 0, Ending::Divide);
    fault("divide 8 bits", divide8, 0, Ending::Divide);
    fault("stop", ends, 0, Ending::Stop(0x11));
    fault("bad switch", ends, 1, Ending::BadSwitch(0x22));
    fault("unsupported", ends, 2, Ending::Unsupported(0x33));
    fault("noreturn", ends, 3, Ending::ReturnedFromNoreturn(0x44));
    fault("resumable", ends, 4, Ending::Fault { at: 0, write: false });
    fault("int3", ends, 5, Ending::Other(0x8000_0003));
    fault("ud2", ends, 6, Ending::Other(0xc000_001d));
    fault("hlt", ends, 7, Ending::Other(0xc000_0096));
    for _ in 0..3 { fault("stack used up", recursion, 0, Ending::Other(0xc000_00fd)); }
    let direction: u32;
    unsafe { asm!("pushfd", "pop {}", out(reg) direction) };
    t.is("direction flag", direction & 0x400, 0);

    // The unit and fs:[0].
    let host = unsafe { (fs_r32(0), stmxcsr(), Cpu::new().fcw()) };
    for _ in 0..20 { t.is("fault with values in the unit", w.run(unit_then_fault, &mut cpu(w), &mut Silent, 100), Ending::Fault { at: 0, write: true }); }
    let mut c = cpu(w);
    t.is("settings", (w.run(settings, &mut c, &mut Silent, 100), c.eax, c.st(0).to_f64()), (Ending::Returned, 0x7f, 1.0));
    t.is("settings after", (w.after.control, w.after.mxcsr, w.after.chain), (0x7f, 0x9fc0, 0x1234));
    t.is("settings and fault", w.run(settings_and_fault, &mut cpu(w), &mut Silent, 100), Ending::Fault { at: 0, write: true });
    t.is("settings after fault", (w.after.control, w.after.mxcsr, w.after.chain), (0x7f, 0x9fc0, sp));
    t.is("this program's settings", unsafe { (fs_r32(0), stmxcsr() & !0x3f, Cpu::new().fcw()) }, (host.0, host.1 & !0x3f, host.2));
    t.is("nothing", (w.run(nothing, &mut cpu(w), &mut Silent, 100), w.after), (Ending::Returned, w.before));
    t.is("x87 exception", w.run(unmasked, &mut cpu(w), &mut Silent, 100), Ending::Other(0xc000_008e));

    t.is("no flags in the beginning", (w.run(flags_kept, &mut cpu(w), &mut Silent, 100), w.after.status & 0x7f), (Ending::Returned, 0x20));
    let (mut c, mut e) = (cpu(w), Busy(0));
    t.is("x87 flags are the program's own", (w.run(flags_kept, &mut c, &mut e, 100), c.ebx & 0xff, w.after.status & 0x7f, e.0), (Ending::Returned, 0x20, 0x20, 2));
    t.is("the SSE unit's too", w.after.mxcsr, 0x1f80);
    t.is("unmasked late, not met", w.run(unmasked_late, &mut cpu(w), &mut Busy(0), 100), Ending::Returned);
    t.is("its settings", (w.after.control, w.after.status & 0x7f), (0x27b, 4));
    let mut c = cpu(w);
    c.edx = 1;
    t.is("unmasked late, met", w.run(unmasked_late, &mut c, &mut Busy(0), 100), Ending::Other(0xc000_008e));
    t.is("unmasked early", w.run(unmasked_early, &mut cpu(w), &mut Busy(0), 100), Ending::Returned);
    t.is("unmasked in SSE", w.run(unmasked_sse, &mut cpu(w), &mut Busy(0), 100), Ending::Other(0xc000_02b5));
    t.is("this program's settings again", unsafe { (fs_r32(0), stmxcsr() & !0x3f, Cpu::new().fcw()) }, (host.0, host.1 & !0x3f, host.2));
    t.is("an event that waits", w.run(endless_events_3, &mut cpu(w), &mut Sleeper, 20), Ending::Returned);
    w.reset();

    // This program's own memory lies above most rubbish; reading the stack's guard page would take it away.
    let limit = unsafe { fs_r32(8) };
    t.is("heap and stack lie high", (Box::new(1u32).as_ref() as *const u32 as u32 >= 0x4300_0000, limit >= 0x4300_0000), (true, true));
    t.is("guard page", (w.absent(limit - 4096, false), w.absent(limit, false)), (false, false));
    #[inline(never)]
    fn deep(n: u32) -> u32 { let mut a = [n; 0x4000]; std::hint::black_box(&mut a); if n == 0 { 0 } else { deep(n - 1) + a[n as usize] } }
    deep(12);
    let mut c = cpu(w);
    t.is("lowest stack address", (w.run(stack_limit, &mut c, &mut Silent, 100), c.eax), (Ending::Returned, limit));
    if cfg!(panic = "unwind") {
        std::panic::set_hook(Box::new(|_| {}));
        for a in [w.teb + 0x34, w.teb, TEXT, 0xe9_5ffe] {
            let old = unsafe { r32(a) };
            t.is(&format!("put at {a:x} is refused"), std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.put(a, &[1, 2, 3, 4]))).is_err(), true);
            t.is("and changes nothing", unsafe { r32(a) }, old);
        }
        let _ = std::panic::take_hook();
    }

    // Events.
    let mut s = script(vec![Answer::Done, Answer::Done, Answer::Done]);
    let mut c = cpu(w);
    t.is("calls", (w.run(calls, &mut c, &mut s, 100), c.ebx, c.esi, c.edi, c.esp), (Ending::Returned, 0x901, 0x902, 0x903, sp + 4));
    let first = (Event::Call { to: 0x2003, run: nothing as GuestFn }, 0x111);
    t.is("their events", s.seen.clone(), vec![first, (Event::Indirect { to: 0x2003, from: None }, 0x222), (Event::Indirect { to: 0x1234_5678, from: Some(0x99) }, 0x333)]);
    // `run` may have a handler of its own in front.
    t.is("fs:[0] in an event", (s.chain.contains(&host.0), s.chain.last()), (true, Some(&!0)));
    let mut c = cpu(w);
    t.is("calls entered", (w.run(calls, &mut c, &mut script(vec![Answer::Enter, Answer::Enter]), 100), c.ebx, c.esi, c.edi), (Ending::Returned, 1, 1, 0x903));
    t.is("untranslated entered", w.run(calls, &mut cpu(w), &mut script(vec![Answer::Enter, Answer::Enter, Answer::Enter]), 100), Ending::Fault { at: 0x1234_5678, write: false });
    let mut s = script(vec![Answer::Enter, Answer::Enter]);
    s.quit_at = 2;
    w.reset();
    t.is("nested quit", (w.run(nested, &mut cpu(w), &mut s, 100), s.seen.len()), (Ending::Quit, 3));
    t.is("pages of a run that quit", w.dirty(), vec![ar / 4096, stack_page]);
    w.reset();
    let mut s = script(vec![]);
    s.panic = true;
    if cfg!(panic = "unwind") {
        std::panic::set_hook(Box::new(|_| {}));
        t.is("panic in an event", std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| w.run(calls, &mut cpu(w), &mut s, 100))).is_err(), true);
        let _ = std::panic::take_hook();
    }
    t.is("small after all that", w.run(small, &mut cpu(w), &mut Silent, 100), Ending::Returned);

    // Endless loops.
    for (what, f) in [("endless", endless as GuestFn), ("endless fill", endless_fill), ("endless events", endless_events)] {
        for ms in [20, 100] {
            let mut c = cpu(w);
            c.eax = ar;
            let (now, before) = (Instant::now(), used());
            t.is(what, w.run(f, &mut c, &mut Silent, ms), Ending::Hang);
            let (took, own) = (now.elapsed().as_millis() as u32, used() - before);
            println!("{what}: {ms} ms allowed, {own} ms used, {took} ms taken");
            t.is("in time", took >= ms && own >= ms && own < ms + 200, true);
        }
    }
    w.reset();
    t.is("all as in the beginning", w.areas_differ(), 0);
    t
}

/// Milliseconds that this thread has worked.
fn used() -> u32 {
    #[link(name = "kernel32")]
    unsafe extern "system" { fn GetCurrentThread() -> u32; fn GetThreadTimes(h: u32, a: &mut u64, b: &mut u64, kernel: &mut u64, user: &mut u64) -> i32; }
    let mut t = [0; 4];
    let [a, b, kernel, user] = &mut t;
    unsafe { GetThreadTimes(GetCurrentThread(), a, b, kernel, user) };
    ((*kernel + *user) / 10_000) as u32
}
/// Bytes of the arena and the stack that are not zero, and of the modules' data that are not the file's.
trait Differ { fn areas_differ(&self) -> usize; }
impl Differ for World {
    fn areas_differ(&self) -> usize {
        let zero = |(a, n): (u32, u32)| (a..a + n).filter(|&a| unsafe { r8(a) } != 0).count();
        // The test's image files are the original ones, except for the import slots.
        let slots = self.imports.iter().map(|i| (i.0 - 0x40_0000) as usize..(i.0 - 0x40_0000) as usize + 4).collect::<Vec<_>>();
        zero(self.arena) + zero(self.stack) + self.code.iter().map(|(base, bytes)| bytes.iter().enumerate().filter(|&(n, b)| unsafe { r8(base + n as u32) } != *b && !(*base == 0x40_0000 && slots.iter().any(|s| s.contains(&n))) && self.imports.iter().all(|i| !(i.0..i.0 + 4).contains(&(base + n as u32)))).count()).sum::<usize>()
    }
}

fn times(w: &mut World) {
    let mut time = |what: &str, count: u32, f: &mut dyn FnMut(&mut World)| {
        // Small portions, so that some are not disturbed by whatever else the machine does.
        let mut all: Vec<f64> = (0..500).map(|_| { let t = Instant::now(); for _ in 0..count / 100 { f(w) } t.elapsed().as_secs_f64() * 1e6 / (count / 100) as f64 }).collect();
        all.sort_by(f64::total_cmp);
        println!("{what}: {:.2} us, half of the time {:.2} us", all[0], all[250]);
    };
    time("run, function without memory", 100_000, &mut |w| { let mut c = cpu(w); w.run(nothing, &mut c, &mut Silent, 100); });
    time("small: run, dirty, reset", 20_000, &mut |w| { let mut c = cpu(w); w.run(small, &mut c, &mut Silent, 100); w.dirty(); w.reset(); });
    time("dirty without changes", 20_000, &mut |w| { let mut c = cpu(w); w.run(nothing, &mut c, &mut Silent, 100); w.dirty(); });
    time("small: run x 10", 20_000, &mut |w| { let mut c = cpu(w); for _ in 0..10 { w.run(small, &mut c, &mut Silent, 100); } });
    time("small: put x 3, run, dirty, reset", 20_000, &mut |w| { let mut c = cpu(w); w.put(c.esp, &[1; 16]); w.put(c.ecx, &[2; 64]); w.put(DATA, &[3; 4]); w.run(small, &mut c, &mut Silent, 100); w.dirty(); w.reset(); });
    time("200 pages: run, dirty, reset", 500, &mut |w| { let mut c = cpu(w); w.run(many, &mut c, &mut Silent, 100); w.dirty(); w.reset(); });
    time("three events: run", 100_000, &mut |w| { let mut c = cpu(w); w.run(calls, &mut c, &mut Silent, 100); });
    time("fault: run", 20_000, &mut |w| { let mut c = cpu(w); w.run(read_null, &mut c, &mut Silent, 100); });
    time("fault: run, dirty, reset", 20_000, &mut |w| { let mut c = cpu(w); w.run(read_null, &mut c, &mut Silent, 100); w.dirty(); w.reset(); });
    time("memory()", 20_000, &mut |w| { std::hint::black_box(w.memory()); });
}

/// Runs that end by themselves at about the moment the watchdog would end them.
fn stress(w: &mut World) -> i32 {
    /// Uses the heap, whose lock must not stay taken.
    struct Heap(Vec<Vec<u8>>, u32);
    impl Engine for Heap { fn event(&mut self, c: &mut Cpu, _: Event) -> Answer { self.0.push(vec![0; self.1 as usize % 3000]); self.1 = self.1.wrapping_mul(69069) + 1; if self.0.len() > 50 { self.0.clear() } c.esp += 4; Answer::Done } }
    let (mut e, mut count, mut wrong, host) = (Heap(Vec::new(), 1), [0; 4], 0, unsafe { (fs_r32(0), Cpu::new().fcw()) });
    let mut c = cpu(w);
    (c.eax, c.ebx) = (w.arena.0, 1_000_000);
    let t = Instant::now();
    w.run(spin, &mut c, &mut e, 1000);
    let ten = (10e6 / t.elapsed().as_secs_f64() / 1000.0) as u32;
    for n in 0..2000u32 {
        let mut c = cpu(w);
        (c.eax, c.edx) = (w.arena.0, [0, 1, 2, 60_000][n as usize % 4]);
        c.ebx = if c.edx > 2 { 1000 } else { ten / 100 * (80 + n % 60) };
        let r = w.run(spin, &mut c, &mut e, 1);
        let wanted = [Ending::Returned, Ending::Fault { at: 0, write: true }, Ending::Stop(5), Ending::Returned][n as usize % 4];
        if r == Ending::Hang { count[n as usize % 4] += 1 } else if r != wanted { wrong += 1; println!("WRONG {r:?} instead of {wanted:?}") }
        if unsafe { (fs_r32(0), Cpu::new().fcw()) } != host { wrong += 1; println!("WRONG settings after {n}") }
        if n % 3 == 0 { w.dirty(); w.reset(); if unsafe { r32(w.arena.0) } != 0 { wrong += 1; println!("WRONG memory after {n}") } }
    }
    println!("ended by the watchdog, of 500 each: {count:?}; {wrong} wrong");
    (wrong != 0) as i32
}

fn shard(mut w: World, options: &[String]) -> i32 {
    let value = |name: &str| options.iter().position(|o| o == name).map(|n| options[n + 1].as_str());
    let (k, n) = value("--shard").and_then(|v| v.split_once('/')).map(|(a, b)| (a.parse::<usize>().unwrap(), b.parse::<usize>().unwrap())).unwrap();
    if options.iter().any(|o| o == "--crash") {
        let after = value("--after").map(|v| u32::from_str_radix(v, 16).unwrap());
        let mine: Vec<u32> = w.functions.iter().map(|f| f.va).enumerate().filter(|x| x.0 % n == k).map(|x| x.1).collect();
        let from = after.map_or(0, |a| mine.iter().position(|&v| v == a).unwrap() + 1);
        for &va in &mine[from..] {
            native::announce(va);
            match va {
                0x2003 => unsafe { r32(0x20); },
                0x2005 => loop { std::hint::spin_loop() },
                0x2007 => std::process::abort(),
                0x2009 => panic!("a mistake in the engine"),
                0x3001 => unsafe { asm!("mov esp, 0", "push eax") },
                _ => println!("done {va:x} by {k}/{n}"),
            }
        }
        return 0;
    }
    if options.iter().any(|o| o == "--time") { times(&mut w); return 0; }
    if options.iter().any(|o| o == "--stress") { return stress(&mut w); }
    if options.iter().any(|o| o == "--talk") { for line in 0..100_000 { native::announce(0x2001); println!("line {line} by {k}/{n}"); } return 0; }
    let t = tests(&mut w);
    println!("part {k}/{n}: {} right, {} wrong", t.good, t.bad);
    (t.bad != 0) as i32
}

fn prepare(to: &str, game: &str) {
    std::fs::create_dir_all(to).unwrap();
    for (n, f) in ["Conquest.exe", "binkw32.dll"].iter().enumerate() {
        let i = conquest_pe::Image::parse(&std::fs::read(format!("{game}/{f}")).unwrap()).unwrap();
        std::fs::write(format!("{to}/image-{n}.bin"), &i.mapped).unwrap();
    }
    let mut lines = "2001\t0\t12\t7\t1\t0\t8d5\t8\tRP\tsmall thing\t2001-2010,2010-2020\t2005>3000,2006>?\t2007:1c\n".to_string();
    for (va, _) in &FUNCTIONS[1..] { lines += &format!("{va:x}\t0\t707ff\t707ff\t1\t0\t0\t?\t-\tf_{va:x}\t\t\t\n"); }
    std::fs::write(format!("{to}/functions.tsv"), lines).unwrap();
}

/// Runs this program in all its modes and looks at what comes out.
fn check(tables: &str, game: &str) -> i32 {
    use std::process::{Command, Stdio};
    let start = |tables: &str, options: &str| { let mut c = Command::new(std::env::current_exe().unwrap()); c.args([tables, game]).args(options.split(' ')); c };
    // Exit code, sorted lines, messages.
    let run = |tables: &str, options: &str| {
        let o = start(tables, options).output().unwrap();
        let mut lines: Vec<String> = String::from_utf8_lossy(&o.stdout).lines().filter(|l| !l.contains(" ms allowed, ")).map(String::from).collect();
        lines.sort();
        (o.status.code().unwrap(), lines, String::from_utf8_lossy(&o.stderr).into_owned())
    };
    let mut t = Tests { good: 0, bad: 0 };
    for jobs in ["1", "3", "8"] {
        let (code, lines, _) = run(tables, &format!("--jobs {jobs}"));
        t.is("tests", (code, lines.len().to_string().as_str(), lines.iter().filter(|l| l.starts_with("part ") && l.ends_with(", 0 wrong")).count() == lines.len()), (0, jobs, true));
        println!("{}", lines.join("\n"));
    }
    let (code, lines, _) = run(tables, "--stress --jobs 4");
    t.is("stress", (code, lines.len(), lines.iter().all(|l| l.ends_with("; 0 wrong"))), (0, 4, true));
    println!("{}", lines.join("\n"));
    let failed = if cfg!(panic = "unwind") { "0x65" } else { "0xc0000409" };
    for jobs in [2, 7] {
        let (code, lines, messages) = run(tables, &format!("--crash --patience 5 --jobs {jobs}"));
        let mine = |n: usize| format!("{}/{jobs}", n % jobs);
        let wanted = ["crashed 00002003 exit code 0xc0000005".into(), "crashed 00002005 no sign of life for 5 seconds".into(), "crashed 00002007 exit code 0xc0000409".into(), format!("crashed 00002009 exit code {failed}"),
            lines.iter().find(|l| l.starts_with("crashed 00003001 exit code 0xc0")).cloned().unwrap_or_default(), format!("done 2001 by {}", mine(0)), format!("done 3003 by {}", mine(6)), format!("done 3005 by {}", mine(7))];
        t.is("crashes", (code, lines), (1, wanted.to_vec()));
        if t.bad != 0 { println!("{messages}"); }
    }
    // Tables that do not fit.
    let list = std::fs::read_to_string(format!("{tables}/functions.tsv")).unwrap();
    let other = format!("{tables}/other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::copy(format!("{tables}/image-0.bin"), format!("{other}/image-0.bin")).unwrap();
    let with = |text: String| { std::fs::write(format!("{other}/functions.tsv"), text).unwrap(); run(&other, "--crash --jobs 7 --patience 5") };
    let (code, lines, _) = with(list.replace("2005\t", "99999\t"));
    t.is("functions on one side only", (code, lines.iter().filter(|l| l.starts_with("not tested")).cloned().collect::<Vec<_>>()), (1, vec![
        "not tested, because in functions.tsv, but not in this program: 1 functions: 00099999".to_string(), "not tested, because in this program, but not in functions.tsv: 1 functions: 00002005".to_string()]));
    for (what, text, message) in [("wrong line", list.replace("2005\t0", "2005\tx"), "line 3 is wrong"), ("module without image", list.replace("2005\t0", "2005\t1"), "00002005 is in module 1, of which there is no image-1.bin")] {
        let (code, lines, message_found) = with(text);
        t.is(what, (code, lines, message_found.contains(message)), (2, vec![], true));
    }
    let (code, _, message) = run(tables, "--jobs many");
    t.is("wrong option", (code, message.trim()), (2, "--jobs needs a number"));
    // Someone who looks away for a while, and someone who has seen enough.
    let mut child = start(tables, "--talk --jobs 3 --patience 2").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    std::thread::sleep(std::time::Duration::from_secs(6));
    let mut lines = String::new();
    std::io::Read::read_to_string(child.stdout.as_mut().unwrap(), &mut lines).unwrap();
    t.is("slow reader", (child.wait().unwrap().code(), lines.lines().count(), lines.contains("crashed")), (Some(0), 300_000, false));
    let now = Instant::now();
    let mut child = start(tables, "--talk --jobs 3").stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut out = child.stdout.take().unwrap();
    std::io::Read::read(&mut out, &mut [0; 1000]).unwrap();
    drop(out);
    let end = child.wait_with_output().unwrap();
    t.is("closed output", (end.status.code(), String::from_utf8_lossy(&end.stderr).contains("cannot write the results"), now.elapsed().as_secs() < 20), (Some(2), true, true));
    println!("all together: {} right, {} wrong", t.good, t.bad);
    (t.bad != 0) as i32
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    if a.get(1).is_some_and(|x| x == "prepare") { return prepare(&a[2], &a[3]); }
    if a.get(1).is_some_and(|x| x == "check") { std::process::exit(check(&a[2], &a[3])) }
    native::start(FUNCTIONS, shard)
}
