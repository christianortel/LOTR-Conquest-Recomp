//! DirectSound stays the system's own. Test runs keep the whole sound path of
//! the game and of its films running, but nothing can be heard: no buffer plays
//! before Windows confirms that its volume is zero. The game makes sound in two
//! ways only, DirectSound for itself and for Bink; both come through here.

use crate::win::*;
use crate::{imports, log, screen};
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;

#[link(name = "ole32")]
unsafe extern "system" {
    fn CoCreateInstance(class: *const [u32; 4], outer: P, context: u32, kind: *const [u32; 4], out: *mut P) -> u32;
}

const DIRECT_SOUND_8: [u32; 4] = [0x3901_cc3f, 0x4fa4_84b5, 0x81aa_35ba, 0x9ba0_b872];
const BUFFER_8: [u32; 4] = [0x6825_a449, 0x4d82_7524, 0xe350_0f92, 0x1eab_b36a];
const FAILED: u32 = 0x8000_4005;
/// DirectSound's lowest volume, in hundredths of a decibel: silence.
const SILENT: i32 = -10000;

// Places in the objects' method tables.
const RELEASE: usize = 2;
const CREATE_BUFFER: usize = 3;
const GET_CAPS: usize = 3;
const GET_VOLUME: usize = 6;
const PLAY: usize = 12;
const SET_VOLUME: usize = 15;
const UNLOCK: usize = 19;

/// (place in a method table, method that was there). Windows has several tables
/// for buffers, so one variable per method would not do.
static ORIGINALS: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

unsafe fn place(object: P, index: usize) -> *mut u32 { unsafe { (*(object as *const *mut u32)).add(index) } }
unsafe fn replace(object: P, index: usize, with: u32) {
    unsafe {
        let at = place(object, index);
        let mut all = ORIGINALS.lock().unwrap();
        if *at == with { return; }
        all.push((at as u32, *at));
        let mut old = 0;
        VirtualProtect(at as u32, 4, 0x40, &mut old);
        *at = with;
        VirtualProtect(at as u32, 4, old, &mut old);
    }
}
/// The system's own method, whether it was replaced or not.
unsafe fn method(object: P, index: usize) -> u32 {
    let at = unsafe { place(object, index) };
    let own = ORIGINALS.lock().unwrap().iter().find(|x| x.0 == at as u32).map(|x| x.1);
    own.unwrap_or_else(|| unsafe { *at })
}
macro_rules! call { ($o:expr, $n:expr $(, $a:expr => $t:ty)*) => { core::mem::transmute::<u32, unsafe extern "system" fn(P $(, $t)*) -> u32>(method($o, $n))($o $(, $a)*) }; }

/// `CoCreateInstance`. The game does not look whether it got DirectSound and
/// would read address 0; one that only fails makes it run on without a device.
pub unsafe extern "system" fn create_instance(class: *const [u32; 4], outer: P, context: u32, kind: *const [u32; 4], out: *mut P) -> u32 {
    unsafe {
        let r = if *class == DIRECT_SOUND_8 && no_device() { FAILED } else { CoCreateInstance(class, outer, context, kind, out) };
        if *class != DIRECT_SOUND_8 { return r; }
        if r != 0 {
            log(format!("Windows has no DirectSound (error {r:#x}): the game runs without sound"));
            let (ok, fail) = (imports::zero::of, imports::fail::of);
            let methods = Box::leak(Box::new([fail(3), ok(1), ok(1), fail(4), fail(2), fail(3), fail(3), fail(1), fail(2), fail(2), fail(2)]));
            *out = Box::leak(Box::new(methods.as_ptr())) as *mut _ as P;
            return 0;
        }
        if screen::quiet() { replace(*out, CREATE_BUFFER, create_buffer as *const () as u32); }
        r
    }
}

/// For tests: as on a PC without a sound device.
fn no_device() -> bool { std::env::var_os("CONQUEST_SOUND").is_some_and(|v| v == "none") }

static DIRECT_SOUND_CREATE: AtomicU32 = AtomicU32::new(0);
/// `GetProcAddress`: Bink looks for DirectSound this way.
pub unsafe extern "system" fn proc_address(module: u32, name: *const u8) -> u32 {
    let f = unsafe { GetProcAddress(module, name) };
    // A name below 64K is a number.
    if f == 0 || !screen::quiet() || (name as u32) < 0x1_0000 || unsafe { imports::text(name) } != "DirectSoundCreate" { return f; }
    DIRECT_SOUND_CREATE.store(f, Relaxed);
    direct_sound_create as *const () as u32
}
unsafe extern "system" fn direct_sound_create(device: P, out: *mut P, outer: P) -> u32 {
    if no_device() { return FAILED; }
    unsafe {
        let r = core::mem::transmute::<u32, unsafe extern "system" fn(P, *mut P, P) -> u32>(DIRECT_SOUND_CREATE.load(Relaxed))(device, out, outer);
        if r == 0 { replace(*out, CREATE_BUFFER, create_buffer as *const () as u32); }
        r
    }
}

unsafe extern "system" fn create_buffer(d: P, wanted: *const u32, out: *mut P, outer: P) -> u32 {
    unsafe {
        let r = call!(d, CREATE_BUFFER, wanted => *const u32, out => *mut P, outer => P);
        if r != 0 { return r; }
        hush(*out);
        // The newer kind of buffer may have a table of its own.
        let mut newer: P = core::ptr::null_mut();
        if call!(*out, 0, &BUFFER_8 => *const [u32; 4], &mut newer => *mut P) == 0 {
            hush(newer);
            call!(newer, RELEASE);
        }
        r
    }
}
unsafe fn hush(b: P) {
    unsafe {
        replace(b, PLAY, play as *const () as u32);
        replace(b, SET_VOLUME, set_volume as *const () as u32);
        replace(b, UNLOCK, unlock as *const () as u32);
        set_volume(b, SILENT);
    }
}
/// (size, whether it is the primary buffer). That one has nothing of its own to
/// play, it mixes the others. Its volume could be the one Windows remembers for
/// this program, so it is never touched.
unsafe fn kind(b: P) -> (u32, bool) {
    let mut caps = [20u32, 0, 0, 0, 0];
    unsafe { call!(b, GET_CAPS, caps.as_mut_ptr() => *mut u32) };
    (caps[2], caps[1] & 1 != 0)
}
unsafe extern "system" fn set_volume(b: P, _wanted: i32) -> u32 {
    unsafe { if kind(b).1 { 0 } else { call!(b, SET_VOLUME, SILENT => i32) } }
}

unsafe extern "system" fn play(b: P, reserved: u32, priority: u32, flags: u32) -> u32 {
    static PLAYED: AtomicU32 = AtomicU32::new(0);
    unsafe {
        set_volume(b, SILENT);
        let (mut volume, (size, primary)) = (0i32, kind(b));
        let known = call!(b, GET_VOLUME, &mut volume => *mut i32) == 0;
        let allowed = primary || (known && volume == SILENT);
        if PLAYED.fetch_add(1, Relaxed) < 10 || !allowed {
            log(format!("a sound buffer of {size} bytes{} {}", if primary { " (primary)" } else { "" }, if allowed { format!("plays, volume {volume}") } else { format!("is not silent (volume {volume}) and may not play") }));
        }
        if allowed { call!(b, PLAY, reserved => u32, priority => u32, flags => u32) } else { FAILED }
    }
}
/// Notes how loud it would have been: silence there means that something on
/// the way to here does not work.
unsafe extern "system" fn unlock(b: P, first: *const i16, size: u32, second: *const i16, size2: u32) -> u32 {
    static LOUDEST: AtomicU32 = AtomicU32::new(0);
    unsafe {
        let peak = |p: *const i16, n: u32| if p.is_null() { 0 } else { core::slice::from_raw_parts(p, n as usize / 2).iter().map(|s| s.unsigned_abs() as u32).max().unwrap_or(0) };
        let now = peak(first, size).max(peak(second, size2));
        if now > 2 * LOUDEST.load(Relaxed) {
            LOUDEST.store(now, Relaxed);
            log(format!("sound written, loudest sample {now} of 32768"));
        }
        call!(b, UNLOCK, first => *const i16, size => u32, second => *const i16, size2 => u32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[link(name = "user32")]
    unsafe extern "system" { fn GetDesktopWindow() -> P; }
    #[link(name = "ole32")]
    unsafe extern "system" { fn CoInitialize(p: P) -> u32; }
    const NULL: P = core::ptr::null_mut();
    /// A method as the game calls it, through the object's own table.
    macro_rules! game { ($o:expr, $n:expr $(, $a:expr => $t:ty)*) => { core::mem::transmute::<u32, unsafe extern "system" fn(P $(, $t)*) -> u32>(*place($o, $n))($o $(, $a)*) }; }

    /// The buffers hold only zeros, so this is silent even if it fails.
    #[test]
    fn nothing_plays_with_a_volume() {
        unsafe {
            std::env::set_var("CONQUEST_QUIET", "1");
            CoInitialize(NULL);
            // As Bink makes it, and as the game does.
            let f = proc_address(LoadLibraryA(c"dsound.dll".as_ptr() as _), c"DirectSoundCreate".as_ptr() as _);
            assert_eq!(f, direct_sound_create as *const () as u32);
            let (mut old, mut new) = (NULL, NULL);
            let r = core::mem::transmute::<u32, unsafe extern "system" fn(P, *mut P, P) -> u32>(f)(NULL, &mut old, NULL);
            assert_eq!(create_instance(&DIRECT_SOUND_8, NULL, 1, &[0xc50a_7e93, 0x4834_f395, 0xa97f_f69e, 0x6609_e59d], &mut new), 0);
            if r != 0 || game!(new, 10, NULL => P) != 0 { eprintln!("no sound device here ({r:#x})"); return; }
            for (d, has_newer) in [(old, false), (new, true)] {
                assert_eq!(game!(d, 6, GetDesktopWindow() => P, 1 => u32), 0);
                let format: [u16; 9] = [1, 2, 48000, 0, 0xee00, 2, 4, 16, 0]; // 48 kHz, stereo, 16 bits
                // With volume control, which both ask for, and without.
                for (flags, may_play) in [(0x1_0080u32, true), (0x1_0000, false)] {
                    let wanted = [36u32, flags, 48000, 0, format.as_ptr() as u32, 0, 0, 0, 0];
                    let mut b = NULL;
                    assert_eq!(game!(d, CREATE_BUFFER, wanted.as_ptr() => *const u32, &mut b => *mut P, NULL => P), 0);
                    let mut part = [0u32; 4];
                    let p = part.as_mut_ptr();
                    assert_eq!(game!(b, 11, 0 => u32, 0 => u32, p => *mut u32, p.add(1) => *mut u32, p.add(2) => *mut u32, p.add(3) => *mut u32, 2 => u32), 0);
                    assert_eq!(part[1], 48000);
                    core::ptr::write_bytes(part[0] as *mut u8, 0, 48000);
                    assert_eq!(game!(b, UNLOCK, part[0] => u32, part[1] => u32, part[2] => u32, part[3] => u32), 0);
                    let mut newer = NULL;
                    assert_eq!(game!(b, 0, &BUFFER_8 => *const [u32; 4], &mut newer => *mut P) == 0, has_newer);
                    for b in [b, newer].into_iter().filter(|b| !b.is_null()) {
                        game!(b, SET_VOLUME, 0 => i32);
                        let mut volume = 1;
                        game!(b, GET_VOLUME, &mut volume => *mut i32);
                        if may_play { assert_eq!(volume, SILENT); }
                        assert_eq!(game!(b, PLAY, 0 => u32, 0 => u32, 0 => u32) == 0, may_play);
                        game!(b, 18);
                    }
                }
            }
        }
    }
}
