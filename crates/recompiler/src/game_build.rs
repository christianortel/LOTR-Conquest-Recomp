// Written by the recompiler. Links the program around the game's own range, gives it a fingerprint of everything it is made from: two players need the
// same, or their games drift apart in a match. And its version for Windows.
mod resource;
const CRATES: &str = "@crates@";

/// Programs that play exactly like an earlier one, although a file is not the same: the
/// fingerprint computed here, and the earlier one that is told instead, so that their
/// players can still play together.
///
/// An entry may only be added when both is shown: every difference between the two sets
/// of files is known and none of it does anything in a match, down to the last file (a
/// path, a version number, a comment); and the two programs were in one battle, each once
/// as the host, with the same positions in both. "It should not matter" is not enough.
///
/// An entry counts for exactly these files. After any later change the computed number is
/// another one, and the entry falls out by itself: do not carry it over without a new proof.
const PLAYS_LIKE: [(u64, u64); 1] = [
    // 0.5.3, like 0.5.0 to 0.5.2: the pictures of the controller's buttons (controls.rs and play.rs
    // of the mods; buttons.rs, controller.rs, playstation.rs, picture.rs, settings.rs, system.rs and
    // lib.rs of the runtime), and the list of online games knows the four versions (hosting.rs).
    // With those put back the files make the number of 0.5.2, d570f466eadf94f6, whose own proof
    // stands in its history. Battles on Weathertop with 0.5.2, 0.5.1 and 0.5.0, each version once
    // as the host, 1 Jan 2027: same places, same health in both copies.
    (0x609e_cf1b_f522_d527, 0x6f7b_7dfd_9426_2055),
];

fn main() {
    // The game's range is an empty section of this program, right behind its header, with
    // everything else after it. So the system sets the range aside before anything of its
    // own can lie there: under Proton the stacks of a new process did, and nothing that is
    // done from outside comes early enough.
    let order = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("order.txt");
    std::fs::write(&order, ".room\r\n.text\r\n.rdata\r\n.data\r\n.fptable\r\n.rsrc\r\n").unwrap();
    println!("cargo:rustc-link-arg-bins=/SECTIONLAYOUT:@{}", order.display());
    for a in ["/BASE:@base@", "/DYNAMICBASE:NO", "/FIXED", "/STACK:1048576", "/LARGEADDRESSAWARE", "/MANIFEST:EMBED", "/MANIFESTUAC:level='asInvoker' uiAccess='false'", "@exports@"] {
        println!("cargo:rustc-link-arg-bins={a}");
    }
    // Its manifest is the linker's (above). It has no icon.
    let out = std::path::PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let path = out.join("version.res");
    std::fs::write(&path, [resource::entry(0, 0, &[]), resource::version("Conquest Rust")].concat()).unwrap();
    println!("cargo:rustc-link-arg-bins={}", path.display());
    let mut files = Vec::new();
    for name in ["cpu", "link", "pe", "overlay", "runtime", "mods", "tunnel", "meet"] { sources(name, &std::path::Path::new(CRATES).join(name), &mut files); }
    let mut parts: Vec<_> = std::fs::read_dir("..").unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.starts_with("code")).collect();
    parts.push("game".into());
    for name in parts { sources(&name, &std::path::Path::new("..").join(&name).join("src"), &mut files); }
    files.sort();
    // FNV-1a. It only has to tell builds apart, not to withstand anybody.
    let mut id = 0xcbf2_9ce4_8422_2325u64;
    let mut add = |bytes: &[u8]| for &b in bytes { id = (id ^ u64::from(b)).wrapping_mul(0x100_0000_01b3); };
    for (name, path) in &files {
        let bytes = std::fs::read(path).unwrap();
        // The same on a PC that keeps text files with other line ends.
        let text: Vec<u8> = bytes.into_iter().filter(|&b| b != b'\r').collect();
        add(name.as_bytes());
        add(&(text.len() as u64).to_le_bytes());
        add(&text);
    }
    // All 0 means that there is no program.
    let id = id.max(1);
    // build.sh shows it.
    std::fs::write(out.join("made-of.txt"), format!("{id:016x}")).unwrap();
    let id = PLAYS_LIKE.iter().find(|p| p.0 == id).map_or(id, |p| p.1);
    let made = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as u32;
    println!("cargo:rustc-env=CONQUEST_BUILD=CONQUEST-BUILD 1 {id:016x} {made:08x};");
}

/// Everything that is compiled below `dir`, under names that do not depend on where it is.
fn sources(name: &str, dir: &std::path::Path, out: &mut Vec<(String, std::path::PathBuf)>) {
    println!("cargo:rerun-if-changed={}", dir.display());
    for e in std::fs::read_dir(dir).unwrap() {
        let path = e.unwrap().path();
        let file = path.file_name().unwrap().to_str().unwrap();
        let name = format!("{name}/{file}");
        if path.is_dir() { if file != "target" && file != "tests" { sources(&name, &path, out); } }
        else if [".rs", ".txt", ".toml", ".hlsl"].iter().any(|e| file.ends_with(e)) { out.push((name, path)); }
    }
}
