//! What happens when the launcher itself has an error.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Where it is written down, in the folder `user`.
pub const FILE: &str = "launcher-error.txt";
const WORDS: &str = "The launcher has stopped because of an error.\n\nIf you are playing with others, finish first: the connection ends when you close this message.\n\nThen start the launcher again. In Help you can save a report about it.";

/// From now on an error is written into a file and told by `say`; without this the
/// window would only vanish.
pub fn watch(user: PathBuf, say: fn(&str)) {
    static TOLD: AtomicBool = AtomicBool::new(false);
    std::panic::set_hook(Box::new(move |why| {
        // The thread that reads the game's pictures: only they are lost, and the launcher goes on
        // with its plain look. It must not end with that, else it could never be opened again
        // with this copy of the game. The finished program cannot unwind (`panic = "abort"`).
        if std::thread::current().name() == Some(crate::game_art::THREAD) {
            let _ = std::fs::write(user.join(FILE), format!("Pictures of the game, Conquest Launcher {}: {why}\n", crate::VERSION));
            crate::game_art::BROKEN.store(true, Ordering::Relaxed);
            loop { std::thread::park(); }
        }
        // Others that follow from the first one wait; the program ends with that.
        if TOLD.swap(true, Ordering::Relaxed) { loop { std::thread::park(); } }
        let [y, m, d, h, min] = crate::win::today();
        let _ = std::fs::write(user.join(FILE), format!("{y}-{m:02}-{d:02} {h:02}:{min:02}, Conquest Launcher {}: {why}\n", crate::VERSION));
        // In a thread of its own: a message box handles messages, and the window's thread is
        // in the middle of something. The connection goes on until the box is closed.
        let _ = std::thread::spawn(move || say(WORDS)).join();
    }));
}
