//! A word about a newer version, in the launcher as the player gets it: this test uses the
//! library in the same shape as the program does. What the launcher makes of an answer is
//! in journeys.rs, the questions themselves in src/web.rs.

use launcher::outside::{Outside, Windows};
use std::io::ErrorKind;
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::mpsc::TryRecvError;

/// Without https the player's program asks nobody, not even on this PC. Only the tests in
/// src/web.rs are built with that way.
#[test]
fn only_https() {
    let server = TcpListener::bind("127.172.2.1:0").unwrap();
    server.set_nonblocking(true).unwrap();
    let address = server.local_addr().unwrap();
    assert_eq!(launcher::web::Address::read(&format!("http://{address}/newest.txt")), None);
    assert_eq!(launcher::web::get(&format!("http://{address}/newest.txt"), 2048), None);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(server.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
}

/// As long as no address is filled in there is no question and no thread, also without a lock.
#[test]
fn asleep() {
    if launcher::newest::AWAKE { return; }
    let pc = Windows { home: std::env::temp_dir(), wake: Arc::new(|| panic!("woken")) };
    assert_eq!((pc.download_page(), pc.may_ask()), ("", false));
    // A thread would still hold the other end.
    assert_eq!(pc.ask_newest().try_recv(), Err(TryRecvError::Disconnected));
}
