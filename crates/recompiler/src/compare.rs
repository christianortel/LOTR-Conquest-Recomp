//! Writes what ../../../compare needs: every function with its direct calls
//! going through `via`, and a table of what the translator believes about it.
//!
//! The second half follows the stack through every function. It finds how many
//! bytes each function and each call through a pointer takes off the stack, and
//! the few functions that leave a caller's stack or frame changed.

use crate::discover::{End, Function};
use crate::flags::{self, direct_call, successors};
use crate::{Failure, Module, regs, structure, write_if_changed};
use iced_x86::{FlowControl, Instruction, InstructionInfoFactory, Mnemonic, OpAccess, OpKind, Register};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub fn export(modules: &[Module], out: &Path, parts: usize) -> Result<(), Failure> {
    let started = std::time::Instant::now();
    let functions = crate::all_functions(modules);
    let wrapped: BTreeSet<u32> = modules.iter().flat_map(|m| &m.changes.wrapped).copied().collect();
    if let Some(f) = wrapped.iter().find(|f| !functions.contains_key(f)) { return Err(format!("cannot wrap {f:08x}: it is not a function").into()); }
    let resumable: BTreeSet<u32> = modules.iter().flat_map(|m| m.resume.values()).flatten().copied().collect();
    let across = flags::Across::find(&functions);
    let pointed = crate::pointed(modules, &functions);
    let regs = regs::Across::find(&functions, &pointed);
    let real = crate::real_functions(modules, &functions);
    let groups = crate::shares(&functions, parts);

    let none = BTreeSet::new();
    let results: Vec<Result<(String, usize), String>> = std::thread::scope(|s| {
        let jobs: Vec<_> = groups.iter().map(|group| {
            let (functions, across, regs, none, wrapped) = (&functions, &across, &regs, &none, &wrapped);
            s.spawn(move || {
                // Without `resumable` and `wrapped` each function has its plain form.
                let cx = structure::Context { functions, resumable: none, across, regs, wrapped: none };
                through_via(&crate::source(group, &cx, &mut structure::Stats::default()), wrapped)
            })
        }).collect();
        jobs.into_iter().map(|j| j.join().expect("lifting thread panicked")).collect()
    });
    let mut calls = 0;
    for (n, r) in results.into_iter().enumerate() {
        let (src, count) = r?;
        calls += count;
        let dir = out.join(format!("code{n:03}"));
        std::fs::create_dir_all(dir.join("src"))?;
        write_if_changed(&dir.join("Cargo.toml"), &crate::code_manifest(n))?;
        write_if_changed(&dir.join("src/lib.rs"), &src)?;
    }
    write_program(out, groups.len(), &functions, &wrapped)?;
    for (n, m) in modules.iter().enumerate() {
        // With the patches: `Module::load` has applied them.
        let path = out.join(format!("image-{n}.bin"));
        if !std::fs::read(&path).is_ok_and(|old| old == m.image.mapped) { std::fs::write(path, &m.image.mapped)?; }
    }
    // `run` loads every image it finds.
    for n in modules.len().. {
        if std::fs::remove_file(out.join(format!("image-{n}.bin"))).is_err() { break; }
    }
    println!("{} functions, {calls} direct calls through via, in {:.1}s", functions.len(), started.elapsed().as_secs_f32());

    let names: HashMap<u32, &str> = modules.iter().flat_map(|m| &m.names).map(|(&a, n)| (a, n.as_str())).collect();
    let never = never_return(&functions, &names);
    let imports: HashMap<u32, Option<i32>> = modules.iter().flat_map(|m| &m.image.imports).map(|i| (i.iat_va, import_pops(&i.symbol.to_string()))).collect();
    let mut stacks = Stacks { functions: &functions, names, imports: &imports, never: &never, real: &real, facts: HashMap::new(), pops: HashMap::new(), guessed: HashSet::new(), varying: HashSet::new(), imported: HashMap::new(), last: HashMap::new(), odd: Vec::new() };
    stacks.solve();
    let must_run = stacks.must_run(&regs);
    stacks.report(&must_run, &real, &pointed);

    let hardware = |f: u32| [(flags::CF, 1), (flags::PF, 4), (flags::ZF, 0x40), (flags::SF, 0x80), (flags::OF, 0x800)].iter().filter(|(b, _)| f & b != 0).map(|(_, b)| b).sum::<u32>();
    let mut table = String::new();
    let mut known = 0;
    for (n, m) in modules.iter().enumerate() {
        for (&va, f) in &m.program.functions {
            let [into, writes, wanted] = regs.sets(va);
            let _ = write!(table, "{va:08x}\t{n}\t{into:06x}\t{writes:06x}\t{wanted:06x}\t{:x}\t{:x}\t", hardware((&across).into(va)), hardware(across.out(va)));
            match stacks.pops_of(va) {
                Some(p) => { known += 1; let _ = write!(table, "{p}\t"); }
                None => table.push_str("?\t"),
            }
            let patched = m.changes.patches.iter().any(|(at, old, _)| f.blocks.values().any(|b| b.start < at + old.len() as u32 && end_of(b) > *at));
            let gone = never.contains(&va) || stacks.facts.get(&va).is_some_and(|x| x.gone);
            let traits: String = [
                ('R', real.contains(&va)), ('P', pointed.contains(&va)), ('N', gone), ('X', resumable.contains(&va)),
                ('W', wrapped.contains(&va) || patched), ('D', must_run.contains_key(&va)),
            ].iter().filter(|t| t.1).map(|t| t.0).collect();
            let name = m.names.get(&va).map_or("-", String::as_str).replace(['\t', '\n', '\r'], " ");
            let blocks: Vec<String> = f.blocks.values().map(|b| format!("{:x}-{:x}", b.start, end_of(b))).collect();
            let mut tails = Vec::new();
            let mut tables = Vec::new();
            for b in f.blocks.values() {
                let at = b.code.last().map_or(b.start, |i| i.ip32());
                match &b.end {
                    End::TailCall(t) => tails.push(format!("{at:x}>{t:x}")),
                    End::TailIndirect => tails.push(format!("{at:x}>?")),
                    End::Switch(ts, _) => tables.push(format!("{at:x}:{:x}", ts.len())),
                    _ => {}
                }
            }
            let _ = writeln!(table, "{}\t{name}\t{}\t{}\t{}", if traits.is_empty() { "-" } else { &traits }, blocks.join(","), tails.join(","), tables.join(","));
        }
    }
    write_if_changed(&out.join("functions.tsv"), &table)?;
    write_if_changed(&out.join("calls.tsv"), &stacks.calls())?;
    println!("functions.tsv: {} lines, pops known for {known}; done in {:.1}s", functions.len(), started.elapsed().as_secs_f32());
    Ok(())
}

fn end_of(b: &crate::discover::Block) -> u32 { b.code.last().map_or(b.start, |i| i.next_ip32()) }

/// Rewrites `f_XXXXXXXX(c)` to `via(c, 0xXXXXXXXX, f_XXXXXXXX)`, whatever stands
/// around it, and calls wrapped functions `o_`. Returns the number of calls.
fn through_via(src: &str, wrapped: &BTreeSet<u32>) -> Result<(String, usize), String> {
    let mut out = String::with_capacity(src.len() * 5 / 4);
    let (mut rest, mut calls, mut others) = (src, 0, 0);
    while let Some(at) = rest.find("f_") {
        let (before, here) = rest.split_at(at);
        out.push_str(before);
        let digits = here.get(2..10).filter(|d| d.bytes().all(|b| b.is_ascii_hexdigit()));
        let whole = !out.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_') && !here[2..].get(8..9).is_some_and(|c| c.as_bytes()[0].is_ascii_alphanumeric() || c == "_");
        let Some((digits, va)) = digits.filter(|_| whole).and_then(|d| Some((d, u32::from_str_radix(d, 16).ok()?))) else {
            out.push_str("f_");
            rest = &here[2..];
            continue;
        };
        let kind = if wrapped.contains(&va) { 'o' } else { 'f' };
        rest = &here[10..];
        if let Some(after) = rest.strip_prefix("(c)") {
            let _ = write!(out, "via(c, 0x{digits}, {kind}_{digits})");
            rest = after;
            calls += 1;
        } else if rest.starts_with("(c: &mut Cpu)") && out.ends_with("fn ") {
            let _ = write!(out, "{kind}_{digits}");
            others += 1;
        } else {
            return Err(format!("a function is used in an unexpected way: {}", &here[..here.len().min(60)]));
        }
    }
    out.push_str(rest);
    // Nothing may be left that calls a function by its name.
    let mentions = |p: &str| out.match_indices(p).filter(|&(at, _)| out[at + 2..].bytes().take_while(u8::is_ascii_hexdigit).count() == 8 && !out[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_')).count();
    if mentions("f_") + mentions("o_") != calls + others || out.matches("via(c, 0x").count() != calls || out.contains("resumable(") {
        return Err("a direct call was not rewritten".into());
    }
    Ok((out, calls))
}

/// The workspace and the program: one table of all functions, handed to `run`.
fn write_program(out: &Path, parts: usize, functions: &BTreeMap<u32, Function>, wrapped: &BTreeSet<u32>) -> std::io::Result<()> {
    let root = crate::crates().parent().expect("crates/ is in the port's folder").to_string_lossy().replace('\\', "/");
    std::fs::create_dir_all(out)?;
    // Cargo would look for the settings of the crates in compare/ in the
    // workspace above it, so each gets a manifest here that points to its source.
    let own = std::fs::read_to_string(format!("{root}/compare/Cargo.toml"))?.replace("\r\n", "\n");
    let settings = own.split_inclusive("\n\n").filter(|s| s.starts_with("[workspace.")).collect::<String>().replace("\"../", &format!("\"{root}/"));
    let mut manifest = format!("[workspace]\nresolver = \"3\"\nmembers = [\"code*\", \"compare\"]\n\n{}\nrun = {{ path = \"run\" }}\n\n# As the game is built, except for the interpreter.\n[profile.release]\nopt-level = 1\npanic = \"abort\"\ncodegen-units = 4\n", settings.trim_end());
    for part in ["base", "int", "x87", "simd", "run"] {
        let text = std::fs::read_to_string(format!("{root}/compare/{part}/Cargo.toml"))?;
        std::fs::create_dir_all(out.join(part))?;
        write_if_changed(&out.join(part).join("Cargo.toml"), &format!("{}\n\n[lib]\npath = \"{root}/compare/{part}/src/lib.rs\"\n", text.trim_end()))?;
        let _ = write!(manifest, "[profile.release.package.{part}]\nopt-level = 3\n");
    }
    manifest.push_str("[profile.release.package.iced-x86]\nopt-level = 3\n");
    write_if_changed(&out.join("Cargo.toml"), &manifest)?;
    // Parts of an earlier, larger translation.
    for n in parts.. {
        if std::fs::remove_dir_all(out.join(format!("code{n:03}"))).is_err() { break; }
    }
    let dir = out.join("compare");
    std::fs::create_dir_all(dir.join("src"))?;
    let mut manifest = String::from("[package]\nname = \"compare\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n\n[dependencies]\nconquest-cpu.workspace = true\nrun.workspace = true\n");
    let mut src = String::from("// Generated. Links every recompiled function into the comparison.\n#![allow(warnings)]\nuse conquest_cpu::*;\n");
    for n in 0..parts {
        let _ = writeln!(manifest, "code{n:03} = {{ path = \"../code{n:03}\" }}");
        let _ = writeln!(src, "use code{n:03} as _;");
    }
    let name = |f: &u32| format!("{}_{f:08x}", if wrapped.contains(f) { "o" } else { "f" });
    src.push_str("unsafe extern \"Rust\" {\n");
    for f in functions.keys() { let _ = writeln!(src, "fn {}(c: &mut Cpu);", name(f)); }
    src.push_str("}\nstatic FUNCTIONS: &[(u32, GuestFn)] = &[\n");
    for f in functions.keys() { let _ = writeln!(src, "({f:#x}, {}),", name(f)); }
    src.push_str("];\nfn main() { run::main(FUNCTIONS) }\n");
    write_if_changed(&dir.join("Cargo.toml"), &manifest)?;
    write_if_changed(&dir.join("src/main.rs"), &src)?;
    // Linked away from the game's own range and from where rubbish used as an
    // address mostly points, for a console, and without memory above 2 GB, so
    // that every address there is certain to fault.
    write_if_changed(&dir.join("build.rs"), "fn main() {\n    for a in [\"/BASE:0x43000000\", \"/DYNAMICBASE:NO\", \"/FIXED\", \"/STACK:1048576\", \"/MANIFEST:EMBED\", \"/MANIFESTUAC:level='asInvoker' uiAccess='false'\"] {\n        println!(\"cargo:rustc-link-arg-bins={a}\");\n    }\n}\n")
}

/// Bytes an imported function takes, where its name tells or the callers are
/// too few to find out.
fn import_pops(symbol: &str) -> Option<i32> {
    match symbol {
        "GetCurrentProcess" | "GetCurrentThread" | "D3DPERF_EndEvent" => Some(0),
        "ExitThread" => Some(4),
        "TerminateProcess" => Some(8),
        "DuplicateHandle" => Some(28),
        _ => symbol.starts_with('_').then(|| symbol.rsplit_once('@')?.1.parse().ok()).flatten(),
    }
}

/// End the program or go on in another frame, though a way seems to lead back.
const GONE: [&str; 2] = ["__exit", "_EH4_TransferToHandler"];

/// Functions with no way to a `ret` that does not pass a call to another of
/// them, and those whose calls the translator treats as the end.
fn never_return(functions: &BTreeMap<u32, Function>, names: &HashMap<u32, &str>) -> HashSet<u32> {
    let mut callers: HashMap<u32, Vec<u32>> = HashMap::new();
    let mut ends = HashSet::new();
    for f in functions.values() {
        for b in f.blocks.values() {
            for t in b.code.iter().filter_map(direct_call).chain(if let End::TailCall(t) = b.end { Some(t) } else { None }) { callers.entry(t).or_default().push(f.entry); }
            if let (End::Stop, Some(t)) = (&b.end, b.code.last().and_then(direct_call)) { ends.insert(t); }
        }
    }
    let mut returns: HashSet<u32> = HashSet::new();
    let mut work: Vec<u32> = functions.keys().copied().collect();
    while let Some(e) = work.pop() {
        if returns.contains(&e) || names.get(&e).is_some_and(|n| GONE.contains(n)) { continue; }
        let f = &functions[&e];
        let passes = |t: u32| returns.contains(&t) || !functions.contains_key(&t);
        let (mut open, mut seen, mut found) = (vec![e], HashSet::from([e]), false);
        while let Some(b) = open.pop() {
            let b = &f.blocks[&b];
            if !b.code.iter().filter_map(direct_call).all(passes) { continue; }
            found |= match b.end { End::Return | End::TailIndirect => true, End::TailCall(t) => passes(t), _ => false };
            open.extend(successors(&b.end).into_iter().filter(|&s| seen.insert(s)));
        }
        if found {
            returns.insert(e);
            work.extend(callers.get(&e).into_iter().flatten());
        }
    }
    let wrong: Vec<String> = ends.iter().filter(|t| returns.contains(t)).map(|t| format!("{t:08x}")).collect();
    println!("never return: {}; the translator ends at calls to {}, of which these seem to return: {wrong:?}", functions.len() - returns.len(), ends.len());
    functions.keys().copied().filter(|f| !returns.contains(f) || ends.contains(f)).collect()
}

// ---- the stack ----

/// An unknown number of bytes taken off the stack.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
enum Var {
    /// By the call through a pointer at this address.
    Site(u32),
    /// By the imported function whose pointer is stored here.
    Import(u32),
    /// By this function, which ends in a jump through a pointer.
    Func(u32),
}

/// A number with multiples of unknown ones added.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord, Default, Debug)]
struct Sum { fixed: i32, vars: Vars }
type Vars = Arc<Vec<(Var, i32)>>;

impl Sum {
    fn number(fixed: i32) -> Sum { Sum { fixed, vars: Vars::default() } }
    fn one(v: Var) -> Sum { Sum { fixed: 0, vars: Arc::new(vec![(v, 1)]) } }
    fn plus(&self, n: i32) -> Sum { Sum { fixed: self.fixed.wrapping_add(n), vars: self.vars.clone() } }
    fn add(&self, o: &Sum, times: i32) -> Sum {
        let mut s = self.plus(o.fixed.wrapping_mul(times));
        for &(v, n) in o.vars.iter() {
            let vars = Arc::make_mut(&mut s.vars);
            match vars.binary_search_by_key(&v, |x| x.0) {
                Ok(at) => { vars[at].1 += n * times; if vars[at].1 == 0 { vars.remove(at); } }
                Err(at) => vars.insert(at, (v, n * times)),
            }
        }
        s
    }
}

/// Start of an address: a register's value on entry, or a new one made by the
/// instruction at this address (`and esp, -16`, or a call to `_alloca`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
enum Base { Entry(u8), Made(u32) }

/// What is known about a word.
#[derive(Clone, PartialEq, Debug)]
enum Word {
    Any,
    Number(u32),
    Address(Base, Sum),
    /// The pointer to an imported function that is stored here.
    Import(u32),
    /// The function's own return address.
    Back,
    /// Return address of an inlined call, the one before this address.
    Here(u32),
    /// Only in memory: something pushed that is no saved register.
    Pushed,
}

const ESP: usize = 4;
/// How often the opinion of a `real` function counts.
const REAL: usize = 1000;
/// ebx, ebp, esi, edi: functions leave these as they were.
const KEPT: [usize; 4] = [3, 5, 6, 7];

#[derive(Clone, PartialEq)]
struct State {
    r: [Word; 8],
    memory: BTreeMap<(Base, Vars, i32), Word>,
    /// Bytes pushed that look like arguments nobody has taken yet.
    args: i32,
    /// Still among the instructions that make the frame.
    fresh: bool,
}

impl State {
    fn start() -> State {
        let mut s = State { r: std::array::from_fn(|n| Word::Address(Base::Entry(n as u8), Sum::default())), memory: BTreeMap::new(), args: 0, fresh: true };
        s.memory.insert((Base::Entry(ESP as u8), Vars::default(), 0), Word::Back);
        s
    }
    fn read(&self, at: &Word) -> Word {
        match at {
            Word::Address(b, s) => self.memory.get(&(*b, s.vars.clone(), s.fixed)).filter(|w| **w != Word::Pushed).cloned().unwrap_or(Word::Any),
            _ => Word::Any,
        }
    }
    fn write(&mut self, at: &Word, size: i32, v: Word) {
        let Word::Address(b, s) = at else { return };
        for n in s.fixed.saturating_sub(3)..s.fixed.saturating_add(size.min(64)) { self.memory.remove(&(*b, s.vars.clone(), n)); }
        if size == 4 && v != Word::Any { self.memory.insert((*b, s.vars.clone(), s.fixed), v); }
    }
    fn push(&mut self, v: Word) {
        self.r[ESP] = moved(&self.r[ESP], -4);
        let at = self.r[ESP].clone();
        self.write(&at, 4, if v == Word::Any { Word::Pushed } else { v });
    }
    fn pop(&mut self) -> Word {
        let v = self.read(&self.r[ESP]);
        self.r[ESP] = moved(&self.r[ESP], 4);
        v
    }
    /// What two ways here have in common. A different stack pointer gives an
    /// equation, and the first way counts. Returns whether this changed.
    fn meet(&mut self, o: &State, equal: &mut Vec<Sum>) -> bool {
        let mut changed = false;
        for n in 0..8 {
            if self.r[n] == o.r[n] || self.r[n] == Word::Any { continue; }
            if let (Word::Address(a, x), Word::Address(b, y)) = (&self.r[n], &o.r[n]) {
                let d = x.add(y, -1);
                if a == b && n == ESP { equal.push(d); continue; }
            }
            self.r[n] = Word::Any;
            changed = true;
        }
        self.args = self.args.max(o.args);
        self.fresh &= o.fresh;
        self.memory.retain(|k, v| match o.memory.get(k) {
            Some(w) => { if w != v && *v != Word::Pushed { changed = true; *v = Word::Pushed; } true }
            None => { changed = true; false }
        });
        changed
    }
}

/// For the report: where a stack pointer or return address is.
impl std::fmt::Display for Word {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Word::Address(b, s) => {
                match b { Base::Entry(n) => write!(f, "{} on entry", regs::describe(1 << n))?, Base::Made(at) => write!(f, "the stack made at {at:08x}")? }
                write!(f, " {:+}{}", s.fixed, if s.vars.is_empty() { "" } else { " and an unknown number" })
            }
            Word::Number(n) => write!(f, "{n:x}"),
            Word::Import(at) => write!(f, "the import at {at:08x}"),
            Word::Back => write!(f, "the return address"),
            Word::Here(at) => write!(f, "{at:08x}"),
            Word::Any | Word::Pushed => write!(f, "something unknown"),
        }
    }
}

fn moved(w: &Word, n: i32) -> Word {
    match w {
        Word::Address(b, s) => Word::Address(*b, s.plus(n)),
        Word::Number(v) => Word::Number(v.wrapping_add_signed(n)),
        _ => Word::Any,
    }
}
fn plus(a: &Word, b: &Word, times: i32) -> Word {
    match (a, b) {
        (Word::Address(x, s), Word::Address(y, t)) if x == y && times == -1 => { let d = s.add(t, -1); if d.vars.is_empty() { Word::Number(d.fixed as u32) } else { Word::Any } }
        (_, Word::Number(n)) => moved(a, (*n as i32).wrapping_mul(times)),
        (Word::Number(n), _) if times == 1 => moved(b, *n as i32),
        _ => Word::Any,
    }
}

/// What the stack analysis found out about one function.
#[derive(Clone, PartialEq, Default, Debug)]
struct Fact {
    /// Bytes of arguments removed; None if not always the same or unclear.
    pops: Option<Sum>,
    /// Registers of `KEPT` that differ afterwards, as bits.
    changed: u32,
    /// Why the stack pointer is not where a caller expects it.
    odd: Option<String>,
    /// Ends in a jump to its return address.
    jumps_back: bool,
    /// Never comes back to its caller: goes on elsewhere with another stack.
    gone: bool,
}
impl Fact {
    fn plain(&self) -> bool { self.odd.is_none() && !self.jumps_back }
}

struct Stacks<'a> {
    functions: &'a BTreeMap<u32, Function>,
    names: HashMap<u32, &'a str>,
    /// Where pointers to imported functions are stored, with what these take if that is certain.
    imports: &'a HashMap<u32, Option<i32>>,
    never: &'a HashSet<u32>,
    /// The functions that are certainly no data and do not begin inside another one.
    real: &'a BTreeSet<u32>,
    facts: HashMap<u32, Fact>,
    pops: HashMap<Var, i32>,
    guessed: HashSet<Var>,
    /// Functions that end in a jump through a pointer and take a different
    /// number of bytes in different places, as the pointer is an argument.
    varying: HashSet<Var>,
    /// Calls through a register that reach an imported function, with the place of its pointer.
    imported: HashMap<u32, u32>,
    /// What each call through a pointer seems to take, where nothing better is known.
    last: HashMap<u32, i32>,
    odd: Vec<String>,
}

/// One way through a function, with everything learned on it.
struct Walk<'a> {
    all: &'a Stacks<'a>,
    /// Numbers found while following this function.
    pops: HashMap<Var, i32>,
    equal: Vec<Sum>,
    info: InstructionInfoFactory,
    open: Vec<u32>,
    jumps_back: bool,
    unclear: Option<String>,
    /// An inlined function did not come back to its caller.
    lost: bool,
    /// Its ways out take different numbers of bytes.
    mixed: bool,
    /// Unknown numbers met, with the call.
    met: BTreeMap<Var, u32>,
    /// What each call through a pointer or with an unknown number seems to take.
    guesses: HashMap<u32, i32>,
    imported: HashMap<u32, u32>,
    /// Bytes the instructions after the call being looked at take off again.
    cleanup: i32,
    /// The call being looked at is a jump that leaves the function.
    tail: bool,
}

impl<'a> Walk<'a> {
    fn value(&self, v: Var) -> Sum {
        match self.pops.get(&v).or_else(|| self.all.pops.get(&v)) {
            Some(&n) => Sum::number(n),
            None => Sum::one(v),
        }
    }
    /// What a function that takes `s` takes when called from `at`.
    fn resolve(&self, s: &Sum, at: u32) -> Sum {
        s.vars.iter().fold(Sum::number(s.fixed), |a, &(v, n)| a.add(&self.value(if self.all.varying.contains(&v) { Var::Site(at) } else { v }), n))
    }
    fn address(&self, s: &State, i: &Instruction) -> Word {
        if i.memory_segment() == Register::FS || i.memory_index() != Register::None && !matches!(s.r[number(i.memory_index())], Word::Number(_)) { return Word::Any; }
        let base = if i.memory_base() == Register::None { Word::Number(0) } else { s.r[number(i.memory_base())].clone() };
        let index = if i.memory_index() == Register::None { Word::Number(0) } else { s.r[number(i.memory_index())].clone() };
        moved(&plus(&base, &index, i.memory_index_scale() as i32), i.memory_displacement32() as i32)
    }
    fn operand(&self, s: &State, i: &Instruction, n: u32) -> Word {
        match i.op_kind(n) {
            OpKind::Register if i.op_register(n).is_gpr32() => s.r[number(i.op_register(n))].clone(),
            OpKind::Memory => match self.address(s, i) {
                Word::Number(at) if self.all.imports.contains_key(&at) => Word::Import(at),
                at if i.memory_size().size() == 4 => s.read(&at),
                _ => Word::Any,
            },
            OpKind::Immediate8 | OpKind::Immediate16 | OpKind::Immediate32 | OpKind::Immediate8to32 | OpKind::Immediate8to16 => Word::Number(i.immediate(n) as u32),
            _ => Word::Any,
        }
    }
    fn put(&self, s: &mut State, i: &Instruction, n: u32, v: Word) {
        match i.op_kind(n) {
            OpKind::Register if i.op_register(n).is_gpr32() => s.r[number(i.op_register(n))] = v,
            OpKind::Register if i.op_register(n).is_gpr() => s.r[number(i.op_register(n))] = Word::Any,
            // Numbers only matter as arguments, and those are pushed.
            OpKind::Memory => { let at = self.address(s, i); s.write(&at, i.memory_size().size() as i32, if let Word::Number(_) = v { Word::Any } else { v }); }
            _ => {}
        }
    }

    /// One instruction that is not a jump.
    fn step(&mut self, s: &mut State, i: &Instruction) {
        use Mnemonic::*;
        let both = i.op_count() == 2 && i.op0_kind() == OpKind::Register && i.op1_kind() == OpKind::Register && i.op0_register() == i.op1_register();
        let wide = i.op_count() == 0 || i.op0_kind() != OpKind::Register || i.op0_register().is_gpr32();
        match i.mnemonic() {
            Mov if wide => {
                let v = if i.op_kind(1) == OpKind::Register && !i.op1_register().is_gpr32() { Word::Any } else { self.operand(s, i, 1) };
                self.put(s, i, 0, v);
            }
            Lea if wide => { let v = self.address(s, i); self.put(s, i, 0, v); }
            Push => {
                let v = if i.op0_kind() == OpKind::Register && !i.op0_register().is_gpr32() { Word::Any } else { self.operand(s, i, 0) };
                if i.stack_pointer_increment() == -4 { s.push(v) } else { s.r[ESP] = moved(&s.r[ESP], i.stack_pointer_increment()); }
            }
            Pop => {
                // A saved register comes back: its place tells where the stack is
                // (but `__SEH_epilog4` throws a word away with its first `pop edi`,
                // and ebp may also have been pushed as the frame pointer).
                let frame = |n| n == 5 && matches!(s.r[5], Word::Address(Base::Entry(4) | Base::Made(_), _));
                let kept = if i.op0_kind() == OpKind::Register && i.op0_register().is_gpr32() { Some(number(i.op0_register())) } else { None }.filter(|n| KEPT.contains(n) && !frame(*n));
                if let (Some(n), Word::Address(b, at)) = (kept, &s.r[ESP]) {
                    if self.open.len() == 1 && !at.vars.is_empty() && !s.memory.contains_key(&(*b, at.vars.clone(), at.fixed)) {
                        let own = Word::Address(Base::Entry(n as u8), Sum::default());
                        let places: Vec<_> = s.memory.iter().filter(|(k, v)| k.0 == *b && **v == own).map(|(k, _)| Sum { fixed: k.2, vars: k.1.clone() }).collect();
                        if let [place] = places.as_slice() {
                            self.equal.push(at.add(place, -1));
                            let next = place.plus(4);
                            s.r[ESP] = Word::Address(*b, next);
                            s.r[n] = own;
                            return;
                        }
                    }
                }
                let v = if i.stack_pointer_increment() == 4 { s.pop() } else { s.r[ESP] = moved(&s.r[ESP], i.stack_pointer_increment()); Word::Any };
                self.put(s, i, 0, v);
            }
            Xchg if if i.op0_kind() == OpKind::Memory { i.memory_size().size() == 4 } else { wide } => {
                let (a, b) = (self.operand(s, i, 0), self.operand(s, i, 1));
                self.put(s, i, 1, a);
                self.put(s, i, 0, b);
            }
            Add | Sub if wide && !(both && i.mnemonic() == Sub) => {
                let v = plus(&self.operand(s, i, 0), &self.operand(s, i, 1), if i.mnemonic() == Add { 1 } else { -1 });
                // Room of a size only known at run time.
                let v = if v == Word::Any && i.op0_kind() == OpKind::Register && i.op0_register() == Register::ESP { Word::Address(Base::Made(i.ip32()), Sum::default()) } else { v };
                self.put(s, i, 0, v);
            }
            Inc | Dec if wide => { let v = moved(&self.operand(s, i, 0), if i.mnemonic() == Inc { 1 } else { -1 }); self.put(s, i, 0, v); }
            Xor | Sub if both && wide => self.put(s, i, 0, Word::Number(0)),
            Or if wide && i.op1_kind() == OpKind::Immediate8to32 && i.immediate8to32() == -1 => self.put(s, i, 0, Word::Number(!0)),
            And if wide && i.op0_kind() == OpKind::Register => {
                let v = match (self.operand(s, i, 0), self.operand(s, i, 1)) {
                    (Word::Number(a), Word::Number(b)) => Word::Number(a & b),
                    (Word::Address(..), Word::Number(m)) if m >= 0xffff_f000 => Word::Address(Base::Made(i.ip32()), Sum::default()),
                    _ => Word::Any,
                };
                self.put(s, i, 0, v);
            }
            Leave => { s.r[ESP] = s.r[5].clone(); s.r[5] = s.pop(); }
            Enter if i.immediate8_2nd() == 0 => {
                s.push(s.r[5].clone());
                s.r[5] = s.r[ESP].clone();
                s.r[ESP] = moved(&s.r[ESP], -(i.immediate16() as i32));
            }
            Pushad => { let esp = s.r[ESP].clone(); for n in 0..8 { let v = if n == ESP { esp.clone() } else { s.r[n].clone() }; s.push(v); } }
            Popad => for n in (0..8).rev() { let v = s.pop(); if n != ESP { s.r[n] = v; } },
            _ => {
                let place = self.address(s, i);
                let info = self.info.info(i);
                let writes = |a| matches!(a, OpAccess::Write | OpAccess::CondWrite | OpAccess::ReadWrite | OpAccess::ReadCondWrite);
                if (0..i.op_count()).any(|n| i.op_kind(n) == OpKind::Memory && writes(info.op_access(n))) {
                    s.write(&place, i.memory_size().size() as i32, Word::Any);
                }
                let esp = moved(&s.r[ESP], i.stack_pointer_increment());
                for r in info.used_registers().iter().filter(|r| writes(r.access()) && r.register().is_gpr()) { s.r[number(r.register())] = Word::Any; }
                if i.is_stack_instruction() { s.r[ESP] = esp; }
            }
        }
    }

    /// The state after a call whose return address is on top of the stack.
    fn after(&mut self, s: &mut State, at: u32, pops: Sum, changed: u32) {
        for n in [0, 1, 2] { s.r[n] = Word::Any; }
        for n in KEPT { if changed >> n & 1 != 0 { s.r[n] = Word::Any; } }
        for &(v, _) in pops.vars.iter() { self.met.entry(v).or_insert(at); }
        let guess = (s.args - self.cleanup).max(0);
        // A function that is jumped to mostly gets the caller's own arguments.
        if !self.tail { self.guesses.entry(at).or_insert(guess); }
        s.args = (s.args - if pops.vars.is_empty() { pops.fixed } else { guess }).max(0);
        if let Word::Address(b, sum) = &s.r[ESP] {
            let top = sum.plus(4).add(&pops, 1);
            // What the callee was given or used itself is gone.
            s.memory.retain(|k, _| k.0 != *b || k.1 != top.vars || k.2 >= top.fixed);
            s.r[ESP] = Word::Address(*b, top);
        }
    }

    /// Runs `t` from a state in which `back`, its return address, is pushed.
    /// None if it does not return.
    fn enter(&mut self, mut s: State, at: u32, t: u32, back: &Word) -> Option<State> {
        if self.all.never.contains(&t) { return None; }
        let Some(f) = self.all.functions.get(&t) else {
            let pops = self.value(Var::Site(at));
            self.after(&mut s, at, pops, 0);
            return Some(s);
        };
        let fact = self.all.facts.get(&t).cloned().unwrap_or_else(|| Fact { pops: Some(self.value(Var::Func(t))), ..Fact::default() });
        if fact.gone { return None; }
        if fact.plain() {
            let pops = match &fact.pops { Some(p) => self.resolve(p, at), None => self.value(Var::Site(at)) };
            self.after(&mut s, at, pops, fact.changed);
            return Some(s);
        }
        // Such functions make or remove the caller's frame.
        s.args = 0;
        let fresh = s.fresh;
        // `_chkstk` takes eax bytes; its test of the pages needs no following.
        if matches!(self.all.names.get(&t), Some(&"__chkstk" | &"__alloca_probe")) {
            let room = plus(&s.r[ESP], &s.r[0].clone(), -1);
            s.r[ESP] = match moved(&room, 4) { Word::Any => Word::Address(Base::Made(at), Sum::default()), w => w };
            s.r[0] = Word::Any;
            return Some(s);
        }
        if self.open.len() < 4 && !self.open.contains(&t) {
            let kept: Vec<Word> = KEPT.iter().map(|&n| s.r[n].clone()).collect();
            let lost = std::mem::take(&mut self.lost);
            let end = self.follow(f, s.clone(), back);
            if let (Some(mut s), false) = (end, std::mem::replace(&mut self.lost, lost)) {
                if s.r[ESP] == Word::Any { s.r[ESP] = Word::Address(Base::Made(at), Sum::default()); }
                for (&n, old) in KEPT.iter().zip(kept) { if fact.changed >> n & 1 == 0 { s.r[n] = old; } }
                (s.args, s.fresh) = (0, fresh);
                return Some(s);
            }
        }
        self.after(&mut s, at, Sum::default(), fact.changed);
        s.r[ESP] = Word::Address(Base::Made(at), Sum::default());
        Some(s)
    }

    /// Follows all ways through a function. Returns what they have in common
    /// after its return, None if there is no return.
    fn follow(&mut self, f: &Function, start: State, back: &Word) -> Option<State> {
        self.open.push(f.entry);
        let restored = f.blocks.values().flat_map(|b| &b.code).fold(0, |a, i| a | match i.mnemonic() {
            Mnemonic::Pop if i.op0_kind() == OpKind::Register && i.op0_register().is_gpr32() => 1 << number(i.op0_register()),
            Mnemonic::Leave => 1 << 5,
            _ => 0,
        });
        let mut states: HashMap<u32, State> = HashMap::from([(f.entry, start)]);
        let mut work = BTreeSet::from([f.entry]);
        let mut left: Option<State> = None;
        while let Some(at) = work.pop_first() {
            let b = &f.blocks[&at];
            self.tail = false;
            let mut s = states[&at].clone();
            let mut stopped = false;
            for (n, i) in b.code.iter().enumerate() {
                let next = i.next_ip32();
                match i.flow_control() {
                    FlowControl::Call if i.near_branch32() == next => s.push(Word::Number(next)),
                    FlowControl::Call => {
                        self.cleanup = self.cleanup(&b.code[n + 1..]);
                        s.push(Word::Here(next));
                        match self.enter(s.clone(), i.ip32(), i.near_branch32(), &Word::Here(next)) { Some(n) => s = n, None => { stopped = true; break } }
                    }
                    FlowControl::IndirectCall => {
                        self.cleanup = self.cleanup(&b.code[n + 1..]);
                        let to = self.operand(&s, i, 0);
                        s.push(Word::Any);
                        if let Word::Import(at) = to { self.imported.insert(i.ip32(), at); }
                        let pops = self.through(to, Var::Site(i.ip32()));
                        self.after(&mut s, i.ip32(), pops, 0);
                    }
                    FlowControl::Next => { count(&mut s, i, restored); self.step(&mut s, i) }
                    _ => {}
                }
            }
            if stopped { continue; }
            let last = b.code.last();
            self.tail = matches!(b.end, End::TailCall(_) | End::TailIndirect);
            let mut leave = |w: &mut Self, s: Option<State>| {
                let Some(s) = s else { return };
                match &mut left {
                    None => left = Some(s),
                    // Ways out should take the same off the stack.
                    Some(l) => {
                        if let (Word::Address(a, x), Word::Address(b, y), Word::Back) = (&l.r[ESP], &s.r[ESP], back) {
                            let d = x.add(y, -1);
                            w.mixed |= a == b && d.vars.is_empty() && d.fixed != 0;
                        }
                        l.meet(&s, &mut w.equal);
                    }
                }
            };
            match &b.end {
                End::Return => {
                    let i = last.expect("a return block ends in ret");
                    self.level(&mut s, back);
                    let to = s.pop();
                    if to != *back { self.stray(back, || format!("the ret at {:08x} takes {to} and leaves esp as {}", i.ip32(), s.r[ESP])); }
                    s.r[ESP] = moved(&s.r[ESP], if i.op_count() == 1 { i.immediate16() as i32 } else { 0 });
                    leave(self, Some(s));
                }
                End::TailCall(t) if self.all.never.contains(t) => {}
                End::TailCall(t) => {
                    // Others are followed, with whatever they find on the stack.
                    if self.all.facts.get(t).is_none_or(Fact::plain) {
                        self.level(&mut s, back);
                        if s.read(&s.r[ESP]) != *back { self.stray(back, || format!("jumps to {t:08x} without its return address on top")); }
                    }
                    let s = self.enter(s, last.map_or(b.start, |i| i.ip32()), *t, back);
                    leave(self, s);
                }
                End::TailIndirect => {
                    let i = last.expect("an indirect jump ends its block");
                    let to = self.operand(&s, i, 0);
                    if to == *back {
                        self.jumps_back |= *back == Word::Back;
                    } else if s.r[ESP] == Word::Any {
                        continue;
                    } else {
                        self.level(&mut s, back);
                        if s.read(&s.r[ESP]) != *back { self.stray(back, || format!("the jump at {:08x} leaves without the return address on top, esp is {}", i.ip32(), s.r[ESP])); }
                        let pops = self.through(to, Var::Func(f.entry));
                        self.after(&mut s, i.ip32(), pops, 0);
                    }
                    leave(self, Some(s));
                }
                end => for t in successors(end) {
                    match states.get_mut(&t) {
                        None => { states.insert(t, s.clone()); work.insert(t); }
                        Some(old) => if old.meet(&s, &mut self.equal) { work.insert(t); }
                    }
                },
            }
        }
        self.open.pop();
        left
    }

    /// How much of what was pushed before a call the instructions after it need
    /// or take off, up to where saved registers return.
    fn cleanup(&self, after: &[Instruction]) -> i32 {
        let (mut depth, mut old) = (0, 0);
        for i in after {
            let taken = match i.flow_control() {
                FlowControl::Next if i.mnemonic() == Mnemonic::Push => { depth += 4; continue }
                FlowControl::Next if i.mnemonic() == Mnemonic::Leave || i.mnemonic() == Mnemonic::Pop && freed(i) == 0 => break,
                FlowControl::Next => freed(i),
                FlowControl::Call | FlowControl::IndirectCall => {
                    let v = if i.flow_control() == FlowControl::Call { Var::Func(i.near_branch32()) } else { Var::Site(i.ip32()) };
                    let pops = match self.all.facts.get(&i.near_branch32()) {
                        Some(f) if i.flow_control() == FlowControl::Call => if f.plain() { f.pops.as_ref().map(|p| self.resolve(p, i.ip32())) } else { None },
                        _ => Some(self.value(v)),
                    };
                    match pops { Some(p) if p.vars.is_empty() => p.fixed, _ => break }
                }
                _ => break,
            };
            old += (taken - depth).max(0);
            depth = (depth - taken).max(0);
        }
        old
    }

    fn through(&self, to: Word, otherwise: Var) -> Sum {
        self.value(if let Word::Import(at) = to { Var::Import(at) } else { otherwise })
    }

    /// Where the function leaves, the stack is where it was at its start. As
    /// long as numbers are missing, that is taken for granted.
    fn level(&mut self, s: &mut State, back: &Word) {
        if let (Word::Address(Base::Entry(4), at), Word::Back) = (&s.r[ESP], back) {
            if !at.vars.is_empty() {
                self.equal.push(at.clone());
                *s = State { args: 0, fresh: false, memory: State::start().memory, r: std::array::from_fn(|n| if KEPT.contains(&n) || n == ESP { State::start().r[n].clone() } else { Word::Any }) };
            }
        }
    }
    fn stray(&mut self, back: &Word, why: impl Fn() -> String) {
        if *back != Word::Back { self.lost = true } else if self.unclear.is_none() { self.unclear = Some(why()) }
    }
}

/// Bytes of arguments that an instruction of the caller takes off the stack.
fn freed(i: &Instruction) -> i32 {
    let first = if i.op_count() > 0 && i.op0_kind() == OpKind::Register { i.op0_register() } else { Register::None };
    match i.mnemonic() {
        Mnemonic::Add if first == Register::ESP && i.op1_kind() != OpKind::Register => i.immediate(1) as i32,
        Mnemonic::Pop if matches!(first, Register::EAX | Register::ECX | Register::EDX) => 4,
        _ => 0,
    }
}

/// Keeps `args` before instruction `i`: pushes that save registers or make
/// room for local variables do not count.
fn count(s: &mut State, i: &Instruction, restored: u32) {
    let first = if i.op_count() > 0 && i.op0_kind() == OpKind::Register { i.op0_register() } else { Register::None };
    let unchanged = first.is_gpr32() && s.r[number(first)] == Word::Address(Base::Entry(number(first) as u8), Sum::default());
    match i.mnemonic() {
        Mnemonic::Push if unchanged && restored >> number(first) & 1 != 0 && !s.memory.values().any(|w| *w == s.r[number(first)]) => if s.fresh { s.args = 0 },
        Mnemonic::Push if unchanged && s.fresh && first == Register::ECX => {}
        Mnemonic::Push => s.args += 4,
        Mnemonic::Sub if first == Register::ESP && i.op1_kind() != OpKind::Register => if s.fresh { s.args = 0 } else { s.args += i.immediate(1) as i32 },
        Mnemonic::Pop if first.is_gpr32() && KEPT.contains(&number(first)) => if let Word::Number(_) = s.read(&s.r[ESP]) { s.args = (s.args - 4).max(0) },
        Mnemonic::Leave => s.args = 0,
        Mnemonic::Mov if first == Register::ESP => s.args = 0,
        Mnemonic::Mov if i.op0_kind() == OpKind::Memory && i.memory_segment() == Register::FS => if s.fresh { s.args = 0 },
        Mnemonic::Mov | Mnemonic::And | Mnemonic::Lea | Mnemonic::Xor if first != Register::None => {}
        _ => { s.args = (s.args - freed(i)).max(0); s.fresh = false; }
    }
}

/// Numbers that equations give, those they give from others, and how many of
/// the equations cannot be.
type Solution = (Vec<(Var, i32)>, Vec<(Var, Sum)>, usize);

/// Solves equations, each saying that a sum is zero.
fn solve(equal: &[Sum]) -> Solution {
    let mut known: BTreeMap<Var, Sum> = BTreeMap::new();
    let mut wrong = 0;
    for e in equal {
        let e = e.vars.iter().fold(Sum::number(e.fixed), |a, &(v, n)| match known.get(&v) { Some(k) => a.add(k, n), None => a.add(&Sum::one(v), n) });
        // None is negative, so if they add up to nothing each is nothing.
        if e.fixed == 0 && e.vars.len() > 1 && (e.vars.iter().all(|x| x.1 > 0) || e.vars.iter().all(|x| x.1 < 0)) {
            for &(v, _) in e.vars.iter() {
                for k in known.values_mut() {
                    if let Some(&(_, m)) = k.vars.iter().find(|x| x.0 == v) { *k = k.add(&Sum::one(v), -m); }
                }
                known.insert(v, Sum::number(0));
            }
            continue;
        }
        let Some(&(v, n)) = e.vars.iter().find(|x| x.1.abs() == 1).or(e.vars.first()) else { wrong += (e.fixed != 0) as usize; continue };
        let rest = Sum::one(v).add(&e, -n.signum());
        if n.abs() != 1 {
            // Several calls to the same function: only useful alone.
            if e.vars.len() == 1 && e.fixed % n == 0 { known.insert(v, Sum::number(-e.fixed / n)); }
            continue;
        }
        for k in known.values_mut() {
            if let Some(&(_, m)) = k.vars.iter().find(|x| x.0 == v) { *k = k.add(&Sum::one(v), -m).add(&rest, m); }
        }
        known.insert(v, rest);
    }
    let (done, rest): (Vec<_>, Vec<_>) = known.into_iter().partition(|(_, s)| s.vars.is_empty());
    (done.into_iter().map(|(v, s)| (v, s.fixed)).collect(), rest, wrong)
}

/// Changes guesses so that they fit the equations, as little as possible. What
/// was pushed before a call may be for a later one, so less is more likely than more.
fn settle(guess: &mut BTreeMap<Var, i32>, depend: &[(Var, Sum)]) {
    if depend.is_empty() { return; }
    let first = guess.clone();
    let cost = |v: &Var, x: i32| -> i64 {
        let g = first.get(v).copied().unwrap_or(0);
        let far = (x - g).abs() as i64 / 4;
        if x < 0 || x % 4 != 0 { 1000 + 10 * far } else if x > 64 { 500 + far } else if x > g { 16 + far } else if x < g { 8 + far } else { 0 }
    };
    let given = |guess: &BTreeMap<Var, i32>, s: &Sum| s.vars.iter().map(|(v, n)| guess.get(v).unwrap_or(&0) * n).sum::<i32>() + s.fixed;
    let free: Vec<Var> = guess.keys().copied().filter(|v| !depend.iter().any(|d| d.0 == *v)).collect();
    for _ in 0..20 {
        let mut better = false;
        for v in &free {
            let touched: Vec<&(Var, Sum)> = depend.iter().filter(|d| d.1.vars.iter().any(|x| x.0 == *v)).collect();
            if touched.is_empty() { continue; }
            let all = |guess: &BTreeMap<Var, i32>| cost(v, guess[v]) + touched.iter().map(|(d, s)| cost(d, given(guess, s))).sum::<i64>();
            let (mut best, old) = (all(guess), guess[v]);
            let mut at = old;
            for x in (0..=64).step_by(4) {
                guess.insert(*v, x);
                let c = all(guess);
                if c < best { (best, at) = (c, x); }
            }
            guess.insert(*v, at);
            better |= at != old;
        }
        if !better { break; }
    }
    for (v, s) in depend { let x = given(guess, s); guess.insert(*v, x); }
}

/// What following one function gave.
struct Found {
    fact: Fact,
    solved: Vec<(Var, i32)>,
    /// Unknown numbers left, each with a guess, if no equation gives it from the others.
    open: Vec<(Var, Option<i32>)>,
    wrong: usize,
    guesses: HashMap<u32, i32>,
    imported: HashMap<u32, u32>,
}

impl Stacks<'_> {
    /// Follows a function until its equations give no more numbers.
    fn study(&self, f: &Function) -> Found {
        let mut found = HashMap::new();
        let mut wrong = 0;
        for _ in 0..60 {
            let mut w = Walk { all: self, pops: found.clone(), equal: Vec::new(), info: InstructionInfoFactory::new(), open: Vec::new(), jumps_back: false, unclear: None, lost: false, mixed: false, met: BTreeMap::new(), guesses: HashMap::new(), imported: HashMap::new(), cleanup: 0, tail: false };
            let end = w.follow(f, State::start(), &Word::Back);
            let mut more = false;
            let (solved, depend, bad) = solve(&w.equal);
            for (v, n) in solved {
                if (0..=512).contains(&n) && n % 4 == 0 { more |= found.insert(v, n).is_none(); } else { wrong += 1; }
            }
            if more { continue; }
            wrong += bad;
            let mut fact = Fact { pops: None, changed: 0, odd: w.unclear.take(), jumps_back: w.jumps_back, gone: end.is_none() };
            if let Some(s) = end {
                for n in KEPT { if s.r[n] != Word::Address(Base::Entry(n as u8), Sum::default()) { fact.changed |= 1 << n; } }
                match &s.r[ESP] {
                    Word::Address(Base::Entry(4), at) if at.fixed >= 4 || !at.vars.is_empty() => fact.pops = Some(at.plus(-4)).filter(|_| !w.mixed),
                    w => { fact.odd.get_or_insert_with(|| format!("leaves esp as {w}")); }
                }
            }
            let mut guess: BTreeMap<Var, i32> = w.met.iter().filter(|(v, _)| !found.contains_key(v)).map(|(&v, at)| (v, w.guesses.get(at).copied().unwrap_or(0))).collect();
            settle(&mut guess, &depend);
            let open = guess.into_iter().map(|(v, n)| (v, if v == Var::Func(f.entry) || !w.guesses.contains_key(&w.met[&v]) || depend.iter().any(|x| x.0 == v) { None } else { Some(n) })).collect();
            return Found { fact, solved: found.into_iter().collect(), open, wrong, guesses: w.guesses, imported: w.imported };
        }
        Found { fact: Fact { odd: Some("too many rounds".into()), ..Fact::default() }, solved: Vec::new(), open: Vec::new(), wrong, guesses: HashMap::new(), imported: HashMap::new() }
    }

    /// What the `ret` instructions say, and which functions without any calls
    /// leave the stack changed.
    fn begin(&mut self) {
        let mut open: Vec<u32> = self.functions.keys().copied().filter(|f| !self.never.contains(f)).collect();
        loop {
            let before = open.len();
            open.retain(|f| {
                let mut ways: Vec<Option<Sum>> = Vec::new();
                for b in self.functions[f].blocks.values() {
                    match (&b.end, b.code.last()) {
                        (End::Return, Some(i)) => ways.push(Some(Sum::number(if i.op_count() == 1 { i.immediate16() as i32 } else { 0 }))),
                        (End::TailCall(t), _) if !self.never.contains(t) && t != f => ways.push(self.facts.get(t).and_then(|x| x.pops.clone())),
                        (End::TailIndirect, Some(i)) => {
                            let import = i.op0_kind() == OpKind::Memory && i.memory_base() == Register::None && i.memory_index() == Register::None && self.imports.contains_key(&i.memory_displacement32());
                            ways.push(Some(Sum::one(if import { Var::Import(i.memory_displacement32()) } else { Var::Func(*f) })));
                        }
                        _ => {}
                    }
                }
                // A number is better than an unknown one.
                let best = ways.iter().flatten().find(|s| s.vars.is_empty()).or(ways.iter().flatten().next());
                if let Some(best) = best { self.facts.insert(*f, Fact { pops: Some(best.clone()), ..Fact::default() }); }
                best.is_none()
            });
            if open.len() == before { break; }
        }
        let leaves: Vec<u32> = self.functions.values().filter(|f| self.facts.contains_key(&f.entry) && f.blocks.values().all(|b| !matches!(b.end, End::TailCall(_)) && b.code.iter().all(|i| !matches!(i.flow_control(), FlowControl::Call | FlowControl::IndirectCall)))).map(|f| f.entry).collect();
        for f in leaves {
            let fact = self.study(&self.functions[&f]).fact;
            self.facts.insert(f, fact);
        }
    }

    fn solve(&mut self) {
        let mut users: HashMap<Var, BTreeSet<u32>> = HashMap::new();
        for f in self.functions.values() {
            for t in f.blocks.values().flat_map(|b| b.code.iter().filter_map(direct_call).chain(if let End::TailCall(t) = b.end { Some(t) } else { None })) {
                users.entry(Var::Func(t)).or_default().insert(f.entry);
            }
        }
        let certain: HashMap<Var, i32> = self.imports.iter().filter_map(|(&at, n)| Some((Var::Import(at), (*n)?))).collect();
        self.pops = certain.clone();
        self.begin();
        let first = self.facts.clone();
        let mut votes: BTreeMap<Var, BTreeMap<i32, usize>> = BTreeMap::new();
        // Many functions begin in the middle of another one and see only half of
        // what is on the stack; they come last.
        let mut all = false;
        let mut work: Vec<u32> = self.real.iter().copied().filter(|f| !self.never.contains(f)).collect();
        let mut open: BTreeMap<u32, Vec<(Var, Option<i32>)>> = BTreeMap::new();
        let mut wrong: BTreeMap<u32, usize> = BTreeMap::new();
        let mut cleaned = false;
        for round in 0..200 {
            let next = AtomicUsize::new(0);
            let results: Vec<(u32, Found)> = std::thread::scope(|s| {
                let this = &*self;
                let (work, next) = (&work, &next);
                let jobs: Vec<_> = (0..32).map(|_| s.spawn(move || {
                    let mut out = Vec::new();
                    while let Some(f) = work.get(next.fetch_add(1, Ordering::Relaxed)) { out.push((*f, this.study(&this.functions[f]))); }
                    out
                })).collect();
                jobs.into_iter().flat_map(|j| j.join().expect("stack analysis panicked")).collect()
            });
            let mut again: BTreeSet<u32> = BTreeSet::new();
            let mut fresh: BTreeMap<Var, BTreeMap<i32, usize>> = BTreeMap::new();
            for (f, r) in results {
                for (v, n) in r.solved { *fresh.entry(v).or_default().entry(n).or_default() += self.weight(f); }
                for (v, _) in &r.open { users.entry(*v).or_default().insert(f); }
                if r.open.is_empty() { open.remove(&f); } else { open.insert(f, r.open); }
                if r.wrong > 0 { wrong.insert(f, r.wrong); } else { wrong.remove(&f); }
                if self.facts.get(&f) != Some(&r.fact) {
                    // A function that keeps changing its mind is unclear.
                    let fact = if round > 120 { Fact { pops: None, ..r.fact } } else { r.fact };
                    if self.facts.insert(f, fact.clone()) != Some(fact) { again.extend(users.get(&Var::Func(f)).into_iter().flatten()); }
                }
            }
            for (v, n) in fresh {
                for (n, c) in n { *votes.entry(v).or_default().entry(n).or_default() += c; }
                let best = votes[&v].iter().max_by_key(|x| x.1).map(|x| *x.0).expect("just added");
                if self.pops.insert(v, best) != Some(best) { again.extend(users.get(&v).into_iter().flatten()); }
            }
            if again.is_empty() {
                // Nothing more follows from what is known; guess the rest.
                let mut guesses: BTreeMap<Var, BTreeMap<i32, usize>> = BTreeMap::new();
                for (f, list) in &open { for (v, g) in list { if let Some(g) = g { *guesses.entry(*v).or_default().entry(*g).or_default() += self.weight(*f); } } }
                for (v, g) in guesses {
                    let best = g.iter().max_by_key(|x| x.1).map(|x| *x.0).expect("one at least");
                    if let std::collections::hash_map::Entry::Vacant(e) = self.pops.entry(v) { e.insert(best); self.guessed.insert(v); again.extend(users.get(&v).into_iter().flatten()); }
                }
            }
            if again.is_empty() && !cleaned {
                // What was wrongly believed for a while may keep itself alive,
                // so do it all again, now that the helpers are known.
                cleaned = true;
                let strange = |f: &u32| self.facts.get(f).is_some_and(|x| !x.plain() || x.changed != 0);
                let doubtful: Vec<u32> = self.functions.values().filter(|f| strange(&f.entry) && f.blocks.values().any(|b| b.code.iter().filter_map(direct_call).any(|t| strange(&t)) || matches!(b.end, End::TailCall(t) if strange(&t)))).map(|f| f.entry).collect();
                for f in doubtful {
                    match first.get(&f) { Some(x) => self.facts.insert(f, x.clone()), None => self.facts.remove(&f) };
                }
                self.varying = votes.iter().filter(|(v, n)| matches!(v, Var::Func(_)) && n.values().filter(|&&c| c >= REAL).count() > 1).map(|(v, _)| *v).collect();
                self.pops = certain.clone();
                self.guessed.clear();
                votes.clear();
                open.clear();
                wrong.clear();
                again.extend(self.real);
            }
            again.retain(|f| all || self.real.contains(f));
            if again.is_empty() && !all { all = true; again.extend(self.functions.keys().filter(|f| !self.real.contains(f))); }
            again.retain(|f| !self.never.contains(f));
            if again.is_empty() { break; }
            work = again.into_iter().collect();
        }
        // Real functions last, so that they decide about code they share with others.
        let mut order: Vec<&Function> = self.functions.values().collect();
        order.sort_by_key(|f| self.real.contains(&f.entry));
        for f in order {
            let r = self.study(f);
            self.last.extend(r.guesses);
            for i in f.blocks.values().flat_map(|b| &b.code) { match r.imported.get(&i.ip32()) { Some(&at) => self.imported.insert(i.ip32(), at), None => self.imported.remove(&i.ip32()) }; }
        }
        for (v, n) in &votes { if n.len() > 1 { self.odd.push(format!("{v:x?} takes {n:?} (bytes: places)")); } }
        for (f, n) in &wrong { self.odd.push(format!("{f:08x}: {n} equations without solution")); }
        // How good the guesses are, where the answer is known.
        let (mut same, mut all) = (0, 0);
        for f in self.functions.values() {
            for i in f.blocks.values().flat_map(|b| &b.code).filter(|i| i.flow_control() == FlowControl::IndirectCall) {
                if let Some(&n) = self.pops.get(&Var::Site(i.ip32())).filter(|_| !self.guessed.contains(&Var::Site(i.ip32()))) { all += 1; same += (Some(&n) == self.last.get(&i.ip32())) as usize; }
            }
        }
        println!("calls through pointers: {} known, {} guessed; a guess is right for {same} of {all} known ones", self.pops.len() - self.guessed.len(), self.guessed.len());
    }

    /// How much the opinion of a function counts.
    fn weight(&self, f: u32) -> usize { if self.real.contains(&f) { REAL } else { 1 } }

    fn pops_of(&self, f: u32) -> Option<i32> {
        let p = self.facts.get(&f).filter(|x| x.plain())?.pops.as_ref()?;
        p.vars.iter().try_fold(p.fixed, |a, (v, n)| Some(a + self.pops.get(v).filter(|_| !self.varying.contains(v))? * n))
    }

    /// What a direct call takes off the stack, and whether that is certain, if
    /// it is not always the same for its function.
    fn varies(&self, i: &Instruction) -> Option<(i32, bool)> {
        let t = direct_call(i).filter(|t| self.pops_of(*t).is_none())?;
        let site = Var::Site(i.ip32());
        let p = match &self.facts.get(&t).filter(|x| x.plain() && !x.gone)?.pops { Some(p) => p.clone(), None => Sum::one(site) };
        p.vars.iter().try_fold((p.fixed, true), |(a, sure), (v, n)| {
            let v = if self.varying.contains(v) { site } else { *v };
            Some((a + self.pops.get(&v)? * n, sure && !self.guessed.contains(&v)))
        })
    }

    /// Bytes each call through a pointer takes off the stack, and each direct
    /// one to a function that does not always take the same.
    fn calls(&self) -> String {
        let mut out = BTreeMap::new();
        let mut none = BTreeSet::new();
        let line = |at: u32, n: i32, sure: bool| format!("{at:08x}\t{n}\t{}\n", if sure { "known" } else { "guess" });
        for f in self.functions.values() {
            for i in f.blocks.values().flat_map(|b| &b.code) { if let Some((n, sure)) = self.varies(i) { out.insert(i.ip32(), line(i.ip32(), n, sure)); } }
            for i in f.blocks.values().flat_map(|b| &b.code).filter(|i| i.flow_control() == FlowControl::IndirectCall) {
                let direct = Some(i.memory_displacement32()).filter(|at| i.op0_kind() == OpKind::Memory && i.memory_base() == Register::None && i.memory_index() == Register::None && self.imports.contains_key(at));
                let v = direct.or(self.imported.get(&i.ip32()).copied()).map_or(Var::Site(i.ip32()), Var::Import);
                let found = self.pops.get(&v).map(|n| (n, !self.guessed.contains(&v))).or(self.last.get(&i.ip32()).map(|n| (n, false)));
                match found {
                    Some((&n, sure)) => { out.insert(i.ip32(), line(i.ip32(), n, sure)); }
                    None => { none.insert(i.ip32()); }
                }
            }
        }
        println!("calls.tsv: {} calls, of which {} guessed; {} calls have no number", out.len(), out.values().filter(|l| l.ends_with("guess\n")).count(), none.len());
        for at in none { println!("  no number for the call at {at:08x}"); }
        out.into_values().collect()
    }

    /// The functions that a caller's test has to run for real, with the reason:
    /// they leave the stack pointer elsewhere, or a register changed that a
    /// caller goes on to use.
    fn must_run(&self, regs: &regs::Across) -> BTreeMap<u32, String> {
        let mut out: BTreeMap<u32, String> = BTreeMap::new();
        let mut tails: HashMap<u32, Vec<u32>> = HashMap::new();
        for f in self.functions.values() {
            let plan = regs.plan(f.entry);
            for b in f.blocks.values() {
                for i in &b.code {
                    let Some((t, fact)) = direct_call(i).and_then(|t| Some((t, self.facts.get(&t)?))) else { continue };
                    let relied = fact.changed & plan.load.get(&i.ip32()).copied().unwrap_or(0);
                    if !fact.plain() { out.entry(t).or_insert_with(|| fact.odd.clone().unwrap_or_else(|| "jumps to its return address".into())); }
                    else if relied != 0 { out.entry(t).or_insert_with(|| format!("changes {}, used after the call at {:08x}", regs::describe(relied), i.ip32())); }
                }
                if let End::TailCall(t) = b.end {
                    tails.entry(f.entry).or_default().push(t);
                    if let Some(fact) = self.facts.get(&t).filter(|x| !x.plain()) { out.entry(t).or_insert_with(|| fact.odd.clone().unwrap_or_else(|| "jumps to its return address".into())); }
                }
            }
        }
        // What such a function jumps to does part of its work.
        let mut work: Vec<u32> = out.keys().copied().collect();
        while let Some(f) = work.pop() {
            for t in tails.get(&f).into_iter().flatten() {
                if self.facts.get(t).is_some_and(|x| !x.plain() || x.changed & self.facts[&f].changed != 0) && !out.contains_key(t) { out.insert(*t, format!("{f:08x} ends with it")); work.push(*t); }
            }
        }
        out
    }

    fn report(&self, must_run: &BTreeMap<u32, String>, real: &BTreeSet<u32>, pointed: &BTreeSet<u32>) {
        let name = |f: &u32| self.names.get(f).copied().unwrap_or("-");
        for (title, wanted) in [("must really run", true), ("must really run, but may be data", false)] {
            let list: Vec<_> = must_run.iter().filter(|(f, _)| real.contains(f) == wanted).collect();
            println!("{title}: {}", list.len());
            for (f, why) in list { println!("  {f:08x} {}: {why}", name(f)); }
        }
        // Code that cleans up after an exception works in the frame of its function.
        let others: BTreeMap<u32, &Fact> = self.facts.iter().filter(|(f, x)| (!x.plain() || x.changed != 0) && real.contains(f) && !must_run.contains_key(f) && !name(f).starts_with("Unwind@")).map(|(f, x)| (*f, x)).collect();
        println!("others that leave the stack or a register changed, without a caller that minds: {}", others.len());
        for (f, x) in &others {
            println!("  {f:08x} {}{}: changes {}; {}", name(f), if pointed.contains(f) { " (pointed)" } else { "" }, regs::describe(x.changed), x.odd.as_deref().unwrap_or(if x.jumps_back { "jumps back" } else { "-" }));
        }
        let gone: Vec<String> = self.facts.iter().filter(|(f, x)| x.gone && real.contains(f)).map(|(f, _)| format!("{f:08x} {}", name(f))).collect();
        println!("others that never return to their caller: {gone:?}");
        println!("contradictions: {}", self.odd.len());
        for o in &self.odd { println!("  {o}"); }
    }
}

fn number(r: Register) -> usize { r.full_register32() as usize - Register::EAX as usize }
