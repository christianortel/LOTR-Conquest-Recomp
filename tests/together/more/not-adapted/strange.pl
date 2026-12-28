# strange.pl <crates> : TEST ONLY: commands "strange" (unknown kinds to the real guard, and all kinds asked) and "strange build" (then the old way beside it: builds, leaks)
use strict; my $C=$ARGV[0]; sub get { open my $h,"<:raw",$_[0] or die $_[0]; local $/; my $x=<$h>; $x=~s/\r\n/\n/g; $x } sub put { open my $h,">:raw",$_[0] or die; print $h $_[1] }
my $g=get("$C/mods/src/guard.rs");
$g=~s/(unsafe fn f_008c6fda\(c: &mut Cpu\) \{\n)/$1    LIST.store(c.ecx, Relaxed); ASKED.fetch_add(1, Relaxed);\n/ or die "guard";
$g.=<<'R'; put("$C/mods/src/guard.rs",$g);

// ---- TEST TOOL ----
static LIST: AtomicU32 = AtomicU32::new(0);
static ASKED: AtomicU32 = AtomicU32::new(0);
pub unsafe fn strange(c: &mut Cpu, build: bool) {
    let list = LIST.load(Relaxed);
    let say = |s: String| conquest_runtime::log(format!("strange: {s}"));
    say(format!("{} objects came so far, {} refusals of all kinds", ASKED.load(Relaxed), REFUSED.load(Relaxed)));
    if list == 0 { return say("no list of objects yet".into()); }
    let world = r32(list + 0x70);
    let (table, count) = (r32(world + 0x4c), r32(r32(world + 0xc) + 0xc));
    // The guard's own lines.
    let new = |c: &mut Cpu, kind: u32| {
        let place = c.esp;
        c.esp -= 4;
        w32(c.esp, kind << 18 | 1);
        let at = c.esp;
        LOOKED.set(Some(false));
        ask(c, f_007e5079, [at, 0], &[world]);
        c.esp = place;
        LOOKED.take() == Some(true)
    };
    let old = |c: &mut Cpu, kind: u32| {
        let place = c.esp;
        c.esp -= 4;
        w32(c.esp, kind << 18 | 1);
        let at = c.esp;
        let r = ask(c, f_007e5079, [at, 0], &[world]) != 0;
        c.esp = place;
        r
    };
    let kinds: Vec<u32> = (0..count).collect();
    say(format!("before: {}", String::new()));
    let good: Vec<u32> = kinds.iter().copied().filter(|&k| new(c, k)).collect();
    let bad: Vec<u32> = kinds.iter().copied().filter(|k| !good.contains(k)).collect();
    for _ in 0..200 { for &k in good.iter().take(50) { new(c, k); } }
    say(format!("{} kinds asked: {} known, {} unknown", kinds.len(), good.len(), bad.len()));
    // Numbers outside the list, through the whole guard as a packet would come.
    for k in [count, count + 1, count + 2, count + 100, 0x3fff, 0x4000 + count, 0xffff_ffff] {
        let bytes = [k, 0, 0];
        let p = bytes.as_ptr() as u32;
        let mut r = [0u32, 0, p, 0, p + 12, 0, p, 0, 0, 0];
        let was = REFUSED.load(Relaxed);
        let got = ask(c, f_008c6fda, [0, list], &[r.as_mut_ptr() as u32, 0xfff0, 0]);
        say(format!("outside: kind {k:x} of {count}: result {got}, refused {}, mark {}", REFUSED.load(Relaxed) - was, core::ptr::read_volatile(&r[1])));
    }
    say(format!("after:  {}", String::new()));
    let also = bad.iter().filter(|&&k| old(c, k)).count();
    say(format!("of the unknown ones the old question knew {also}"));
    // The whole guard with packets that name unknown kinds.
    // A kind that is known: its class gets a name nobody has, for the moment.
    let Some(k) = good.iter().rev().copied().find(|&k| { let n = r32(r32(table + 4 * k) + 4); let real = r32(n); w32(n, 0x1234_5679); let known = new(c, k); w32(n, real); !known }) else { return say("no kind to try".into()) };
    let name = r32(r32(table + 4 * k) + 4);
    let real = r32(name);
    for (what, hash) in [("an unknown class", 0x1234_5679u32), ("its real class, only asked", real)] {
        w32(name, hash);
        let bytes = [k, 0, 0];
        let p = bytes.as_ptr() as u32;
        let mut r = [0u32, 0, p, 0, p + 12, 0, p, 0, 0, 0];
        let was = REFUSED.load(Relaxed);
        if hash == real { say(format!("kind {k:x} with {what}: known {}", new(c, k))); continue; }
        let got = ask(c, f_008c6fda, [0, list], &[r.as_mut_ptr() as u32, 0xfff0, 0]);
        w32(name, real);
        say(format!("a packet with kind {k:x} of {what}: result {got}, refused {}, mark {}", REFUSED.load(Relaxed) - was, core::ptr::read_volatile(&r[1])));
    }
    say(format!("after:  {}", String::new()));
    if build {
        let mut same = 0;
        for &k in good.iter().take(300) { if old(c, k) { same += 1; } }
        say(format!("the old question for {} known kinds: {same} yes; now {}", good.len().min(300), String::new()));
    }
}
R
my $m=get("$C/mods/src/camp.rs"); $m=~s/"hurt", \.\.\]/"hurt" | "strange", ..]/ or die "verb"; $m=~s/(\n            "weak" => )/\n            "strange" => crate::guard::strange(c, a(1) == "build"),$1/ or die "camp"; put("$C/mods/src/camp.rs",$m);
