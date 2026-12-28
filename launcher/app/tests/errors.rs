//! An error in the launcher itself is written down and told. The test starts itself
//! a second time, because such an error ends the whole program.

use std::path::PathBuf;

const FOLDER: &str = "LAUNCHER_TEST_ERROR";

/// Instead of the message box.
fn say(text: &str) { std::fs::write(PathBuf::from(std::env::var_os(FOLDER).unwrap()).join("said.txt"), text).unwrap(); }

#[test]
fn an_error_is_told() {
    if let Some(folder) = std::env::var_os(FOLDER) {
        launcher::errors::watch(folder.into(), say);
        panic!("just a test");
    }
    let folder = std::env::temp_dir().join(format!("conquest-launcher-error-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let r = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "an_error_is_told"]).env(FOLDER, &folder).output().unwrap();
    assert!(!r.status.success());
    let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap();
    assert!(read(launcher::errors::FILE).contains("just a test") && read(launcher::errors::FILE).contains("errors.rs"));
    assert!(read("said.txt").contains("stopped because of an error"));
    let _ = std::fs::remove_dir_all(&folder);
}
