//! A net for what has gone wrong before: an object that ends has to be one still.
//!
//! Seen twice in Isengard with some 150 soldiers. Once the level was taken apart
//! after its end, and a drawn thing gave back its model, over whose first word
//! somebody had written the address of another object: the game jumped into
//! nothing. Once a group of the AI counted its members, and one of them was gone.
//! It was most likely the AI's list of all soldiers, which had room for 150 and no look at
//! its end (longer now, see Conquest.txt). Should it happen again, such a thing is left out,
//! with a line in the log; while everything is sound nothing is done differently.
//!
//! One place that can do such damage is known and closed: the world's table of all
//! objects that come and go while a level runs. The original gives it 1024 places
//! and never looks at its end; object number 1025 would write its address over the
//! first word of whatever lies behind. Conquest.txt makes the table four times as
//! large, and here its end holds.

use conquest_cpu::*;
use conquest_runtime::log;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

unsafe extern "Rust" {
    fn o_007e4347(c: &mut Cpu);
    fn o_004014df(c: &mut Cpu);
    fn o_008ff6e6(c: &mut Cpu);
    fn o_0088f765(c: &mut Cpu);
    fn o_007a955c(c: &mut Cpu);
    fn o_007a957c(c: &mut Cpu);
}

// ---- the table ----

/// Places in the table, as in Conquest.txt. A number has room for 16384.
const PLACES: u32 = 4096;
const ORIGINAL: u32 = 1024;
/// A place: a number, the object's record, the object.
const PLACE: u32 = 12;
/// In the world: the first place given back, the first never used, the table.
const FREE: u32 = 0x268;
const NEXT: u32 = 0x26c;
const TABLE: u32 = 0x270;

/// Gives a new object its place: world in edx, where its number goes in esi.
#[unsafe(no_mangle)]
unsafe fn f_007e4347(c: &mut Cpu) {
    static NOTED: AtomicU32 = AtomicU32::new(ORIGINAL);
    let world = c.edx;
    if r32(world + FREE) == 0 {
        let used = (r32(world + NEXT) - r32(world + TABLE)) / PLACE;
        if used >= NOTED.load(Relaxed) {
            NOTED.store(used + 512, Relaxed);
            log(format!("{} objects at once: the original had room for {ORIGINAL}, here there is for {PLACES}", used + 1));
        }
        // The last place takes all that is too much: whoever had it is no longer found.
        if used >= PLACES { w32(world + NEXT, r32(world + TABLE) + PLACE * (PLACES - 1)); }
    }
    o_007e4347(c)
}

// ---- the end of an object ----

/// The game's constants, among them the tables of functions of all its classes.
const CONSTANTS: core::ops::Range<u32> = 0x97_0000..0xa2_bf60;
/// A model's table, and where a drawn thing keeps its model.
const MODELS: u32 = 0x9f_c848;
const MODEL: u32 = 0x1a0;

/// The block that all of the game's own memory comes from: its beginning, and how far it is in use.
const BLOCK: (u32, u32) = (0xcd_8104, 0xcd_810c);

/// Whether an object still is one: the second function of its table ends it.
unsafe fn sound(object: u32) -> bool {
    // Asking Windows takes longer, and nearly everything lies in the block.
    if !in_block(object) && !conquest_runtime::can_read(object, 8) { return false; }
    let table = r32(object);
    if CONSTANTS.contains(&table) { return table & 3 == 0 && conquest_runtime::is_function(r32(table + 4)); }
    conquest_runtime::can_read(table, 8) && conquest_runtime::is_function(r32(table + 4))
}
/// A line in the log about what is left out. What lies before the object tells who wrote over it.
unsafe fn left_out(what: &str, object: u32, from: u32) {
    static TIMES: AtomicU32 = AtomicU32::new(0);
    if TIMES.fetch_add(1, Relaxed) >= 40 { return; }
    let words = |at: u32| (0..8).map(|i| at + 4 * i).map(|at| if conquest_runtime::can_read(at, 4) { format!("{:08x}", r32(at)) } else { "-".into() }).collect::<Vec<_>>().join(" ");
    log(format!("{what} at {object:08x} is none any more and is left out (for {from:08x}): {} | before it {}", words(object), words(object.saturating_sub(32))));
}

/// One user less, and the end if that was the last: object in ecx.
#[unsafe(no_mangle)]
unsafe fn f_004014df(c: &mut Cpu) {
    if sound(c.ecx) { return o_004014df(c); }
    left_out("an object", c.ecx, r32(c.esp));
    c.eax = 0;
    c.esp += 4;
}

/// A drawn thing gives back its model only if it is one: the thing.
unsafe fn look_at_model(thing: u32, from: u32) {
    let model = r32(thing + MODEL);
    if model == 0 || conquest_runtime::can_read(model, 0x150) && r32(model) == MODELS && r16(model + 4) != 0 { return; }
    left_out("the model of a drawn thing", model, from);
    w32(thing + MODEL, 0);
}
/// The end of a drawn thing (ecx).
#[unsafe(no_mangle)]
unsafe fn f_008ff6e6(c: &mut Cpu) {
    look_at_model(c.ecx, r32(c.esp));
    o_008ff6e6(c)
}

/// The drawn things that nobody shows any more end: (scene, all of them), their list in edi.
#[unsafe(no_mangle)]
unsafe fn f_0088f765(c: &mut Cpu) {
    let (list, mut i) = (c.edi, 0);
    while (i as i32) < r32(list + 4) as i32 {
        let at = r32(list) + 4 * i;
        if sound(r32(at)) { i += 1; continue; }
        left_out("a drawn thing", r32(at), r32(c.esp));
        let last = r32(list + 4) - 1;
        w32(at, r32(r32(list) + 4 * last));
        w32(list + 4, last);
    }
    o_0088f765(c)
}

// ---- members of the AI's groups ----

/// Whether an address lies in the block that all of the game's own memory comes from.
unsafe fn in_block(at: u32) -> bool {
    at & 3 == 0 && at >= r32(BLOCK.0) && at < r32(BLOCK.1)
}
/// Whether something of the game's can be looked at; asks Windows only for what lies outside its own memory.
unsafe fn readable(at: u32) -> bool {
    at & 3 == 0 && (in_block(at) || conquest_runtime::can_read(at, 12))
}
/// The soldier behind a member (eax), 0 if he is gone. The original has that answer, too, but not for a member without a reference.
#[unsafe(no_mangle)]
unsafe fn f_007a955c(c: &mut Cpu) {
    if readable(c.eax) && readable(r32(c.eax)) { return o_007a955c(c); }
    left_out("a member of a group", c.eax, r32(c.esp));
    c.eax = 0;
    c.esp += 4;
}
/// How many members of a group (ecx) are of one side (eax; or not of it: the argument). The original takes for granted that nobody is gone.
#[unsafe(no_mangle)]
unsafe fn f_007a957c(c: &mut Cpu) {
    let head = c.ecx + 0xc;
    let (mut member, mut members) = (r32(head), 0);
    let gone = |member: u32| {
        let reference = r32(member + 8);
        !readable(reference) || !readable(r32(reference)) || matches!(r32(r32(reference)), 0 | 0xc) || !readable(r32(r32(reference)))
    };
    while member != head && readable(member) && members < 4096 && !gone(member) { (member, members) = (r32(member), members + 1); }
    if member == head { return o_007a957c(c); }
    left_out("the group's member", member, r32(c.esp));
    let side = if r8(c.esp + 4) != 0 { (c.eax != 1) as u32 } else { c.eax };
    let (mut member, mut members, mut count) = (r32(head), 0, 0);
    while member != head && readable(member) && members < 4096 {
        if !gone(member) && (r32(r32(r32(r32(member + 8))) - 0xc + 0x1b4) == 1) as u32 == side { count += 1; }
        (member, members) = (r32(member), members + 1);
    }
    c.eax = count;
    c.esp += 8;
}

// ---- built-in check ----

/// Part of `CONQUEST_CHECK=1`: a table that gets more objects than it holds, and objects that are none.
pub unsafe fn check(c: &mut Cpu) {
    let (mut cases, mut wrong) = (0, 0);
    let mut expect = |what: &str, got: String, want: &str| {
        cases += 1;
        if got != want { wrong += 1; log(format!("objects: {what}: {got} instead of {want}")); }
    };
    let call = |c: &mut Cpu, f: unsafe fn(&mut Cpu), regs: [u32; 4], args: &[u32]| -> u32 {
        let saved = crate::Saved::of(c);
        let before = c.esp;
        for &a in args.iter().rev() { crate::push(c, a); }
        crate::push(c, 0x8b_7e36);
        [c.ecx, c.edx, c.esi, c.edi] = regs;
        f(c);
        let left = before.wrapping_sub(c.esp);
        saved.restore(c);
        left
    };

    // The table, with 64 words behind it that nobody may touch.
    let words = (PLACES * PLACE / 4) as usize;
    let mut table = vec![0u32; words + 64];
    table[words..].fill(0x5555_5555);
    let mut world = vec![0u32; 0x400 / 4];
    let start = table.as_ptr() as u32;
    (world[NEXT as usize / 4], world[TABLE as usize / 4], world[0x348 / 4]) = (start, start, 2);
    let mut given = Vec::new();
    for _ in 0..PLACES + 100 {
        let mut number = 0u32;
        call(c, f_007e4347, [0, world.as_mut_ptr() as u32, &mut number as *mut u32 as u32, 0], &[]);
        given.push(core::ptr::read_volatile(&number));
    }
    let places: std::collections::HashSet<u32> = given.iter().map(|n| n >> 18).collect();
    expect("places given", format!("{}, highest {}", places.len(), places.iter().max().unwrap()), &format!("{PLACES}, highest {}", PLACES - 1));
    expect("words touched behind the table", (0..64).filter(|&i| core::ptr::read_volatile(&table[words + i]) != 0x5555_5555).count().to_string(), "0");
    expect("the 1025th object", format!("{:x}", given[1024]), &format!("{:x}", 1024 << 18 | 1026));

    // What the crash showed, a freed piece of memory, a wild address, and two sound objects of which one user goes.
    let heap = table.as_ptr() as u32;
    for (what, first, want) in [("written over", heap, 1), ("free memory", heap + 0x100, 1), ("a number", 0x3f80_0000, 1), ("nothing", 0, 1), ("a model", MODELS, 0), ("a thing", 0x9c_7570, 0)] {
        let mut object = vec![0u32; 0x150 / 4];
        (object[0], object[1]) = (first, 2);
        let left = call(c, f_004014df, [object.as_ptr() as u32, 0, 0, 0], &[]);
        expect(&format!("one user less of {what}"), format!("{} {left}", core::ptr::read_volatile(&object[1])), &format!("{} 0", 1 + want));
        let mut thing = vec![0u32; 0x1c0 / 4];
        thing[MODEL as usize / 4] = object.as_ptr() as u32;
        look_at_model(thing.as_ptr() as u32, 0);
        let kept = core::ptr::read_volatile(&thing[MODEL as usize / 4]) != 0;
        expect(&format!("a model that is {what}"), kept.to_string(), &(first == MODELS).to_string());
    }
    // A list of three with one that is none: the two sound ones stay, as they are new to it.
    let mut things = [vec![0u32; 0x1c0 / 4], vec![0u32; 0x1c0 / 4], vec![0u32; 0x1c0 / 4]];
    for (t, table) in things.iter_mut().zip([0x9c_7570, heap, 0x9c_7570]) { t[0] = table; }
    let at: Vec<u32> = things.iter().map(|t| t.as_ptr() as u32).collect();
    let entries = at.clone();
    let mut list = [entries.as_ptr() as u32, 3];
    let scene = vec![0u32; 0x200 / 4];
    call(c, f_0088f765, [0, 0, 0, list.as_mut_ptr() as u32], &[scene.as_ptr() as u32, 0]);
    expect("things in the list", format!("{} {}", core::ptr::read_volatile(&list[1]), core::ptr::read_volatile(&entries[0]) == at[0] && core::ptr::read_volatile(&entries[1]) == at[2]), "2 true");
    // A group of three: two of side 1, one of side 2, then one of them gone, then one without a reference.
    let block = [r32(BLOCK.0), r32(BLOCK.1)];
    let soldiers: Vec<Vec<u32>> = [1u32, 2, 1].iter().map(|&side| { let mut s = vec![0u32; 0x200 / 4]; s[0x1b4 / 4] = side; s }).collect();
    let mut references: Vec<[u32; 2]> = soldiers.iter().map(|s| [s.as_ptr() as u32 + 0xc, 1]).collect();
    let mut members: Vec<[u32; 1]> = references.iter().map(|r| [r.as_ptr() as u32]).collect();
    let mut list = vec![0u32; 6 + 3 * 3];
    let head = list.as_ptr() as u32;
    for i in 0..3u32 { (list[6 + 3 * i as usize], list[8 + 3 * i as usize]) = (if i == 2 { head + 0xc } else { head + 4 * (9 + 3 * i) }, members[i as usize].as_ptr() as u32); }
    list[3] = head + 4 * 6;
    (w32(BLOCK.0, 0x1_0000), w32(BLOCK.1, 0xffff_0000));
    for (what, want) in [("whole", "2 1 1 2"), ("one gone", "1 1 1 1"), ("one without a reference", "1 0 0 1"), ("one with a wild reference", "1 0 0 1")] {
        match what { "one gone" => core::ptr::write_volatile(&mut references[0][0], 0), "whole" => {} "one without a reference" => core::ptr::write_volatile(&mut members[1][0], 0), _ => core::ptr::write_volatile(&mut members[1][0], 0xffff_0000) }
        let mut got = Vec::new();
        for (side, other) in [(1, 0), (0, 0), (1, 1), (2, 1)] {
            let saved = crate::Saved::of(c);
            crate::push(c, other);
            crate::push(c, 0x8b_7e36);
            (c.eax, c.ecx) = (side, head);
            f_007a957c(c);
            got.push(c.eax.to_string());
            saved.restore(c);
        }
        expect(&format!("a group, {what}"), got.join(" "), want);
    }
    (w32(BLOCK.0, block[0]), w32(BLOCK.1, block[1]));
    log(format!("objects: {cases} cases, {wrong} differ"));
}
