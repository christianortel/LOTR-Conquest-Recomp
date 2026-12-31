//! The launcher of the Conquest port: finds the game, starts it, and brings
//! players together. `app.rs` holds what it knows and decides, `pages` what is
//! shown, `window.rs` puts that on the screen.

pub mod agree;
pub mod app;
pub mod art;
pub mod check;
pub mod errors;
pub mod files;
pub mod game_art;
pub mod game;
pub mod ini;
mod list;
pub mod lock;
pub mod maps;
pub mod music;
pub mod net;
pub mod newest;
pub mod outside;
pub mod pages;
pub mod parts;
pub mod real_net;
pub mod report;
pub mod rules;
pub mod settings;
pub mod soft;
pub mod theme;
pub mod update;
pub mod web;
pub mod win;
pub mod window;

/// Name of the window; Windows' question about the network shows the same one,
/// from the program's description (`build.rs`).
pub const NAME: &str = "Conquest Launcher";
#[cfg(not(feature = "try-update"))]
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
#[cfg(feature = "try-update")]
pub const VERSION: &str = match option_env!("TRY_VERSION") { Some(v) => v, None => env!("CARGO_PKG_VERSION") };
/// Where players tell about faults.
pub const PROJECT: &str = "github.com/christianortel/LOTR-Conquest-Recomp/issues";

/// Makes the window look again; may be called from any thread.
pub type Wake = std::sync::Arc<dyn Fn() + Send + Sync>;

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    /// This test program once more, or a copy of it: sleeps a minute, without a window.
    pub fn sleeper(program: &std::path::Path) -> std::process::Child {
        use std::os::windows::process::CommandExt;
        const NO_WINDOW: u32 = 0x0800_0000;
        std::process::Command::new(program).args(["--exact", "game::tests::sleeper", "--ignored"]).stdout(std::process::Stdio::null()).creation_flags(NO_WINDOW).spawn().unwrap()
    }
    /// A new empty folder.
    pub fn folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("conquest-launcher-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }
}
