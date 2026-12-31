//! The few things asked of Windows directly.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, HWND, LPARAM};
use windows_sys::Win32::Globalization::MultiByteToWideChar;
use windows_sys::Win32::Graphics::Gdi::{DEVMODEW, ENUM_CURRENT_SETTINGS, ENUM_DISPLAY_SETTINGS_MODE, EnumDisplaySettingsW};
use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows_sys::Win32::System::Power::{ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState};
use windows_sys::Win32::System::SystemInformation::GetSystemWow64DirectoryW;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub fn wide(s: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// Text in the computer's own code page, as old editors save it.
pub fn from_code_page(b: &[u8]) -> String {
    let mut out = vec![0u16; b.len()];
    let n = unsafe { MultiByteToWideChar(0, 0, b.as_ptr(), b.len() as i32, out.as_mut_ptr(), out.len() as i32) };
    String::from_utf16_lossy(&out[..n.max(0) as usize])
}

/// Opens a folder, a file or a page in the program that Windows uses for it.
pub fn open(what: impl AsRef<std::ffi::OsStr>) -> bool {
    let (verb, what) = (wide("open"), wide(what));
    let done = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), what.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
    done as usize > 32
}

/// The folder for 32-bit system files: the game is a 32-bit program.
pub fn system32() -> PathBuf {
    let mut path = [0u16; 300];
    let n = unsafe { GetSystemWow64DirectoryW(path.as_mut_ptr(), 300) } as usize;
    if n == 0 || n > 300 { return PathBuf::from("C:\\Windows\\SysWOW64"); }
    OsString::from_wide(&path[..n]).into()
}

/// Built-in drives. Discs and network drives would only make the search slow.
pub fn drives() -> Vec<PathBuf> {
    const FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    (0..26).filter(|n| mask >> n & 1 != 0).map(|n| format!("{}:\\", (b'A' + n) as char)).filter(|d| unsafe { GetDriveTypeW(wide(d).as_ptr()) } == FIXED).map(PathBuf::from).collect()
}

/// Width, height and pictures per second of the main screen, now and all it offers.
pub fn screen_modes() -> ((u32, u32, u32), Vec<(u32, u32)>) {
    let ask = |n: ENUM_DISPLAY_SETTINGS_MODE| {
        let mut m: DEVMODEW = unsafe { std::mem::zeroed() };
        m.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        (unsafe { EnumDisplaySettingsW(std::ptr::null(), n, &mut m) } != 0).then_some((m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency.max(60)))
    };
    let now = ask(ENUM_CURRENT_SETTINGS).unwrap_or((1920, 1080, 60));
    // The game takes nothing below 640 x 480.
    let mut all: Vec<_> = (0..).map_while(ask).map(|m| (m.0, m.1)).filter(|m| m.0 >= 640 && m.1 >= 480 && m.0 >= m.1).collect();
    all.push((now.0, now.1));
    all.sort_by_key(|m| std::cmp::Reverse((m.0 * m.1, m.0)));
    all.dedup();
    (now, all)
}

/// Keeps the PC from going to sleep while others play on it.
pub fn stay_awake(on: bool) {
    unsafe { SetThreadExecutionState(if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED } else { ES_CONTINUOUS }) };
}

pub fn say_box(text: &str) {
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(text).as_ptr(), wide(crate::NAME).as_ptr(), MB_OK | MB_ICONERROR) };
}

/// The kind of window the launcher has. An Explorer window can have the same title.
pub const CLASS: &str = "ConquestLauncherWindow";
/// False if the launcher in this folder is open already; its window comes to the front then.
/// `anyway`: another one is there, but it is about to end (`update.rs`).
pub fn only_one(folder: &Path, anyway: bool) -> bool {
    use std::hash::{Hash, Hasher};
    let mut h = std::hash::DefaultHasher::new();
    folder.as_os_str().to_ascii_lowercase().hash(&mut h);
    let name = wide(format!("Local\\ConquestLauncher{:016x}", h.finish()));
    let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
    const ALREADY_EXISTS: u32 = 183;
    if !anyway && !mutex.is_null() && unsafe { GetLastError() } == ALREADY_EXISTS {
        unsafe { CloseHandle(mutex) };
        let window = unsafe { FindWindowW(wide(CLASS).as_ptr(), wide(crate::NAME).as_ptr()) };
        if !window.is_null() { to_front(window); }
        return false;
    }
    // Stays open until the program ends.
    true
}

fn to_front(w: HWND) {
    unsafe {
        if IsIconic(w) != 0 { ShowWindow(w, SW_RESTORE); }
        SetForegroundWindow(w);
    }
}

/// Main window of a process, the visible one without an owner.
fn window_of(pid: u32) -> Option<HWND> {
    struct Search(u32, HWND);
    unsafe extern "system" fn look(w: HWND, search: LPARAM) -> i32 {
        unsafe {
            let s = &mut *(search as *mut Search);
            let mut pid = 0;
            GetWindowThreadProcessId(w, &mut pid);
            if pid == s.0 && IsWindowVisible(w) != 0 && GetWindow(w, GW_OWNER).is_null() { s.1 = w; return 0; }
            1
        }
    }
    let mut s = Search(pid, std::ptr::null_mut());
    unsafe { EnumWindows(Some(look), &mut s as *mut Search as LPARAM) };
    (!s.1.is_null()).then_some(s.1)
}

/// The game starts itself a second time, so its window belongs to a child of `pid`.
/// The number of a process is used again after its end, and a program whose parent
/// is long gone may name it too: only children of the same name are the game.
fn family(pid: u32) -> Vec<u32> {
    use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
    let mut all = Vec::new();
    unsafe {
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(list, &mut e);
        while more != 0 {
            all.push((e.th32ProcessID, e.th32ParentProcessID, e.szExeFile));
            more = Process32NextW(list, &mut e);
        }
        CloseHandle(list);
    }
    let name = |n: &[u16; 260]| String::from_utf16_lossy(&n[..n.iter().position(|&c| c == 0).unwrap_or(260)]);
    let Some(own) = all.iter().find(|p| p.0 == pid).map(|p| name(&p.2)) else { return vec![] };
    std::iter::once(pid).chain(all.iter().filter(|p| p.1 == pid && p.0 != pid && name(&p.2) == own).map(|p| p.0)).collect()
}
pub fn show_window_of(pid: u32) -> bool {
    family(pid).into_iter().rev().find_map(window_of).map(to_front).is_some()
}
/// Asks the game to end, as its close button does.
pub fn close_window_of(pid: u32) -> bool {
    let Some(w) = family(pid).into_iter().rev().find_map(window_of) else { return false };
    unsafe { PostMessageW(w, WM_CLOSE, 0, 0) != 0 }
}

/// Windows' own number of the version, for the report.
pub fn windows_version() -> String {
    use windows_sys::Win32::System::Registry::*;
    let get = |name: &str| {
        let mut b = [0u16; 128];
        let mut n = 256u32;
        let key = wide("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
        let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, key.as_ptr(), wide(name).as_ptr(), RRF_RT_REG_SZ, std::ptr::null_mut(), b.as_mut_ptr() as _, &mut n) };
        if r == 0 { String::from_utf16_lossy(&b[..(n as usize / 2).saturating_sub(1)]) } else { String::new() }
    };
    let build = get("CurrentBuildNumber");
    // Windows 11 still calls itself 10 there.
    let name = if build.parse().unwrap_or(0) >= 22000 { get("ProductName").replace("Windows 10", "Windows 11") } else { get("ProductName") };
    format!("{name} {} (build {build})", get("DisplayVersion"))
}

/// "Text size" in the Windows settings (Accessibility), 1 to 2.25. It is not part
/// of the screen's scale: every program has to ask for it.
pub fn text_size() -> f32 {
    use windows_sys::Win32::System::Registry::*;
    let (mut percent, mut n) = (0u32, 4u32);
    let key = wide("Software\\Microsoft\\Accessibility");
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), wide("TextScaleFactor").as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), &mut percent as *mut u32 as _, &mut n) };
    if r == 0 { (percent as f32 / 100.0).clamp(1.0, 2.25) } else { 1.0 }
}

/// Names of the graphics cards, for the report.
pub fn graphics_cards() -> Vec<String> {
    use windows_sys::Win32::Graphics::Gdi::{DISPLAY_DEVICEW, EnumDisplayDevicesW};
    let mut names = Vec::new();
    for n in 0.. {
        let mut d: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        d.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), n, &mut d, 0) } == 0 { break; }
        let name = String::from_utf16_lossy(&d.DeviceString[..d.DeviceString.iter().position(|&c| c == 0).unwrap_or(128)]);
        if !names.contains(&name) { names.push(name); }
    }
    names
}

/// Lets the game put its window in front of the launcher's.
pub fn may_come_to_front(pid: u32) {
    unsafe { AllowSetForegroundWindow(pid) };
}
/// Ends a game that does not answer. Its second process ends with the first.
pub fn end_process(pid: u32) {
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_TERMINATE, TerminateProcess};
    unsafe {
        let p = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if !p.is_null() { TerminateProcess(p, 0); CloseHandle(p); }
    }
}

/// A program that somebody else has started: the game, when the launcher was closed
/// and opened again meanwhile.
pub struct Process(windows_sys::Win32::Foundation::HANDLE);
// A handle belongs to the whole program, not to a thread.
unsafe impl Send for Process {}
impl Drop for Process { fn drop(&mut self) { unsafe { CloseHandle(self.0) }; } }
impl Process {
    /// `None` if there is no such process, or it is another program.
    pub fn open(pid: u32, program: &Path) -> Option<Self> {
        use windows_sys::Win32::System::Threading::*;
        const SYNCHRONIZE: u32 = 0x10_0000;
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | SYNCHRONIZE, 0, pid) };
        if h.is_null() { return None; }
        let p = Self(h);
        let (mut name, mut n) = ([0u16; 1024], 1024u32);
        if unsafe { QueryFullProcessImageNameW(h, 0, name.as_mut_ptr(), &mut n) } == 0 { return None; }
        let is = PathBuf::from(OsString::from_wide(&name[..n as usize]));
        let same = is.canonicalize().ok()? == program.canonicalize().ok()?;
        same.then_some(p)
    }
    /// When it was started: the number of a process is given to another one later.
    pub fn born(&self) -> u64 {
        use windows_sys::Win32::Foundation::FILETIME;
        let mut t: [FILETIME; 4] = unsafe { std::mem::zeroed() };
        let [a, b, c, d] = &mut t;
        if unsafe { windows_sys::Win32::System::Threading::GetProcessTimes(self.0, a, b, c, d) } == 0 { return 0; }
        u64::from(a.dwHighDateTime) << 32 | u64::from(a.dwLowDateTime)
    }
    /// Its exit code once it has ended.
    pub fn ended(&self) -> Option<u32> {
        use windows_sys::Win32::System::Threading::*;
        if unsafe { WaitForSingleObject(self.0, 0) } != 0 { return None; }
        let mut code = 0;
        unsafe { GetExitCodeProcess(self.0, &mut code) };
        Some(code)
    }
}

/// The player's desktop.
pub fn desktop_folder() -> Option<PathBuf> {
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_Desktop, SHGetKnownFolderPath};
    unsafe {
        let mut p = std::ptr::null_mut();
        let r = SHGetKnownFolderPath(&FOLDERID_Desktop, 0, std::ptr::null_mut(), &mut p);
        let path = (r == 0).then(|| PathBuf::from(OsString::from_wide(std::slice::from_raw_parts(p, (0..).take_while(|&i| *p.add(i) != 0).count()))));
        CoTaskMemFree(p as _);
        path
    }
}

/// Year, month, day, hour, minute.
pub fn today() -> [u16; 5] {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    [t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute]
}

pub fn windows() -> PathBuf {
    std::env::var_os("WINDIR").map_or_else(|| "C:\\Windows".into(), PathBuf::from)
}

#[test]
fn only_the_game_itself() {
    let me = std::env::current_exe().unwrap();
    let copy = crate::tests::folder("family").join("another program.exe");
    std::fs::copy(&me, &copy).unwrap();
    let (mut game, mut other) = (crate::tests::sleeper(&me), crate::tests::sleeper(&copy));
    let all = family(std::process::id());
    for c in [&mut game, &mut other] { c.kill().unwrap(); c.wait().unwrap(); }
    // Other tests may start the same program at the same time.
    assert!(all[0] == std::process::id() && all.contains(&game.id()) && !all.contains(&other.id()), "{all:?}");
}
#[test]
fn a_window_without_a_program() { assert!(family(u32::MAX).is_empty() && !close_window_of(u32::MAX)); }
