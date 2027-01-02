//! Whose buttons the controller has that is played with: an Xbox or a PlayStation one. The game
//! hears of controllers only through Windows' XInput, which knows none but Xbox ones. Those of
//! PlayStation come there through a program (DS4Windows, Steam ...) that pretends one, so the
//! real one is looked for behind it.

use crate::settings::settings;
use crate::win::*;
use crate::log;
use crate::system::{GetOverlappedResult, ReadFile};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

static PLAYSTATION: AtomicBool = AtomicBool::new(false);
/// Whether the pictures are to be those of a PlayStation controller.
pub fn playstation() -> bool {
    match settings().button_pictures { 1 => false, 2 => true, _ => PLAYSTATION.load(Relaxed) }
}
/// For tests: as if it were one, or not.
pub fn pretend(playstation: bool) { PLAYSTATION.store(playstation, Relaxed); PRETENDED.store(true, Relaxed); }
static PRETENDED: AtomicBool = AtomicBool::new(false);

/// The place among the four of XInput of the controller that is played with.
static PLACE: AtomicU32 = AtomicU32::new(0);
/// A controller was plugged in, or taken up again. Looks anew, on a thread of its own, as a
/// device may take its time.
pub fn look(place: Option<u32>) {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    static BUSY: AtomicBool = AtomicBool::new(false);
    if let Some(p) = place { PLACE.store(p, Relaxed); }
    if settings().button_pictures != 0 || PRETENDED.load(Relaxed) { return; }
    {
        let mut last = LAST.lock().unwrap();
        if place.is_none() && last.is_some_and(|l| l.elapsed() < Duration::from_secs(5)) { return; }
        *last = Some(Instant::now());
    }
    if BUSY.swap(true, Relaxed) { return; }
    let made = std::thread::Builder::new().name("controller".into()).spawn(|| {
        // The program that pretends a controller needs a moment too.
        let mut found = find();
        if !found.0 { std::thread::sleep(Duration::from_millis(1500)); found = find(); }
        let (is, why) = found;
        static SAID: Mutex<String> = Mutex::new(String::new());
        let text = format!("the controller's buttons are shown as on {} ({why})", if is { "PlayStation" } else { "an Xbox one" });
        let mut said = SAID.lock().unwrap();
        if *said != text { log(&text); *said = text; }
        if !PRETENDED.load(Relaxed) { PLAYSTATION.store(is, Relaxed); }
        BUSY.store(false, Relaxed);
    });
    if made.is_err() { BUSY.store(false, Relaxed); }
}

const SONY: u32 = 0x054c;
const STEAM: u32 = 0x28de;
const RECEIVER: u32 = 0x0ba0;
/// DualShock 3 and 4 with its receiver, DualSense, Edge, Access.
const GAMEPADS: [u32; 7] = [0x0268, 0x05c4, 0x09cc, RECEIVER, 0x0ce6, 0x0df2, 0x0e5f];

fn find() -> (bool, String) {
    let id = unsafe { identity(PLACE.load(Relaxed)) };
    let name = id.map_or("unknown".into(), |(v, p, _)| format!("{v:04x}:{p:04x}"));
    // Steam writes the real ones into a file for the games that it starts.
    if let Some((STEAM, _, slot)) = id {
        let real = std::env::var_os("SteamVirtualGamepadInfo").and_then(|f| std::fs::read(f).ok()).and_then(|t| behind_steam(&String::from_utf8_lossy(&t), slot));
        if let Some(maker) = real { return (maker == SONY, format!("{name}, {maker:04x} behind it")); }
    }
    match id {
        // Wine tells the real one.
        Some((SONY, ..)) => return (true, name),
        // What the programs pretend: an Xbox 360 controller, or Steam's own. Anything else is real.
        Some((0x045e, 0x028e, _) | (STEAM, ..) | (0, ..)) | None => {}
        _ => return (false, name),
    }
    let all: Vec<(u32, State)> = unsafe { devices() }.iter().filter_map(|d| gamepad(d).map(|p| (p, unsafe { state(d, p) }))).collect();
    let behind = all.iter().map(|(p, s)| format!(", {SONY:04x}:{p:04x} {s:?}")).collect::<String>();
    (all.iter().any(|d| d.1 != State::Silent), name + &behind)
}

/// The maker of the controller in a slot: `[slot 0]`, then lines like `VID=0x054c`.
fn behind_steam(text: &str, slot: u32) -> Option<u32> {
    let own = format!("[slot {slot}]");
    let maker = text.lines().map(str::trim).skip_while(|l| *l != own).skip(1).take_while(|l| !l.starts_with('[')).find_map(|l| l.strip_prefix("VID="))?;
    maker.strip_prefix("0x").map_or_else(|| maker.parse().ok(), |h| u32::from_str_radix(h, 16).ok()).filter(|&m| m != 0)
}

/// Maker and model of a controller as XInput has it, and its number in Steam if it is Steam's.
unsafe fn identity(place: u32) -> Option<(u32, u32, u32)> {
    unsafe {
        let m = LoadLibraryA(c"XInput1_4.dll".as_ptr() as _);
        // XInputGetCapabilitiesEx, which has no name there.
        let f = if m == 0 { 0 } else { GetProcAddress(m, 108 as _) };
        if f == 0 { return None; }
        let mut all = [0u32; 16];
        let r = core::mem::transmute::<u32, unsafe extern "system" fn(u32, u32, u32, *mut u32) -> u32>(f)(1, place, 0, all.as_mut_ptr());
        // After the 20 bytes of XINPUT_CAPABILITIES.
        (r == 0).then(|| (all[5] & 0xffff, all[5] >> 16, all[7]))
    }
}

/// The model, if this is the path of a PlayStation controller: `...vid_054c&pid_0ce6...` by
/// cable, `..._vid&0002054c_pid&0ce6...` by Bluetooth.
fn gamepad(path: &[u16]) -> Option<u32> {
    let path = String::from_utf16_lossy(path).to_ascii_lowercase();
    let after = |what: &str| {
        let t = &path[path.find(what)? + what.len()..];
        let t = &t[..t.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(t.len())];
        u32::from_str_radix(&t[t.len().saturating_sub(4)..], 16).ok()
    };
    let (maker, model) = (after("vid_").or_else(|| after("vid&"))?, after("pid_").or_else(|| after("pid&"))?);
    (maker == SONY && GAMEPADS.contains(&model)).then_some(model)
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileW(n: *const u16, access: u32, share: u32, sa: P, disp: u32, flags: u32, t: P) -> u32;
    fn CreateEventW(sa: P, manual: i32, set: i32, n: *const u16) -> u32;
    fn CancelIo(h: u32) -> i32;
}
/// The paths of all input devices that are there, each ending in 0.
unsafe fn devices() -> Vec<Vec<u16>> {
    const HID: [u32; 4] = [0x4d1e_55b2, 0x11cf_f16f, 0x1100_cb88, 0x3000_0011];
    unsafe {
        let m = LoadLibraryA(c"cfgmgr32.dll".as_ptr() as _);
        if m == 0 { return vec![]; }
        let (size, list) = (GetProcAddress(m, c"CM_Get_Device_Interface_List_SizeW".as_ptr() as _), GetProcAddress(m, c"CM_Get_Device_Interface_ListW".as_ptr() as _));
        if size == 0 || list == 0 { return vec![]; }
        let mut n = 0;
        if core::mem::transmute::<u32, unsafe extern "system" fn(*mut u32, *const u32, P, u32) -> u32>(size)(&mut n, HID.as_ptr(), core::ptr::null_mut(), 0) != 0 || n > 1 << 20 { return vec![]; }
        // Room for one that is plugged in just now.
        let mut all = vec![0u16; n as usize + 1024];
        if core::mem::transmute::<u32, unsafe extern "system" fn(*const u32, P, *mut u16, u32, u32) -> u32>(list)(HID.as_ptr(), core::ptr::null_mut(), all.as_mut_ptr(), all.len() as u32, 0) != 0 { return vec![]; }
        all.split(|&v| v == 0).filter(|p| !p.is_empty()).map(|p| [p, &[0]].concat()).collect()
    }
}
#[derive(Debug, PartialEq)]
enum State { Awake, Taken, Silent }
/// Windows still has a Bluetooth controller that is switched off. One that is on never stops
/// telling its state. One that may not be opened is hidden by the program that uses it.
unsafe fn state(path: &[u16], model: u32) -> State {
    const PENDING: u32 = 997;
    unsafe {
        let h = CreateFileW(path.as_ptr(), 0x8000_0000, 3, core::ptr::null_mut(), 3, 0x4000_0000, core::ptr::null_mut());
        if h == u32::MAX { return if matches!(GetLastError(), 5 | 32) { State::Taken } else { State::Silent }; }
        let event = CreateEventW(core::ptr::null_mut(), 1, 0, core::ptr::null());
        let (mut told, mut got, mut o) = ([0u8; 1024], 0, [0, 0, 0, 0, event]);
        let mut ok = ReadFile(h as P, told.as_mut_ptr() as P, told.len() as u32, &mut got, o.as_mut_ptr() as P) != 0;
        if !ok && GetLastError() == PENDING {
            if WaitForSingleObject(event as P, 400) != 0 { CancelIo(h); }
            // Until then Windows may still write there.
            ok = GetOverlappedResult(h as P, o.as_mut_ptr() as P, &mut got, 1) != 0;
        }
        CloseHandle(event);
        CloseHandle(h);
        if ok && somebody(&told[..got as usize], model) { State::Awake } else { State::Silent }
    }
}

/// Whether this was told by a controller. Sony's receiver for the DualShock 4 always tells
/// something, and has a mark for "none is on".
fn somebody(told: &[u8], model: u32) -> bool {
    !told.is_empty() && (model != RECEIVER || told.get(31).is_some_and(|v| v & 4 == 0))
}

#[test]
fn a_receiver_without_a_controller() {
    let mut told = [0u8; 64];
    assert!(somebody(&told, RECEIVER) && somebody(&told[..10], 0x0ce6) && !somebody(&[], 0x0ce6) && !somebody(&told[..10], RECEIVER));
    told[31] = 0x04;
    assert!(!somebody(&told, RECEIVER) && somebody(&told, 0x09cc));
}
#[test]
fn playstation_controllers_by_their_path() {
    let of = |p: &str| gamepad(&p.encode_utf16().collect::<Vec<_>>());
    assert_eq!(of(r"\\?\HID#VID_054C&PID_09CC&MI_03#8&1&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"), Some(0x09cc));
    assert_eq!(of(r"\\?\HID#{00001124-0000-1000-8000-00805F9B34FB}_VID&0002054C_PID&0CE6#8&2&3&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"), Some(0x0ce6));
    for p in [r"\\?\HID#VID_045E&PID_028E&IG_00#8", r"\\?\HID#VID_054C&PID_0001#8", r"\\?\HID#VID_&PID_#8", "", r"\\?\HID#ACPI0011"] { assert_eq!(of(p), None); }
}
#[test]
fn the_controller_behind_steams() {
    let t = "[slot 0]\r\nname=A\r\nVID=0x045e\r\nPID=0x0b12\r\n\r\n[slot 1]\r\nname=B\r\nVID=0x054c\r\n[slot 2]\nname=C\n";
    assert_eq!([0, 1, 2, 3].map(|n| behind_steam(t, n)), [Some(0x045e), Some(SONY), None, None]);
}
#[test]
fn looking_changes_nothing_and_ends() {
    let began = Instant::now();
    let found = find();
    println!("{found:?}, {} ms, {} input devices", began.elapsed().as_millis(), unsafe { devices() }.len());
    assert!(unsafe { !devices().is_empty() });
}
