//! Puts text where the player can paste it from.

use crate::online::{Mode, mode};
use crate::win::{GetLastError, P};
use crate::{game, log, screen};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::time::Duration;

#[link(name = "user32")]
unsafe extern "system" {
    fn OpenClipboard(w: P) -> i32;
    fn EmptyClipboard() -> i32;
    fn SetClipboardData(format: u32, data: P) -> P;
    fn CloseClipboard() -> i32;
    fn IsClipboardFormatAvailable(format: u32) -> i32;
    fn GetClipboardData(format: u32) -> P;
    fn GetClipboardSequenceNumber() -> u32;
    fn RegisterClipboardFormatW(name: *const u16) -> u32;
    fn GetForegroundWindow() -> P;
    fn GetWindowThreadProcessId(w: P, process: *mut u32) -> u32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalAlloc(flags: u32, n: usize) -> P;
    fn GlobalLock(h: P) -> P;
    fn GlobalUnlock(h: P) -> i32;
    fn GlobalFree(h: P) -> P;
    fn GlobalSize(h: P) -> usize;
}
/// CF_UNICODETEXT, and memory as the clipboard wants it (GMEM_MOVEABLE).
const TEXT: u32 = 13;
const MOVEABLE: u32 = 2;

/// What this program itself has copied last: that is no invite from somebody else.
static OWN: Mutex<String> = Mutex::new(String::new());

/// Not for the game's thread: waits up to half a second for another program that
/// holds the clipboard. In a test the clipboard is a file: the one of this PC
/// belongs to whoever works on it.
pub fn copy(text: &str) -> bool {
    *OWN.lock().unwrap() = text.into();
    if let Mode::Test(_) = mode() { return std::fs::write(game().user.join("clipboard.txt"), text).is_ok(); }
    if mode() != Mode::On || screen::quiet() { return false; }
    let good = put(text).map_err(|why| log(format!("the clipboard was not to be had: {why}"))).is_ok();
    OURS.store(if good { unsafe { GetClipboardSequenceNumber() } } else { 0 }, Relaxed);
    good
}
/// Windows' number for what `copy` has put there: it counts every change by anybody.
static OURS: AtomicU32 = AtomicU32::new(0);
/// Whether `text`, copied last, is still there: what the player has copied since is his.
/// (Nobody reads what that is.)
pub fn untouched(text: &str) -> bool {
    if let Mode::Test(_) = mode() { return std::fs::read_to_string(game().user.join("clipboard.txt")).is_ok_and(|t| t == text); }
    let ours = OURS.load(Relaxed);
    ours != 0 && ours == unsafe { GetClipboardSequenceNumber() }
}
fn put(text: &str) -> Result<(), String> {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let error = |what: &str| format!("{what} (error {})", unsafe { GetLastError() });
    unsafe {
        let mut tries = 0;
        while OpenClipboard(core::ptr::null_mut()) == 0 {
            tries += 1;
            if tries == 25 { return Err(error("another program holds it")); }
            std::thread::sleep(Duration::from_millis(20));
        }
        let give = || {
            let data = GlobalAlloc(MOVEABLE, text.len() * 2);
            let at = if data.is_null() { data } else { GlobalLock(data) };
            if at.is_null() { return Err(error("no memory")); }
            core::ptr::copy_nonoverlapping(text.as_ptr(), at as *mut u16, text.len());
            GlobalUnlock(data);
            if EmptyClipboard() != 0 && !SetClipboardData(TEXT, data).is_null() { return Ok(()); }
            let why = error("it does not take the text");
            // Only what it has taken is Windows' own.
            GlobalFree(data);
            Err(why)
        };
        let done = give();
        CloseClipboard();
        done
    }
}

/// What the clipboard held when it was read last: Windows counts its changes. A test looks
/// at the time and the size of its file.
static READ: Mutex<Option<u128>> = Mutex::new(None);
fn count() -> u128 {
    match mode() {
        Mode::Test(_) => std::fs::metadata(game().user.join("clipboard.txt")).map_or(1, |m| m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(1, |t| t.as_nanos() << 24) + u128::from(m.len())),
        _ => unsafe { GetClipboardSequenceNumber() }.into(),
    }
}
/// Whether anything has been copied since `invite` has looked. Does not open the clipboard.
/// Only while the player is in the game: what he copies elsewhere for something else is
/// not looked at, unless it is still there when he comes back.
pub fn changed() -> bool { *READ.lock().unwrap() != Some(count()) && in_front() }
pub fn in_front() -> bool {
    if let Mode::Test(_) = mode() { return true; }
    let mut owner = 0;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut owner) };
    owner == std::process::id()
}
/// Programs that keep passwords mark what they copy with this, so that nobody looks at it.
fn private() -> bool {
    let name: Vec<u16> = "ExcludeClipboardContentFromMonitorProcessing\0".encode_utf16().collect();
    unsafe { let format = RegisterClipboardFormatW(name.as_ptr()); format != 0 && IsClipboardFormatAvailable(format) != 0 }
}

/// The text the player has copied, if there is an invite in it. Whatever else he
/// copies is nobody's business: it is dropped at once. Not for the game's thread.
pub fn invite() -> Option<String> {
    // Before it is read: what comes meanwhile is news.
    *READ.lock().unwrap() = Some(count());
    let text = match mode() {
        Mode::Test(_) => std::fs::read_to_string(game().user.join("clipboard.txt")).ok()?,
        Mode::On if !screen::quiet() => get()?,
        _ => return None,
    };
    (has_invite(&text) && *OWN.lock().unwrap() != text).then_some(text)
}
fn has_invite(text: &str) -> bool { text.as_bytes().windows(8).any(|w| w.eq_ignore_ascii_case(b"CONQUEST")) }
fn get() -> Option<String> {
    unsafe {
        // Another program may hold it for a moment.
        if IsClipboardFormatAvailable(TEXT) == 0 || private() { return None; }
        if (0..10).all(|n| { if n > 0 { std::thread::sleep(Duration::from_millis(20)); } OpenClipboard(core::ptr::null_mut()) == 0 }) {
            // Then it is looked at once more.
            *READ.lock().unwrap() = None;
            return None;
        }
        let data = GetClipboardData(TEXT);
        // An invite with the message around it is short.
        let n = if data.is_null() { 0 } else { GlobalSize(data) / 2 };
        let at = if n == 0 || n > 20_000 { core::ptr::null() } else { GlobalLock(data) as *const u16 };
        let text = (!at.is_null()).then(|| {
            let all = core::slice::from_raw_parts(at, n);
            let text = String::from_utf16_lossy(&all[..all.iter().position(|&u| u == 0).unwrap_or(n)]);
            GlobalUnlock(data);
            text
        });
        CloseClipboard();
        text
    }
}

/// Every window station has a clipboard of its own. So this uses the real one of
/// Windows without touching that of the person at this PC.
#[cfg(test)]
mod tests {
    use super::*;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn CreateWindowStationW(name: *const u16, flags: u32, access: u32, sa: P) -> P;
        fn SetProcessWindowStation(s: P) -> i32;
        fn GetProcessWindowStation() -> P;
        fn GetUserObjectInformationW(h: P, index: i32, info: P, n: u32, needed: *mut u32) -> i32;
        fn GetClipboardData(format: u32) -> P;
        fn CreateDesktopW(name: *const u16, device: P, mode: P, flags: u32, access: u32, sa: P) -> P;
        fn SetThreadDesktop(d: P) -> i32;
        fn CreateWindowExW(ex: u32, class: *const u16, name: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: P, menu: P, module: P, more: P) -> P;
        fn DestroyWindow(w: P) -> i32;
    }
    fn station() -> String {
        let (mut name, mut n) = ([0u16; 64], 0);
        unsafe { GetUserObjectInformationW(GetProcessWindowStation(), 2, name.as_mut_ptr() as P, 128, &mut n) };
        String::from_utf16_lossy(&name).trim_end_matches('\0').into()
    }
    fn paste() -> String {
        unsafe {
            assert_ne!(OpenClipboard(core::ptr::null_mut()), 0);
            let data = GetClipboardData(TEXT);
            let at = if data.is_null() { data } else { GlobalLock(data) } as *const u16;
            let text = if at.is_null() { String::new() } else { String::from_utf16_lossy(&(0..).map(|n| *at.add(n)).take_while(|&u| u != 0).collect::<Vec<_>>()) };
            CloseClipboard();
            text
        }
    }
    #[test]
    fn what_is_copied_can_be_pasted() {
        let new = unsafe { CreateWindowStationW(core::ptr::null(), 0, 0x37f, core::ptr::null_mut()) };
        assert!(!new.is_null() && unsafe { SetProcessWindowStation(new) } != 0, "no window station of its own: error {}", unsafe { GetLastError() });
        assert_ne!(station().to_ascii_lowercase(), "winsta0");
        for text in ["CONQUEST-ABC-123", "Zo\u{eb} \u{2019}", "again"] {
            let before = unsafe { GetClipboardSequenceNumber() };
            put(text).unwrap();
            assert_ne!(unsafe { GetClipboardSequenceNumber() }, before, "nobody would look at it again");
            assert_eq!((paste(), get()), (text.to_string(), Some(text.to_string())));
        }
        // Held by somebody else for a moment, then for too long. He needs a window
        // (one that is never shown): Windows lets everybody in who has none.
        for (ms, good) in [(150, true), (6000, false)] {
            let (say, held) = std::sync::mpsc::channel();
            let other = std::thread::spawn(move || unsafe {
                let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
                let none = core::ptr::null_mut();
                let desktop = CreateDesktopW(wide("unseen").as_ptr(), none, none, 0, 0x1000_0000, none);
                assert!(!desktop.is_null() && SetThreadDesktop(desktop) != 0, "no desktop: error {}", GetLastError());
                let window = CreateWindowExW(0, wide("STATIC").as_ptr(), wide("").as_ptr(), 0, 0, 0, 0, 0, -3isize as P, none, none, none);
                assert!(!window.is_null() && OpenClipboard(window) != 0, "no window: error {}", GetLastError());
                say.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(ms));
                CloseClipboard();
                DestroyWindow(window);
            });
            held.recv().unwrap();
            let begun = std::time::Instant::now();
            assert_eq!(put("later").is_ok(), good, "{ms}");
            assert!(begun.elapsed().as_millis() > 100, "it was not held");
            other.join().unwrap();
        }
        assert_eq!(paste(), "later");
        // What a password manager copies.
        put("CONQUEST-ABC-123").unwrap();
        assert!(get().is_some());
        let mark: Vec<u16> = "ExcludeClipboardContentFromMonitorProcessing\0".encode_utf16().collect();
        unsafe {
            assert_ne!(OpenClipboard(core::ptr::null_mut()), 0);
            let data = GlobalAlloc(MOVEABLE, 4);
            assert!(!SetClipboardData(RegisterClipboardFormatW(mark.as_ptr()), data).is_null());
            CloseClipboard();
        }
        assert_eq!((paste(), get()), ("CONQUEST-ABC-123".to_string(), None));
        // Too long for an invite.
        put(&"CONQUEST".repeat(4000)).unwrap();
        assert_eq!(get(), None);
        assert!(has_invite("here: Conquest1234") && !has_invite("CONQUES") && !has_invite(""));
    }
}
