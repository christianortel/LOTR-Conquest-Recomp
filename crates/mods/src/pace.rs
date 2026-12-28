//! Movements that cover a fixed share of their way in every frame, and so
//! depend on the frame rate. Each keeps the pace it has at 60 per second.

use conquest_cpu::*;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};

unsafe extern "Rust" {
    fn o_0087f324(c: &mut Cpu);
    fn o_008f84f3(c: &mut Cpu);
    fn o_00859aba(c: &mut Cpu);
}

/// Calls the original with some of its settings changed, for this call only.
unsafe fn changed(c: &mut Cpu, settings: &[u32], change: impl Fn(f32) -> f32, original: unsafe fn(&mut Cpu)) {
    let before: Vec<u32> = settings.iter().map(|&at| r32(at)).collect();
    for &at in settings { wf32(at, change(rf32(at))) }
    original(c);
    for (&at, v) in settings.iter().zip(before) { w32(at, v) }
}

/// A frame's length in steps of 1/60 s, 1 at most: at 60 frames per second and below all stays as
/// it was, also while the time stands still.
pub unsafe fn steps(seconds: u32) -> f32 {
    let steps = rf32(seconds) * 60.0;
    if steps > 1e-3 { steps.min(1.0) } else { 1.0 }
}

/// Two kinds of animation nodes, the turning of heads and the tilt of bodies on slopes, cover
/// s * s * (3 - 2 * s) of the way per frame, with s = speed * time: about 3 * s * s, so twice the
/// frames give half the pace.
#[unsafe(no_mangle)]
unsafe fn f_0087f324(c: &mut Cpu) {
    let steps = steps(0xcd_8934);
    changed(c, &[c.ecx + 0xa0], |speed| speed / steps.sqrt(), o_0087f324)
}
#[unsafe(no_mangle)]
unsafe fn f_008f84f3(c: &mut Cpu) {
    let steps = steps(0xcd_8934);
    changed(c, &[c.ecx + 0xe8, c.ecx + 0xec], |speed| speed / steps.sqrt(), o_008f84f3)
}

/// One of the two physics steps of a frame (eax: physics, [esp+4]: half of the frame's time).
/// Havok puts loose objects to sleep and holds slow ones back per step, not per second. Above
/// 125 frames per second, the most the original reached, one step per frame is enough.
#[unsafe(no_mangle)]
unsafe fn f_00859aba(c: &mut Cpu) {
    static ONE: AtomicBool = AtomicBool::new(false);
    let half = rf32(c.esp + 4);
    let first = r32(c.esp) == 0x85_ac6b;
    // From 125 to 139 per second it stays as it was: frames are not even, and at 120 or 144 per
    // second some would change over. The second step does what the first has decided.
    if first && !(0.0036..0.004).contains(&half) { ONE.store(half < 0.004, Relaxed) }
    if ONE.load(Relaxed) {
        if first {                        // left out
            c.eax = c.eax & !0xff | 1;
            c.esp += 8;
            return;
        }
        wf32(c.esp + 4, half * 2.0);
    }
    o_00859aba(c)
}

/// For `CONQUEST_CHECK=1`: the part of its way that a head turns in half a second,
/// with a node and a character of which only the fields matter that the function reads.
pub unsafe fn half_a_second(c: &mut Cpu, fps: u32, ours: bool) -> f64 {
    #[repr(align(16))]
    struct Block([u32; 0xa0]);
    let (mut node, mut out, mut state, mut who) = (Block([0; 0xa0]), Block([0; 0xa0]), Block([0; 0xa0]), Block([0; 0xa0]));
    let at = |b: &mut Block| b.0.as_mut_ptr() as u32;
    let mut states = [at(&mut state)];
    node.0[0x0c / 4] = at(&mut out);
    node.0[0xa0 / 4] = 10f32.to_bits();
    who.0[0xdc / 4] = states.as_mut_ptr() as u32;
    who.0[0x19c / 4] = at(&mut out);
    for i in 0..3 { state.0[0x20 / 4 + i] = 1f32.to_bits(); }
    let (node, state, who) = (at(&mut node), at(&mut state), at(&mut who));
    unsafe {
        let before = rf32(0xcd_8934);
        let step = 1.0 / fps as f32;
        wf32(0xcd_8934, step);
        for _ in 0..fps / 2 {
            let saved = crate::Saved::of(c);
            crate::push(c, 1f32.to_bits());
            crate::push(c, step.to_bits());
            crate::push(c, who);
            c.ecx = node;
            crate::push(c, 0x87_f324);
            if ours { f_0087f324(c) } else { o_0087f324(c) }
            if c.esp != saved.0[4] { conquest_runtime::log("the turning of heads moved the stack"); }
            saved.restore(c);
        }
        wf32(0xcd_8934, before);
        rf32(state + 0x10) as f64
    }
}
