//! The radar and the big map keep the corners of their coloured marks as x/2048 in
//! 16 bits. Right of pixel 2048 that wraps, and the marks end up outside the
//! picture. Here the corners become floats, in the same 12 bytes.

use conquest_cpu::*;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

unsafe extern "Rust" {
    fn o_008cf0a4(c: &mut Cpu);
    fn o_0068bc76(c: &mut Cpu);
    fn o_0068bc18(c: &mut Cpu);
}

/// The buffer being filled, and the middle of the map on the screen.
static BUFFER: AtomicU32 = AtomicU32::new(0);
static MIDDLE: [AtomicU32; 2] = [const { AtomicU32::new(0) }; 2];
/// What the game multiplies a pixel with: 32767 / 2048.
const UNIT: f64 = 32767.0 / 2048.0;

/// Draws marks: (this, view, marks, count, area {x, y, w, h}, ...).
#[unsafe(no_mangle)]
unsafe fn f_008cf0a4(c: &mut Cpu) {
    // Type of the position in the vertex format: 10 is SHORT4N, 1 is FLOAT2.
    let kind = r32(0xcd_8024) + 0x194 + 8;
    if r32(kind) == 10 { w32(kind, 1); }
    let area = r32(c.esp + 0x14);
    for n in 0..2 { MIDDLE[n].store(r32(area + n as u32 * 4), Relaxed); }
    o_008cf0a4(c)
}

/// Locks a vertex buffer.
#[unsafe(no_mangle)]
unsafe fn f_0068bc76(c: &mut Cpu) {
    let marks = matches!(r32(c.esp), 0x8c_f1e0 | 0x8c_f870);
    o_0068bc76(c);
    if marks { BUFFER.store(c.eax, Relaxed); }
}

/// Unlocks it; ebx is the end of what the marks filled.
#[unsafe(no_mangle)]
unsafe fn f_0068bc18(c: &mut Cpu) {
    if matches!(r32(c.esp), 0x8c_f7d7 | 0x8c_fc27) {
        let mut at = BUFFER.swap(0, Relaxed);
        while at != 0 && at + 12 <= c.ebx {
            let corner = [r16(at) as i16, r16(at + 2) as i16];
            for n in 0..2 {
                // The value nearest to the middle of the map is the one meant.
                let middle = (f32::from_bits(MIDDLE[n].load(Relaxed)) as f64 * UNIT) as i32;
                let v = middle + (corner[n] as i32 - middle) as i16 as i32;
                wf32(at + n as u32 * 4, v as f32 / 32767.0);
            }
            at += 12;
        }
    }
    o_0068bc18(c)
}
