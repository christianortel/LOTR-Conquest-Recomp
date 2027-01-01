//! Binds the game's imports.
//!
//! Most go straight to the system DLL. The exceptions are calls that depend on
//! the game being the process's main module, and calls this port keeps off:
//! networking, registry writes, third-party DLLs, and file changes outside the
//! game and user folders.

use crate::win::*;
use crate::{game, graphics, log, net, screen, sound, system};
use conquest_cpu::{Cpu, r32, w32};
use conquest_pe::{Image, Symbol};
use std::collections::HashMap;
use std::ffi::CStr;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU32, Ordering};

static NAMES: OnceLock<HashMap<u32, String>> = OnceLock::new();
static TRACE: AtomicU32 = AtomicU32::new(0);

/// Address of the game's executable, which this process is not.
fn main_base() -> u32 {
    game().program.modules[0].base
}

/// What to ask Windows for the resources of a module: the header at the game's address may
/// be this program's.
fn with_resources(m: u32) -> u32 {
    if m == 0 || m == main_base() { game().resources } else { m }
}

pub fn tracing() -> bool {
    TRACE.load(Ordering::Relaxed) != 0
}

pub fn trace_call(c: &Cpu, target: u32) {
    // The game may be about to ask for the error of its last call: writing the log must not change it.
    let error = unsafe { GetLastError() };
    let args: Vec<String> = (1..5).map(|n| format!("{:x}", unsafe { r32(c.esp + n * 4) })).collect();
    match NAMES.get().and_then(|n| n.get(&target)) {
        Some(n) => log(format!("{n}({}, ..) from {:08x}", args.join(", "), unsafe { r32(c.esp) })),
        None => log(format!("native {target:08x}({}, ..) from {:08x}", args.join(", "), unsafe { r32(c.esp) })),
    }
    unsafe { SetLastError(error) }
}

pub unsafe fn text(p: *const u8) -> String {
    if (p as u32) < 0x10000 { return format!("#{}", p as u32); }
    let s = unsafe { CStr::from_ptr(p as *const i8) }.to_bytes();
    if s.is_ascii() { return String::from_utf8_lossy(s).into_owned(); }
    let mut w = vec![0u16; s.len()];
    let n = unsafe { MultiByteToWideChar(0, 0, s.as_ptr(), s.len() as i32, w.as_mut_ptr(), w.len() as i32) };
    String::from_utf16_lossy(&w[..n.max(0) as usize])
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn MultiByteToWideChar(page: u32, flags: u32, s: *const u8, n: i32, w: *mut u16, m: i32) -> i32;
    fn WideCharToMultiByte(page: u32, flags: u32, w: *const u16, n: i32, s: *mut u8, m: i32, other: *const u8, used: *mut i32) -> i32;
    fn GetShortPathNameW(long: *const u16, short: *mut u16, n: u32) -> u32;
}

pub fn short_name(p: &Path) -> Vec<u16> {
    let long: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    let mut short = vec![0u16; 1024];
    let n = unsafe { GetShortPathNameW(long.as_ptr(), short.as_mut_ptr(), 1024) } as usize;
    if n == 0 || n >= short.len() { return long[..long.len() - 1].to_vec(); }
    short.truncate(n);
    short
}

/// A path the way the game and the `...A` functions write it, with the final
/// zero: in the system's old code page, by its short name if need be.
pub fn native(p: &Path) -> Option<Vec<u8>> {
    [p.as_os_str().encode_wide().collect(), short_name(p)].into_iter().find_map(|w: Vec<u16>| {
        let (mut s, mut lost) = (vec![0u8; w.len() * 3 + 1], 0);
        let n = unsafe { WideCharToMultiByte(0, 0x400, w.as_ptr(), w.len() as i32, s.as_mut_ptr(), s.len() as i32, core::ptr::null(), &mut lost) };
        s.truncate(n.max(0) as usize);
        s.push(0);
        (n > 0 && lost == 0).then_some(s)
    })
}

/// Whether the game can handle a folder's name: it keeps one byte of each
/// letter of the short name, which has to mean the same letter to Windows. If a
/// letter has no such byte it gets nothing at all, which is good enough for its
/// own folder: names then count from the current one.
pub fn usable(p: &Path, may_be_empty: bool) -> bool {
    let w = short_name(p);
    let bytes: Option<Vec<u8>> = w.iter().map(|&c| u8::try_from(c).ok()).chain([Some(0)]).collect();
    bytes.map_or(may_be_empty, |b| unsafe { text(b.as_ptr()) } == String::from_utf16_lossy(&w))
}

/// Stand-ins that return a fixed value and remove their own arguments.
macro_rules! fixed {
    ($name:ident, $v:expr; $($a:ident)*) => { unsafe extern "system" fn $name($($a: u32),*) -> u32 { $(let _ = $a;)* $v } };
}
pub mod zero {
    fixed!(f0, 0;); fixed!(f1, 0; a); fixed!(f2, 0; a b); fixed!(f3, 0; a b c); fixed!(f4, 0; a b c d); fixed!(f5, 0; a b c d e);
    pub fn of(args: usize) -> u32 { [f0 as *const () as u32, f1 as *const () as u32, f2 as *const () as u32, f3 as *const () as u32, f4 as *const () as u32, f5 as *const () as u32][args] }
}
pub mod fail {
    // SOCKET_ERROR and INVALID_SOCKET are both all ones.
    fixed!(f1, !0; a); fixed!(f2, !0; a b); fixed!(f3, !0; a b c); fixed!(f4, !0; a b c d); fixed!(f5, !0; a b c d e); fixed!(f6, !0; a b c d e f);
    fixed!(f7, !0; a b c d e f g); fixed!(f9, !0; a b c d e f g h i);
    pub fn of(args: usize) -> u32 {
        match args { 1 => f1 as *const () as u32, 2 => f2 as *const () as u32, 3 => f3 as *const () as u32, 4 => f4 as *const () as u32, 5 => f5 as *const () as u32, 6 => f6 as *const () as u32, 7 => f7 as *const () as u32, _ => f9 as *const () as u32 }
    }
}

/// Networking calls that could reach another machine, with their argument
/// counts. Address and byte-order helpers are left alone.
fn network(symbol: &Symbol) -> Option<usize> {
    Some(match symbol {
        Symbol::Ordinal(n) => match n { 1 | 2 | 4 | 5 | 6 | 23 => 3, 13 => 2, 16 | 19 => 4, 17 | 20 => 6, 101 => 4, _ => return None },
        Symbol::Name(n) => match n.as_str() { "WSARecvFrom" => 9, "WSARecv" => 7, "WSAIoctl" => 9, _ => return None },
    })
}
unsafe extern "system" fn wsa_startup(_v: u32, _d: u32) -> u32 {
    log("networking is off: WSAStartup refused");
    10091 // WSASYSNOTREADY
}

unsafe extern "system" fn get_module_handle(n: *const u8) -> u32 {
    if n.is_null() { main_base() } else { unsafe { GetModuleHandleA(n) } }
}
/// Path of one of the game's own modules; 0 means the executable.
fn module_path(m: u32) -> Option<PathBuf> {
    let list = game().program.modules;
    let module = if m == 0 { list.first() } else { list.iter().find(|x| x.base == m) }?;
    Some(game().dir.join(module.file))
}
unsafe extern "system" fn module_file_name_a(m: u32, b: *mut u8, n: u32) -> u32 {
    let Some(s) = module_path(m) else { return unsafe { GetModuleFileNameA(m, b, n) } };
    let Some(s) = native(&s).filter(|s| s.len() as u32 <= n) else { return 0 };
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), b, s.len()) };
    s.len() as u32 - 1
}
unsafe extern "system" fn module_file_name_w(m: u32, b: *mut u16, n: u32) -> u32 {
    let Some(s) = module_path(m) else { return unsafe { GetModuleFileNameW(m, b, n) } };
    let s: Vec<u16> = s.as_os_str().encode_wide().collect();
    if s.len() as u32 >= n { return 0; }
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), b, s.len()); *b.add(s.len()) = 0; }
    s.len() as u32
}
unsafe extern "system" fn load_library(n: *const u8) -> u32 {
    let name = unsafe { text(n) };
    if name.to_lowercase().contains("1911") {
        log(format!("refused to load {name}"));
        return 0;
    }
    let m = unsafe { LoadLibraryA(n) };
    log(format!("LoadLibrary {name} -> {m:#x}"));
    m
}
unsafe extern "system" fn find_resource(m: u32, n: u32, t: u32) -> u32 {
    let m = with_resources(m);
    match unsafe { FindResourceA(m, n, t) } {
        0 if (m, t, n) == (game().resources, 6, 7) => texts(),
        r => r,
    }
}
/// The game takes two texts from its program's resources, 101 for its window and
/// 102 if it runs already. A player's copy may have none, and the game would then
/// show whatever is in memory. This is block 7: numbers 96 to 111, each a length and letters.
fn texts() -> u32 {
    static BLOCK: OnceLock<Vec<u16>> = OnceLock::new();
    BLOCK.get_or_init(|| (96..112).flat_map(|id| {
        let text = match id { 101 => crate::start::TITLE, 102 => "The game is already running.", _ => "" };
        [text.len() as u16].into_iter().chain(text.encode_utf16())
    }).collect()).as_ptr() as u32
}
unsafe extern "system" fn find_resource_ex(m: u32, t: u32, n: u32, l: u16) -> u32 {
    unsafe { FindResourceExA(with_resources(m), t, n, l) }
}
unsafe extern "system" fn load_resource(m: u32, r: u32) -> u32 {
    if r == texts() { return r; }
    unsafe { LoadResource(with_resources(m), r) }
}
#[link(name = "user32")]
unsafe extern "system" {
    fn LoadIconA(m: u32, n: u32) -> u32;
    fn LoadCursorA(m: u32, n: u32) -> u32;
}
unsafe extern "system" fn load_icon(m: u32, n: u32) -> u32 {
    // 0 means Windows' own icons here.
    unsafe { LoadIconA(if m == 0 { 0 } else { with_resources(m) }, n) }
}
unsafe extern "system" fn load_cursor(m: u32, n: u32) -> u32 {
    unsafe { LoadCursorA(if m == 0 { 0 } else { with_resources(m) }, n) }
}
unsafe extern "system" fn set_filter(_f: u32) -> u32 {
    0 // The runtime's own crash report stays in place.
}

/// Whether the game may change a file: only inside the user folder. (The test
/// programs write beside themselves.)
unsafe fn may_change(n: *const u8) -> bool {
    let path = std::path::absolute(unsafe { text(n) }).unwrap_or_default();
    // Resolve the nearest existing parent, so short (8.3) names, links and
    // `..` compare by where they really lead.
    let real = path.ancestors().find_map(|p| p.canonicalize().ok());
    let g = game();
    let ok = [&g.user, &g.dir][..if g.program.is_game() { 1 } else { 2 }].iter().filter_map(|d| d.canonicalize().ok()).any(|d| real.as_ref().is_some_and(|r| r.starts_with(&d)));
    if !ok { log(format!("blocked a change to {}", path.display())); }
    ok
}
/// Files the game asked for that are not there, newest last.
static MISSED: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// Returns false if the game has just asked for the same one: it repeats that
/// all the time if a level has no loading picture.
unsafe fn missed(n: *const u8) -> bool {
    let Ok(mut list) = MISSED.lock() else { return true };
    let name = unsafe { text(n) };
    // The game looks for these on the chance that they exist.
    let low = name.to_ascii_lowercase();
    if low.ends_with(".mini") || low.ends_with("input.xml") || low.contains("addon\\") { return true; }
    if list.last() == Some(&name) { return false; }
    list.retain(|x| *x != name);
    if list.len() == 40 { list.remove(0); }
    list.push(name);
    true
}
pub fn missing_files() -> Vec<String> {
    MISSED.try_lock().map(|l| l.clone()).unwrap_or_default()
}
/// Where a file is really read from, if not where the game looks.
unsafe fn elsewhere(n: *const u8) -> Option<Vec<u8>> {
    let path = PathBuf::from(unsafe { text(n) });
    if let Some(file) = crate::overlay::instead(&path) {
        // A name that Windows' old functions cannot be given: then it is the game's own file.
        let name = native(&file).filter(|n| n.len() <= 260);
        if name.is_none() { log(format!("{} cannot be read: its name is too long or has letters the game does not know", file.display())); }
        if name.is_some() { return name; }
    }
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let g = game();
    let found = if name == "input.xml" {
        // Default keys of the player's own. Never the game's folder: the
        // original does not read one there unless it was started by a developer.
        Some(g.user.join(&name))
    } else if name.starts_with("shaders_pc_") && crate::start::size(&path) == 0 {
        // One pack per graphics card maker; another maker's is better than none.
        let other = [&g.dir, &g.user].iter().flat_map(|d| ["nvidia", "generic", "ati"].map(|v| d.join(format!("Shaders_PC_{v}.bin")))).find(|p| crate::start::size(p) != 0);
        static NOTED: AtomicU32 = AtomicU32::new(0);
        if let Some(o) = other.as_ref().filter(|_| NOTED.swap(1, Ordering::Relaxed) == 0) { log(format!("{name} is not there: using {} instead", o.display())); }
        other
    } else { None }?;
    // Files of the game's folder count from the current one, which it is.
    native(found.strip_prefix(&g.dir).unwrap_or(&found))
}
const DENIED: u32 = 5;
unsafe extern "system" fn create_file(n: *const u8, access: u32, share: u32, sa: P, disp: u32, flags: u32, t: P) -> u32 {
    unsafe {
        // GENERIC_WRITE, GENERIC_ALL, or a disposition that creates or empties.
        let changes = access & 0x5000_0000 != 0 || matches!(disp, 1 | 2 | 4 | 5);
        if changes && !(text(n).starts_with("\\\\.\\") || may_change(n)) { SetLastError(DENIED); return !0; }
        let other = if changes { None } else { elsewhere(n) };
        let n = other.as_ref().map_or(n, |o| o.as_ptr());
        // The game reads its large files overlapped and past Windows' cache.
        // That only works for whole sectors, and its last read is as long as
        // what is left of the file. The cache has no such rule.
        let overlapped = flags & 0x4000_0000 != 0;
        let flags = if overlapped { flags & !0x2000_0000 } else { flags };
        let h = CreateFileA(n, access, share, sa, disp, flags, t);
        system::opened(h as _, &text(n), overlapped);
        let e = GetLastError();
        if h == !0 { missed(n); }
        log(format!("open {} -> {}", text(n), if h == !0 { format!("failed, error {e}") } else { "ok".into() }));
        SetLastError(e);
        h
    }
}
unsafe extern "system" fn delete_file(n: *const u8) -> i32 {
    unsafe { if may_change(n) { DeleteFileA(n) } else { SetLastError(DENIED); 0 } }
}
unsafe extern "system" fn move_file(a: *const u8, b: *const u8) -> i32 {
    unsafe { if may_change(a) && may_change(b) { MoveFileA(a, b) } else { SetLastError(DENIED); 0 } }
}
unsafe extern "system" fn create_directory(n: *const u8, sa: P) -> i32 {
    unsafe { if may_change(n) { CreateDirectoryA(n, sa) } else { SetLastError(DENIED); 0 } }
}
unsafe extern "system" fn file_attributes(n: *const u8) -> u32 {
    let other = unsafe { elsewhere(n) };
    let n = other.as_ref().map_or(n, |o| o.as_ptr());
    let a = unsafe { GetFileAttributesA(n) };
    let e = unsafe { GetLastError() };
    log(format!("attributes of {} -> {a:#x}", unsafe { text(n) }));
    unsafe { SetLastError(e) };
    a
}
unsafe extern "system" fn find_first_file(n: *const u8, d: P) -> u32 {
    unsafe {
        let other = elsewhere(n);
        let n = other.as_ref().map_or(n, |o| o.as_ptr());
        let h = FindFirstFileA(n, d);
        let e = GetLastError();
        if h != !0 || missed(n) { log(format!("look for {} -> {}", text(n), if h == !0 { format!("not found, error {e}") } else { "found".into() })); }
        SetLastError(e);
        h
    }
}
/// Documents and similar folders become the port's own user folder.
unsafe extern "system" fn folder_path(_w: u32, _id: u32, _t: u32, _f: u32, out: *mut u16) -> u32 {
    let s: Vec<u16> = game().user.as_os_str().encode_wide().chain([0]).collect();
    if s.len() > 260 { return 0x8000_4005; }
    unsafe { core::ptr::copy_nonoverlapping(s.as_ptr(), out, s.len()) };
    0
}
unsafe extern "system" fn message_box(_w: u32, t: *const u16, c: *const u16, f: u32) -> u32 {
    let s = |p: *const u16| unsafe { if p.is_null() { String::new() } else { String::from_utf16_lossy(core::slice::from_raw_parts(p, (0..2000).take_while(|&n| *p.add(n) != 0).count())) } };
    screen::tell(&s(c), &s(t), f & 0xff) as u32
}
unsafe extern "system" fn message_box_a(_w: u32, t: *const u8, c: *const u8, f: u32) -> u32 {
    let s = |p: *const u8| if p.is_null() { String::new() } else { unsafe { text(p) } };
    screen::tell(&s(c), &s(t), f & 0xff) as u32
}
unsafe extern "system" fn debug_string(s: *const u8) {
    log(format!("debug: {}", unsafe { text(s) }.trim_end()));
}
unsafe extern "system" fn exit_process(code: u32) {
    log(format!("the game exited with code {code}{}", screen::since_closing()));
    // The game's code is whatever its last window message carried, which must
    // not look like a crash to `start`.
    let code = if game().program.is_game() && (code == crate::STOPPED || code >= 0xc000_0000) { 0 } else { code };
    system::unlock();
    unsafe { ExitProcess(code) }
}
unsafe extern "system" fn direct_input(_h: u32, v: u32, iid: u32, out: u32, outer: u32) -> u32 {
    unsafe {
        let f = GetProcAddress(LoadLibraryA(c"dinput8.dll".as_ptr() as _), c"DirectInput8Create".as_ptr() as _);
        let f: unsafe extern "system" fn(u32, u32, u32, u32, u32) -> u32 = core::mem::transmute(f);
        f(GetModuleHandleA(core::ptr::null()), v, iid, out, outer)
    }
}

fn replacement(dll: &str, symbol: &Symbol) -> Option<u32> {
    macro_rules! at { ($f:expr) => { $f as *const () as u32 }; }
    if dll == "ws2_32.dll" || dll == "wsock32.dll" {
        return match symbol {
            Symbol::Ordinal(115) => Some(at!(wsa_startup)),
            Symbol::Ordinal(52) => Some(zero::of(1)),
            Symbol::Ordinal(2) => Some(at!(net::bind)),
            Symbol::Ordinal(3) => Some(at!(net::close)),
            // ioctlsocket; 12 is inet_ntoa in the other library.
            Symbol::Ordinal(12) if dll == "wsock32.dll" => Some(at!(net::control)),
            Symbol::Ordinal(17) => Some(at!(net::receive_from)),
            Symbol::Ordinal(20) => Some(at!(net::send_to)),
            Symbol::Ordinal(21) => Some(at!(net::option)),
            Symbol::Ordinal(23) => Some(at!(net::socket)),
            Symbol::Ordinal(116) => Some(at!(net::cleanup)),
            Symbol::Ordinal(57) => Some(at!(system::host_name)),
            s => network(s).map(fail::of),
        };
    }
    if dll == "xinput1_3.dll" {
        return match symbol {
            Symbol::Ordinal(2) => Some(at!(system::pad_state)),
            Symbol::Ordinal(3) => Some(at!(system::pad_rumble)),
            _ => None,
        };
    }
    let Symbol::Name(n) = symbol else { return None };
    if dll == "binkw32.dll" {
        // Without a translated video library, every call reports "no video".
        return Some(zero::of(n.rsplit('@').next()?.parse::<usize>().ok()? / 4));
    }
    Some(match n.as_str() {
        "GetModuleHandleA" => at!(get_module_handle),
        "GetModuleFileNameA" => at!(module_file_name_a),
        "GetModuleFileNameW" => at!(module_file_name_w),
        "LoadLibraryA" => at!(load_library),
        "FindResourceA" => at!(find_resource),
        "FindResourceExA" => at!(find_resource_ex),
        "LoadResource" => at!(load_resource),
        "LoadIconA" => at!(load_icon),
        "LoadCursorA" => at!(load_cursor),
        "SetUnhandledExceptionFilter" => at!(set_filter),
        "CreateFileA" => at!(create_file),
        "DeleteFileA" => at!(delete_file),
        "MoveFileA" => at!(move_file),
        "CreateDirectoryA" => at!(create_directory),
        "GetFileAttributesA" => at!(file_attributes),
        "FindFirstFileA" => at!(find_first_file),
        "SHGetFolderPathW" => at!(folder_path),
        "CreateThread" => at!(system::create_thread),
        "ReadFile" => at!(system::read_file),
        "GetOverlappedResult" => at!(system::overlapped_result),
        "GetFileSizeEx" => at!(system::file_size),
        "TerminateThread" => at!(system::terminate_thread),
        "CoCreateInstance" => at!(sound::create_instance),
        "GetProcAddress" => at!(sound::proc_address),
        // Bink could play this way too; the game never asks it to.
        "waveOutOpen" if screen::quiet() => fail::of(6),
        "RegOpenKeyExA" => at!(system::reg_open),
        "RegQueryValueExA" => at!(system::reg_query),
        "RegSetValueExA" => at!(system::reg_set),
        "RegCloseKey" => at!(system::reg_close),
        "GetUserNameA" => at!(system::user_name),
        "CreateMutexA" => at!(system::create_mutex),
        "GetClientRect" => at!(screen::client_rect),
        "GetCursorPos" => at!(screen::cursor_pos),
        "ScreenToClient" => at!(screen::screen_to_client),
        "ClientToScreen" => at!(screen::client_to_screen),
        "AdjustWindowRect" => at!(screen::adjust_window_rect),
        "CreateWindowExW" => at!(screen::create_window),
        "SetWindowLongA" => at!(screen::set_window_long),
        "SetWindowPos" => at!(screen::set_window_pos),
        "ShowWindow" => at!(screen::show_window),
        "SetFocus" => at!(screen::set_focus),
        "SetCursor" => at!(screen::set_cursor),
        "Direct3DCreate9" => at!(graphics::direct3d_create9),
        "MessageBoxW" => at!(message_box),
        "MessageBoxA" => at!(message_box_a),
        "RaiseException" => game().raise_exception,
        "RtlUnwind" => game().rtl_unwind,
        // The game's own modules are not modules of this process.
        "DisableThreadLibraryCalls" => zero::of(1),
        "OutputDebugStringA" => at!(debug_string),
        "ExitProcess" => at!(exit_process),
        "DirectInput8Create" => at!(direct_input),
        "Netbios" => zero::of(1),
        _ => return None,
    })
}

/// Fills in every module's import table. Returns the libraries Windows lacks.
pub unsafe fn bind(images: &[Image]) -> Vec<String> {
    TRACE.store(std::env::var_os("CONQUEST_TRACE_CALLS").is_some() as u32, Ordering::Relaxed);
    let mut names = HashMap::new();
    let (mut total, mut replaced) = (0, 0);
    let mut lacking: Vec<String> = Vec::new();
    for i in images.iter().flat_map(|i| &i.imports) {
        let dll = i.dll.to_lowercase();
        // Calls between the translated modules stay inside the game.
        let own = game().program.modules.iter().position(|m| m.file.eq_ignore_ascii_case(&dll));
        let target = match own {
            Some(m) => images[m].exports.iter().find(|e| match &i.symbol { Symbol::Name(n) => e.name.as_ref() == Some(n), Symbol::Ordinal(o) => e.ordinal == *o as u32 }).map_or(0, |e| e.va),
            None => replacement(&dll, &i.symbol).inspect(|_| replaced += 1).unwrap_or_else(|| unsafe {
                let m = LoadLibraryA(format!("{dll}\0").as_ptr());
                if m == 0 && !lacking.contains(&dll) { lacking.push(dll.clone()); }
                match &i.symbol {
                    Symbol::Name(n) => GetProcAddress(m, format!("{n}\0").as_ptr()),
                    Symbol::Ordinal(o) => GetProcAddress(m, *o as u32 as *const u8),
                }
            }),
        };
        if target == 0 {
            log(format!("missing import {dll} {}", i.symbol));
        }
        names.entry(target).or_insert_with(|| format!("{dll}!{}", i.symbol));
        unsafe { w32(i.iat_va, target) };
        total += 1;
    }
    log(format!("{total} imports bound, {replaced} replaced"));
    let _ = NAMES.set(names);
    lacking
}
