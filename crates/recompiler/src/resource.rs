//! A resource file for the linker, written without a resource compiler. Part of two
//! build scripts: the game's (`game_build.rs`) and the launcher's (`launcher/app/build.rs`).

/// One resource with its header; kind and name are numbers. A file begins with an empty one of kind 0.
pub fn entry(kind: u16, name: u16, data: &[u8]) -> Vec<u8> {
    let mut e = vec![];
    e.extend((data.len() as u32).to_le_bytes());
    e.extend(32u32.to_le_bytes());
    for n in [kind, name] { e.extend([0xff, 0xff]); e.extend(n.to_le_bytes()); }
    e.extend(0u32.to_le_bytes());
    e.extend(0x1030u16.to_le_bytes()); // movable, pure, discardable
    e.extend(if kind == 0 { 0u16 } else { 0x409 }.to_le_bytes());
    e.extend([0; 8]);
    e.extend(data);
    e.resize(e.len().next_multiple_of(4), 0);
    e
}

/// What Windows shows among the properties of `<name>.exe`, and the firewall's question
/// as its name. The number is that of the package whose build script this is part of.
pub fn version(name: &str) -> Vec<u8> {
    let number = |k: &str| std::env::var(format!("CARGO_PKG_VERSION_{k}")).unwrap().parse::<u32>().unwrap();
    let (high, low) = (number("MAJOR") << 16 | number("MINOR"), number("PATCH") << 16);
    let mut fixed = vec![];
    for n in [0xfeef_04bd, 0x1_0000, high, low, high, low, 0x3f, 0, 0x4_0004, 1, 0, 0, 0] { fixed.extend(u32::to_le_bytes(n)); }
    let (text, file) = (std::env::var("CARGO_PKG_VERSION").unwrap(), format!("{name}.exe"));
    let strings: Vec<u8> = [
        ("FileDescription", name), ("ProductName", "Conquest Rust"), ("InternalName", name), ("OriginalFilename", &file),
        ("FileVersion", &text), ("ProductVersion", &text), ("Comments", "A fan project, not connected with the makers of the game or the films."),
    ].iter().flat_map(|(k, v)| { let w = wide(v); node(k, w.len() / 2, true, &w, &[]) }).collect();
    let table = node("StringFileInfo", 0, true, &[], &node("040904B0", 0, true, &[], &strings));
    let languages = node("VarFileInfo", 0, true, &[], &node("Translation", 4, false, &[9, 4, 0xb0, 4], &[]));
    entry(16, 1, &node("VS_VERSION_INFO", fixed.len(), false, &fixed, &[table, languages].concat()))
}
fn wide(s: &str) -> Vec<u8> { s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect() }
/// A part of the version block; every piece starts at a multiple of four.
fn node(key: &str, length: usize, text: bool, value: &[u8], children: &[u8]) -> Vec<u8> {
    let mut n = vec![0, 0];
    n.extend((length as u16).to_le_bytes());
    n.extend((text as u16).to_le_bytes());
    n.extend(wide(key));
    n.resize(n.len().next_multiple_of(4), 0);
    n.extend(value);
    n.resize(n.len().next_multiple_of(4), 0);
    n.extend(children);
    let whole = (n.len() as u16).to_le_bytes();
    n[..2].copy_from_slice(&whole);
    n.resize(n.len().next_multiple_of(4), 0);
    n
}
