# help19.pl <crates> : TEST ONLY, after strange.pl. "late <s>" (host: a guest's word "my HUD shows a scene" reaches the host's HUD only s seconds after the host's own scene is over), "scenefix 0|1" (this copy's repair of scene.rs off or on), "plain 1", "room <hex>" (crowd), and no read through a missing table while a level loads.
use strict; my $C=$ARGV[0]; sub get { open my $h,"<:raw",$_[0] or die $_[0]; local $/; my $x=<$h>; $x=~s/\r\n/\n/g; $x } sub put { open my $h,">:raw",$_[0] or die; print $h $_[1] }
my $g=get("$C/mods/src/guard.rs"); $g=~s/if known && about\(c, "a state of the HUD", player, true\) \{ o_008c811e\(c\) \}/if known \&\& about(c, "a state of the HUD", player, true) { if crate::scene::late(c) { back(c, 0, 8) } else { o_008c811e(c) } }/ or die "guard"; put("$C/mods/src/guard.rs",$g);
my $s=get("$C/mods/src/scene.rs"); $s=~s/(pub unsafe fn step\(c: &mut Cpu\) \{\n)/$1    deliver(c);\n    if OFF.load(core::sync::atomic::Ordering::Relaxed) { return; }\n/ or die "scene"; $s.=<<'R'; put("$C/mods/src/scene.rs",$s);

// ---- TEST TOOL ----
pub static OFF: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
pub static LATE: Mutex<Option<f32>> = Mutex::new(None);
static HELD: Mutex<Option<(u32, Option<Instant>)>> = Mutex::new(None);
/// The word (ecx: player's number at +8, state at +0Ch) is held back.
pub unsafe fn late(c: &mut Cpu) -> bool {
    if LATE.lock().unwrap().is_none() || r32(c.ecx + 0xc) != SCENE { return false; }
    *HELD.lock().unwrap() = Some((r16(c.ecx + 8) as u32, None));
    conquest_runtime::log("test: the guest's word that his scene runs is held back");
    true
}
unsafe fn deliver(c: &mut Cpu) {
    let Some(wait) = *LATE.lock().unwrap() else { return };
    let mut held = HELD.lock().unwrap();
    let Some((place, over)) = &mut *held else { return };
    let players = r32(0xcd_7f20);
    if players == 0 { *held = None; return; }
    let hud = |n: u32| { let p = r32(players + 0x24 + 4 * n); if p == 0 { 0 } else { r32(p + 0x84) } };
    let (own, his) = (hud(0), hud(*place));
    if own == 0 || his == 0 || own == his { return; }
    if r32(own + 0x2c) == SCENE { *over = None; return; }
    if over.get_or_insert_with(Instant::now).elapsed().as_secs_f32() < wait { return; }
    conquest_runtime::log(format!("test: the word comes now, the host's HUD for him was {}", r32(his + 0x2c)));
    *held = None;
    drop(held);
    call(c, f_00744d98, |c| c.edi = his, &[SCENE]);
}
R
my $m=get("$C/mods/src/camp.rs");
$m=~s/(if low == 1 \{ )let e = r32\(t \+ 0x274\)/$1if r32(t + 0x274) == 0 { return 0; } let e = r32(t + 0x274)/ or die "o1"; $m=~s/(else \{ )let e = r32\(t \+ 0x270\)/$1if r32(t + 0x270) == 0 { return 0; } let e = r32(t + 0x270)/ or die "o2";
$m=~s/"hurt" \| "strange", \.\.\]/"hurt" | "strange" | "late" | "scenefix", ..]/ or die "verb";
$m=~s/(\n            "weak" => )/\n            "late" => *crate::scene::LATE.lock().unwrap() = Some(f(1, 0.5)),\n            "scenefix" => crate::scene::OFF.store(a(1) == "0", std::sync::atomic::Ordering::Relaxed),$1/ or die "camp"; put("$C/mods/src/camp.rs",$m);
