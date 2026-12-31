//! Everything the launcher does with the PC around it, behind one interface so
//! that tests can pretend it.

use crate::files::{self, Report};
use crate::newest;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

/// A search or check that runs beside the window.
pub struct Look {
    pub result: Receiver<Option<Report>>,
    /// Where it is looking right now.
    pub place: Arc<Mutex<PathBuf>>,
}

pub trait Outside {
    /// Folder of the launcher and the game's program.
    fn home(&self) -> PathBuf;
    /// Whether that program is really there.
    fn program_there(&self) -> bool { true }
    /// Looks in all the usual places; `given` is the folder in the settings.
    fn search(&self, given: &str) -> Look;
    fn check(&self, folder: &Path) -> Look;
    /// Wakes the window, from any thread.
    fn wake(&self) -> crate::Wake { Arc::new(|| ()) }
    /// Where the game was the last time, without looking for it: its pictures can be
    /// there with the first page.
    fn known_game(&self, _given: &str) -> Option<PathBuf> { None }
    /// Where the letters and pictures of this game are read; none: the plain look.
    fn art(&self, game: &Path) -> Option<PathBuf> { Some(game.into()) }
    /// The page with newer versions of Conquest Rust. Empty: there is none, and nothing is said of it.
    fn download_page(&self) -> &str { if newest::AWAKE { newest::PAGE } else { "" } }
    /// Whether anybody may be asked which version is the newest: not in a locked run.
    fn may_ask(&self) -> bool { false }
    /// Asks, beside the window: the file as it came, or nothing.
    fn ask_newest(&self) -> Receiver<Option<Vec<u8>>> { std::sync::mpsc::channel().1 }
    /// Whether the launcher may bring the new version itself, and not only show its page.
    fn can_update(&self) -> bool { false }
    fn update(&self) -> crate::update::Job { crate::update::Job::new() }
    /// Lets the player choose a folder.
    fn choose_folder(&self, start: &Path) -> Receiver<Option<PathBuf>>;
    /// Opens a folder, file or web page in Windows.
    fn open(&self, what: &str) -> bool;
    fn open_firewall(&self);
    /// Size and rate of the main screen, and all sizes it offers.
    fn screen(&self) -> ((u32, u32, u32), Vec<(u32, u32)>);
    /// Where a report goes, and the day for its name.
    fn desktop(&self) -> PathBuf;
    fn today(&self) -> [u16; 5];
    fn stay_awake(&self, on: bool);
}

pub struct Windows {
    pub home: PathBuf,
    pub wake: crate::Wake,
}
impl Windows {
    fn beside(&self, work: impl FnOnce(&Mutex<PathBuf>) -> Option<Report> + Send + 'static) -> Look {
        let (send, result) = std::sync::mpsc::channel();
        let place = Arc::new(Mutex::new(PathBuf::new()));
        let (wake, now) = (self.wake.clone(), place.clone());
        std::thread::spawn(move || { let r = work(&now); let _ = send.send(r); wake(); });
        Look { result, place }
    }
    /// In a locked run nothing may appear on the screen of whoever uses the PC: a file says
    /// what would have been opened.
    fn locked(&self, what: &str) -> bool {
        if crate::lock::mode() == crate::lock::Mode::On { return false; }
        let file = self.home.join("user").join("opened.txt");
        let before = std::fs::read_to_string(&file).unwrap_or_default();
        let _ = std::fs::write(file, format!("{before}{what}\r\n"));
        true
    }
    fn system(&self) -> Vec<PathBuf> { vec![crate::win::system32(), self.home.clone()] }
}
impl Outside for Windows {
    fn home(&self) -> PathBuf { self.home.clone() }
    fn program_there(&self) -> bool { self.home.join(crate::game::PROGRAM).is_file() }
    fn search(&self, given: &str) -> Look {
        let (home, given, system) = (self.home.clone(), given.to_string(), self.system());
        self.beside(move |now| files::search(&home, &given, &files::usual_places(&home), &system, now))
    }
    fn check(&self, folder: &Path) -> Look {
        let (folder, system) = (folder.to_path_buf(), self.system());
        self.beside(move |_| Some(files::check(&files::plain(&files::meant(&folder)), &system)))
    }
    fn wake(&self) -> crate::Wake { self.wake.clone() }
    fn known_game(&self, given: &str) -> Option<PathBuf> {
        // Asked before the window is there. A drive that sleeps, or one in the network that is
        // gone, answers after many seconds: then the pictures come when the search has ended.
        let (send, found) = std::sync::mpsc::channel();
        let all = files::port_places(&self.home, given);
        std::thread::spawn(move || { let _ = send.send(all.into_iter().find(|d| d.join(files::PROGRAM).is_file()).map(|d| files::plain(&d))); });
        found.recv_timeout(std::time::Duration::from_millis(300)).ok().flatten()
    }
    fn may_ask(&self) -> bool { newest::AWAKE && crate::lock::mode().may_look() }
    fn ask_newest(&self) -> Receiver<Option<Vec<u8>>> {
        // The compiler leaves out what comes after this as long as there is no address.
        if !newest::AWAKE { return std::sync::mpsc::channel().1; }
        crate::web::ask(crate::lock::mode(), &crate::update::Source::real().file, newest::MOST, self.wake.clone())
    }
    fn can_update(&self) -> bool { self.may_ask() }
    fn update(&self) -> crate::update::Job { crate::update::start(self.home.clone(), crate::update::Source::real(), self.wake.clone()) }
    fn choose_folder(&self, start: &Path) -> Receiver<Option<PathBuf>> {
        let (send, result) = std::sync::mpsc::channel();
        let (wake, start) = (self.wake.clone(), start.to_path_buf());
        std::thread::spawn(move || {
            let mut d = rfd::FileDialog::new().set_title("Choose the folder with Conquest.exe");
            if start.is_dir() { d = d.set_directory(start); }
            let _ = send.send(d.pick_folder());
            wake();
        });
        result
    }
    fn open(&self, what: &str) -> bool { if self.locked(what) { return true; } crate::win::open(what) }
    fn open_firewall(&self) {
        if self.locked("Windows' page of the firewall") { return; }
        let _ = std::process::Command::new(crate::win::windows().join("System32\\control.exe")).args(["/name", "Microsoft.WindowsFirewall", "/page", "pageConfigureApps"]).spawn();
    }
    fn screen(&self) -> ((u32, u32, u32), Vec<(u32, u32)>) { crate::win::screen_modes() }
    fn desktop(&self) -> PathBuf { crate::win::desktop_folder().unwrap_or_else(|| self.home.clone()) }
    fn today(&self) -> [u16; 5] { crate::win::today() }
    fn stay_awake(&self, on: bool) { crate::win::stay_awake(on) }
}
