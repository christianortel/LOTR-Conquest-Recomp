//! The version stands in two files, one for the game and one for the launcher. They are
//! given out together, and each shows its own to the player.

fn number(file: &str) -> String {
    let text = std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(file)).unwrap();
    let part = text.split("[workspace.package]").nth(1).and_then(|t| t.split("\n[").next()).expect(file);
    part.lines().find_map(|l| l.strip_prefix("version = \"")?.strip_suffix('"')).expect(file).into()
}

#[test]
fn game_and_launcher_have_the_same() {
    let game = number("Cargo.toml");
    assert_eq!(game, number("launcher/Cargo.toml"), "Cargo.toml and launcher/Cargo.toml");
    assert_eq!(game, env!("CARGO_PKG_VERSION"), "the crates do not take theirs from Cargo.toml");
}
