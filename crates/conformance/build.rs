// The cases are generated from the user's own copy of the game, so they are
// not in the repository. Without them the test program has nothing to run.
fn main() {
    let cases = std::path::Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../generated/conformance.rs");
    println!("cargo:rerun-if-changed={}", cases.display());
    let text = std::fs::read_to_string(&cases).unwrap_or_else(|_| "pub static CASES: &[Case] = &[];".into());
    std::fs::write(std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("cases.rs"), text).unwrap();
}
