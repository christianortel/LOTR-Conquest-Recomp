//! "Conquest Launcher.exe". It lies beside "Conquest Rust.exe".
#![windows_subsystem = "windows"]

use launcher::app::App;
use launcher::game::Real;
use launcher::outside::Windows;
use launcher::real_net::RealNet;
use launcher::{win, window};
use std::sync::{Arc, Mutex};

fn main() {
    // Tries the ways to this PC without a window and writes what it found into the file.
    let mut args = std::env::args_os().skip(1);
    let first = args.next();
    if first.as_ref().is_some_and(|a| a == "--connection-test") {
        if let Some(file) = args.next() { launcher::check::run(std::path::Path::new(&file), args.next().and_then(|s| s.into_string().ok())); }
        return;
    }
    let home = std::env::current_exe().ok().and_then(|p| Some(p.parent()?.to_path_buf())).unwrap_or_default();
    // A second one would only be in the way of the first; it is shown instead.
    // After an update the old one is still there and waits until this one's window is.
    let updated = first.is_some_and(|a| a == launcher::update::AFTER);
    if !win::only_one(&home, updated) { return; }
    if !updated { launcher::update::tidy(&home); }
    launcher::errors::watch(home.join("user"), win::say_box);
    let made = window::run(|wake| {
        let own = home.join("user").join("launcher.ini");
        let lines = Arc::new(Mutex::new(Vec::new()));
        let log = lines.clone();
        let net = RealNet::new(&own, launcher::real_net::key(&own), launcher::lock::mode(), wake.clone(), Arc::new(move |s| launcher::app::keep_line(&log, s)));
        let mut app = App::new(Box::new(Windows { home: home.clone(), wake: wake.clone() }), Box::new(net), Box::new(Real::new(home, launcher::game::PROGRAM, wake)));
        app.log = lines;
        app
    }, None);
    if let Err(e) = made { win::say_box(&format!("The launcher could not open its window.\n\n{e}\n\nYou can still start \"Conquest Rust.exe\" and play alone.")); }
}
