# crowd-help.pl <crates> : TEST ONLY: measures per frame how full the four pose stores, their job lists and the node pools of the animation manager are. Wraps three functions, changes nothing.
use strict; my $C=$ARGV[0]; sub get { open my $h,"<:raw",$_[0] or die $_[0]; local $/; my $x=<$h>; $x=~s/\r\n/\n/g; $x } sub put { open my $h,">:raw",$_[0] or die; print $h $_[1] }
my $t=get("$C/mods/Conquest.txt"); $t.="\n# TEST TOOL (crowd)\nwrap 008827f0\nwrap 00884782\nwrap 008f6746\n"; put("$C/mods/Conquest.txt",$t);
my $l=get("$C/mods/src/lib.rs"); $l=~s/\nmod camp;/\nmod camp;\nmod crowd;/ or die "lib"; put("$C/mods/src/lib.rs",$l);
put("$C/mods/src/crowd.rs",<<'R');
//! TEST TOOL: how full the stores of the animation manager get in a frame. Logs a line every 2 seconds.
use conquest_cpu::*;
use core::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Instant;
unsafe extern "Rust" { fn o_008827f0(c: &mut Cpu); fn o_00884782(c: &mut Cpu); fn o_008f6746(c: &mut Cpu); }
const MANAGER: u32 = 0xcd_7e7c;
const PEAK: u32 = 0xe5_6b78;
const N: usize = 19;
// a: pose bytes of the three stores (highest of any soldier), b: the 4th store; j1..j4: jobs; then the node pools, the list of nodes, and the list for the ones that move extra bones.
const NAMES: [&str; N] = ["three", "fourth", "j1", "j2", "j3", "j4", "n9000", "n47004", "n4e008", "n4fc0c", "n51c10", "n52ed4", "n56ef8", "list", "extra", "small", "gap", "size4", "size1"];
struct Seen { window: [u32; N], all: [u32; N], since: Option<Instant>, world: u32 }
static SEEN: Mutex<Seen> = Mutex::new(Seen { window: [0; N], all: [0; N], since: None, world: 0 });
static BEFORE: AtomicU32 = AtomicU32::new(0);
fn see(i: usize, v: u32) { let mut s = SEEN.lock().unwrap(); s.window[i] = s.window[i].max(v); s.all[i] = s.all[i].max(v); }

/// Empties one store (ecx).
#[unsafe(no_mangle)]
unsafe fn f_008827f0(c: &mut Cpu) {
    let (m, s) = (r32(MANAGER), c.ecx);
    if m != 0 {
        let (used, jobs, size) = (r32(s + 8).wrapping_sub(r32(s)), r32(r32(s + 0x118)), r32(s + 4).wrapping_sub(r32(s)));
        if s == r32(m + 0x4098) {
            see(1, used); see(5, jobs); see(17, size);
            // How near the poses of this frame come to the header that lies behind the store: 0 = touched.
            see(16, used.saturating_sub(size));
        } else { let i = (s.wrapping_sub(r32(m + 0x4094)) / 0x11c) as usize; if i < 3 { see(2 + i, jobs); see(18, size); } }
    }
    o_008827f0(c)
}
/// Walks all nodes of a frame. The highest use at e56b78 is that of the three stores alone here.
#[unsafe(no_mangle)]
unsafe fn f_00884782(c: &mut Cpu) {
    let before = r32(PEAK);
    let m = r32(MANAGER);
    see(13, r32(m + 0x4010));
    BEFORE.store(before, Relaxed);
    w32(PEAK, 0);
    o_00884782(c);
    let three = r32(PEAK);
    see(0, three);
    see(14, r32(0xa3_e8d4));
    if PLAIN.load(Relaxed) != 0 { everybody(); }
    let room = ROOM.load(Relaxed);
    if room != 0 { let s = r32(m + 0x4098); w32(s + 4, r32(s) + room); }
    w32(PEAK, three.max(before));
}
/// Empties the node pools.
#[unsafe(no_mangle)]
unsafe fn f_008f6746(c: &mut Cpu) {
    let m = r32(MANAGER);
    let p = r32(m + 0xc);
    for (i, at) in [0x9000, 0x4_7004, 0x4_e008, 0x4_fc0c, 0x5_1c10, 0x5_2ed4, 0x5_6ef8].into_iter().enumerate() { see(6 + i, r32(p + at)); }
    o_008f6746(c);
    see(15, r32(0xe5_6b7c));
    let mut s = SEEN.lock().unwrap();
    let world = r32(crate::WORLD);
    let new = s.world != world; s.world = world;
    if new || s.since.is_none_or(|t| t.elapsed().as_millis() > 2000) {
        let text = |v: &[u32; N]| (0..N).map(|i| format!("{}={}", NAMES[i], v[i])).collect::<Vec<_>>().join(" ");
        if s.window.iter().any(|&v| v != 0) { conquest_runtime::log(format!("crowd now: {} | highest: {}", text(&s.window), text(&s.all))); }
        s.window = [0; N]; s.since = Some(Instant::now());
    }
}
/// Command "plain 1": from now on every soldier plays one plain movement in every frame, as all of a wave do now and then. "room <hex>": the 4th store ends after so many bytes (only the repaired program looks at the end).
pub static PLAIN: AtomicU32 = AtomicU32::new(0);
pub static ROOM: AtomicU32 = AtomicU32::new(0);
unsafe fn everybody() {
    const LIST: u32 = 0xa3_fbb8;
    let mut at = r32(LIST);
    while at != LIST && at != 0 { let who = r32(at + 8); w8(who + 0x83, 1); wf32(who + 0x6c, 1e6); at = r32(at); }
}

R
my $m=get("$C/mods/src/camp.rs"); $m=~s{"hurt" \| "strange" \| "late" \| "scenefix", \.\.\]}{"hurt" | "strange" | "plain" | "room" | "late" | "scenefix", ..]} or die "verb"; $m=~s{(\n            "weak" => )}{\n            "plain" => crate::crowd::PLAIN.store(a(1).parse().unwrap_or(0), std::sync::atomic::Ordering::Relaxed),\n            "room" => crate::crowd::ROOM.store(u32::from_str_radix(a(1), 16).unwrap_or(0), std::sync::atomic::Ordering::Relaxed),$1} or die "camp"; put("$C/mods/src/camp.rs",$m);
