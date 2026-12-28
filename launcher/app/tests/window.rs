//! Opens the real window, but never shows it, and looks at what it would show.

mod pretend;
use launcher::window::{Trial, run};
use std::sync::mpsc::channel;
use std::time::Duration;

#[test]
fn the_window_shows_the_first_page() {
    let (send, result) = channel();
    let trial = Trial { time: Duration::from_secs(1), done: Box::new(move |pixels, width, slowest| send.send((pixels, width, slowest)).unwrap()) };
    run(|_| pretend::launcher("window", false).0, Some(trial)).unwrap();
    let (pixels, width, slowest) = result.recv_timeout(Duration::from_secs(1)).unwrap();
    println!("{width} x {}, slowest picture {slowest:?}", pixels.len() / width);
    // The gold band of the one that is lit, and the grey ones of the two others.
    for (r, g, b) in [(0x84, 0x70, 0x2f), (0x44, 0x45, 0x4b)] {
        let near = |p: u32, c: u32, shift: u32| (p >> shift & 0xff).abs_diff(c) < 7;
        let n = pixels.iter().filter(|&&p| near(p, r, 16) && near(p, g, 8) && near(p, b, 0)).count();
        assert!(n > 1000, "{n} pixels of {r:x}{g:x}{b:x}");
    }
}
