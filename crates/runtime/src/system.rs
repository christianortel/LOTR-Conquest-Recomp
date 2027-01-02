//! Windows calls that need a different answer than the system would give:
//! overlapped reads, the game's registry values, and controllers.

use crate::imports::text;
use crate::settings::settings;
use crate::win::*;
use crate::{game, log};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateThread(sa: P, size: u32, f: P, arg: P, flags: u32, id: *mut u32) -> P;
    pub(crate) fn ReadFile(h: P, b: P, n: u32, done: *mut u32, o: P) -> i32;
    pub(crate) fn GetOverlappedResult(h: P, o: P, done: *mut u32, wait: i32) -> i32;
    fn GetFileSizeEx(h: P, size: *mut u64) -> i32;
    fn GetFinalPathNameByHandleW(h: P, name: *mut u16, n: u32, flags: u32) -> u32;
    fn TerminateThread(h: P, code: u32) -> i32;
    fn CreateMutexA(sa: P, owned: i32, name: *const u8) -> u32;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowA(class: *const u8, title: *const u8) -> P;
    fn IsWindowVisible(w: P) -> i32;
}
#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(ms: u32) -> u32;
}

/// The game's lock against a second copy, while this process holds it.
static LOCK: AtomicU32 = AtomicU32::new(0);
/// Windows frees the lock only when the old process is gone for good, seconds
/// after its window at times (graphics driver, after changes of the resolution).
/// Whoever starts the game again then would be told that it is still running.
/// So a copy without a window is given time to disappear.
pub unsafe extern "system" fn create_mutex(sa: P, owned: i32, name: *const u8) -> u32 {
    let ours = !name.is_null() && unsafe { text(name) } == "Global\\MutexLOTRConquest";
    // A test run that nobody sees must not keep the player from starting the game.
    let name = if ours && crate::screen::unseen() { core::ptr::null() } else { name };
    let start = Instant::now();
    unsafe {
        loop {
            let h = CreateMutexA(sa, owned, name);
            let e = GetLastError();
            let taken = e == 183 || e == 5;
            if ours && taken && start.elapsed() < Duration::from_secs(12) {
                let w = FindWindowA(c"Magellan".as_ptr() as _, core::ptr::null());
                if w.is_null() || IsWindowVisible(w) == 0 {
                    if h != 0 { CloseHandle(h); }
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
            }
            if ours && start.elapsed() > Duration::from_millis(90) {
                log(format!("waited {:.1} s for another copy of the game to end", start.elapsed().as_secs_f32()));
            }
            if ours && !taken { LOCK.store(h, Relaxed); }
            SetLastError(e);
            return h;
        }
    }
}
/// Says goodbye to friends who are in the player's game, and gives the lock back;
/// for whoever is about to end the process.
pub fn unlock() {
    crate::joining::finish();
    crate::hosting::finish();
    let h = LOCK.swap(0, Relaxed);
    if h != 0 { unsafe { CloseHandle(h) }; }
}

/// Stack size in the original program's header, the default for its threads.
pub const STACK: u32 = 5 << 20;
pub unsafe extern "system" fn create_thread(sa: P, size: u32, f: P, arg: P, flags: u32, id: *mut u32) -> P {
    // Without the flag, `size` is only what is committed at once.
    let size = if flags & 0x1_0000 != 0 { size } else { size.max(STACK) };
    unsafe { CreateThread(sa, size, f, arg, flags | 0x1_0000, id) }
}

/// `Sleep(1)` should mean about a millisecond, not up to sixteen.
pub fn exact_sleep() {
    unsafe { timeBeginPeriod(1) };
    // Windows 11 forgets that for a program whose window is not seen: sleeps then take 15 ms, and the
    // host of a match with another window in front would hold everybody to 30 steps per second.
    // Not for this program (class 4: power throttling; 1: the speed, 4: the timer; off). Windows 10
    // knows only the first, and older ones have no such function.
    unsafe {
        let f = GetProcAddress(GetModuleHandleA(c"kernel32.dll".as_ptr() as _), c"SetProcessInformation".as_ptr() as _);
        if f == 0 { return; }
        let set = core::mem::transmute::<u32, unsafe extern "system" fn(P, u32, *const u32, u32) -> i32>(f);
        let _ = [5u32, 1].iter().any(|&what| set(GetCurrentProcess(), 4, [1, what, 0].as_ptr(), 12) != 0);
    }
}

/// Wwise ends a thread by force if it does not end by itself. Not while it
/// writes to the log: the whole game would wait for the lock it took along.
pub unsafe extern "system" fn terminate_thread(h: P, code: u32) -> i32 {
    log("a thread did not end by itself and is stopped");
    let _log = crate::LOG.lock();
    let _err = std::io::stderr().lock();
    unsafe { TerminateThread(h, code) }
}

/// Textures and meshes of a level are read in whole blocks of this size.
const BLOCK: u64 = 0x800;
thread_local! {
    /// The file this thread opened last, if it is one of those.
    static LEVEL_FILE: std::cell::Cell<P> = const { std::cell::Cell::new(core::ptr::null_mut()) };
}
pub fn opened(h: P, name: &str, overlapped: bool) {
    let name = name.to_ascii_lowercase();
    let level = overlapped && (name.ends_with(".bin") || name.ends_with(".mini"));
    LEVEL_FILE.set(if level { h } else { core::ptr::null_mut() });
}

/// The game asks for a file's size right after opening it and shortens its
/// reads to that. If a level file's last block is not complete, it then waits
/// for the rest for ever. So the size of these files is given in whole blocks,
/// and `read_file` fills up the last one.
pub unsafe extern "system" fn file_size(h: P, size: *mut u64) -> i32 {
    unsafe {
        let r = GetFileSizeEx(h, size);
        if r != 0 && LEVEL_FILE.get() == h { *size = (*size).next_multiple_of(BLOCK); }
        r
    }
}

/// The game takes an overlapped read that finishes at once for a failure and
/// repeats it. "Still running" is as true for it, and it asks for the result.
/// Until that has every byte it wanted, it waits, for ever if need be.
pub unsafe extern "system" fn read_file(h: P, b: P, n: u32, done: *mut u32, o: P) -> i32 {
    unsafe {
        let noted = std::env::var_os("CONQUEST_READS").is_some();
        if o.is_null() {
            let r = ReadFile(h, b, n, done, o);
            let e = GetLastError();
            if noted { log(format!("read {n} -> {r}, {} bytes", if done.is_null() { 0 } else { *done })); }
            // The game tries five times and then goes on without: it will crash.
            if r == 0 { cannot_read(h, e); }
            SetLastError(e);
            return r;
        }
        // OVERLAPPED: status, bytes, place in the file (low, high), event.
        let state = o as *mut u32;
        let at = *state.add(2) as u64 | (*state.add(3) as u64) << 32;
        let mut size = u64::MAX;
        GetFileSizeEx(h, &mut size);
        let there = size.saturating_sub(at).min(n as u64) as u32;
        if noted { log(format!("overlapped read {n} at {at}, {there} of them in the file")); }
        if there == 0 {
            unreadable(h, at, "ends too early");
            // The game sees this as a failed read (STATUS_END_OF_FILE).
            (*state, *state.add(1)) = (0xc000_0011, 0);
        } else {
            if ReadFile(h, b, there, done, o) == 0 && GetLastError() != 997 {
                unreadable(h, at, &format!("cannot be read, error {}", GetLastError()));
                (*state, *state.add(1)) = (0xc000_0001, 0);
            } else if there < n {
                if (n - there) as u64 >= BLOCK && !sounds(h) { unreadable(h, at, "ends too early"); }
                // The rest of the last block does not matter to the game, only
                // that the read was as long as it wanted.
                let mut got = 0;
                if GetOverlappedResult(h, o, &mut got, 1) != 0 {
                    core::ptr::write_bytes((b as *mut u8).add(there as usize), 0, (n - there) as usize);
                    *state.add(1) = n;
                }
            }
        }
        SetLastError(997);
        0
    }
}
/// The game's question how a read is getting on. Of errors it takes no notice.
pub unsafe extern "system" fn overlapped_result(h: P, o: P, done: *mut u32, wait: i32) -> i32 {
    unsafe {
        let r = GetOverlappedResult(h, o, done, wait);
        let e = GetLastError();
        // 995: called off, because the thread that wanted it has ended.
        if r == 0 && !matches!(e, 995..=997) {
            let state = o as *const u32;
            unreadable(h, *state.add(2) as u64 | (*state.add(3) as u64) << 32, &format!("cannot be read, error {e}"));
        }
        SetLastError(e);
        r
    }
}
/// Begins the line with a file that Windows could not read.
pub const UNREAD: &str = "  could not be read: ";
fn cannot_read(h: P, e: u32) {
    static NOTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let name = name_of(h);
    if !name.is_empty() && NOTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 10 { log(format!("{UNREAD}{name} (error {e})")); }
}
fn name_of(h: P) -> String {
    let mut name = [0u16; 1024];
    let n = unsafe { GetFinalPathNameByHandleW(h, name.as_mut_ptr(), 1024, 0) } as usize;
    String::from_utf16_lossy(&name[..n.min(1024)]).trim_start_matches("\\\\?\\").into()
}
/// Wwise asks for whole blocks beyond the end of its files, and does without
/// what it cannot get.
fn sounds(h: P) -> bool { name_of(h).to_ascii_lowercase().ends_with(".pck") }
/// Ends the game with the file's name, instead of an endless LOADING. Nobody
/// waits for a sound.
unsafe fn unreadable(h: P, at: u64, why: &str) {
    let mut size = 0;
    unsafe { GetFileSizeEx(h, &mut size) };
    let text = format!("{} {why} (at {at}, the file has {size} bytes)", name_of(h));
    if sounds(h) {
        static NOTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        if NOTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed) < 20 { log(text); }
        return;
    }
    crate::fatal(crate::here(), &format!("{text}. The file is damaged or was not unpacked completely"));
}

// ---- registry: the game's two values live in the user folder ----
const KEY: u32 = 0x7a57_0001;
const MISSING: u32 = 2;
fn stored(name: &str) -> PathBuf {
    game().user.join(format!("{name}.txt"))
}
/// The game shows its list of profiles if it does not know the last one. Started
/// into a multiplayer game it cannot ask, so it gets the one that was saved last.
fn last_profile() -> Option<Vec<u8>> {
    let name = std::fs::read(stored("ProfileName")).ok();
    if std::env::var_os("CONQUEST_START").is_none() { return name; }
    let saves = game().user.join("The Lord of the Rings - Conquest");
    let there = |n: &Vec<u8>| saves.join(format!("{}_Save.dat", String::from_utf8_lossy(n))).exists();
    name.filter(there).or_else(|| {
        let files = std::fs::read_dir(&saves).ok()?.flatten();
        files.filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.file_name().to_str()?.strip_suffix("_Save.dat")?.as_bytes().to_vec()))).max().map(|f| f.1)
    })
}
pub unsafe extern "system" fn reg_open(_root: u32, name: *const u8, _o: u32, _a: u32, out: *mut u32) -> u32 {
    let own = unsafe { text(name) }.eq_ignore_ascii_case("SOFTWARE\\Electronic Arts\\The Lord of the Rings - Conquest");
    unsafe { *out = if own { KEY } else { 0 } };
    if own { 0 } else { MISSING }
}
pub unsafe extern "system" fn reg_close(_k: u32) -> u32 { 0 }
pub unsafe extern "system" fn reg_query(k: u32, name: *const u8, _r: u32, kind: *mut u32, data: *mut u8, size: *mut u32) -> u32 {
    let value = match unsafe { text(name) }.as_str() {
        _ if k != KEY => None,
        "Language" => Some(settings().language.clone().into_bytes()),
        "ProfileName" => last_profile(),
        _ => None,
    };
    let Some(mut value) = value else { return MISSING };
    value.push(0);
    unsafe {
        if !kind.is_null() { *kind = 1; }
        if size.is_null() { return 0; }
        let room = *size as usize;
        *size = value.len() as u32;
        if data.is_null() { return 0; }
        if room < value.len() { return 234; }
        core::ptr::copy_nonoverlapping(value.as_ptr(), data, value.len());
    }
    0
}
pub unsafe extern "system" fn reg_set(k: u32, name: *const u8, _r: u32, kind: u32, data: *const u8, size: u32) -> u32 {
    let name = unsafe { text(name) };
    if k != KEY || kind != 1 || name != "ProfileName" || size > 0x200 || data.is_null() { return 5; }
    let mut value = unsafe { core::slice::from_raw_parts(data, size as usize) }.to_vec();
    if let Some(end) = value.iter().position(|&b| b == 0) { value.truncate(end); }
    if let Err(e) = std::fs::write(stored(&name), value) { log(format!("cannot remember the profile: {e}")); }
    0
}

/// The name other players would see. The real one is nobody's business.
pub unsafe extern "system" fn user_name(b: *mut u8, n: *mut u32) -> i32 {
    unsafe {
        let name = [crate::online::player_name().as_bytes(), &[0]].concat();
        let (room, size) = (*n, name.len() as u32);
        *n = size;
        if room < size { SetLastError(122); return 0; }
        core::ptr::copy_nonoverlapping(name.as_ptr(), b, name.len());
    }
    1
}

// ---- controllers ----
const NOT_CONNECTED: u32 = 1167;
struct Pads { get: u32, set: u32 }
fn pads() -> &'static Pads {
    static PADS: OnceLock<Pads> = OnceLock::new();
    PADS.get_or_init(|| unsafe {
        for dll in [c"XInput1_4.dll", c"XInput1_3.dll", c"XInput9_1_0.dll"] {
            let m = LoadLibraryA(dll.as_ptr() as _);
            if m == 0 { continue; }
            let (get, set) = (GetProcAddress(m, c"XInputGetState".as_ptr() as _), GetProcAddress(m, c"XInputSetState".as_ptr() as _));
            if get != 0 && set != 0 { return Pads { get, set }; }
        }
        Pads { get: 0, set: 0 }
    })
}
/// The controller that is played with. The game takes the first one that it finds, looks at no
/// other place from then on, and Windows may give another place to one that was unplugged.
static PLACE: AtomicU32 = AtomicU32::new(0);
/// The game asks for one of four places; the first is that of `PLACE`, the others are empty.
pub unsafe extern "system" fn pad_state(n: u32, out: P) -> u32 {
    if n != 0 { return NOT_CONNECTED; }
    static THERE: AtomicBool = AtomicBool::new(false);
    let at = PLACE.load(Relaxed);
    for n in (at..4).chain(0..at) {
        let r = unsafe { real_pad(n, out) };
        if r != NOT_CONNECTED {
            if PLACE.swap(n, Relaxed) != n || !THERE.swap(true, Relaxed) { crate::controller::look(Some(n)); }
            return r;
        }
    }
    THERE.store(false, Relaxed);
    NOT_CONNECTED
}
unsafe fn real_pad(n: u32, out: P) -> u32 {
    // Asking for a controller that is not there takes long, so ask rarely.
    static ABSENT: Mutex<[Option<Instant>; 4]> = Mutex::new([None; 4]);
    if n >= 4 || pads().get == 0 { return NOT_CONNECTED; }
    if ABSENT.lock().unwrap()[n as usize].is_some_and(|until| Instant::now() < until) { return NOT_CONNECTED; }
    let r = unsafe { core::mem::transmute::<u32, unsafe extern "system" fn(u32, P) -> u32>(pads().get)(n, out) };
    // Not all four slots in the same frame.
    ABSENT.lock().unwrap()[n as usize] = (r == NOT_CONNECTED).then(|| Instant::now() + Duration::from_millis(1700 + 200 * n as u64));
    r
}
pub unsafe extern "system" fn pad_rumble(n: u32, v: *const u32) -> u32 {
    static LAST: Mutex<[u32; 4]> = Mutex::new([0; 4]);
    let n = if n == 0 { PLACE.load(Relaxed) } else { n };
    if n >= 4 || pads().set == 0 || v.is_null() { return NOT_CONNECTED; }
    let value = unsafe { v.read_unaligned() };
    if LAST.lock().unwrap()[n as usize] == value { return 0; }
    let r = unsafe { core::mem::transmute::<u32, unsafe extern "system" fn(u32, *const u32) -> u32>(pads().set)(n, v) };
    if r == 0 { LAST.lock().unwrap()[n as usize] = value; }
    r
}

pub unsafe extern "system" fn host_name(b: *mut u8, n: u32) -> u32 {
    if n < 7 { return !0; }
    unsafe { core::ptr::copy_nonoverlapping(c"Player".as_ptr() as *const u8, b, 7) };
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    /// Reads as the game does: starts it, then asks until it has every byte.
    fn read(name: &str, len: usize, at: u32, n: u32) -> Result<Vec<u8>, u32> {
        let path = std::env::temp_dir().join(format!("conquest-{}-{at}-{n}-{name}", std::process::id()));
        std::fs::write(&path, (0..len).map(|i| i as u8 | 1).collect::<Vec<_>>()).unwrap();
        let file = std::fs::OpenOptions::new().read(true).custom_flags(0x4000_0000).open(&path).unwrap();
        let (h, mut b, mut state) = (file.as_raw_handle() as P, vec![0xeeu8; n as usize + 8], [0u32, 0, at, 0, 0]);
        let o = state.as_mut_ptr() as P;
        let mut result = Err(0);
        unsafe {
            assert_eq!(read_file(h, b.as_mut_ptr() as P, n, core::ptr::null_mut(), o), 0);
            assert_eq!(GetLastError(), 997);
            for _ in 0..1000 {
                let mut got = 0;
                let ok = overlapped_result(h, o, &mut got, 0) != 0;
                let e = GetLastError();
                if ok && got == n { result = Ok(()); break; }
                if !ok && !matches!(e, 996 | 997) { result = Err(e); break; }
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        drop(file);
        let _ = std::fs::remove_file(&path);
        assert_eq!(b[n as usize..], [0xee; 8], "wrote behind the buffer");
        b.truncate(n as usize);
        result.map(|_| b)
    }
    #[test]
    fn overlapped_reads_come_to_an_end() {
        let whole = |n: usize| (0..n).map(|i| i as u8 | 1).collect::<Vec<_>>();
        assert_eq!(read("a.bin", 5000, 0, 4096).unwrap(), whole(4096));
        // An end that is no whole sector, asked for exactly and as a whole block.
        assert_eq!(read("b.bin", 5000, 4096, 904).unwrap(), whole(5000)[4096..]);
        let mut padded = whole(5000)[4096..].to_vec();
        padded.resize(2048, 0);
        assert_eq!(read("c.bin", 5000, 4096, 2048).unwrap(), padded);
        // Sounds may ask for far more than there is, and learn if there is nothing.
        let mut long = whole(5000)[4096..].to_vec();
        long.resize(65536, 0);
        assert_eq!(read("d.pck", 5000, 4096, 65536).unwrap(), long);
        assert_eq!(read("e.pck", 5000, 8192, 2048), Err(38));
    }
    #[test]
    fn only_level_files_have_whole_blocks() {
        let path = std::env::temp_dir().join(format!("conquest-{}-size", std::process::id()));
        std::fs::write(&path, [1; 5000]).unwrap();
        let file = std::fs::File::open(&path).unwrap();
        let h = file.as_raw_handle() as P;
        let size = |name, overlapped| { let mut n = 0; opened(h, name, overlapped); unsafe { file_size(h, &mut n) }; n };
        assert_eq!([size("A.BIN", true), size("a.bin", false), size("sound.pck", true)], [6144, 5000, 5000]);
        size("a.bin", true);
        opened(core::ptr::null_mut(), "b.txt", false);
        let mut n = 0;
        unsafe { file_size(h, &mut n) };
        assert_eq!(n, 5000);
        drop(file);
        let _ = std::fs::remove_file(&path);
    }
}
