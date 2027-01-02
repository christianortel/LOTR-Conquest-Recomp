//! Pictures of the running game for tests: `CONQUEST_PICTURES=5,10` writes
//! `user/picture-5.png` after 5 seconds, and so on.

use crate::win::P;
use crate::{game, log};
use std::sync::OnceLock;
use std::time::Instant;

/// Calls a method of a COM object with up to five arguments.
pub unsafe fn method(object: P, index: usize, args: &[u32]) -> u32 {
    unsafe {
        let f = *(*(object as *const *const u32)).add(index);
        macro_rules! call { ($($n:literal)*) => { core::mem::transmute::<u32, unsafe extern "system" fn(P $(, call!(@ $n))*) -> u32>(f)(object $(, args[$n])*) }; (@ $n:literal) => { u32 }; }
        match args.len() { 0 => call!(), 1 => call!(0), 2 => call!(0 1), 3 => call!(0 1 2), 4 => call!(0 1 2 3), 6 => call!(0 1 2 3 4 5), 8 => call!(0 1 2 3 4 5 6 7), _ => unreachable!() }
    }
}

/// Called before a frame is shown.
pub fn take(device: P) {
    static PLAN: OnceLock<(Instant, Vec<u32>, std::sync::atomic::AtomicUsize)> = OnceLock::new();
    let (start, times, done) = PLAN.get_or_init(|| {
        let times = std::env::var("CONQUEST_PICTURES").unwrap_or_default();
        (Instant::now(), times.split(',').filter_map(|t| t.parse().ok()).collect(), Default::default())
    });
    let n = done.load(std::sync::atomic::Ordering::Relaxed);
    if times.get(n).is_none_or(|&t| start.elapsed().as_secs() < t as u64) { return; }
    done.store(n + 1, std::sync::atomic::Ordering::Relaxed);
    let path = game().user.join(format!("picture-{}.png", times[n]));
    match unsafe { back_buffer(device) } {
        Ok((w, h, rgb)) => {
            let light = rgb.iter().map(|&b| b as u64).sum::<u64>() / rgb.len() as u64;
            let r = std::fs::write(&path, png(w, h, &rgb));
            log(format!("picture after {} s: {w} x {h}, average brightness {light}{}", times[n], if r.is_err() { ", not saved" } else { "" }));
        }
        Err(e) => log(format!("no picture: {e}")),
    }
}

unsafe fn back_buffer(device: P) -> Result<(u32, u32, Vec<u8>), String> {
    let mut surface: P = core::ptr::null_mut();
    let mut copy: P = core::ptr::null_mut();
    let check = |what: &str, r: u32| if r == 0 { Ok(()) } else { Err(format!("{what} failed, error {r:#x}")) };
    unsafe {
        check("GetBackBuffer", method(device, 18, &[0, 0, 0, &mut surface as *mut P as u32]))?;
        let mut desc = [0u32; 8]; // Format first, width and height last.
        method(surface, 12, &[desc.as_mut_ptr() as u32]);
        let (w, h) = (desc[6], desc[7]);
        let r = check("CreateOffscreenPlainSurface", method(device, 36, &[w, h, desc[0], 2, &mut copy as *mut P as u32, 0]))
            .and_then(|_| check("GetRenderTargetData", method(device, 32, &[surface as u32, copy as u32])))
            .and_then(|_| {
                let mut lock = [0u32; 2]; // Bytes per line, address.
                check("LockRect", method(copy, 13, &[lock.as_mut_ptr() as u32, 0, 0x10]))?;
                let mut rgb = Vec::with_capacity((w * h * 3) as usize);
                for y in 0..h {
                    let line = core::slice::from_raw_parts((lock[1] + y * lock[0]) as *const u8, w as usize * 4);
                    rgb.extend(line.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]));
                }
                method(copy, 14, &[]);
                Ok(rgb)
            });
        if !copy.is_null() { method(copy, 2, &[]); }
        method(surface, 2, &[]);
        r.map(|rgb| (w, h, rgb))
    }
}

/// An uncompressed PNG file.
fn png(w: u32, h: u32, rgb: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity(rgb.len() + h as usize);
    for line in rgb.chunks_exact(w as usize * 3) { raw.push(0); raw.extend(line); }
    let mut data = vec![0x78, 1];
    let blocks = raw.chunks(0xffff).count();
    for (i, b) in raw.chunks(0xffff).enumerate() {
        data.push((i + 1 == blocks) as u8);
        data.extend((b.len() as u16).to_le_bytes());
        data.extend((!(b.len() as u16)).to_le_bytes());
        data.extend(b);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &x in &raw { a = (a + x as u32) % 65521; b = (b + a) % 65521; }
    data.extend((b << 16 | a).to_be_bytes());
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut head = [w.to_be_bytes(), h.to_be_bytes()].concat();
    head.extend([8, 2, 0, 0, 0]);
    for (kind, body) in [(b"IHDR", head), (b"IDAT", data), (b"IEND", Vec::new())] {
        out.extend((body.len() as u32).to_be_bytes());
        let from = out.len();
        out.extend(kind);
        out.extend(body);
        let crc = out[from..].iter().fold(!0u32, |c, &x| (0..8).fold(c ^ x as u32, |c, _| c >> 1 ^ if c & 1 != 0 { 0xedb8_8320 } else { 0 }));
        out.extend((!crc).to_be_bytes());
    }
    out
}

/// `CONQUEST_PEEK=cd7fa4,cd7ea0+150` notes game variables whenever one changes,
/// up to 200 times.
/// `+` follows a pointer: the value at (value at 0xcd7ea0) + 0x150.
pub fn peek() {
    static LAST: std::sync::Mutex<(String, u32)> = std::sync::Mutex::new((String::new(), 0));
    static WHAT: OnceLock<Option<String>> = OnceLock::new();
    let Some(what) = WHAT.get_or_init(|| std::env::var("CONQUEST_PEEK").ok()) else { return };
    let mut last = LAST.lock().unwrap();
    if last.1 >= 200 { return; }
    let value = |path: &str| {
        path.split('+').try_fold(0u32, |v, step| {
            let at = v.wrapping_add(u32::from_str_radix(step, 16).ok()?);
            crate::readable(at).filter(|end| end - at >= 4).map(|_| unsafe { conquest_cpu::r32(at) })
        })
    };
    let text: Vec<String> = what.split(',').map(|p| format!("{p}={}", value(p).map_or("-".into(), |v| format!("{v:x}")))).collect();
    let text = text.join(" ");
    if text == last.0 { return; }
    log(format!("peek {text}"));
    *last = (text, last.1 + 1);
}
