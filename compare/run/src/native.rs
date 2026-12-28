//! Agent "native": the process and the translated side.
//!
//! `compare.exe <folder with functions.tsv and image-N.bin> <folder with Conquest.exe and binkw32.dll> [--jobs N] [--patience SECONDS] [options for shard]`
//!
//! The first process only starts children and watches them. A child gets the
//! game's address ranges before anything else in it can claim them, maps the
//! files there and calls `shard` with the remaining options and `--shard k/N`.
//! If it dies or shows no sign of life, the parent reports the function it
//! had announced as `crashed <va> <how>` and starts it again with `--after <va>`.
//! The exit code is the highest of all children's, at least 1 after a crash or if
//! functions.tsv and the program do not have the same functions, 2 if the work could not be done.

use crate::{Answer, Ending, Engine, Event, Function};
use conquest_cpu::{Cpu, GuestFn, fs_r32, fs_w32, ldmxcsr, stmxcsr};
use conquest_pe::Image;
use core::arch::{asm, naked_asm};
use core::sync::atomic::{AtomicPtr, AtomicU32, Ordering::SeqCst};
use iced_x86::{Decoder, DecoderOptions, InstructionInfoFactory, OpAccess, Register};
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const PAGE: u32 = 4096;
/// The modules in the order of functions.tsv; a later one counts if its image-N.bin is there.
const FILES: [&str; 2] = ["Conquest.exe", "binkw32.dll"];
/// Everything else the game's code may touch lies in one reserved range, the same in every run:
/// addresses that imports have, arena and stack, each with nothing around it.
const BLOCK: u32 = 0x1a00_0000;
const BLOCK_SIZE: u32 = 0x40_0000;
const ARENA: (u32, u32) = (BLOCK + 0x10_0000, 0x10_0000);
const STACK: (u32, u32) = (BLOCK + 0x30_0000, 0x4_0000);
/// A child has its heap and stacks from here on. Rubbish used as an address mostly lies below and hardly ever in the
/// next 100 MB (51 of 27,000 times), so it meets nothing, as in the interpreter, instead of this program's memory.
/// Linking the program itself with /BASE:0x43000000 helps too.
const LOW: u32 = 0x4300_0000;
const CHILD: &str = "CONQUEST_COMPARE_CHILD";

// ---- memory ----

/// Settings of the thread that translated code uses directly.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Unit {
    /// x87 control word.
    pub control: u16,
    /// Low byte of the x87 status word: the exception flags. A run begins without any, and what the
    /// engine does during events leaves none.
    pub status: u16,
    pub mxcsr: u32,
    /// fs:[0], the first exception handler's record.
    pub chain: u32,
}

/// Memory that code can change. Windows notes which pages were written. `first` is read-only, out of reach of wild writes.
struct Area { start: u32, first: &'static [u8], marks: Vec<u8>, fresh: Vec<u32> }
/// Differs from `first`.
const CHANGED: u8 = 1;
/// Not told by `dirty` yet.
const NEW: u8 = 2;
/// Known to have been written, so Windows has to forget about it before the next run. Not earlier:
/// the first write after that takes a while.
const FRESH: u8 = 4;

pub struct World {
    pub functions: Vec<Function>,
    /// Address and bytes of each module with patches applied, for fetching code.
    pub code: Vec<(u32, Vec<u8>)>,
    /// Readable ranges for the interpreter: start, end, writable. Includes arena, stack and the beginning of the thread's
    /// block. They overlap: a module's writable parts are also within its whole range.
    pub regions: Vec<(u32, u32, bool)>,
    /// Start and size.
    pub arena: (u32, u32),
    pub stack: (u32, u32),
    pub teb: u32,
    /// Import table slots: address, value (each a different address where nothing is), `dll!name`.
    pub imports: Vec<(u32, u32, String)>,
    /// What a run begins with, and what the last one ended with.
    pub before: Unit,
    pub after: Unit,
    areas: Vec<Area>,
    changed: Vec<u32>,
    new: Vec<u32>,
    ran: bool,
}

impl World {
    /// Changes memory for the coming case; `reset` undoes it. Not for the thread's block, which is the
    /// real one: only its first word can be chosen, in `before.chain`.
    pub fn put(&mut self, at: u32, data: &[u8]) {
        let end = at as u64 + data.len() as u64;
        assert!(self.regions.iter().any(|r| r.2 && r.0 != self.teb && at >= r.0 && end <= r.1 as u64), "put {at:#x}+{:#x} outside the program's writable memory", data.len());
        self.collect();
        unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), at as *mut u8, data.len()) };
        if data.is_empty() { return; }
        for page in at / PAGE..=(at + data.len() as u32 - 1) / PAGE { self.mark(page, CHANGED | FRESH); }
    }
    /// Pages changed since the last call or `reset`, not counting `put`. Page numbers, sorted.
    pub fn dirty(&mut self) -> Vec<u32> {
        self.collect();
        for &p in &self.new { let (a, n) = area(&mut self.areas, p); a.marks[n] &= !NEW; }
        self.new.sort_unstable();
        core::mem::take(&mut self.new)
    }
    /// Puts every page changed since the last `reset` back to its first content. (fs:[0] belongs to this
    /// program again as soon as `run` is over; its last value is in `after`.)
    pub fn reset(&mut self) {
        self.collect();
        self.new.clear();
        for p in core::mem::take(&mut self.changed) {
            let (a, n) = area(&mut self.areas, p);
            a.marks[n] &= FRESH;
            unsafe { core::ptr::copy_nonoverlapping(a.first[n * PAGE as usize..].as_ptr(), (p * PAGE) as *mut u8, PAGE as usize) };
            self.mark(p, FRESH);
        }
    }
    fn mark(&mut self, page: u32, what: u8) {
        let (a, n) = area(&mut self.areas, page);
        let added = what & !a.marks[n];
        a.marks[n] |= what;
        if added & FRESH != 0 { a.fresh.push(page); }
        if added & CHANGED != 0 { self.changed.push(page); }
        if added & NEW != 0 { self.new.push(page); }
    }
    /// Asks Windows which pages the last runs wrote.
    fn collect(&mut self) {
        if !core::mem::take(&mut self.ran) { return; }
        // A larger buffer takes longer, even if little is found.
        let mut found = [0u32; 32];
        for n in 0..self.areas.len() {
            let (mut at, end) = (self.areas[n].start, self.areas[n].start + self.areas[n].first.len() as u32);
            while at < end {
                let (mut count, mut unit) = (found.len() as u32, 0);
                let r = unsafe { GetWriteWatch(0, at, end - at, found.as_mut_ptr(), &mut count, &mut unit) };
                assert!(r == 0, "GetWriteWatch failed at {at:#x}");
                for &f in &found[..count as usize] { self.mark(f / PAGE, CHANGED | NEW | FRESH); }
                if count < found.len() as u32 { break; }
                at = found[count as usize - 1] + PAGE;
            }
        }
    }
    /// Memory for the interpreter: this process's, with fs:[0] as a run finds it.
    pub fn memory(&self) -> base::Memory {
        let mut m = base::Memory { regions: self.regions.iter().map(|&(start, end, writable)| base::Region { start, end, writable }).collect(), ..Default::default() };
        let _ = m.write(self.teb, &self.before.chain.to_le_bytes());
        m
    }
    /// Whether an access by translated code fails there and does nothing else. An address outside `regions`
    /// can belong to this program; a run that uses it proves nothing and may do harm.
    pub fn absent(&self, at: u32, write: bool) -> bool {
        let mut i = [0u32; 7];
        if at < 0x1_0000 || unsafe { VirtualQuery(at, &mut i, 28) } == 0 || i[4] != 0x1000 { return true; }
        // Protection: anything but "no access" can be read, some can be written. Guard pages (0x100) are the ends of
        // this program's stacks: the first access fails, but then they are guarded no longer.
        i[5] & 0x100 == 0 && (i[5] & 1 != 0 || write && i[5] & 0xcc == 0)
    }
    /// An access violation the way an interpreter sees it: `at` is the operand's first byte even if only its end is
    /// on a bad page, and what reads before it writes, like `add [x], y`, fails when it reads if it cannot even do that.
    /// The processor calls it a write from the start, and the compiler makes such instructions out of separate reads and
    /// writes. Violations of other rules Windows reports as reads at !0: the end of the address space inside an operand, where
    /// the same processor sometimes sees this and sometimes an ordinary fault, or a misaligned operand, or a wrong value for
    /// mxcsr. None if no operand is there. `r`: registers of the instruction, see `FAULT`.
    fn operand(&self, at: u32, write: bool, r: &[u32; 11]) -> Option<(u32, bool)> {
        let [edi, esi, ebx, edx, ecx, eax, ebp, eip, _, _, esp] = *r;
        // It may have been a jump to nowhere, if the stack is destroyed.
        if self.absent(eip, false) || self.absent(eip.wrapping_add(14), false) { return Some((at, write)); }
        let i = Decoder::with_ip(32, unsafe { core::slice::from_raw_parts(eip as *const u8, 15) }, eip as u64, DecoderOptions::NONE).decode();
        use Register::*;
        let value = |r: Register, _: usize, _: usize| Some(match r { EAX => eax, ECX => ecx, EDX => edx, EBX => ebx, ESP => esp, EBP => ebp, ESI => esi, EDI => edi, FS => self.teb, _ => 0 } as u64);
        InstructionInfoFactory::new().info(&i).used_memory().iter().find_map(|m| {
            use OpAccess::*;
            let start = m.virtual_address(0, value)? as u32;
            let (reads, writes) = (matches!(m.access(), Read | CondRead | ReadWrite | ReadCondWrite), matches!(m.access(), Write | CondWrite | ReadWrite | ReadCondWrite));
            // Of a repeated instruction the round that failed.
            let size = match m.memory_size().size() { 0 => i.memory_size().size(), n => n } as u32;
            let here = at.wrapping_sub(start) < size && if write { writes } else { reads || at == !0 };
            let unreadable = || self.absent(start, false) || self.absent(start.wrapping_add(size - 1), false);
            here.then(|| (start, if write { !(reads && unreadable()) } else { !reads }))
        }).or((at != !0).then_some((at, write)))
    }
    /// Runs a translated function until it returns or ends some other way. `c` holds only what was
    /// stored there when it did not return by itself. A `Fault` is as `operand` says, but operands of 8 and
    /// 16 bytes the compiler may have split, and it takes the parts in any order: then `at` is the first byte of
    /// one of them. `Other(c0000005)` is an access violation for another reason than the address.
    /// `milliseconds`: of this thread's own time, events included.
    pub fn run(&mut self, f: GuestFn, c: &mut Cpu, e: &mut dyn Engine, milliseconds: u32) -> Ending {
        for a in &mut self.areas {
            // One call for everything is worth three for single pages.
            let all = a.fresh.len() > 3;
            if all { unsafe { ResetWriteWatch(a.start, a.first.len() as u32) }; }
            for p in a.fresh.drain(..) {
                a.marks[(p - a.start / PAGE) as usize] &= !FRESH;
                if !all { unsafe { ResetWriteWatch(p * PAGE, PAGE) }; }
            }
        }
        self.ran = true;
        unsafe {
            let host = Unit::now();
            HOST = host;
            ENGINE = Some(core::mem::transmute::<&mut dyn Engine, *mut dyn Engine>(e));
            (ENDING, FAULT, QUIT, CHAIN) = (Ending::Returned, None, false, self.before.chain);
            LIMIT.store(milliseconds, SeqCst);
            RUNS.fetch_add(1, SeqCst);
            sign();
            asm!("fninit", options(nostack));
            self.before.set();
            guarded(enter, f, c);
            self.after = Unit { chain: CHAIN, ..Unit::now() };
            // A run cut short may leave values in the unit.
            asm!("fninit", options(nostack));
            host.set();
            match (ENDING, FAULT) {
                (Ending::Fault { at, write }, Some(r)) => self.operand(at, write, &r).map_or(Ending::Other(VIOLATION), |(at, write)| Ending::Fault { at, write }),
                (e, _) => { if e == Ending::Other(OVERFLOW) { _resetstkoflw(); stretch(); } e }
            }
        }
    }
}
/// Uses more of this thread's stack than anything else is going to, so that its limit, which the game's code can read
/// at fs:[8], does not change between the interpreter's run and the translation's.
#[inline(never)]
fn stretch() { core::hint::black_box(&mut core::mem::MaybeUninit::<[u8; 1 << 20]>::uninit()); }
fn area(areas: &mut [Area], page: u32) -> (&mut Area, usize) {
    let a = areas.iter_mut().find(|a| page * PAGE >= a.start && page * PAGE - a.start < a.first.len() as u32).expect("page in writable memory");
    let n = (page - a.start / PAGE) as usize;
    (a, n)
}

impl Unit {
    fn now() -> Unit {
        let (mut control, mut status) = (0u16, 0u16);
        unsafe { asm!("fnstcw word ptr [{}]", "fnstsw word ptr [{}]", in(reg) &mut control, in(reg) &mut status, options(nostack)) };
        Unit { control, status: status & 0xff, mxcsr: stmxcsr(), chain: unsafe { fs_r32(0) } }
    }
    /// All but `status` and `chain`.
    fn set(&self) {
        unsafe {
            asm!("fldcw word ptr [{}]", in(reg) &self.control, options(nostack));
            ldmxcsr(self.mxcsr);
        }
    }
}

// ---- running translated code ----
// One thread does, so the state of its run is simply global. Leaving a run early
// throws away the frames of translated code, which own nothing.

const IDLE: u32 = 0;
const RUNNING: u32 = 1;
/// In the middle of an event.
const ENGINE_WORKS: u32 = 2;
static STATE: AtomicU32 = AtomicU32::new(IDLE);
/// The exception handler is at work.
static BUSY: AtomicU32 = AtomicU32::new(0);
/// Number of runs, milliseconds allowed for this one, number of the run that took too long.
static RUNS: AtomicU32 = AtomicU32::new(0);
static LIMIT: AtomicU32 = AtomicU32::new(0);
static OVERDUE: AtomicU32 = AtomicU32::new(0);
/// Stack pointer to go back to.
static mut SAVED: u32 = 0;
/// fs:[0] at the start and at the end of a run.
static mut CHAIN: u32 = 0;
static mut ENDING: Ending = Ending::Returned;
/// Registers of the instruction that caused an access violation: edi esi ebx edx ecx eax ebp eip cs flags esp.
static mut FAULT: Option<[u32; 11]> = None;
static mut ENGINE: Option<*mut dyn Engine> = None;
static mut HOST: Unit = Unit { control: 0, status: 0, mxcsr: 0, chain: 0 };
static mut QUIT: bool = false;
static mut THREAD: u32 = 0;
static TABLE: OnceLock<HashMap<u32, GuestFn>> = OnceLock::new();

const OVERFLOW: u32 = 0xc000_00fd;
const VIOLATION: u32 = 0xc000_0005;

/// For the engine: once the current `event` has returned, whatever its answer, the run ends with `Quit`.
pub fn quit() { unsafe { QUIT = true } }

#[allow(improper_ctypes_definitions)]
// "C-unwind", or the compiler would add an exception handler of its own and with it change fs:[0].
unsafe extern "C-unwind" fn enter(f: GuestFn, c: *mut Cpu) { unsafe { f(&mut *c) } }

/// Calls `f(g, c)` in such a way that `leave_run` can be jumped to from anywhere inside.
#[unsafe(naked)]
#[allow(improper_ctypes_definitions)]
unsafe extern "C" fn guarded(f: unsafe extern "C-unwind" fn(GuestFn, *mut Cpu), g: GuestFn, c: *mut Cpu) {
    naked_asm!(
        "push ebp", "push ebx", "push esi", "push edi", "push dword ptr fs:[0]",
        "mov dword ptr [{saved}], esp",
        "mov eax, dword ptr [{chain}]", "mov dword ptr fs:[0], eax",
        "mov eax, dword ptr [esp + 24]",
        "push dword ptr [esp + 32]", "push dword ptr [esp + 32]",
        "mov dword ptr [{state}], 1",
        "call eax",
        "jmp {leave}",
        saved = sym SAVED, chain = sym CHAIN, state = sym STATE, leave = sym leave_run)
}
/// Goes back to the caller of `guarded`.
#[unsafe(naked)]
unsafe extern "C" fn leave_run() {
    naked_asm!(
        "mov dword ptr [{state}], 0", "mov dword ptr [{busy}], 0",
        "cld",
        "mov esp, dword ptr [{saved}]",
        "mov eax, dword ptr fs:[0]", "mov dword ptr [{chain}], eax",
        "pop dword ptr fs:[0]", "pop edi", "pop esi", "pop ebx", "pop ebp", "ret",
        state = sym STATE, busy = sym BUSY, saved = sym SAVED, chain = sym CHAIN)
}
fn leave(e: Ending) -> ! {
    unsafe {
        ENDING = e;
        asm!("jmp {}", sym leave_run, options(noreturn))
    }
}

/// Asks the engine, with this program's own settings in place.
unsafe fn event(c: &mut Cpu, e: Event) -> Answer {
    unsafe {
        let (chain, mxcsr, host) = (fs_r32(0), stmxcsr(), HOST);
        // The x87 unit's settings and exception flags as a whole: the engine may calculate too, and `fldcw`
        // alone would raise here what the program has unmasked but not met yet.
        let mut x87 = [0u32; 7];
        asm!("fnstenv [{}]", "fnclex", in(reg) &mut x87, options(nostack));
        fs_w32(0, host.chain);
        host.set();
        STATE.store(ENGINE_WORKS, SeqCst);
        let answer = match ENGINE { Some(engine) => (*engine).event(c, e), None => Answer::Done };
        STATE.store(RUNNING, SeqCst);
        fs_w32(0, chain);
        ldmxcsr(mxcsr);
        asm!("fnclex", "fldenv [{}]", in(reg) &x87, options(nostack));
        if QUIT { leave(Ending::Quit) }
        if OVERDUE.load(SeqCst) == RUNS.load(SeqCst) { leave(Ending::Hang) }
        answer
    }
}

// What translated code calls, see ../../../crates/link.
#[unsafe(no_mangle)]
unsafe fn on_call(c: &mut Cpu, va: u32, f: GuestFn) {
    unsafe { if let Answer::Enter = event(c, Event::Call { to: va, run: f }) { f(c) } }
}
#[unsafe(no_mangle)]
unsafe fn call_other(c: &mut Cpu, target: u32) { unsafe { indirect(c, target, None) } }
#[unsafe(no_mangle)]
unsafe fn jump_other(c: &mut Cpu, target: u32, from: u32) { unsafe { indirect(c, target, Some(from)) } }
unsafe fn indirect(c: &mut Cpu, to: u32, from: Option<u32>) {
    unsafe {
        if let Answer::Enter = event(c, Event::Indirect { to, from }) {
            // Where nothing is translated, going there counts as a fault.
            match TABLE.get().and_then(|t| t.get(&to)) { Some(f) => f(c), None => leave(Ending::Fault { at: to, write: false }) }
        }
    }
}
#[unsafe(no_mangle)]
unsafe fn resumable(c: &mut Cpu, _entry: u32, body: GuestFn) { unsafe { body(c) } }
#[unsafe(no_mangle)]
unsafe fn bad_switch(at: u32) -> ! { leave(Ending::BadSwitch(at)) }
#[unsafe(no_mangle)]
unsafe fn stop(at: u32) -> ! { leave(Ending::Stop(at)) }
#[unsafe(no_mangle)]
unsafe fn unsupported(at: u32) -> ! { leave(Ending::Unsupported(at)) }
#[unsafe(no_mangle)]
unsafe fn returned_from_noreturn(at: u32) -> ! { leave(Ending::ReturnedFromNoreturn(at)) }

#[repr(C)]
struct ExceptionRecord { code: u32, flags: u32, next: u32, address: u32, count: u32, info: [u32; 15] }
/// Indexes into the x86 CONTEXT structure, in 32-bit words.
const EDI: usize = 0x9c / 4;
const EIP: usize = 0xb8 / 4;
const ESP: usize = 0xc4 / 4;
const CONTEXT: usize = 0x2cc / 4;

/// Notes at once that it runs, so that the watchdog leaves it alone.
#[unsafe(naked)]
unsafe extern "system" fn on_exception(p: *const (*const ExceptionRecord, *mut u32)) -> i32 {
    naked_asm!("mov dword ptr [{busy}], 1", "jmp {caught}", busy = sym BUSY, caught = sym caught)
}
unsafe extern "system" fn caught(p: *const (*const ExceptionRecord, *mut u32)) -> i32 {
    unsafe {
        let (r, x) = (&*(*p).0, (*p).1);
        // 0xe06d7363 is a panic on its way through.
        if STATE.load(SeqCst) == RUNNING && r.code >> 31 != 0 && r.code != 0xe06d_7363 && GetCurrentThreadId() == THREAD {
            FAULT = Some(x.add(EDI).cast::<[u32; 11]>().read());
            ENDING = match r.code {
                VIOLATION if r.info[0] < 2 => Ending::Fault { at: r.info[1], write: r.info[0] == 1 },
                0xc000_0094 | 0xc000_0095 => Ending::Divide,
                code => Ending::Other(code),
            };
            *x.add(EIP) = leave_run as *const () as u32;
            *x.add(ESP) = SAVED;
            return -1;
        }
        BUSY.store(0, SeqCst);
        0
    }
}
/// Mistakes in the tool itself. The parent takes note and goes on with the next function.
unsafe extern "system" fn on_unhandled(p: *const (*const ExceptionRecord, *mut u32)) -> i32 {
    let r = unsafe { &*(*p).0 };
    eprintln!("the tool itself failed at function {:08x}: exception {:08x} at {:08x} ({:x} {:08x}), state {}", unsafe { (*SHARED.load(SeqCst)).va.load(SeqCst) }, r.code, r.address, r.info[0], r.info[1], STATE.load(SeqCst));
    unsafe { TerminateProcess(-1, r.code) };
    0
}

/// Ends runs that take too long. Only the thread's own time counts: a busy machine does not matter, nor
/// does an engine that waits, say for whoever reads its output. (If it waits for ever, that is for the parent.)
fn watch(thread: u32) {
    let base = unsafe { GetModuleHandleA(0) };
    let own = base..base + unsafe { *((base + *((base + 0x3c) as *const u32) + 80) as *const u32) };
    let used = || {
        let mut t = [0u64; 4];
        unsafe { GetThreadTimes(thread, &mut t[0], &mut t[1], &mut t[2], &mut t[3]) };
        (t[2] + t[3]) / 10_000
    };
    let mut seen = (0, Instant::now(), 0);
    loop {
        std::thread::sleep(Duration::from_millis(5));
        let run = RUNS.load(SeqCst);
        if STATE.load(SeqCst) == IDLE || run != seen.0 { seen = (run, Instant::now(), used()); continue; }
        let limit = LIMIT.load(SeqCst) as u64;
        if (seen.1.elapsed().as_millis() as u64) < limit || used() - seen.2 < limit { continue; }
        // `event` looks at this.
        OVERDUE.store(run, SeqCst);
        unsafe {
            SuspendThread(thread);
            let mut x = [0u32; CONTEXT];
            x[0] = 0x1_0001;
            // Only while it is in the program's own code: in the middle of a system function it could hold a lock.
            if RUNS.load(SeqCst) == run && STATE.load(SeqCst) == RUNNING && BUSY.load(SeqCst) == 0 && GetThreadContext(thread, x.as_mut_ptr()) != 0
                && own.contains(&x[EIP]) && x[EIP] != on_exception as *const () as u32 {
                ENDING = Ending::Hang;
                x[EIP] = leave_run as *const () as u32;
                x[ESP] = SAVED;
                SetThreadContext(thread, x.as_ptr());
            }
            ResumeThread(thread);
        }
    }
}

// ---- processes ----

/// What a child tells its parent, in memory that both have.
#[repr(C)]
struct Shared { va: AtomicU32, signs: AtomicU32, done: AtomicU32 }
static NOBODY: Shared = Shared { va: AtomicU32::new(0), signs: AtomicU32::new(0), done: AtomicU32::new(0) };
static SHARED: AtomicPtr<Shared> = AtomicPtr::new(&raw const NOBODY as *mut Shared);

/// The engine calls this before it begins with a function, so that the parent knows what a crash belongs to.
pub fn announce(va: u32) {
    unsafe { (*SHARED.load(SeqCst)).va.store(va, SeqCst) };
    sign();
}
/// A sign of life; every run gives one.
pub fn sign() { unsafe { (*SHARED.load(SeqCst)).signs.fetch_add(1, SeqCst) }; }

fn share(name: &str) -> Result<u32, String> {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    unsafe {
        let section = CreateFileMappingW(-1, 0, 4, 0, PAGE, wide.as_ptr());
        let at = MapViewOfFile(section, 2, 0, 0, 0);
        if at == 0 { return Err(format!("cannot share memory (error {})", GetLastError())); }
        SHARED.store(at as *mut Shared, SeqCst);
        Ok(at)
    }
}

/// The two folders, and the options in front of which they are.
fn folders(args: &[String]) -> Result<(PathBuf, PathBuf), String> {
    match args { [a, b, ..] => Ok((a.into(), b.into())), _ => Err("usage: compare <folder with functions.tsv> <folder with Conquest.exe> [--jobs N] [--patience SECONDS] [options]".into()) }
}
fn read(p: &Path) -> Result<Vec<u8>, String> { std::fs::read(p).map_err(|e| format!("{}: {e}", p.display())) }
fn images(tables: &Path, game: &Path) -> Result<Vec<Image>, String> {
    FILES.iter().enumerate().filter(|&(n, _)| n == 0 || tables.join(format!("image-{n}.bin")).exists())
        .map(|(_, f)| Image::parse(&read(&game.join(f))?).map_err(|e| format!("{f}: {e}"))).collect()
}
/// Address and size of each range a child needs, in whole pages.
fn ranges(images: &[Image]) -> Vec<(u32, u32)> {
    images.iter().map(|i| (i.base, i.mapped.len() as u32)).map(|(a, n)| (a, n.next_multiple_of(PAGE))).chain([(BLOCK, BLOCK_SIZE)]).collect()
}
/// Takes the option `name` and its value out of the list.
fn take(options: &mut Vec<String>, name: &str) -> Result<Option<u32>, String> {
    let Some(at) = options.iter().position(|o| o == name) else { return Ok(None) };
    if at + 1 == options.len() { return Err(format!("{name} needs a number")); }
    let v = options.drain(at..at + 2).nth(1).and_then(|v| v.parse().ok());
    v.map(Some).ok_or(format!("{name} needs a number"))
}

/// Parent: reserves the address range in a child and starts it. Child: maps everything and calls `shard`. Never returns.
pub fn start(functions: &'static [(u32, GuestFn)], shard: fn(World, &[String]) -> i32) {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match std::env::var(CHILD) {
        // The first thread's stack is small, and its place is not known in advance.
        Ok(name) => std::thread::Builder::new().stack_size(16 << 20).spawn(move || child(functions, shard, &args, &name)).map_err(|e| e.to_string())
            .and_then(|t| t.join().unwrap_or_else(|_| std::process::exit(101))),
        Err(_) => parent(functions, args),
    };
    std::process::exit(r.unwrap_or_else(|e| { eprintln!("{e}"); 2 }))
}

fn parent(functions: &[(u32, GuestFn)], args: Vec<String>) -> Result<i32, String> {
    let (tables, game) = folders(&args)?;
    let (folders, mut options) = (args[..2].to_vec(), args[2..].to_vec());
    let jobs = take(&mut options, "--jobs")?.unwrap_or(1).max(1);
    let patience = take(&mut options, "--patience")?.unwrap_or(60);
    let images = images(&tables, &game)?;
    let ranges = ranges(&images);
    // A function that only one side knows would never be tested, and nobody would notice.
    let (listed, missing) = listed(&tables, &functions.iter().copied().collect())?;
    if let Some(f) = listed.iter().find(|f| f.module as usize >= images.len()) { return Err(format!("{:08x} is in module {}, of which there is no image-{}.bin", f.va, f.module, f.module)); }
    let known: HashSet<u32> = listed.iter().map(|f| f.va).collect();
    let unlisted: Vec<u32> = functions.iter().map(|f| f.0).filter(|va| !known.contains(va)).collect();
    let mut incomplete = 0;
    for (all, how) in [(missing, "in functions.tsv, but not in this program"), (unlisted, "in this program, but not in functions.tsv")] {
        if all.is_empty() { continue; }
        incomplete = 1;
        println!("not tested, because {how}: {} functions: {}{}", all.len(), all.iter().take(20).map(|va| format!("{va:08x}")).collect::<Vec<_>>().join(" "), if all.len() > 20 { " ..." } else { "" });
    }
    let job = unsafe {
        // Children inherit this: no message boxes when one crashes.
        SetErrorMode(3);
        // They must not outlive this process.
        let job = CreateJobObjectW(0, 0);
        let mut limits = [0u32; 28];
        limits[4] = 0x2000;
        SetInformationJobObject(job, 9, limits.as_ptr(), 112);
        job
    };
    let one = |k| supervise(k, jobs, patience, job, &ranges, &folders, &options);
    std::thread::scope(|s| {
        let all: Vec<_> = (0..jobs).map(|k| s.spawn(move || one(k))).collect();
        all.into_iter().map(|t| t.join().unwrap_or_else(|_| Err("a thread of the parent failed".into()))).collect::<Vec<_>>()
    }).into_iter().try_fold(incomplete, |worst, r| Ok(worst.max(r?)))
}

/// Runs one part of the work to its end, with as many children as it takes. Returns the highest exit code, at least 1 if one crashed.
fn supervise(k: u32, jobs: u32, patience: u32, job: u32, ranges: &[(u32, u32)], folders: &[String], options: &[String]) -> Result<i32, String> {
    use std::os::windows::io::AsRawHandle;
    let (mut options, mut worst, mut idle) = (options.to_vec(), 0, 0);
    let name = format!("Local\\conquest-compare-{}-{k}", std::process::id());
    let shared = unsafe { &*(share(&name)? as *const Shared) };
    loop {
        shared.va.store(0, SeqCst);
        let mut child = launch(&name, k, jobs, job, ranges, folders, &options)?;
        let out = child.stdout.take().ok_or("no output")?;
        let writing = Arc::new(AtomicU32::new(0));
        let w = writing.clone();
        // If nobody takes the results any more, the pipe closes, the child fails at its next line and the work ends.
        let reader = std::thread::spawn(move || std::io::BufReader::new(out).split(b'\n').map_while(Result::ok).try_for_each(|line| {
            w.store(1, SeqCst);
            let mut o = std::io::stdout().lock();
            let r = o.write_all(&[&line[..], b"\n"].concat()).and_then(|_| o.flush());
            w.store(0, SeqCst);
            r
        }));
        let (mut seen, mut quiet) = (shared.signs.load(SeqCst), 0);
        let mut how = String::new();
        while unsafe { WaitForSingleObject(child.as_raw_handle() as u32, 200) } != 0 {
            let signs = shared.signs.load(SeqCst);
            // Rounds are counted and not the time, which goes on while the computer sleeps. As long as
            // nobody takes the results, as in a stopped console, the child cannot go on.
            quiet = if signs == seen && writing.load(SeqCst) == 0 { quiet + 1 } else { 0 };
            seen = signs;
            if quiet > patience * 5 { how = format!("no sign of life for {patience} seconds"); let _ = child.kill(); }
        }
        let code = child.wait().ok().and_then(|s| s.code()).unwrap_or(-1);
        if let Ok(Err(e)) = reader.join() { return Err(format!("cannot write the results: {e}")); }
        if shared.done.swap(0, SeqCst) != 0 { return Ok(worst.max(code)); }
        if how.is_empty() { how = format!("exit code {code:#x}"); }
        let va = shared.va.load(SeqCst);
        if va == 0 {
            // It may have been bad luck, but not every time.
            idle += 1;
            if idle == 3 { return Err(format!("part {k}/{jobs} does not get to its first function: {how}")); }
            continue;
        }
        println!("crashed {va:08x} {how}");
        (idle, worst) = (0, worst.max(1));
        if let Some(at) = options.iter().position(|o| o == "--after") { options.drain(at..(at + 2).min(options.len())); }
        options.extend(["--after".into(), format!("{va:x}")]);
    }
}

/// Starts this program again with the ranges reserved before anything else in the new process can claim them.
fn launch(name: &str, k: u32, jobs: u32, job: u32, ranges: &[(u32, u32)], folders: &[String], options: &[String]) -> Result<std::process::Child, String> {
    use std::os::windows::{io::AsRawHandle, process::CommandExt};
    let mut why = String::new();
    // Windows puts a few things into the new process at random places, and one may be in the way.
    for _ in 0..20 {
        let mut child = std::process::Command::new(std::env::current_exe().map_err(|e| e.to_string())?)
            .args(folders).args(options).args(["--shard", &format!("{k}/{jobs}")]).env(CHILD, name)
            .stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).creation_flags(4).spawn().map_err(|e| format!("cannot start a child: {e}"))?;
        let process = child.as_raw_handle() as u32;
        unsafe {
            AssignProcessToJobObject(job, process);
            // Memory with this flag (0x200000) lets GetWriteWatch say what was written.
            let taken = ranges.iter().find(|&&(a, n)| VirtualAllocEx(process, a, n, if a == BLOCK { 0x20_2000 } else { 0x20_3000 }, 4) != a);
            match taken {
                None => { keep_low_free(process); NtResumeProcess(process); return Ok(child); }
                Some(&(a, n)) => why = format!("the address range {a:#x}+{n:#x} is taken (error {})", GetLastError()),
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }
    Err(why)
}

/// Reserves what is still free below `LOW` in a process that has not begun yet, so that its heap and stacks go above.
unsafe fn keep_low_free(process: u32) {
    let mut at = 0x1_0000;
    while at < LOW {
        let mut i = [0u32; 7];
        if unsafe { VirtualQueryEx(process, at, &mut i, 28) } == 0 { break; }
        let (a, end) = (at.next_multiple_of(0x1_0000), i[0] + i[3]);
        // If one cannot be had, there is only a little less protection.
        if i[4] == 0x1_0000 && a < end.min(LOW) { unsafe { VirtualAllocEx(process, a, end.min(LOW) - a, 0x2000, 1) }; }
        at = end;
    }
}

fn child(functions: &'static [(u32, GuestFn)], shard: fn(World, &[String]) -> i32, args: &[String], name: &str) -> Result<i32, String> {
    share(name)?;
    let (tables, game) = folders(args)?;
    let world = World::new(functions, &tables, &game)?;
    let code = shard(world, &args[2..]);
    let _ = std::io::stdout().flush();
    unsafe { (*SHARED.load(SeqCst)).done.store(1, SeqCst) };
    Ok(code)
}

impl World {
    fn new(functions: &'static [(u32, GuestFn)], tables: &Path, game: &Path) -> Result<World, String> {
        let images = images(tables, game)?;
        let mut w = World {
            functions: Vec::new(), code: Vec::new(), regions: Vec::new(), arena: ARENA, stack: STACK, teb: unsafe { fs_r32(0x18) }, imports: Vec::new(),
            before: Unit { control: 0x27f, status: 0, mxcsr: 0x1f80, chain: !0 }, after: Unit::now(), areas: Vec::new(), changed: Vec::new(), new: Vec::new(), ran: false,
        };
        for (start, size) in [w.stack, w.arena] {
            if unsafe { VirtualAlloc(start, size, 0x1000, 4) } != start { return Err(format!("no memory at {start:#x} (error {})", unsafe { GetLastError() })); }
            w.regions.push((start, start + size, true));
            w.watch(start, start + size);
        }
        // The game uses fs:[0] to fs:[24h] and writes only the first. Windows puts the block at a random place between
        // 200000h and 3fffffh, where rubbish points now and then; a write to the rest of it would kill this process.
        w.regions.extend([(w.teb, w.teb + 4, true), (w.teb, w.teb + 0x40, false)]);
        let mut old = 0;
        for (n, i) in images.iter().enumerate() {
            let patched = read(&tables.join(format!("image-{n}.bin")))?;
            if patched.len() != i.mapped.len() { return Err(format!("image-{n}.bin does not belong to {}: {:#x} bytes instead of {:#x}", FILES[n], patched.len(), i.mapped.len())); }
            w.code.push((i.base, patched));
            let end = i.base + (i.mapped.len() as u32).next_multiple_of(PAGE);
            unsafe {
                core::ptr::copy_nonoverlapping(i.mapped.as_ptr(), i.base as *mut u8, i.mapped.len());
                for m in &i.imports {
                    let value = BLOCK + w.imports.len() as u32 * 16;
                    *(m.iat_va as *mut u32) = value;
                    w.imports.push((m.iat_va, value, format!("{}!{}", m.dll, m.symbol)));
                }
                // Never executable; what is not in a writable section is read-only.
                VirtualProtect(i.base, end - i.base, 2, &mut old);
                let mut writable = (end, i.base);
                for s in i.sections.iter().filter(|s| s.writable()) {
                    let (a, b) = (i.base + s.rva, (i.base + s.rva + s.size()).next_multiple_of(PAGE));
                    VirtualProtect(a, b - a, 4, &mut old);
                    w.regions.push((a, b, true));
                    writable = (writable.0.min(a), writable.1.max(b));
                }
                w.regions.push((i.base, end, false));
                if writable.0 < writable.1 { w.watch(writable.0, writable.1); }
            }
        }
        if w.imports.len() as u32 * 16 > ARENA.0 - BLOCK { return Err("too many imports".into()); }
        w.functions = listed(tables, TABLE.get_or_init(|| functions.iter().copied().collect()))?.0;
        unsafe {
            THREAD = GetCurrentThreadId();
            // Room for the handler when translated code has used up the stack.
            SetThreadStackGuarantee(&mut 0x1_0000);
            stretch();
            AddVectoredExceptionHandler(1, on_exception);
            SetUnhandledExceptionFilter(on_unhandled);
            let thread = OpenThread(0x1f_ffff, 0, THREAD);
            std::thread::Builder::new().name("watchdog".into()).spawn(move || watch(thread)).map_err(|e| e.to_string())?;
        }
        Ok(w)
    }
    fn watch(&mut self, start: u32, end: u32) {
        let size = end - start;
        let first = unsafe {
            let copy = VirtualAlloc(0, size, 0x3000, 4);
            assert!(copy != 0, "no memory for the first content of {start:#x}");
            core::ptr::copy_nonoverlapping(start as *const u8, copy as *mut u8, size as usize);
            VirtualProtect(copy, size, 2, &mut 0);
            ResetWriteWatch(start, size);
            core::slice::from_raw_parts(copy as *const u8, size as usize)
        };
        self.areas.push(Area { start, first, marks: vec![0; (size / PAGE) as usize], fresh: Vec::new() });
    }
}

/// What functions.tsv lists: the functions, and the addresses of those that this program does not have.
fn listed(tables: &Path, table: &HashMap<u32, GuestFn>) -> Result<(Vec<Function>, Vec<u32>), String> {
    let path = tables.join("functions.tsv");
    let (mut all, mut missing) = (Vec::new(), Vec::new());
    for (n, line) in String::from_utf8_lossy(&read(&path)?).lines().enumerate().filter(|l| !l.1.trim().is_empty()) {
        match function(line, table).ok_or_else(|| format!("{}: line {} is wrong: {line}", path.display(), n + 1))? { Ok(f) => all.push(f), Err(va) => missing.push(va) }
    }
    Ok((all, missing))
}
/// One line of functions.tsv; only its address if this program does not have the function.
fn function(line: &str, table: &HashMap<u32, GuestFn>) -> Option<Result<Function, u32>> {
    let hex = |s: &str| u32::from_str_radix(s, 16).ok();
    fn list<'a, T>(s: &'a str, by: char, f: impl Fn(&'a str, &'a str) -> Option<T>) -> Option<Vec<T>> {
        s.split(',').filter(|x| !matches!(*x, "" | "-")).map(|x| x.split_once(by).and_then(|(a, b)| f(a, b))).collect()
    }
    let mut f = line.trim_end_matches(['\r', '\n']).split('\t');
    let mut next = || f.next();
    let mut number = || next().and_then(hex);
    let (va, module, into, writes, wanted, flags_in, flags_out) = (number()?, number()?, number()?, number()?, number()?, number()?, number()?);
    let pops = match next()? { "?" => None, n => Some(n.parse().ok()?) };
    let (traits, name) = (next()?.into(), next()?.into());
    let blocks = list(next()?, '-', |a, b| Some((hex(a)?, hex(b)?)))?;
    let tails = list(next().unwrap_or(""), '>', |a, b| Some((hex(a)?, if b == "?" { None } else { Some(hex(b)?) })))?;
    let tables = list(next().unwrap_or(""), ':', |a, b| Some((hex(a)?, hex(b)?)))?;
    Some(table.get(&va).map(|&run| Function { va, run, module: module as u8, into, writes, wanted, flags_in, flags_out, pops, traits, name, blocks, tails, tables }).ok_or(va))
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn VirtualAlloc(a: u32, n: u32, t: u32, p: u32) -> u32;
    fn VirtualAllocEx(h: u32, a: u32, n: u32, t: u32, p: u32) -> u32;
    fn VirtualProtect(a: u32, n: u32, p: u32, old: *mut u32) -> i32;
    fn VirtualQuery(a: u32, i: *mut [u32; 7], n: u32) -> u32;
    fn VirtualQueryEx(h: u32, a: u32, i: *mut [u32; 7], n: u32) -> u32;
    fn GetWriteWatch(flags: u32, a: u32, n: u32, pages: *mut u32, count: *mut u32, unit: *mut u32) -> u32;
    fn ResetWriteWatch(a: u32, n: u32) -> u32;
    fn CreateFileMappingW(file: i32, sa: u32, p: u32, high: u32, low: u32, name: *const u16) -> u32;
    fn MapViewOfFile(section: u32, access: u32, high: u32, low: u32, n: u32) -> u32;
    fn GetLastError() -> u32;
    fn SetErrorMode(mode: u32) -> u32;
    fn CreateJobObjectW(sa: u32, name: u32) -> u32;
    fn SetInformationJobObject(j: u32, class: u32, info: *const u32, n: u32) -> i32;
    fn AssignProcessToJobObject(j: u32, p: u32) -> i32;
    fn WaitForSingleObject(h: u32, ms: u32) -> u32;
    fn TerminateProcess(h: i32, code: u32) -> i32;
    fn GetModuleHandleA(n: u32) -> u32;
    fn GetCurrentThreadId() -> u32;
    fn OpenThread(access: u32, inherit: i32, id: u32) -> u32;
    fn SuspendThread(h: u32) -> u32;
    fn ResumeThread(h: u32) -> u32;
    fn GetThreadContext(h: u32, x: *mut u32) -> i32;
    fn SetThreadContext(h: u32, x: *const u32) -> i32;
    fn GetThreadTimes(h: u32, created: *mut u64, ended: *mut u64, kernel: *mut u64, user: *mut u64) -> i32;
    fn SetThreadStackGuarantee(n: *mut u32) -> i32;
    fn AddVectoredExceptionHandler(first: u32, f: unsafe extern "system" fn(*const (*const ExceptionRecord, *mut u32)) -> i32) -> u32;
    fn SetUnhandledExceptionFilter(f: unsafe extern "system" fn(*const (*const ExceptionRecord, *mut u32)) -> i32) -> u32;
}
#[link(name = "ntdll")]
unsafe extern "system" {
    fn NtResumeProcess(p: u32) -> i32;
}
unsafe extern "C" {
    fn _resetstkoflw() -> i32;
}
