mod compare;
mod discover;
mod eh;
mod emit;
mod flags;
mod regs;
mod structure;
mod tables;

use conquest_pe::{Image, Needs};
use std::collections::BTreeMap;

type Failure = Box<dyn std::error::Error>;

const USAGE: &str = "usage: [--crates <dir>] <command>
  --crates <dir>: the port's crates folder, whose mods/<file>.txt changes the game and which
      generated code links; without it the folder this tool was compiled in
  info <file>
  scan|eh|flags <file> <analysis dir>
  dis <file> <hex address> [count]
  xref <file> <analysis dir> <hex address>
  needs <file>: what a player's copy of it must have
  tables <file> <analysis dir>: what the translation looks up between the code
  conformance <out dir> <file> <analysis dir> [<file> <analysis dir>]...
  lift <out dir> <parts> <file> <analysis dir> [<file> <analysis dir>]...
  compare <out dir> <parts> <file> <analysis dir> [<file> <analysis dir>]...";

fn main() -> Result<(), Failure> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
    if let ["--crates", dir, ..] = args.as_slice() {
        // Without the file with the changes the game would be translated unchanged, and without a word.
        if !std::path::Path::new(dir).join("mods").is_dir() { return Err(format!("{dir} is not the port's crates folder: it has no mods folder").into()); }
        // Generated manifests name it, wherever they are.
        let _ = CRATES.set(std::path::absolute(dir)?);
        args.drain(..2);
    }
    let open = |path: &str| -> Result<Image, Failure> { Ok(Image::parse(&std::fs::read(path)?)?) };
    match args.as_slice() {
        ["info", exe] => info(&open(exe)?),
        ["scan", exe, dir] => scan(&open(exe)?, dir)?,
        ["eh", exe, dir] => {
            let m = Module::load(exe, dir)?;
            println!("{:#x?}\n{} resume points", m.report, m.resume.len());
            for (at, owners) in &m.resume { println!("{at:08x} in {owners:x?}"); }
        }
        ["flags", exe, dir] => flag_report(&Module::load(exe, dir)?),
        ["dis", exe, at, rest @ ..] => disassemble(&open(exe)?, u32::from_str_radix(at, 16)?, rest.first().map_or(Ok(40), |s| s.parse())?),
        ["xref", exe, dir, at] => xref(&open(exe)?, dir, u32::from_str_radix(at, 16)?)?,
        ["needs", exe] => print!("{}", needs(exe)?),
        ["tables", exe, dir] => tables(&Module::load(exe, dir)?)?,
        ["conformance", out, modules @ ..] => conformance(&Module::load_all(modules)?, out, 6, 12000)?,
        ["lift", out, parts, modules @ ..] => lift(&Module::load_all(modules)?, out, parts.parse()?)?,
        ["compare", out, parts, modules @ ..] => compare::export(&Module::load_all(modules)?, std::path::Path::new(out), parts.parse()?)?,
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

/// The port's crates: `mods/<file>.txt` says what to change in a file of the game,
/// and generated code links `cpu`, `link`, `runtime` and `mods` from here. A tool
/// that was compiled in one copy of the port and is run in another would translate
/// with the first one's changes, so a copy names its own with `--crates`.
static CRATES: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
fn crates() -> &'static std::path::Path {
    CRATES.get_or_init(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("this crate is in crates/").to_path_buf())
}

/// A file of the game with everything found in it.
struct Module {
    file: String,
    image: Image,
    program: discover::Program,
    resume: eh::Resume,
    report: eh::Report,
    changes: Changes,
    names: std::collections::HashMap<u32, String>,
    needs: Needs,
}

impl Module {
    fn load(path: &str, dir: &str) -> Result<Module, Failure> {
        let mut image = Image::parse(&std::fs::read(path)?)?;
        let file = std::path::Path::new(path).file_name().ok_or("no file name")?.to_string_lossy().into_owned();
        let changes = Changes::load(&file)?;
        changes.apply(&mut image)?;
        let mut seeds = load_seeds(&image, dir)?;
        seeds.entries.extend(extra_entries(&std::path::Path::new(dir).join("../missing-functions.txt")));
        let first = discover::run(&image, &seeds);
        // What the exception tables name, then everything again with it known.
        seeds.entries.extend(eh::stubs(&image, &first));
        let (resume, report) = eh::find(&image, &discover::run(&image, &seeds), &seeds);
        seeds.resume = resume.keys().copied().collect();
        let program = discover::run(&image, &seeds);
        Ok(Module { file, image, program, resume, report, changes, names: seeds.names.into_iter().collect(), needs: needs(path)? })
    }
    fn load_all(args: &[&str]) -> Result<Vec<Module>, Failure> {
        if args.is_empty() || args.len() % 2 != 0 { return Err(USAGE.into()); }
        std::thread::scope(|s| {
            let jobs: Vec<_> = args.chunks(2).map(|m| s.spawn(|| Module::load(m[0], m[1]).map_err(|e| format!("{}: {e}", m[0])))).collect();
            jobs.into_iter().map(|j| Ok(j.join().expect("discovery panicked")?)).collect()
        })
    }
}

/// What the port changes in one file of the game: `crates/mods/<file>.txt`.
#[derive(Default)]
struct Changes {
    /// Address, the bytes that must be there, the bytes to translate instead.
    patches: Vec<(u32, Vec<u8>, Vec<u8>)>,
    wrapped: Vec<u32>,
}

impl Changes {
    fn path(file: &str) -> std::path::PathBuf {
        crates().join("mods").join(file).with_extension("txt")
    }
    /// Lines are `patch <address> <old bytes> -> <new bytes>` or `wrap <address>`;
    /// anything after `#` is a comment.
    fn load(file: &str) -> Result<Changes, Failure> {
        let mut c = Changes::default();
        let Ok(text) = std::fs::read_to_string(Self::path(file)) else { return Ok(c) };
        for (n, line) in text.lines().enumerate() {
            let line = line.split('#').next().unwrap_or_default().trim();
            let bad = || format!("{}:{}: cannot read this line", Self::path(file).display(), n + 1);
            let address = |s: &str| u32::from_str_radix(s, 16).map_err(|_| bad());
            let bytes = |s: &str| s.split_whitespace().map(|b| u8::from_str_radix(b, 16)).collect::<Result<Vec<u8>, _>>().map_err(|_| bad());
            match line.split_once(' ') {
                None if line.is_empty() => {}
                Some(("wrap", a)) => c.wrapped.push(address(a.trim())?),
                Some(("patch", rest)) => {
                    let (at, rest) = rest.trim().split_once(' ').ok_or_else(bad)?;
                    let (old, new) = rest.split_once("->").ok_or_else(bad)?;
                    let (old, new) = (bytes(old)?, bytes(new)?);
                    if old.is_empty() || old.len() != new.len() { return Err(bad().into()); }
                    c.patches.push((address(at)?, old, new));
                }
                _ => return Err(bad().into()),
            }
        }
        // Shown, as a build with the changes of another copy looks right until it runs.
        println!("{}: {} patches, {} wrapped functions", Self::path(file).display(), c.patches.len(), c.wrapped.len());
        Ok(c)
    }
    fn apply(&self, image: &mut Image) -> Result<(), Failure> {
        for (at, old, new) in &self.patches {
            let rva = at.wrapping_sub(image.base);
            // Only code is translated; data comes from the original file at run time.
            if !image.sections.iter().any(|s| s.executable() && rva >= s.rva && rva + (old.len() as u32) <= s.rva + s.size()) { return Err(format!("the patch at {at:08x} is not in code").into()); }
            let here = &mut image.mapped[rva as usize..][..old.len()];
            if here != old.as_slice() { return Err(format!("the patch at {at:08x} expects {old:02x?} but the file has {here:02x?}").into()); }
            here.copy_from_slice(new);
        }
        Ok(())
    }
}

/// What a player's copy of a file must have for the port to use it.
fn needs(path: &str) -> Result<Needs, Failure> {
    let name = std::path::Path::new(path).file_name().ok_or("no file name")?.to_string_lossy().into_owned();
    Ok(Needs::of(&name, &std::fs::read(path)?)?)
}

/// Lists what the translation looks up between the code, and every other mention of a place there.
fn tables(m: &Module) -> Result<(), Failure> {
    let found = tables::find(m);
    let real = real_functions(std::slice::from_ref(m), &m.program.functions);
    for (at, n) in tables::lists(m, &tables::likely(m, real.clone())) { println!("list {at:08x} {n:x}, for Windows"); }
    for (at, n) in found.known.iter().filter(|t| *t.1 > 0) { println!("table {at:08x} {n:x}"); }
    println!("{} tables, {} bytes; {} tables of addresses are part of the translation", found.known.values().filter(|n| **n > 0).count(), found.known.values().sum::<u32>(), found.known.values().filter(|n| **n == 0).count());
    for (at, f) in found.odd {
        println!("other {at:08x} {} in {f:08x}{}", discover::decode(&m.image, at).map_or_else(String::new, |i| i.to_string()), if real.contains(&f) { "" } else { ", which may be data" });
    }
    Ok(())
}

/// Where execution starts. The game's own file begins with a stub that loads a
/// third-party DLL first; the recompiled game never runs it.
fn entry_point(image: &Image) -> u32 {
    if image.entry_va == 0x0047_2534 { GAME_ENTRY } else { image.entry_va }
}

fn info(image: &Image) {
    println!("base {:#010x}  entry {:#010x}  end {:#010x}  timestamp {}", image.base, image.entry_va, image.end(), image.timestamp);
    for s in &image.sections {
        println!(
            "section {:8} va {:#010x} vsize {:#09x} raw {:#09x} {}{}",
            s.name, image.base + s.rva, s.virtual_size, s.raw_size,
            if s.executable() { "X" } else { "-" }, if s.writable() { "W" } else { "-" }
        );
    }
    println!("tls directory: {:x?}", image.tls_directory_va);
    let mut by_dll: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    for i in &image.imports {
        by_dll.entry(&i.dll).or_default().push(i.symbol.to_string());
    }
    println!("imports: {}", image.imports.len());
    for (dll, syms) in by_dll {
        println!("  {dll} ({}): {}", syms.len(), syms.join(" "));
    }
    println!("exports: {}", image.exports.len());
    for e in &image.exports {
        println!("  {:#010x} {}", e.va, e.name.as_deref().unwrap_or("(by ordinal)"));
    }
}

/// Where the game's own start-up code begins.
const GAME_ENTRY: u32 = 0x0060_f8e7;

fn load_seeds(image: &Image, dir: &str) -> Result<discover::Seeds, Failure> {
    let mut seeds = discover::Seeds::default();
    seeds.entries.insert(entry_point(image));
    let dir = std::path::Path::new(dir);
    let hex = |s: &str| u32::from_str_radix(s, 16);
    for line in std::fs::read_to_string(dir.join("functions.tsv"))?.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        // External (import) functions have addresses like "EXTERNAL:00000001".
        let (Some(Ok(va)), Some(name)) = (f.first().map(|s| hex(s)), f.get(5)) else { continue };
        seeds.entries.insert(va);
        seeds.names.insert(va, name.to_string());
        if f[3] == "noreturn" {
            seeds.noreturn.insert(va);
        }
    }
    for line in std::fs::read_to_string(dir.join("switches.tsv"))?.lines() {
        if let Some((from, to)) = line.split_once('\t') {
            if let (Ok(from), Ok(to)) = (hex(from), hex(to)) {
                seeds.switches.entry(from).or_default().push(to);
            }
        }
    }
    Ok(seeds)
}

fn scan(image: &Image, ghidra: &str) -> Result<(), Failure> {
    use std::collections::{BTreeMap, HashSet};
    let started = std::time::Instant::now();
    let seeds = load_seeds(image, ghidra)?;
    let p = discover::run(image, &seeds);
    let mut covered: HashSet<u32> = HashSet::new();
    let mut mnemonics: BTreeMap<String, u32> = BTreeMap::new();
    let (mut bytes, mut total, mut blocks, mut invalid) = (0u64, 0u64, 0u64, 0u64);
    for f in p.functions.values() {
        for b in f.blocks.values() {
            blocks += 1;
            if matches!(b.end, discover::End::Invalid) {
                invalid += 1;
            }
            for i in &b.code {
                total += 1;
                if covered.insert(i.ip32()) {
                    bytes += i.len() as u64;
                    *mnemonics.entry(format!("{:?}", i.mnemonic())).or_default() += 1;
                }
            }
        }
    }
    println!("functions {}  blocks {blocks}  instructions {} unique, {total} emitted", p.functions.len(), covered.len());
    println!("code bytes covered {bytes}  invalid blocks {invalid}  unresolved jumps {}", p.unresolved_jumps.len());
    println!("time {:.1}s", started.elapsed().as_secs_f32());
    let mut m: Vec<_> = mnemonics.into_iter().collect();
    m.sort_by_key(|x| std::cmp::Reverse(x.1));
    println!("mnemonics {}:", m.len());
    println!("{}", m.iter().map(|(n, c)| format!("{n}:{c}")).collect::<Vec<_>>().join(" "));
    println!("unresolved: {:x?}", &p.unresolved_jumps[..p.unresolved_jumps.len().min(40)]);
    Ok(())
}

/// All modules' functions by address.
fn all_functions(modules: &[Module]) -> BTreeMap<u32, discover::Function> {
    modules.iter().flat_map(|m| &m.program.functions).map(|(&a, f)| (a, f.clone())).collect()
}

/// Equal shares by instruction count, so crates take similar time to build.
fn shares(functions: &BTreeMap<u32, discover::Function>, parts: usize) -> Vec<Vec<&discover::Function>> {
    let weight = |f: &discover::Function| f.blocks.values().map(|b| b.code.len() + 2).sum::<usize>();
    let share = functions.values().map(weight).sum::<usize>() / parts + 1;
    let mut groups: Vec<Vec<&discover::Function>> = vec![Vec::new()];
    let mut filled = 0;
    for f in functions.values() {
        if filled >= share && groups.len() < parts {
            groups.push(Vec::new());
            filled = 0;
        }
        filled += weight(f);
        groups.last_mut().expect("never empty").push(f);
    }
    groups
}

/// The source of one crate.
fn source(group: &[&discover::Function], cx: &structure::Context, stats: &mut structure::Stats) -> String {
    use std::collections::BTreeSet;
    use std::fmt::Write;
    let mut called = BTreeSet::new();
    let mut body = String::new();
    for f in group {
        body.push_str(&structure::function(f, cx, &mut called, stats));
    }
    let own: BTreeSet<u32> = group.iter().map(|f| f.entry).filter(|f| !cx.wrapped.contains(f)).collect();
    let mut src = String::from("// Generated from the game's executable. Do not edit or publish.\n#![allow(warnings)]\n#![no_std]\nuse conquest_cpu::*;\nuse conquest_link::*;\nunsafe extern \"Rust\" {\n");
    for t in called.difference(&own) {
        let _ = writeln!(src, "fn f_{t:08x}(c: &mut Cpu);");
    }
    src.push_str("}\n");
    src.push_str(&body);
    src
}

fn code_manifest(n: usize) -> String {
    format!("[package]\nname = \"code{n:03}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[dependencies]\nconquest-cpu.workspace = true\nconquest-link.workspace = true\n")
}

/// Functions known to Ghidra or called by ones that are. The rest may be data
/// that was taken for code.
fn real_functions(modules: &[Module], functions: &BTreeMap<u32, discover::Function>) -> std::collections::BTreeSet<u32> {
    let mut real: std::collections::BTreeSet<u32> = modules.iter().flat_map(|m| m.names.keys()).copied().filter(|f| functions.contains_key(f)).collect();
    let mut work: Vec<u32> = real.iter().copied().collect();
    while let Some(f) = work.pop() {
        for b in functions[&f].blocks.values() {
            for t in b.code.iter().filter_map(flags::direct_call).chain(if let discover::End::TailCall(t) = b.end { Some(t) } else { None }) {
                if functions.contains_key(&t) && real.insert(t) { work.push(t); }
            }
        }
    }
    real
}

/// Writes the generated crates.
fn lift(modules: &[Module], out: &str, parts: usize) -> Result<(), Failure> {
    use std::collections::BTreeSet;
    let started = std::time::Instant::now();
    let functions = all_functions(modules);
    let wrapped: BTreeSet<u32> = modules.iter().flat_map(|m| &m.changes.wrapped).copied().collect();
    if let Some(f) = wrapped.iter().find(|f| !functions.contains_key(f)) { return Err(format!("cannot wrap {f:08x}: it is not a function").into()); }
    let resumable: BTreeSet<u32> = modules.iter().flat_map(|m| m.resume.values()).flatten().copied().collect();
    let across = flags::Across::find(&functions);
    let pointed = pointed(modules, &functions);
    let regs = regs::Across::find(&functions, &pointed);
    println!("analysed in {:.1}s; {} functions can be called through pointers", started.elapsed().as_secs_f32(), pointed.len());
    let cx = structure::Context { functions: &functions, resumable: &resumable, across: &across, regs: &regs, wrapped: &wrapped };
    let out = std::path::Path::new(out);
    for m in modules {
        println!("{}: {} functions, {} resume points, {} odd exception tables", m.file, m.program.functions.len(), m.resume.len(), m.report.odd.len());
    }
    let groups = shares(&functions, parts);
    let results: Vec<_> = std::thread::scope(|s| {
        let handles: Vec<_> = groups.iter().enumerate().map(|(n, group)| {
            let cx = structure::Context { functions: cx.functions, resumable: cx.resumable, across: cx.across, regs: cx.regs, wrapped: cx.wrapped };
            s.spawn(move || {
                let mut stats = structure::Stats::default();
                let src = source(group, &cx, &mut stats);
                (n, src, stats)
            })
        }).collect();
        handles.into_iter().map(|h| h.join().expect("lifting thread panicked")).collect()
    });
    write_game(out, groups.len(), modules, &functions)?;
    // The launcher judges a player's files by the same lists, so they are also kept in the crate it shares.
    for m in modules {
        let path = crates().join("pe/src").join(format!("{}.txt", m.file));
        let text = m.needs.to_string();
        if path.is_file() && std::fs::read(&path)? != text.as_bytes() {
            std::fs::write(&path, text)?;
            println!("NEW {}: build the launcher again too", path.display());
        }
    }
    for &f in &wrapped { println!("wrapped {f:08x}: {}", regs.contract(f)); }
    let mut total = structure::Stats::default();
    let mut bytes = 0;
    for (n, src, st) in results {
        let dir = out.join(format!("code{n:03}"));
        std::fs::create_dir_all(dir.join("src"))?;
        bytes += src.len();
        write_if_changed(&dir.join("Cargo.toml"), &code_manifest(n))?;
        write_if_changed(&dir.join("src/lib.rs"), &src)?;
        total.functions += st.functions;
        total.dispatch_form += st.dispatch_form;
        total.instructions += st.instructions;
        for (k, v) in st.unsupported { *total.unsupported.entry(k).or_default() += v; }
        total.unsupported_at.extend(st.unsupported_at);
        total.calls_to_unknown.extend(st.calls_to_unknown);
    }
    let missing: u32 = total.unsupported.values().sum();
    println!("functions {}  instructions {}  source {:.1} MB  in {:.1}s", total.functions, total.instructions, bytes as f64 / 1e6, started.elapsed().as_secs_f32());
    println!("dispatch-form functions {}", total.dispatch_form);
    println!("unsupported {missing} ({:.4}%): {:?}", missing as f64 * 100.0 / total.instructions as f64, total.unsupported);
    // Data that was taken for code ends up here too, so tell the two apart:
    // real functions are known to Ghidra or called by ones that are.
    let real = real_functions(modules, &functions);
    total.unsupported_at.retain(|(_, f)| real.contains(f));
    println!("of these in real functions: {}", total.unsupported_at.len());
    for (at, f) in &total.unsupported_at {
        let m = modules.iter().find(|m| m.program.functions.contains_key(f)).expect("every function is in a module");
        println!("  {at:08x} {} in {} ({f:08x})", discover::decode(&m.image, *at).map_or_else(String::new, |i| i.to_string()), m.names.get(f).map_or("-", String::as_str));
    }
    println!("functions that take flags from their caller: {}, that leave flags for it: {}", across.into.len(), across.out.len());
    println!("calls to unknown code: {:x?}", total.calls_to_unknown);
    let odd: Vec<String> = regs::Across::odd(&functions, &pointed).into_iter().filter(|s| u32::from_str_radix(&s[..8], 16).is_ok_and(|f| real.contains(&f))).collect();
    println!("registers outside the calling conventions: {} places in real functions", odd.len());
    for o in odd { println!("  {o}"); }
    Ok(())
}

/// Functions whose address is written anywhere in the files. All others are
/// only ever called directly, so all their callers are known.
fn pointed(modules: &[Module], functions: &BTreeMap<u32, discover::Function>) -> std::collections::BTreeSet<u32> {
    let mut out = std::collections::BTreeSet::new();
    let known: std::collections::HashSet<u32> = functions.keys().copied().collect();
    let (low, high) = (*functions.keys().next().expect("functions"), *functions.keys().last().expect("functions"));
    for m in modules {
        for w in m.image.mapped.windows(4) {
            let v = u32::from_le_bytes(w.try_into().expect("four bytes"));
            if v >= low && v <= high && known.contains(&v) { out.insert(v); }
        }
        out.extend(m.image.exports.iter().map(|e| e.va));
        out.extend(m.resume.keys());
        out.extend([m.image.entry_va, entry_point(&m.image)]);
    }
    out
}

fn write_if_changed(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    std::fs::write(path, text)
}

/// Writes test cases: real instructions from the game, several of each form.
/// Memory operands are redirected to the test's buffer at [esi].
fn conformance(modules: &[Module], out: &str, each: usize, sequences: usize) -> Result<(), Failure> {
    use iced_x86::*;
    use std::collections::{HashMap, HashSet};
    use std::fmt::Write;
    let functions = || modules.iter().flat_map(|m| m.program.functions.values());
    let mut taken: HashMap<String, usize> = HashMap::new();
    let mut seen: HashSet<Vec<u8>> = HashSet::new();
    let (mut funcs, mut table) = (String::new(), String::new());
    let mut n = 0;
    for i in functions().flat_map(|f| f.blocks.values()).flat_map(|b| &b.code) {
        if i.flow_control() != FlowControl::Next || i.segment_prefix() != Register::None || i.is_privileged() { continue; }
        use Mnemonic::*;
        if matches!(i.mnemonic(), Rdtsc | Cpuid | Ldmxcsr | Stmxcsr | Pushfd | Popfd | Std | Leave | Enter | Fnstenv | Fldenv | Fnsave | Frstor | Fldcw | Popad | Emms | Xlatb) { continue; }
        let mut t = *i;
        let memory = (0..i.op_count()).any(|o| i.op_kind(o) == OpKind::Memory);
        if memory && matches!(i.mnemonic(), Bt | Bts | Btr | Btc) && i.op1_kind() == OpKind::Register { continue; }
        if memory && i.mnemonic() != Lea {
            t.set_memory_base(Register::ESI);
            t.set_memory_index(Register::None);
            t.set_memory_index_scale(1);
            t.set_memory_displ_size(1);
            t.set_memory_displacement64(16);
        }
        // Writing esi/esp moves the buffer only after the access: still valid.
        let shape: String = (0..i.op_count()).map(|o| match i.op_kind(o) {
            OpKind::Register => { let r = i.op_register(o); if r.is_gpr8() && matches!(r, Register::AH | Register::BH | Register::CH | Register::DH) { "h" } else { "r" } }
            OpKind::Memory => "m",
            _ => "i",
        }).collect();
        let same = i.op_count() == 2 && i.op0_kind() == OpKind::Register && i.op1_kind() == OpKind::Register && i.op0_register() == i.op1_register();
        let rep = if i.has_repne_prefix() { "repne" } else if i.has_rep_prefix() { "rep" } else { "" };
        let name = format!("{:?}/{shape}{}{rep}", i.code(), if same { "=" } else { "" });
        let slot = taken.entry(name.clone()).or_default();
        if *slot >= each { continue; }
        let mut enc = Encoder::new(32);
        if enc.encode(&t, 0).is_err() { continue; }
        let bytes = enc.take_buffer();
        if !seen.insert(bytes.clone()) { continue; }
        let t = Decoder::with_ip(32, &bytes, 0, DecoderOptions::NONE).decode();
        let flags = t.rflags_modified() & !t.rflags_undefined() & flags::ALL;
        // iced numbers flags its own way; the test wants EFLAGS positions.
        let hardware = [(flags::CF, 1), (flags::PF, 4), (flags::ZF, 0x40), (flags::SF, 0x80), (flags::OF, 0x800)].iter().filter(|(f, _)| flags & f != 0).map(|(_, b)| b).sum::<u32>();
        let mut body = String::new();
        if !emit::instruction(&t, flags, &mut body) { continue; }
        *slot += 1;
        let regs: Vec<Register> = (0..t.op_count()).filter(|&o| t.op_kind(o) == OpKind::Register).map(|o| t.op_register(o)).collect();
        let lower = format!("{:?}", t.mnemonic()).to_lowercase();
        let kind = if regs.iter().any(|r| r.is_mm()) { 'm' }
            else if lower.starts_with('f') { 'x' }
            else if regs.iter().any(|r| r.is_xmm()) || lower.starts_with("cvt") {
                if lower.starts_with('p') || lower.contains("dq") { 'i' } else if lower.contains("sd") || lower.contains("pd") { 'd' } else { 'f' }
            } else { 'i' };
        let by_cl = matches!(t.mnemonic(), Shl | Sal | Shr | Sar | Rol | Ror | Rcl | Rcr) && t.op1_kind() == OpKind::Register || matches!(t.mnemonic(), Shld | Shrd) && t.op2_kind() == OpKind::Register;
        let divides = if matches!(t.mnemonic(), Div | Idiv) { if t.op0_kind() == OpKind::Memory { t.memory_size().size() * 8 } else { t.op0_register().size() * 8 } } else { 0 };
        if divides != 0 && regs.iter().any(|r| matches!(r.full_register32(), Register::EAX | Register::EDX | Register::ESP | Register::ESI)) { continue; }
        let deep = regs.iter().any(|r| r.is_st() && r.number() >= 6);
        let fcc = matches!(t.mnemonic(), Fcom | Fcomp | Fcompp | Fucom | Fucomp | Fucompp | Ftst | Ficom | Ficomp | Fxam | Fprem | Fprem1);
        let used = regs::mentioned(&structure::words(&body));
        let _ = writeln!(funcs, "unsafe fn t{n}(c: &mut Cpu, fl: &mut Flags) {{ let Flags {{ mut cf, mut pf, mut zf, mut sf, mut of }} = *fl; {}{body} {}*fl = Flags {{ cf, pf, zf, sf, of }}; }}", regs::declare(used, used), regs::store(used));
        let _ = writeln!(table, "Case {{ name: {name:?}, code: &{bytes:?}, run: t{n}, flags: {hardware:#x}, kind: {kind:?}, shift_by_cl: {by_cl}, divides: {divides}, fcc: {fcc}, base: 6, deep: {deep} }},");
        n += 1;
    }
    // Runs of consecutive instructions, to catch mistakes that only appear in
    // combination: flag liveness, and what the compiler does across statements.
    let singles = n;
    let mut pool: Vec<&Instruction> = Vec::new();
    let mut windows: Vec<Vec<Instruction>> = Vec::new();
    for b in functions().flat_map(|f| f.blocks.values()) {
        pool.clear();
        for i in &b.code {
            use Mnemonic::*;
            let fine = i.flow_control() == FlowControl::Next && i.segment_prefix() == Register::None && !i.is_privileged() && !i.is_string_instruction() && !i.has_lock_prefix()
                && !matches!(i.mnemonic(), Rdtsc | Cpuid | Ldmxcsr | Stmxcsr | Pushfd | Popfd | Std | Leave | Enter | Fnstenv | Fldenv | Fnsave | Frstor | Fldcw | Pushad | Popad | Emms | Xlatb | Div | Idiv | Lahf | Sahf | F2xm1 | Fptan | Fsincos | Fninit | Rcpss | Rsqrtss | Push | Pop | Xchg)
                && !(matches!(i.mnemonic(), Shl | Sal | Shr | Sar | Rol | Ror | Rcl | Rcr | Shld | Shrd) && i.op_kind(i.op_count() - 1) == OpKind::Register)
                && !(0..i.op_count()).any(|o| i.op_kind(o) == OpKind::Register && (i.op_register(o).is_mm() || i.op_register(o).full_register32() == Register::ESP));
            if fine { pool.push(i); }
            if !fine || pool.len() == 14 {
                if pool.len() >= 4 { windows.push(pool.iter().map(|i| **i).collect()); }
                pool.clear();
            }
        }
        if pool.len() >= 4 { windows.push(pool.iter().map(|i| **i).collect()); }
    }
    let step = (windows.len() / sequences).max(1);
    for w in windows.iter().step_by(step) {
        // The buffer register must keep its value throughout.
        let mut info = InstructionInfoFactory::new();
        let mut changed: HashSet<Register> = HashSet::new();
        for i in w {
            for r in info.info(i).used_registers() {
                if !matches!(r.access(), OpAccess::Read | OpAccess::CondRead | OpAccess::None | OpAccess::NoMemAccess) { changed.insert(r.register().full_register32()); }
            }
        }
        let Some((base, number)) = [(Register::ESI, 6), (Register::EDI, 7), (Register::EBX, 3), (Register::EBP, 5)].into_iter().find(|(r, _)| !changed.contains(r)) else { continue };
        let mut depth = 6i32;
        let mut code = Vec::new();
        let mut list = Vec::new();
        let mut good = true;
        for i in w {
            let mut t = *i;
            if (0..i.op_count()).any(|o| i.op_kind(o) == OpKind::Memory) && i.mnemonic() != Mnemonic::Lea {
                t.set_memory_base(base);
                t.set_memory_index(Register::None);
                t.set_memory_index_scale(1);
                t.set_memory_displ_size(1);
                t.set_memory_displacement64((i.memory_displacement32() & 0x70) as u64);
            }
            for o in 0..i.op_count() {
                if i.op_kind(o) == OpKind::Register && i.op_register(o).is_st() { good &= (i.op_register(o).number() as i32) < depth; }
            }
            depth += i.fpu_stack_increment_info().increment() * -1;
            good &= (1..=8).contains(&depth);
            let mut enc = Encoder::new(32);
            good &= enc.encode(&t, code.len() as u64).is_ok();
            let bytes = enc.take_buffer();
            list.push(Decoder::with_ip(32, &bytes, code.len() as u64, DecoderOptions::NONE).decode());
            code.extend(bytes);
        }
        if !good || code.len() > 200 || !seen.insert(code.clone()) { continue; }
        let mut defined = 0;
        for t in &list { defined = (defined & !t.rflags_modified()) | (t.rflags_modified() & !t.rflags_undefined()); }
        let mut live = defined & flags::ALL;
        let hardware = [(flags::CF, 1), (flags::PF, 4), (flags::ZF, 0x40), (flags::SF, 0x80), (flags::OF, 0x800)].iter().filter(|(f, _)| live & f != 0).map(|(_, b)| b).sum::<u32>();
        let mut after = vec![0; list.len()];
        for (k, t) in list.iter().enumerate().rev() {
            after[k] = live;
            live = (live & !t.rflags_modified()) | (t.rflags_read() & flags::ALL);
        }
        let mut body = String::new();
        if !list.iter().zip(&after).all(|(t, &l)| emit::instruction(t, l, &mut body)) { continue; }
        let name = format!("sequence at {:#x}", w[0].ip32());
        let used = regs::mentioned(&structure::words(&body));
        let _ = writeln!(funcs, "unsafe fn t{n}(c: &mut Cpu, fl: &mut Flags) {{ let Flags {{ mut cf, mut pf, mut zf, mut sf, mut of }} = *fl; {}{body} {}*fl = Flags {{ cf, pf, zf, sf, of }}; }}", regs::declare(used, used), regs::store(used));
        let _ = writeln!(table, "Case {{ name: {name:?}, code: &{code:?}, run: t{n}, flags: {hardware:#x}, kind: 'q', shift_by_cl: false, divides: 0, fcc: false, base: {number}, deep: false }},");
        n += 1;
    }
    println!("{} sequences", n - singles);
    let path = std::path::Path::new(out).join("conformance.rs");
    write_if_changed(&path, &format!("{funcs}\npub static CASES: &[Case] = &[\n{table}];\n"))?;
    println!("{n} cases covering {} instruction forms", taken.len());
    Ok(())
}

/// Writes the workspace and the crate that links all generated code together.
fn write_game(out: &std::path::Path, parts: usize, modules: &[Module], functions: &BTreeMap<u32, discover::Function>) -> std::io::Result<()> {
    use std::fmt::Write;
    let crates = crates().to_string_lossy().replace('\\', "/");
    write_if_changed(&out.join("Cargo.toml"), &format!("[workspace]\nresolver = \"3\"\nmembers = [\"code*\", \"game\"]\n\n[workspace.dependencies]\nconquest-cpu = {{ path = \"{crates}/cpu\" }}\nconquest-link = {{ path = \"{crates}/link\" }}\nconquest-runtime = {{ path = \"{crates}/runtime\" }}\nconquest-mods = {{ path = \"{crates}/mods\" }}\n\n[profile.release]\nopt-level = 1\npanic = \"abort\"\ncodegen-units = 4\n"))?;
    // Parts of an earlier, larger translation.
    for n in parts.. {
        if std::fs::remove_dir_all(out.join(format!("code{n:03}"))).is_err() { break; }
    }
    let dir = out.join("game");
    std::fs::create_dir_all(dir.join("src"))?;
    // The port's version: Windows shows it among the program's properties.
    let mut manifest = String::from(concat!("[package]\nname = \"conquest\"\nversion = \"", env!("CARGO_PKG_VERSION"), "\"\nedition = \"2024\"\npublish = false\n\n[features]\ntrace = [\"conquest-runtime/trace\"]\n\n[dependencies]\nconquest-cpu.workspace = true\nconquest-runtime.workspace = true\n"));
    let mut src = String::from("// Generated. Links every recompiled function into one program.\n#![allow(warnings)]\nuse conquest_cpu::*;\nuse conquest_runtime::{Module, Program};\n");
    // The port's changes only fit the game itself, not the test programs.
    let mods = !modules[0].changes.wrapped.is_empty() || !modules[0].changes.patches.is_empty();
    if mods {
        manifest.push_str("conquest-mods.workspace = true\n");
        // No console window beside the game; the log goes to a file as well.
        src = src.replacen("#![allow(warnings)]\n", "#![allow(warnings)]\n#![windows_subsystem = \"windows\"]\n", 1);
    }
    for n in 0..parts {
        let _ = writeln!(manifest, "code{n:03} = {{ path = \"../code{n:03}\" }}");
        let _ = writeln!(src, "use code{n:03} as _;");
    }
    let list: Vec<u32> = functions.keys().copied().collect();
    src.push_str("unsafe extern \"Rust\" {\n");
    for f in &list {
        let _ = writeln!(src, "fn f_{f:08x}(c: &mut Cpu);");
    }
    let _ = writeln!(src, "}}\nstatic TABLE: [(u32, GuestFn); {}] = [", list.len());
    for f in &list {
        let _ = writeln!(src, "({f:#x}, f_{f:08x}),");
    }
    let _ = writeln!(src, "];\nstatic PROGRAM: Program = Program {{\ntable: &TABLE,\nentry: {:#x},\nbuild: env!(\"CONQUEST_BUILD\"),", entry_point(&modules[0].image));
    let mut resume: Vec<(u32, u32)> = modules.iter().flat_map(|m| &m.resume).flat_map(|(&a, o)| o.iter().map(move |&f| (a, f))).collect();
    resume.sort_unstable();
    let _ = writeln!(src, "resume: &{resume:#x?},\nmodules: &[");
    for m in modules {
        let list = format!("{}.txt", m.file);
        write_if_changed(&dir.join("src").join(&list), &m.needs.to_string())?;
        let _ = writeln!(src, "Module {{ file: {:?}, base: {:#x}, needs: include_str!({list:?}), tables: &[", m.file, m.image.base);
        let found = tables::find(m);
        let lists = tables::lists(m, &tables::likely(m, real_functions(std::slice::from_ref(m), &m.program.functions)));
        println!("{}: {} tables between the code, {} bytes; {} lists for Windows, {} bytes; places in the code named in other ways: {}", m.file, found.known.values().filter(|n| **n > 0).count(), found.known.values().sum::<u32>(), lists.len(), lists.iter().map(|l| l.1).sum::<u32>(), found.odd.len());
        for (at, n) in found.known.into_iter().filter(|t| t.1 > 0).chain(lists) {
            let _ = writeln!(src, "({at:#x}, &{:?}),", m.image.bytes(at, n as usize).expect("checked when it was found"));
        }
        src.push_str("] },\n");
    }
    let _ = writeln!(src, "],\nprepare: {},\nready: {},\nframe: {} }};", if mods { "conquest_mods::prepare" } else { "|| {}" }, if mods { "conquest_mods::ready" } else { "|| {}" }, if mods { "conquest_mods::frame" } else { "|| {}" });
    // See game_build.rs. The header page before the room is this program's own.
    let (base, room) = (modules[0].image.base, (modules[0].image.mapped.len() as u32).next_multiple_of(0x1000) - 0x1000);
    let _ = writeln!(src, "core::arch::global_asm!(\".section .room,\\\"bw\\\"\", \".globl _game_room\", \"_game_room:\", \".zero {room:#x}\");\nunsafe extern \"C\" {{ static game_room: u8; }}\n#[used]\nstatic ROOM: unsafe extern \"C\" fn() -> *const u8 = room;\nunsafe extern \"C\" fn room() -> *const u8 {{ &raw const game_room }}");
    src.push_str("fn main() { conquest_runtime::run(&PROGRAM) }\n");
    // In laptops with two graphics chips the drivers of Nvidia and AMD look for these
    // names in the program, and then give it the strong one.
    let strong = if mods { ["NvOptimusEnablement", "AmdPowerXpressRequestHighPerformance"].as_slice() } else { &[] };
    for name in strong { let _ = writeln!(src, "#[used]\n#[unsafe(no_mangle)]\npub static {name}: u32 = 1;"); }
    let exports: String = strong.iter().map(|name| format!(", \"/EXPORT:{name},DATA\"")).collect();
    write_if_changed(&dir.join("Cargo.toml"), &manifest)?;
    write_if_changed(&dir.join("src/main.rs"), &src)?;
    write_if_changed(&dir.join("resource.rs"), include_str!("resource.rs"))?;
    write_if_changed(&dir.join("build.rs"), &include_str!("game_build.rs").replace("@crates@", &crates).replace("@base@", &format!("{base:#x}")).replace(", \"@exports@\"", &exports))
}

/// Entry points the running game asked for but discovery had not found.
fn extra_entries(path: &std::path::Path) -> Vec<u32> {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    text.lines().filter_map(|l| u32::from_str_radix(l.trim(), 16).ok()).collect()
}

/// Lists places where flags cross from one function to another.
fn flag_report(m: &Module) {
    let across = flags::Across::find(&m.program.functions);
    let mut callers: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for f in m.program.functions.values() {
        for b in f.blocks.values() {
            for i in &b.code {
                if i.mnemonic() == iced_x86::Mnemonic::Call && i.op0_kind() == iced_x86::OpKind::NearBranch32 {
                    callers.entry(i.near_branch32()).or_default().push(format!("call at {:x}", i.ip32()));
                }
            }
            if let discover::End::TailCall(t) = b.end {
                callers.entry(t).or_default().push(format!("jump at {:x} in {:x}", b.code.last().map_or(b.start, |i| i.ip32()), f.entry));
            }
        }
    }
    for f in m.program.functions.values() {
        let live = flags::analyse(f, &across, false);
        if live.at_entry != 0 {
            if let Some(c) = callers.get(&f.entry) { println!("{:08x} needs flags {:x} from: {}", f.entry, live.at_entry, c.join(", ")); }
        }
        for at in live.across_calls { println!("{:08x} reads flags left by the call at {at:08x}", f.entry); }
    }
}

/// Prints the original instructions of the function containing an address.
fn disassemble(image: &Image, at: u32, count: usize) {
    use iced_x86::{Formatter, IntelFormatter};
    let mut f = IntelFormatter::new();
    let mut va = at;
    for _ in 0..count {
        let Some(i) = discover::decode(image, va) else { println!("{va:08x}  (not code)"); break };
        let mut s = String::new();
        f.format(&i, &mut s);
        println!("{va:08x}  {s}");
        va = i.next_ip32();
    }
}

/// Lists instructions that mention an address, with their function.
fn xref(image: &Image, ghidra: &str, target: u32) -> Result<(), Failure> {
    let program = discover::run(image, &load_seeds(image, ghidra)?);
    for f in program.functions.values() {
        for i in f.blocks.values().flat_map(|b| &b.code) {
            let near = (0..i.op_count()).any(|o| matches!(i.op_kind(o), iced_x86::OpKind::NearBranch32) && i.near_branch32() == target);
            let imm = (0..i.op_count()).any(|o| matches!(i.op_kind(o), iced_x86::OpKind::Immediate32) && i.immediate32() == target);
            if near || imm || i.memory_displacement32() == target {
                println!("{:08x} in {:08x}: {i}", i.ip32(), f.entry);
            }
        }
    }
    Ok(())
}
