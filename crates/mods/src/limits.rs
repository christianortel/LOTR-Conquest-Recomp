//! Places where the original relies on numbers that its own levels and files
//! never exceed. The port draws more, so it keeps an eye on them.

use crate::WORLD;
use crate::online::call;
use conquest_cpu::*;
use conquest_runtime::{SHADER, log, set_constant};
use core::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

unsafe extern "Rust" {
    fn o_0069680c(c: &mut Cpu);
    fn o_008fefaf(c: &mut Cpu);
    fn o_0070f891(c: &mut Cpu);
    fn o_0070fdcc(c: &mut Cpu);
    fn o_00713a79(c: &mut Cpu);
    fn o_0074eb2b(c: &mut Cpu);
    fn o_00920b18(c: &mut Cpu);
    fn o_0068b2c9(c: &mut Cpu);
    fn o_0068b206(c: &mut Cpu);
    fn o_006a6bf6(c: &mut Cpu);
    fn o_006a6476(c: &mut Cpu);
    fn o_0088259e(c: &mut Cpu);
    fn o_0040774d(c: &mut Cpu);
    fn o_0045549c(c: &mut Cpu);
    fn o_00413065(c: &mut Cpu);
    fn o_0087e50d(c: &mut Cpu);
    fn o_00880dab(c: &mut Cpu);
    fn o_00407ab6(c: &mut Cpu);
    fn o_0040173d(c: &mut Cpu);
    fn o_0088aa03(c: &mut Cpu);
    fn o_0067d790(c: &mut Cpu);
    fn o_0067d7d3(c: &mut Cpu);
    fn f_0060ea4d(c: &mut Cpu);
    fn f_0067c667(c: &mut Cpu);
    fn f_0067d773(c: &mut Cpu);
}

/// Before the game's first instruction.
pub unsafe fn prepare() {
    wf64(FADE.0, FADE.1);
    w32(LATER, &raw const LATER_STEPS as u32);
}

// ---- the table of changed shader values ----
// Each object in view whose model fades between steps of detail takes one of
// 2048 places per frame, and each screen effect. Only one of the functions that
// fill it (00696fbb) looks whether there is room; behind it lie the next frame's
// table and its counter.

/// Where the constant is that the distance of the steps follows from, and its
/// value: twice the original's.
pub const FADE: (u32, f64) = (0xa0_0708, 78.75);
const ORIGINAL_FADE: f64 = 39.375;
/// The renderer's lists for one frame; the number of places taken is at +0x342074,
/// the place that what is drawn now gets its values from at +0x34206C.
const LISTS: u32 = 0xcd_8098;
const TAKEN: u32 = 0x34_2074;
const CURRENT: u32 = 0x34_206c;
const NONE: u32 = !0;

/// Places in the table. For tests `CONQUEST_ROOM` makes it smaller.
fn room() -> u32 {
    static ROOM: OnceLock<u32> = OnceLock::new();
    *ROOM.get_or_init(|| std::env::var("CONQUEST_ROOM").ok().and_then(|n| n.parse().ok()).unwrap_or(2048).min(2048))
}
static HIGHEST: AtomicU32 = AtomicU32::new(0);
static LEFT_OUT: AtomicU32 = AtomicU32::new(0);
/// Whether objects fade as near as in the original again.
static NEARER: AtomicBool = AtomicBool::new(false);
/// This frame's place for all objects that get none of their own.
static SHARED: AtomicU32 = AtomicU32::new(NONE);

/// Runs once per frame, before the lists (eax) are emptied.
#[unsafe(no_mangle)]
unsafe fn f_0069680c(c: &mut Cpu) {
    // The first call for new lists sets the number for the first time.
    static KNOWN: AtomicU32 = AtomicU32::new(0);
    if KNOWN.swap(c.eax, Relaxed) == c.eax { count(r32(c.eax + TAKEN)); }
    SHARED.store(NONE, Relaxed);
    o_0069680c(c)
}
unsafe fn count(taken: u32) {
    static LEVEL: AtomicU32 = AtomicU32::new(0);
    static NOTED: Mutex<Option<Instant>> = Mutex::new(None);
    HIGHEST.fetch_max(taken, Relaxed);
    let world = r32(WORLD);
    let other_level = LEVEL.swap(world, Relaxed) != world;
    if other_level {
        if NEARER.swap(false, Relaxed) { set_constant(FADE.0, FADE.1); }
    } else if taken > room() / 4 * 3 && !NEARER.swap(true, Relaxed) {
        log(format!("{taken} objects and effects with values of their own in one frame: objects fade out at the original distance until the next level"));
        set_constant(FADE.0, ORIGINAL_FADE);
    }
    let mut noted = NOTED.lock().unwrap();
    if !other_level && noted.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) { return; }
    *noted = Some(Instant::now());
    // The heap is one block; the game takes what it needs from its lower end.
    let (heap, end, top) = (r32(BLOCK), r32(BLOCK_END), r32(BLOCK_USED));
    let left_out = match LEFT_OUT.swap(0, Relaxed) { 0 => String::new(), n => format!(" ({n} effects left out or objects in full detail for want of room)") };
    log(format!("limits{}: table of changed shader values at most {} of {}{left_out}, heap {:.1} of {:.1} MiB, textures reduced by {} levels",
        if other_level { ", level changed" } else { "" }, HIGHEST.swap(0, Relaxed), room(), top.wrapping_sub(heap) as f64 / 1048576.0, end.wrapping_sub(heap) as f64 / 1048576.0, r32(0xcd_7ea4)));
}
unsafe fn full(wanted: u32) -> bool {
    let lists = r32(LISTS);
    let full = lists != 0 && r32(lists + TAKEN) + wanted > room();
    if full { LEFT_OUT.fetch_add(1, Relaxed); }
    full
}

/// Draws an object: (object), camera in eax. Bit 19 of its flags says that its
/// model fades between steps of detail, which takes a place. Without the bit it
/// is drawn in the nearest step, but with the weights of whatever came before,
/// which may hide it: so the objects that are too many share one place. The last
/// 256 are for the effects, which cannot do without.
#[unsafe(no_mangle)]
unsafe fn f_008fefaf(c: &mut Cpu) {
    const FADES: u32 = 0x8_0000;
    let flags = r32(c.esp + 4) + 0x1b0;
    if r32(flags) & FADES == 0 { return o_008fefaf(c); }
    let lists = r32(LISTS);
    // Inside an effect (00920b18), which has kept a place for its object.
    let outer = r32(lists + CURRENT);
    if !full(if outer == NONE { 256 } else { 8 } + 1) { return o_008fefaf(c); }
    // The last place of all means "none".
    if SHARED.load(Relaxed) == NONE && r32(lists + TAKEN) < 2047 { SHARED.store(share(lists), Relaxed); }
    w32(lists + CURRENT, SHARED.load(Relaxed));
    w32(flags, r32(flags) & !FADES);
    o_008fefaf(c);
    w32(flags, r32(flags) | FADES);
    w32(lists + CURRENT, outer);
}
/// Takes a place and fills it as 008fefaf does, for the nearest step alone.
unsafe fn share(lists: u32) -> u32 {
    let (place, scene, used) = (r32(lists + TAKEN), r32(r32(0xcd_7f9c) + 0x1e0), r32(0xcd_80b4));
    // 0A: first what another place says. 0B: a function to call, here the one
    // that sets the weights of four steps: 84 of 255 shows a step, 255 hides it.
    let mut list = if scene == NONE { vec![] } else { vec![0xa, scene] };
    list.extend([0xb, 0x8f_c5d5, 0xffff_ff54, 0xd]);
    let at = 0xa5_6308 + 4 * ((r32(0xcd_80b8) << 17) + used);
    for (i, &v) in list.iter().enumerate() { w32(at + 4 * i as u32, v); }
    let entry = lists + 0x33_606c + 12 * (r32(lists + 0x35_2e10) * 2048 + place);
    w32(entry + 4, at);
    w32(entry + 8, list.len() as u32);
    w32(0xcd_80b4, used + list.len() as u32);
    w32(0xcd_80bc, 0);
    w32(lists + TAKEN, place + 1);
    place
}

/// What else takes places: drawn only if there is room. Eight stay free for
/// 007dab5c, which takes one per frame and cannot be left out.
macro_rules! effects { ($($f:ident $o:ident, $args:literal arguments, $places:expr;)*) => { $(
    #[unsafe(no_mangle)]
    unsafe fn $f(c: &mut Cpu) {
        let places: unsafe fn(&Cpu) -> u32 = $places;
        if full(8 + places(c)) { c.esp += 4 + 4 * $args } else { $o(c) }
    }
)* } }
effects! {
    f_0070f891 o_0070f891, 2 arguments, |_| 1;
    f_0070fdcc o_0070fdcc, 0 arguments, |_| 1;
    f_00713a79 o_00713a79, 1 arguments, |c| unsafe { r32(r32(c.esp + 4) + 0x5f4) };
    f_0074eb2b o_0074eb2b, 1 arguments, |_| 1;
    f_00920b18 o_00920b18, 4 arguments, |_| 2;
}

// ---- poses of a crowd ----
// A soldier that plays one plain movement gets his pose for the frame from one
// store, and other threads compute it from a list. The original never looks
// whether they are full: from the 96th such soldier on it wrote over the list's
// head behind the store, which ended the game sooner or later. Conquest.txt
// makes both larger; should that not do either, the soldier keeps his last pose
// for a moment.

/// Jobs in a list, as in Conquest.txt.
const JOBS: u32 = 1024;

/// Takes room for a pose and orders it: manager in ecx, (skeleton, time, bones).
/// The answer 0 is "no pose in this frame" for both callers.
#[unsafe(no_mangle)]
unsafe fn f_0088259e(c: &mut Cpu) {
    let store = r32(c.ecx + 0x4098);
    let after = ((r32(store + 8) + 0x2b) & !15) + 48 * r32(r32(c.esp + 4) + 0x10);
    if after > r32(store + 4) || r32(r32(store + 0x118)) >= JOBS {
        static FULL: AtomicBool = AtomicBool::new(false);
        if !FULL.swap(true, Relaxed) { log("no room for the poses of more soldiers in this frame"); }
        c.eax = 0;
        c.esp += 16;
        return;
    }
    o_0088259e(c)
}

// What a pose is made of, a creature puts down step by step: which animations,
// how they are mixed, what holds hands and feet. The places for that come from
// seven pools, which are empty at the start of a frame. When one was full the
// original got address 0 for a place, and wrote there. Conquest.txt makes them
// twice as large, which is enough for some 300 creatures at once; should that not
// do, a creature goes without a new pose for a frame, as one out of sight does.

/// What makes the poses: the object with the pools is at +0Ch, the list of all steps at +10h.
const POSES: u32 = 0xcd_7e7c;
/// Where each pool counts, and its places, as in Conquest.txt: animations, mixtures,
/// references, results (one for each creature), ragdolls, heads, limbs.
const POOLS: [(u32, u32); 7] = [(0x1_2000, 2048), (0x8_e004, 2048), (0x9_c008, 2048), (0x9_f80c, 512), (0xa_3810, 512), (0xa_5d94, 300), (0xa_ddd8, 912)];
/// The same for the list of steps, as long as it always was.
const STEPS: (u32, u32) = (0x4010, 4096);
/// The address of a further list, for ragdolls, heads and limbs. The original's has
/// 1024 places, enough for its own pools.
const LATER: u32 = 0xa3_e8d0;
static mut LATER_STEPS: [u32; 2048] = [0; 2048];
/// Something was full since the creature began.
static FULL: AtomicBool = AtomicBool::new(false);

/// The last place, of a pool as of the list, takes all that is too much.
unsafe fn place(pool: usize) {
    let poses = r32(POSES);
    for (count, places) in [(r32(poses + 0xc) + POOLS[pool].0, POOLS[pool].1), (poses + STEPS.0, STEPS.1)] {
        if r32(count) >= places - 1 {
            w32(count, places - 1);
            FULL.store(true, Relaxed);
        }
    }
}
macro_rules! places { ($($f:ident $o:ident $pool:literal;)*) => { $(
    #[unsafe(no_mangle)]
    unsafe fn $f(c: &mut Cpu) {
        place($pool);
        $o(c)
    }
)* } }
places! {
    f_0040774d o_0040774d 0;
    f_0045549c o_0045549c 1;
    f_00413065 o_00413065 2;
    f_0087e50d o_0087e50d 3;
    f_00880dab o_00880dab 4;
    f_00407ab6 o_00407ab6 5;
    f_0040173d o_0040173d 6;
}

/// The movements of a creature go on: (its values, time). The first byte of the
/// values says whether it wants a pose in this frame.
#[unsafe(no_mangle)]
unsafe fn f_0088aa03(c: &mut Cpu) {
    /// Animations and mixtures are computed by other threads. Their three lists take turns, a creature each.
    static JOBS_OF: [AtomicU32; 3] = [const { AtomicU32::new(0) }; 3];
    let values = r32(c.esp + 4);
    if r8(values) == 0 { return o_0088aa03(c); }
    let poses = r32(POSES);
    let counts: [u32; 8] = core::array::from_fn(|i| if i < 7 { unsafe { r32(poses + 0xc) + POOLS[i].0 } } else { poses + STEPS.0 });
    let before = counts.map(|count| unsafe { r32(count) });
    o_0088aa03(c);
    if before[3] == 0 { JOBS_OF.iter().for_each(|n| n.store(0, Relaxed)); }
    let list = &JOBS_OF[before[3] as usize % 3];
    let jobs = list.load(Relaxed) + r32(counts[0]) - before[0] + r32(counts[1]) - before[1];
    if !FULL.swap(false, Relaxed) && jobs <= JOBS { return list.store(jobs, Relaxed); }
    // As if it had wanted none.
    for (count, n) in counts.into_iter().zip(before) { w32(count, n); }
    w8(values, 0);
    static NOTED: AtomicBool = AtomicBool::new(false);
    if !NOTED.swap(true, Relaxed) { log("no room for the movements of more soldiers in this frame"); }
}

// ---- the game's own memory ----
// All of it comes out of one block, which the original makes 101 MiB large. When
// that is full the answer is address 0, which hardly anybody looks at. A single
// battle has filled 95 MiB of it, and levels one after another leave gaps.

/// Where the block begins, where it ends, and how far it is in use.
const BLOCK: u32 = 0xcd_8104;
const BLOCK_END: u32 = 0xcd_8108;
const BLOCK_USED: u32 = 0xcd_810c;
/// How far it was ever in use.
static REACHED: AtomicU32 = AtomicU32::new(0);

/// Makes the block, before the first piece of it is given out.
#[unsafe(no_mangle)]
unsafe fn f_0067d790(c: &mut Cpu) {
    // 32 bit Windows has only 2 GB of addresses for everything in a program.
    let size = if conquest_runtime::above_2_gb() { 256 << 20 } else { 160 << 20 };
    let block = call(c, f_0060ea4d, |_| {}, &[size]);
    if block == 0 {
        o_0067d790(c);
        return REACHED.store(r32(BLOCK_END), Relaxed);
    }
    w32(BLOCK, block);
    call(c, f_0067c667, |_| {}, &[]);
    w32(BLOCK_END, block + size);
    call(c, f_0067d773, |_| {}, &[]);
    w32(BLOCK_USED, block);
    REACHED.store(block, Relaxed);
    c.esp += 4;
}

/// Takes more of the block into use, or gives some back: (bytes). The answer is
/// where that begins, or -1 if there is no more.
#[unsafe(no_mangle)]
unsafe fn f_0067d7d3(c: &mut Cpu) {
    let bytes = r32(c.esp + 4);
    o_0067d7d3(c);
    // The original fills the whole block with ABh first. Done piece by piece it
    // is the same for the game, and the PC only gives what is used.
    let (reached, used) = (REACHED.load(Relaxed), r32(BLOCK_USED));
    if used > reached {
        conquest_runtime::forwards("when the game's own memory grew");
        // Once it went wrong, nothing is filled any more.
        static LEAVE: AtomicBool = AtomicBool::new(false);
        if !LEAVE.load(Relaxed) && let Some(at) = fill_new(reached, used) {
            LEAVE.store(true, Relaxed);
            log(format!("the game's own memory grew from {reached:#x} to {used:#x}, but {at:#x} was in use already: new memory stays as it is"));
        }
        REACHED.store(used, Relaxed);
    }
    static NOTED: AtomicBool = AtomicBool::new(false);
    if c.eax == !0 && !NOTED.swap(true, Relaxed) {
        log(format!("the game's own memory is full: {} KiB more do not fit into its {} MiB", bytes >> 10, (r32(BLOCK_END) - r32(BLOCK)) >> 20));
    }
}

/// Fills new memory with ABh. It is all zero then; if not, something in there is in use
/// already and all of it stays as it is. That was so on one player's PC, where the game
/// crashed before its menus. The answer is the first place in use.
unsafe fn fill_new(from: u32, to: u32) -> Option<u32> {
    let new = core::slice::from_raw_parts_mut(from as *mut u8, (to - from) as usize);
    let used = new.iter().position(|&b| b != 0);
    if used.is_none() { new.fill(0xab); }
    used.map(|n| from + n as u32)
}

// ---- shaders that are missing or do not work ----
// The game's pack has all it asks for. Packs for other graphics cards, or a
// damaged one, may not.

/// Creates a vertex shader: (code), the engine's object in esi, its name at +0x10.
#[unsafe(no_mangle)]
unsafe fn f_0068b2c9(c: &mut Cpu) {
    SHADER.store(r32(c.esi + 0x10), Relaxed);
    o_0068b2c9(c)
}
/// The same for pixel shaders.
#[unsafe(no_mangle)]
unsafe fn f_0068b206(c: &mut Cpu) {
    SHADER.store(r32(c.esi + 0x10), Relaxed);
    o_0068b206(c)
}

fn note(text: String) {
    static NOTED: AtomicU32 = AtomicU32::new(0);
    if NOTED.fetch_add(1, Relaxed) < 40 { log(text); }
}
/// The engine's objects for "no shader", in its shader manager.
const NO_VERTEX_SHADER: u32 = 0x903c;
const NO_PIXEL_SHADER: u32 = 0x9040;

/// Makes a pair: manager in eax, (vertex shader, pixel shader). The original
/// reads from address 2Ah if one is missing. A pair without shaders draws
/// nothing useful, but does no harm. It is ours, so that the game does not free
/// it with the level's.
#[unsafe(no_mangle)]
unsafe fn f_006a6bf6(c: &mut Cpu) {
    static mut SPARE: [u32; 8] = [0; 8];
    let (vertex, pixel) = (r32(c.esp + 4), r32(c.esp + 8));
    if vertex != 0 && pixel != 0 { return o_006a6bf6(c); }
    let from = r32(c.esp);
    // Only one of the callers leaves the names behind.
    let names = if from == 0x6a_6f6d { format!("vertex {:08x}, pixel {:08x}", r32(0xe8_8060), r32(0xe8_805c)) } else { "names not known".into() };
    note(format!("shader missing in the pack: {} for {from:08x} ({names})", match (vertex, pixel) { (0, 0) => "both", (0, _) => "vertex shader", _ => "pixel shader" }));
    let spare = &raw mut SPARE as u32;
    w32(spare, 0x9f_c92c);
    w32(spare + 0x18, r32(c.eax + NO_VERTEX_SHADER));
    w32(spare + 0x1c, r32(c.eax + NO_PIXEL_SHADER));
    c.eax = spare;
    c.esp += 12;
}

/// Looks up a vertex shader: manager in ecx, (name). The menus (004501c7) use
/// the answer unseen; everybody else has to learn that there is none.
#[unsafe(no_mangle)]
unsafe fn f_006a6476(c: &mut Cpu) {
    let (from, name, manager) = (r32(c.esp), r32(c.esp + 4), c.ecx);
    o_006a6476(c);
    if c.eax == 0 && from == 0x45_01cc {
        note(format!("shader missing in the pack: vertex shader {name:08x} of the menus"));
        c.eax = r32(manager + NO_VERTEX_SHADER);
    }
}

/// Part of `CONQUEST_CHECK=1`.
pub fn check() {
    let mut block = vec![0u8; 0x6000];
    let from = block.as_mut_ptr() as u32;
    let new = unsafe { fill_new(from, from + 0x3000) };
    let filled = block[..0x3000].iter().all(|&b| b == 0xab) && block[0x3000..].iter().all(|&b| b == 0);
    block[0x5001] = 7;
    let used = unsafe { fill_new(from + 0x3000, from + 0x6000) };
    let kept = (0x3000..0x6000).all(|n| block[n] == if n == 0x5001 { 7 } else { 0 });
    let wrong = [new.is_none(), filled, used == Some(from + 0x5001), kept].into_iter().filter(|ok| !ok).count();
    log(format!("new memory: 4 cases, {wrong} differ"));
}
