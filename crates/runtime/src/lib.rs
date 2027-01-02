//! Hosts the recompiled game: maps its image at the original address, binds
//! its imports to the real system, and dispatches indirect calls.

pub mod bridge;
pub mod buttons;
pub mod controller;
mod campaign;
mod clipboard;
mod firewall;
mod frames;
pub mod graphics;
pub mod hosting;
mod imports;
pub mod joining;
pub mod levels;
mod net;
pub mod online;
pub mod overlay;
mod picture;
mod playstation;
pub mod screen;
mod seh;
pub mod settings;
mod smooth;
mod smooth_code;
mod sound;
mod start;
mod system;
mod trace;
mod win;

use conquest_cpu::{Cpu, GuestFn, TRACE_LEN, r32};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU32, Ordering};
use win::*;

pub use graphics::SHADER;
pub use net::{connect_inside, on_air, ports_free};
pub use start::run;

/// One file of the game that was translated.
pub struct Module {
    pub file: &'static str,
    pub base: u32,
    /// What a player's copy of it must have (`conquest_pe::Needs`).
    pub needs: &'static str,
    /// Tables between its code that the translation looks up, by address. They
    /// come with the translation.
    pub tables: &'static [(u32, &'static [u8])],
}

/// What the generated crate hands to the runtime.
pub struct Program {
    pub table: &'static [(u32, GuestFn)],
    /// (address, function whose frame execution resumes in), sorted.
    pub resume: &'static [(u32, u32)],
    pub entry: u32,
    /// `CONQUEST-BUILD 1 <fingerprint> <seconds since 1970>;`, 16 and 8 hex digits. The
    /// launcher finds it in the file: players need the same fingerprint for a match.
    pub build: &'static str,
    /// The executable, then the libraries it needs.
    pub modules: &'static [Module],
    /// The port's changes to the game's data, made before any of it runs.
    pub prepare: fn(),
    /// Called when the game's functions can be called, just before its entry point.
    pub ready: fn(),
    /// Called before every frame is shown.
    pub frame: fn(),
}

impl Program {
    fn is_game(&self) -> bool {
        self.modules[0].file.eq_ignore_ascii_case("Conquest.exe")
    }
    fn is_resume(&self, va: u32) -> bool {
        self.resume.binary_search_by_key(&va, |r| r.0).is_ok()
    }
}

struct Game {
    /// Where the game's executable lies.
    range: (u32, u32),
    /// The address under which Windows finds its resources.
    resources: u32,
    program: &'static Program,
    /// Whether the code in memory is the one that was translated. Only crash reports look at it.
    same_code: bool,
    table: Vec<(u32, GuestFn)>,
    index: Box<[u32; INDEX]>,
    code: Vec<(u32, u32)>,
    dir: PathBuf,
    user: PathBuf,
    // Addresses of runtime functions; see `start`.
    nested: u32,
    collided: u32,
    raise_exception: u32,
    rtl_unwind: u32,
}

const INDEX: usize = 1 << 17;
static GAME: OnceLock<Game> = OnceLock::new();
static LOG: Mutex<Option<std::fs::File>> = Mutex::new(None);

fn game() -> &'static Game {
    GAME.get().expect("the game is loaded before any of its code runs")
}

pub fn log(text: impl AsRef<str>) {
    let line = format!("[{:>5}] {}\n", unsafe { GetCurrentThreadId() }, text.as_ref());
    if let Ok(mut f) = LOG.lock() {
        if let Some(f) = f.as_mut() {
            let _ = f.write_all(line.as_bytes());
        }
    }
    let _ = std::io::stderr().write_all(line.as_bytes());
}

/// Changes one of the game's constants, which are read-only once it runs.
pub unsafe fn set_constant(at: u32, v: f64) {
    // Two threads at once would restore each other's protection.
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().unwrap();
    unsafe {
        let mut old = 0;
        VirtualProtect(at, 8, PAGE_READWRITE, &mut old);
        conquest_cpu::wf64(at, v);
        VirtualProtect(at, 8, old, &mut old);
    }
}

fn slot(va: u32) -> usize {
    (va.wrapping_mul(0x9e37_79b1) >> 15) as usize
}

impl Game {
    fn find(&self, va: u32) -> Option<GuestFn> {
        let mut s = slot(va);
        loop {
            let n = self.index[s] as usize;
            if n == 0 {
                return None;
            }
            let (a, f) = self.table[n - 1];
            if a == va {
                return Some(f);
            }
            s = (s + 1) % INDEX;
        }
    }
    /// Whether an address lies in the game's executable, code or data.
    fn is_inside(&self, va: u32) -> bool {
        va >= self.range.0 && va < self.range.1
    }
    fn is_code(&self, va: u32) -> bool {
        self.code.iter().any(|&(a, b)| va >= a && va < b)
    }
    /// The guest function whose compiled body contains a host address.
    fn by_host(&self, eip: u32) -> Option<(u32, u32)> {
        self.program.table.iter().map(|&(va, f)| (f as usize as u32, va)).filter(|x| x.0 <= eip).max().map(|(h, va)| (va, eip - h))
    }
}

pub(crate) unsafe fn call_guest(c: &mut Cpu, va: u32) {
    match game().find(va) {
        Some(f) => unsafe { f(c) },
        None => missing(c, va, "callback"),
    }
}

fn missing(c: &mut Cpu, va: u32, how: &str) -> ! {
    // The recompiler reads this file, so running the game finds its own gaps.
    let path = game().user.join("missing-functions.txt");
    let noted = game().is_code(va) && std::fs::OpenOptions::new().create(true).append(true).open(&path).and_then(|mut f| writeln!(f, "{va:08x}")).is_ok();
    let more = if noted { format!(". This part of the game was missed when the port was made. Building the port again repairs it; its address is in {}", path.display()) } else { String::new() };
    fatal(c, &format!("{how} to {va:#010x}, which has no recompiled function{more}"))
}

fn fatal(c: &Cpu, why: &str) -> ! {
    log(format!("FATAL: {why}"));
    describe(c);
    stopped()
}

/// Exit code of a game that could not go on. The process that started it then
/// tells the player: a message box in here would run the game's window code.
const STOPPED: u32 = 70;
/// How the line with the files the game missed begins.
const MISSING: &str = "  files it did not find: ";

fn stopped() -> ! {
    let missing = imports::missing_files();
    if !missing.is_empty() { log(format!("{MISSING}{}", missing.join(", "))); }
    let code = if screen::ending() { log("the player had closed the window, so this error is not shown"); 0 } else { STOPPED };
    system::unlock();
    unsafe { TerminateProcess(GetCurrentProcess(), code) };
    loop {}
}

/// Errors in the port itself end up in the log and in front of the player too.
fn watch_panics() {
    std::panic::set_hook(Box::new(|why| {
        log(format!("FATAL: the port itself failed: {}", why.to_string().replace('\n', " ")));
        if start::is_child() { stopped() }
        screen::tell(start::TITLE, &why.to_string(), 0x10);
    }));
}

/// Whether there are addresses above 2 GB for this program, as on 64 bit Windows.
pub fn above_2_gb() -> bool {
    let mut info: MemoryInfo = unsafe { core::mem::zeroed() };
    unsafe { VirtualQuery(0x9000_0000, &mut info, 28) != 0 }
}

/// The end of the readable memory around an address.
fn readable(at: u32) -> Option<u32> {
    let mut info: MemoryInfo = unsafe { core::mem::zeroed() };
    let known = unsafe { VirtualQuery(at, &mut info, 28) } != 0;
    (known && info.state == 0x1000 && info.protect & 0x101 == 0).then(|| info.base.saturating_add(info.size))
}
/// Whether so many bytes from an address on can be read.
pub fn can_read(at: u32, bytes: u32) -> bool {
    at >= 0x1_0000 && readable(at).is_some_and(|end| end - at >= bytes)
}
/// Whether one of the game's functions begins at an address.
pub fn is_function(at: u32) -> bool {
    game().find(at).is_some()
}
fn describe(c: &Cpu) {
    log(format!("  eax {:08x} ecx {:08x} edx {:08x} ebx {:08x} esp {:08x} ebp {:08x} esi {:08x} edi {:08x}", c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi));
    // What the registers point to.
    for (name, at) in [("eax", c.eax), ("ebx", c.ebx), ("ecx", c.ecx), ("esi", c.esi), ("edi", c.edi)] {
        if readable(at).is_some_and(|end| end - at >= 32) {
            log(format!("  [{name}] {}", (0..8).map(|i| format!("{:08x}", unsafe { r32(at + i * 4) })).collect::<Vec<_>>().join(" ")));
        }
    }
    // Return addresses still on the guest stack give a rough call chain.
    let mut chain = Vec::new();
    if let Some(end) = readable(c.esp) {
        let mut a = c.esp & !3;
        while a + 4 <= end && chain.len() < 24 && a < c.esp.saturating_add(0x4000) {
            let v = unsafe { r32(a) };
            // Only addresses that follow a call instruction, if that can be seen.
            if game().is_code(v) && game().is_code(v - 5) && (!game().same_code || unsafe { *((v - 5) as *const u8) == 0xe8 || *((v - 6) as *const u8) == 0xff || *((v - 2) as *const u8) == 0xff || *((v - 3) as *const u8) == 0xff }) {
                chain.push(format!("{v:08x}"));
            }
            a += 4;
        }
    }
    log(format!("  possible callers: {}", chain.join(" ")));
    if cfg!(feature = "trace") {
        let recent: Vec<String> = (0..48).map(|n| format!("{:08x}", c.trace[c.trace_at.wrapping_sub(48 - n) % TRACE_LEN])).collect();
        log(format!("  recently entered: {}", recent.join(" ")));
    }
}

fn here() -> &'static mut Cpu {
    unsafe { &mut (*bridge::thread()).cpu }
}

// ---- what generated code calls ----

#[unsafe(no_mangle)]
unsafe fn call_other(c: &mut Cpu, target: u32) {
    let g = game();
    if let Some(f) = g.find(target) {
        return unsafe { f(c) };
    }
    if g.is_code(target) || target < 0x10000 {
        missing(c, target, "call");
    }
    if imports::tracing() {
        imports::trace_call(c, target);
    }
    unsafe { bridge::call_native(c, target) }
}

#[unsafe(no_mangle)]
unsafe fn jump_other(c: &mut Cpu, target: u32, from: u32) {
    let g = game();
    if g.program.is_resume(target) {
        unsafe { frames::resume(c, target, |f| g.program.resume.contains(&(target, f))) }
    }
    if g.find(target).is_none() && (g.is_code(target) || target < 0x10000) {
        missing(c, target, &format!("jump from {from:#x}"));
    }
    unsafe { call_other(c, target) }
}

#[unsafe(no_mangle)]
unsafe fn bad_switch(at: u32) -> ! {
    fatal(here(), &format!("jump table at {at:#x} used out of range"))
}
#[unsafe(no_mangle)]
unsafe fn stop(at: u32) -> ! {
    fatal(here(), &format!("reached {at:#x}, where the original stops (int3 or not code)"))
}
#[unsafe(no_mangle)]
unsafe fn unsupported(at: u32) -> ! {
    fatal(here(), &format!("instruction at {at:#x} is not translated"))
}
#[unsafe(no_mangle)]
unsafe fn returned_from_noreturn(at: u32) -> ! {
    fatal(here(), &format!("the call at {at:#x} returned but never should"))
}

// ---- exceptions ----

unsafe extern "system" fn on_exception(p: *mut ExceptionPointers) -> i32 {
    unsafe {
        let (r, cx) = (&*(*p).record, (*p).context);
        let g = game();
        // Guest code is mapped without execute permission, so native code
        // calling a guest callback faults here and is sent to the bridge.
        if r.code == 0xc000_0005 && r.address == *cx.add(ctx::EIP) && g.is_code(r.address) {
            *cx.add(ctx::EAX) = r.address;
            *cx.add(ctx::EIP) = bridge::guest_entry as *const () as u32;
            return -1;
        }
        let eip = *cx.add(ctx::EIP);
        let (mut own, mut at) = (0, 0);
        GetModuleHandleExA(6, on_exception as *const () as u32, &mut own);
        GetModuleHandleExA(6, eip, &mut at);
        if !matches!(r.code, 0xc000_0005 | 0xc000_001d | 0xc000_0094 | 0xc000_0095 | 0xc000_0096 | 0xc000_0409 | 0xc000_00fd | 0x8000_0003) { return 0; }
        // The game's range is part of this program (game_build.rs), but not its code.
        if at != own || g.is_inside(eip) {
            // Faults inside system DLLs are often expected and handled there.
            // Not so if the next handler is the game's: Windows refuses to run
            // that and would end the process without a word.
            let first = conquest_cpu::fs_r32(0);
            let unguarded = first != !0 && seh::is_guest(r32(first + 4));
            let wild = r.code == 0xc000_0005 && r.info[0] == 8 && r.info[1] == eip;
            if unguarded || wild { report(p, "fault outside the recompiled code") }
            static NOTED: AtomicU32 = AtomicU32::new(0);
            if NOTED.fetch_add(1, Ordering::Relaxed) < 50 { log(format!("left to Windows: code {:#010x} at {eip:#010x} in the module at {at:#x}", r.code)); }
        } else {
            log(fault_text(r, eip));
            // The game may guard this code with a handler of its own.
            if let Some(t) = bridge::existing_thread() {
                let place = g.by_host(eip).map_or(0, |x| x.0);
                if seh::fault(&mut (*t).cpu, r, place) {
                    return -1;
                }
            }
            report(p, "fault in recompiled code");
        }
        0
    }
}

unsafe extern "system" fn on_unhandled(p: *mut ExceptionPointers) -> i32 {
    unsafe { report(p, "unhandled exception") }
}

/// Clears the direction flag, and notes who left it set: everybody has to leave it clear,
/// but a driver or another program inside this one may not. `place` is where it was seen.
pub fn forwards(place: &str) {
    let flags: u32;
    unsafe { core::arch::asm!("pushfd", "cld", "pop {}", out(reg) flags) };
    if flags & 0x400 != 0 { went_backwards(|| place.into()); }
}
#[cold]
fn went_backwards(place: impl Fn() -> String) {
    static NOTED: AtomicU32 = AtomicU32::new(0);
    if NOTED.fetch_add(1, Ordering::Relaxed) < 20 { log(format!("the direction flag was left set, and is cleared: {}", place())); }
}

/// The library an address belongs to.
fn module_at(at: u32) -> String {
    if game().is_inside(at) { return "the game's data".into(); }
    let (mut module, mut name) = (0, [0u16; 260]);
    unsafe { GetModuleHandleExA(6, at, &mut module) };
    if module == 0 { return "no module".into(); }
    let n = unsafe { GetModuleFileNameW(module, name.as_mut_ptr(), 260) } as usize;
    String::from_utf16_lossy(&name[..n.min(260)]).rsplit('\\').next().unwrap_or_default().to_string()
}

fn fault_text(r: &ExceptionRecord, eip: u32) -> String {
    let place = if game().is_code(eip) { format!("the game's {eip:#010x}") } else {
        // Far from any of this program's functions it is somewhere else.
        game().by_host(eip).filter(|x| x.1 < 0x10_0000).map(|(va, off)| format!("host {eip:#010x}, nearest recompiled function {va:#010x} +{off:#x}")).unwrap_or_else(|| format!("host {eip:#010x} in {}", module_at(eip)))
    };
    let detail = if r.code == 0xc000_0005 { format!(" ({} {:#010x})", ["reading", "writing"].get(r.info[0] as usize).unwrap_or(&"executing"), r.info[1]) } else { String::new() };
    format!("code {:#010x}{detail} at {place}", r.code)
}

unsafe fn report(p: *mut ExceptionPointers, what: &str) -> ! {
    unsafe {
        let (r, cx) = (&*(*p).record, (*p).context);
        log(format!("FATAL: {what}: {}", fault_text(r, *cx.add(ctx::EIP))));
        if let Some(t) = bridge::existing_thread() {
            describe(&(*t).cpu);
        }
        stopped()
    }
}
