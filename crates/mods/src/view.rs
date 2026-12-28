//! Camera corrections for views wider than 16:9.

use conquest_cpu::*;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

unsafe extern "Rust" {
    fn o_00610440(c: &mut Cpu);
    fn o_00716c46(c: &mut Cpu);
    fn o_00714cb9(c: &mut Cpu);
}

/// Up to here the original formula is right and stays in use.
const WIDE: f64 = 1.78;
/// Camera the grass renderer is working on.
static GRASS_CAMERA: AtomicU32 = AtomicU32::new(0);

/// Grass renderer(this, view index, camera).
#[unsafe(no_mangle)]
unsafe fn f_00716c46(c: &mut Cpu) {
    GRASS_CAMERA.store(r32(c.esp + 0xc), Relaxed);
    o_00716c46(c)
}

/// cos(st0). The grass renderer scales its distances with it, but passes an
/// angle that grows with the width of the picture and reaches past 90 degrees.
#[unsafe(no_mangle)]
unsafe fn f_00610440(c: &mut Cpu) {
    if r32(c.esp) == 0x71_75e2 {
        let camera = r32(GRASS_CAMERA.load(Relaxed) + 0xa0);
        let aspect = rf32(camera + 0xb08) as f64;
        if aspect > WIDE {
            // As deep in the middle of the picture as at 16:9, and in the
            // corners never deeper than the level's author set.
            let tan = rf32(camera + 0xb30) as f64;
            let half = (rf32(camera + 0xb38) as f64 / (aspect * 0.5625) * 0.5).to_radians();
            let v = (half.cos().powi(2) * (1.0 + tan * tan).sqrt()).min(1.0);
            c.fpop();
            c.fpush(F80::from_f64(v));
            c.esp += 4;
            return;
        }
    }
    o_00610440(c)
}

/// Default settings of the split screen: side by side on very wide screens,
/// where one above the other leaves two strips.
#[unsafe(no_mangle)]
unsafe fn f_00714cb9(c: &mut Cpu) {
    let object = c.eax;
    o_00714cb9(c);
    let (w, h) = (r32(crate::RENDERER + 0x18), r32(crate::RENDERER + 0x1c));
    if h != 0 && w as f32 / h as f32 > 2.4 {
        w8(0xcd_7e3b, 1);
        let profile = r32(object + 0x162c);
        if profile != 0 { w8(profile + 0x9c, 1); }
    }
}
