//! Compares the game's own memory routines with Rust's. They have special
//! paths for each size and alignment that no other test reaches. Run with
//! `CONQUEST_CHECK=1`; the program ends once it has also checked, with the game
//! started, what the game's sine, cosine, tangent and power make of extreme
//! numbers, and whether what Conquest.txt changes for high frame rates gives the
//! same at all of them. For extreme numbers the functions leave their usual ways.

use conquest_cpu::{Cpu, x87::F80};

unsafe extern "Rust" {
    fn f_0061dd10(c: &mut Cpu);
    fn f_0061dec0(c: &mut Cpu);
    fn f_00946fb0(c: &mut Cpu);
    fn f_006125b0(c: &mut Cpu);
    fn f_00417b44(c: &mut Cpu);
    fn f_004081c9(c: &mut Cpu);
    fn f_007d6374(c: &mut Cpu);
    fn f_00861022(c: &mut Cpu);
    fn f_008f84f3(c: &mut Cpu);
    fn f_0085e1e6(c: &mut Cpu);
    fn f_00859aba(c: &mut Cpu);
}

/// Numbers in and out through the x87 stack.
unsafe fn call(c: &mut Cpu, f: unsafe fn(&mut Cpu), args: &[f64]) -> f64 {
    let saved = crate::Saved::of(c);
    for &a in args { c.fpush(F80::from_f64(a)); }
    unsafe { crate::push(c, 0x7d_a360); f(c) };
    let r = c.st(0).to_f64();
    c.fpop();
    if c.esp != saved.0[4] { conquest_runtime::log("a mathematical function moved the stack"); }
    saved.restore(c);
    r
}

pub fn maths(c: &mut Cpu) {
    if std::env::var_os("CONQUEST_CHECK").is_none() { return; }
    let (mut cases, mut wrong) = (0, 0);
    let mut expect = |what: String, got: f64, want: f64, off: f64| {
        cases += 1;
        if !(got == want || got.is_nan() && want.is_nan() || (got - want).abs() <= off) {
            wrong += 1;
            conquest_runtime::log(format!("{what} gives {got:e} instead of {want:e}"));
        }
    };
    let level = c.ftop();
    // Direct3D has set the x87 unit to single precision.
    c.set_fcw(0x27f);
    let huge = [0.0, 0.5, -2.0, 3.0, 1000.0, 9e4, 1e5, 1e6, -1e6, 1e9, -1e15, f64::INFINITY, f64::NEG_INFINITY, f64::NAN];
    for x in huge {
        // The processor's own reduction by pi is good to about 66 bits.
        let off = 1e-12 + x.abs() * 1e-19;
        unsafe {
            expect(format!("cos({x:e})"), call(c, f_0061dd10, &[x]), x.cos(), off);
            expect(format!("sin({x:e})"), call(c, f_0061dec0, &[x]), x.sin(), off);
            let t = x.tan();
            expect(format!("tan({x:e})"), call(c, f_00946fb0, &[x]), t, off * (1.0 + t * t));
        }
    }
    let sse = unsafe { conquest_cpu::r32(0xe9_4da0) };
    for way in [0, 1] {
        unsafe { conquest_cpu::w32(0xe9_4da0, way) };
        for (x, y) in [(2.0, 0.5), (10.0, 3.0), (0.5, 20.0), (1e6, 1e6), (1e300, 2.0), (1e-300, 2.0), (f64::INFINITY, 2.0), (2.0, f64::NEG_INFINITY), (f64::NAN, 1.0), (-8.0, 1.0 / 3.0), (-2.0, 3.0), (0.0, 2.0), (0.0, -1.0), (7.0, 0.0)] {
            let want = x.powf(y);
            expect(format!("pow({x:e}, {y:e}) by way {way}"), unsafe { call(c, f_006125b0, &[x, y]) }, want, want.abs() * 1e-14);
        }
    }
    unsafe { conquest_cpu::w32(0xe9_4da0, sse) };
    for (shape, want) in [(32.0 / 9.0, 1.0), (16.0 / 9.0, 1.0), (1366.0 / 768.0, 1.0), (1.6, 1.0925), (4.0 / 3.0, 1.2639), (1.25, 1.3274)] {
        expect(format!("the view's extra height for the shape {shape:.3}"), crate::taller(shape, 1.0), want, 5e-4);
    }
    for fps in [30, 60, 66, 67, 90, 143, 240, 500, 1000] {
        let frame = 1.0 / fps as f64;
        // The fades may begin with a part of a step, 1/50 s at most, left from before.
        if fps >= 60 {
            expect(format!("the way a head turns in half a second at {fps} frames per second"), unsafe { crate::pace::half_a_second(c, fps, true) }, 0.90, 0.03);
            let [tilt, height] = unsafe { slope(c, fps) };
            expect(format!("the way a body tilts in half a second at {fps} frames per second"), tilt, 0.78, 0.02);
            expect(format!("the way a body sinks in half a second at {fps} frames per second"), height, 0.45, 0.02);
        }
        expect(format!("the push upwards from collisions at {fps} frames per second in m/s2"), unsafe { pushed(c, fps) }, 6.0, 0.01);
        expect(format!("the physics' part of the time at {fps} frames per second"), unsafe { physics(c, fps) }, 1.0, 1e-4);
        expect(format!("the black fade away at {fps} frames per second in seconds"), unsafe { fade(c, fps, true, false) }, 1.5, 0.02 + frame);
        expect(format!("the fade to black at {fps} frames per second in seconds"), unsafe { fade(c, fps, true, true) }, 2.0, 0.02 + frame);
        expect(format!("sprinting for a second at {fps} frames per second"), unsafe { sprint(c, fps) }, 4.0, 0.02);
        expect(format!("a small turn at {fps} frames per second"), unsafe { turn(c, fps) }, SMALL as f64, 0.0);
        expect(format!("the start of a fall at {fps} frames per second in seconds"), unsafe { fall(c, fps) }, 0.25, 1.01 * frame);
    }
    conquest_runtime::log(format!("the original's fade: {}", [30, 60, 66, 67, 143].map(|fps| format!("{:.2} s at {fps} fps", unsafe { fade(c, fps, false, false) })).join(", ")));
    if c.ftop() != level { conquest_runtime::log("a mathematical function left something on the x87 stack"); }
    conquest_runtime::log(format!("mathematical functions: {cases} cases, {wrong} differ"));
    unsafe { crate::guard_check::run(c); crate::rate::check(c); crate::release::check(c) };
    crate::fade::check();
    crate::limits::check();
    std::process::exit(0);
}

/// Stand-in for an object of the game, aligned for its vector instructions.
#[repr(align(16))]
struct Block([u32; 0x260]);
impl Block {
    fn new() -> Block { Block([0; 0x260]) }
    fn at(&mut self) -> u32 { self.0.as_mut_ptr() as u32 }
}

/// Calls a function of the game with arguments on the stack, which it takes off.
unsafe fn ask(c: &mut Cpu, f: unsafe fn(&mut Cpu), eax: u32, args: &[u32]) {
    let saved = crate::Saved::of(c);
    unsafe {
        for &a in args.iter().rev() { crate::push(c, a); }
        crate::push(c, 0x7d_a360);
        c.eax = eax;
        f(c);
    }
    if c.esp != saved.0[4] { conquest_runtime::log("a function of the game took off another number of arguments"); }
    saved.restore(c);
}

/// How much of the sprint meter a second at 4 points per second takes: the game
/// rounds the meter in every frame (00841c0f), to the steps of a table.
unsafe fn sprint(c: &mut Cpu, fps: u32) -> f64 {
    let (mut table, mut meter) = (Block::new(), 50f32);
    let at = table.at();
    for _ in 0..fps {
        meter -= 4.0 / fps as f32;
        unsafe {
            ask(c, f_00417b44, at, &[]);
            ask(c, f_004081c9, at + 0xc, &[meter.to_bits()]);
        }
        meter = c.st(0).to_f64() as f32;
        c.fpop();
    }
    50.0 - meter as f64
}

/// What one frame leaves of an angle smaller than the game's steps for the network.
const SMALL: f32 = 0.0012;
unsafe fn turn(c: &mut Cpu, fps: u32) -> f64 {
    let mut body = Block::new();
    body.0[0x80 / 4] = SMALL.to_bits();
    body.0[0x84 / 4] = 1 << 16; // no new wish from the player
    body.0[0x1c8 / 4] = 1; // a player's: -1 for the others
    let at = body.at();
    unsafe { ask(c, f_007d6374, 0, &[at, (1.0 / fps as f32).to_bits()]) };
    f32::from_bits(body.0[0x80 / 4]) as f64
}

/// Seconds without ground until a body starts to fall, at most 2.
unsafe fn fall(c: &mut Cpu, fps: u32) -> f64 {
    let (mut states, mut state, mut body, mut input, mut output) = (Block::new(), Block::new(), Block::new(), Block::new(), Block::new());
    state.0[0] = 0x9c_aa30;
    states.0[2..5].fill(state.at());
    body.0[0xc / 4] = states.at();
    body.0[0x28 / 4] = 0.249267f32.to_bits(); // what the game starts with
    input.0[0x78 / 4] = (1.0 / fps as f32).to_bits();
    let args = [body.at(), input.at(), output.at()];
    let mut frames = 0;
    while unsafe { conquest_cpu::r32(args[0] + 0x10) } != 2 && frames < 2 * fps {
        unsafe { ask(c, f_00861022, 0, &args) };
        frames += 1;
    }
    frames as f64 / fps as f64
}

/// The parts of their ways that a body's tilt and height cover in half a second,
/// on a slope of 0.3 that two rays have found under it, with speeds of 8 and 5.
unsafe fn slope(c: &mut Cpu, fps: u32) -> [f64; 2] {
    const SLOPE: f32 = 0.3;
    let [mut node, mut state, mut who, mut body, mut mover, mut place, mut tables, mut out] = [const { Block([0; 0x260]) }; 8];
    tables.0[0x48 / 4] = 0x83_9287; // the body's mover, at +940h
    tables.0[0x100 / 4 + 0x74 / 4] = 0x40_c3ca; // of what a ray has hit: the normal
    tables.0[0x100 / 4 + 0x78 / 4] = 0x40_c3e2; // and the place
    let table = tables.at();
    for i in 0..4 { place.0[4 + 5 * i] = 1f32.to_bits(); }
    for (ray, ahead) in [0.5, -0.5].into_iter().enumerate() {
        for copy in [0x210, 0x410] {
            mover.0[copy / 4 + 4 * ray + 1] = (0.2 + ahead * SLOPE.sin()).to_bits();
            mover.0[copy / 4 + 4 * ray + 2] = (ahead * SLOPE.cos()).to_bits();
        }
    }
    mover.0[0] = table + 0x100;
    (body.0[0], body.0[0x98 / 4], body.0[0x124 / 4], body.0[0x940 / 4]) = (table, 2, place.at(), mover.at());
    let states = [state.at()];
    (who.0[0xd4 / 4], who.0[0xdc / 4]) = (body.at(), states.as_ptr() as u32);
    node.0[0xc / 4] = out.at();
    // Most and least tilt, least and most height, their speeds, greatest speed of the body.
    for (i, v) in [1.5f32, -1.5, -10.0, 10.0, 8.0, 5.0, 1.0].into_iter().enumerate() { node.0[0xd8 / 4 + i] = v.to_bits(); }
    let step = 1.0 / fps as f32;
    unsafe {
        let before = conquest_cpu::rf32(0xcd_8934);
        conquest_cpu::wf32(0xcd_8934, step);
        for _ in 0..fps / 2 {
            c.ecx = node.at();
            ask(c, f_008f84f3, 0, &[who.at(), step.to_bits(), 0]);
        }
        conquest_cpu::wf32(0xcd_8934, before);
    }
    [f32::from_bits(state.0[0x14 / 4]) / -SLOPE, f32::from_bits(state.0[0x18 / 4]) / (0.2 * SLOPE.cos().powi(2))].map(f64::from)
}

/// How much faster upwards collisions make a character in a second, if they always
/// ask for more than the game allows. Havok's part (0053a930) may try 0 times to
/// move it, and then takes for the new speed what lies on the stack.
unsafe fn pushed(c: &mut Cpu, fps: u32) -> f64 {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn TlsGetValue(slot: u32) -> u32;
        fn TlsSetValue(slot: u32, v: u32) -> i32;
    }
    let [mut character, mut proxy, mut shape, mut times] = [const { Block([0; 0x260]) }; 4];
    let mut table = [0u32; 8];
    table[0x14 / 4] = 0x4e_fc70; // says that it is a body, by 1
    (shape.0[0], shape.0[0x18 / 4]) = (table.as_mut_ptr() as u32, shape.at() + 0x100);
    proxy.0[0x30 / 4] = shape.at();
    (character.0[0x20 / 4], character.0[0x24 / 4]) = (proxy.at(), proxy.at());
    unsafe {
        // Where Havok's threads note times, which this one is not.
        let slot = conquest_cpu::r32(0xa4_6c30);
        let before = TlsGetValue(slot);
        TlsSetValue(slot, times.at());
        for _ in 0..fps {
            character.0[0xf8 / 4] = 1 << 24; // it moves
            let up = f32::from_bits(proxy.0[0x14 / 4]) + 5.0;
            let low = (c.esp & !15) - 0x2000;
            // Downwards, as Windows lets a stack grow only page by page.
            for at in (low..low + 0x1f00).step_by(16).rev() { conquest_cpu::wf32(at + 4, up); }
            c.edi = character.at();
            ask(c, f_0085e1e6, 0, &[(1.0 / fps as f32).to_bits()]);
        }
        TlsSetValue(slot, before);
    }
    f32::from_bits(proxy.0[0x14 / 4]) as f64
}

/// How much of the time that it is asked for the physics makes in its two steps per
/// frame, if frames are 20 % longer and shorter in turn.
unsafe fn physics(c: &mut Cpu, fps: u32) -> f64 {
    let [mut game, mut world, mut steps] = [const { Block([0; 0x260]) }; 3];
    let mut table = [0u32; 4];
    table[3] = 0x4b_e040; // notes the time at +14h
    steps.0[0] = table.as_mut_ptr() as u32;
    world.0[2] = steps.at();
    game.0[0xfc / 4] = world.at();
    let (mut asked, mut made) = (0.0, 0.0);
    for frame in 0..fps {
        let half = if frame % 2 == 0 { 0.6 } else { 0.4 } / fps as f32;
        for back in [0x85_ac6b, 0x85_ac8f] {
            steps.0[5] = 0;
            let saved = crate::Saved::of(c);
            unsafe {
                crate::push(c, half.to_bits());
                crate::push(c, back);
                c.eax = game.at();
                f_00859aba(c);
            }
            if c.esp != saved.0[4] || c.eax as u8 != 1 { conquest_runtime::log("a physics step moved the stack or did not say 1"); }
            saved.restore(c);
            asked += half as f64;
            made += f32::from_bits(steps.0[5]) as f64;
        }
    }
    made / asked
}

/// Seconds the HUD's black fade takes to go, or to come, at most 5, with a
/// stand-in for the HUD. The sum is the one of 00745cef, the limits those of
/// 00730926.
unsafe fn fade(c: &mut Cpu, fps: u32, ours: bool, black: bool) -> f64 {
    use conquest_cpu::{r32, rf32, w32, wf32};
    let mut screen = [0u32; 0x40];
    let mut hud = [0u32; 0x40];
    hud[0x74 / 4] = black as u32;
    screen[0x14 / 4] = hud.as_ptr() as u32;
    let (from, to, rate) = if black { (0, 100, 0xa4_1b7c) } else { (100, 0, 0xa0_09d0) };
    screen[0x94 / 4] = from;
    let at = screen.as_mut_ptr() as u32;
    let mut frames = 0;
    unsafe {
        let step = rf32(0xcd_88f4);
        wf32(0xcd_88f4, 1.0 / fps as f32);
        while r32(at + 0x94) != to && frames < 5 * fps {
            let saved = crate::Saved::of(c);
            c.eax = r32(at + 0x94).wrapping_add((rf32(rate) as f64 * rf32(0xcd_88f4) as f64) as i32 as u32);
            c.edx = at;
            crate::push(c, 0x8b_54c3);
            if ours { crate::whole_steps(c) }
            w32(at + 0x94, (c.eax as i32).clamp(0, 100) as u32);
            saved.restore(c);
            frames += 1;
        }
        wf32(0xcd_88f4, step);
    }
    frames as f64 / fps as f64
}

const SIZE: usize = 0x3000;

pub fn run() {
    type Copy = unsafe extern "C" fn(*mut u8, *const u8, usize) -> *mut u8;
    type Fill = unsafe extern "C" fn(*mut u8, u32, usize) -> *mut u8;
    let (copy, fill) = unsafe { (core::mem::transmute::<u32, Copy>(0x60_fec0), core::mem::transmute::<u32, Fill>(0x61_0230)) };
    // One block for source and target, so that they may overlap.
    let start: Vec<u8> = (0..SIZE as u32).map(|i| (i.wrapping_mul(0x9e37_79b1) >> 13) as u8).collect();
    let (mut cases, mut wrong) = (0, 0);
    let sizes = (0..70).chain([127, 128, 129, 200, 255, 256, 257, 383, 384, 472, 511, 512, 1000, 1024, 4000]);
    for sse in [0u32, 1] {
        // The C library's "SSE2 is there" flag, set later by the real start-up.
        unsafe { conquest_cpu::w32(0xe9_4da4, sse) };
        for n in sizes.clone() {
            for (to, from) in [(0x1000, 0x2000), (0x2000, 0x1000), (0x1000, 0x1010), (0x1010, 0x1000), (0x1000, 0x1003), (0x1003, 0x1000), (0x1000, 0x1080), (0x1080, 0x1000)] {
                for shift in [0, 1, 4, 5, 8, 15] {
                    let (to, from) = (to + shift, from + shift);
                    let (mut ours, mut theirs) = (start.clone(), start.clone());
                    ours.copy_within(from..from + n, to);
                    let r = unsafe { copy(theirs.as_mut_ptr().add(to), theirs.as_ptr().add(from), n) };
                    cases += 1;
                    if ours != theirs || r != unsafe { theirs.as_mut_ptr().add(to) } {
                        wrong += 1;
                        let at = ours.iter().zip(&theirs).position(|(a, b)| a != b);
                        if wrong < 12 { conquest_runtime::log(format!("memcpy differs: {n} bytes, {from:#x} to {to:#x}, sse {sse}, first at {at:x?}")); }
                    }
                }
            }
            for shift in 0..16 {
                let (mut ours, mut theirs) = (start.clone(), start.clone());
                ours[0x1000 + shift..][..n].fill(0xa5);
                unsafe { fill(theirs.as_mut_ptr().add(0x1000 + shift), 0xa5, n) };
                cases += 1;
                if ours != theirs {
                    wrong += 1;
                    if wrong < 12 { conquest_runtime::log(format!("memset differs: {n} bytes, shift {shift}, sse {sse}")); }
                }
            }
        }
    }
    unsafe { conquest_cpu::w32(0xe9_4da4, 0) };
    conquest_runtime::log(format!("memory routines: {cases} cases, {wrong} differ"));
}
