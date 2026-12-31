//! Reads a file from the web with Windows' own WinHTTP: its check of certificates
//! and the proxy of this PC. The page sees the internet address of this PC and the name
//! "Conquest Launcher", nothing else: no cookies, no log-in, no version. Only https, also
//! wherever the page sends us on to.
//! A launcher that is asleep (`newest.rs`) does not even contain this.

use crate::lock::Mode;
use crate::win::wide;
use core::ffi::c_void;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};
use windows_sys::Win32::Networking::WinHttp::*;

/// For the whole question, however slowly the page answers.
const WHOLE: Duration = Duration::from_secs(10);
/// So long the launcher waits for an answer; then it counts as none.
pub const PATIENCE: Duration = Duration::from_secs(12);
/// So long a download may stand still.
const SILENCE: Duration = Duration::from_secs(30);
const PIECE: usize = 16 << 10;
/// GitHub's address for the newest release sends us on twice.
const ONWARD: usize = 5;
/// Longest address that a page may send us on to; GitHub's have about 1000 letters.
const LONGEST: usize = 4096;

/// Asks beside the window. In a locked run nobody is asked, and there is no answer.
pub fn ask(lock: Mode, address: &str, most: usize, wake: crate::Wake) -> Receiver<Option<Vec<u8>>> {
    let (send, answer) = channel();
    let address = address.to_string();
    if lock.may_look() { let _ = std::thread::Builder::new().spawn(move || { let _ = send.send(get(&address, most)); wake(); }); }
    answer
}

#[derive(Clone, Debug, PartialEq)]
pub struct Address { secure: bool, host: String, port: u16, path: String }
impl Address {
    pub fn read(s: &str) -> Option<Self> {
        let (secure, rest) = match s.strip_prefix("https://") { Some(rest) => (true, rest), None => (false, plain(s)?) };
        let (server, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (host, port) = match server.split_once(':') { Some((h, p)) => (h, p.parse().ok().filter(|p| *p != 0)?), None => (server, if secure { 443 } else { 80 }) };
        let fine = s.len() <= LONGEST && (1..=253).contains(&host.len()) && host.bytes().all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b)) && path.bytes().all(|b| b.is_ascii_graphic() && !b"\\#".contains(&b));
        fine.then(|| Self { secure, host: host.into(), port, path: if path.is_empty() { "/" } else { path }.into() })
    }
    /// Where the page sends us on to: the same server or another one, but never without https.
    fn onward(&self, to: &str) -> Option<Self> {
        if to.starts_with('/') && !to.starts_with("//") { return Self::read(&format!("http{}://{}:{}{to}", if self.secure { "s" } else { "" }, self.host, self.port)); }
        Self::read(to).filter(|a| a.secure || !self.secure)
    }
}
/// Without https only this crate's own tests ask, and only their servers on this PC. In the
/// player's program there is no such way (test `only_https` in tests/newest.rs).
#[cfg(not(any(test, feature = "try-update")))]
fn plain(_: &str) -> Option<&str> { None }
#[cfg(any(test, feature = "try-update"))]
fn plain(s: &str) -> Option<&str> {
    let rest = s.strip_prefix("http://")?;
    let ip: std::net::Ipv4Addr = rest.split([':', '/']).next()?.parse().ok()?;
    (ip.octets()[..2] == [127, 172]).then_some(rest)
}

struct Handle(*mut c_void);
impl Handle {
    fn new(h: *mut c_void) -> Option<Self> { (!h.is_null()).then_some(Self(h)) }
    fn set<T>(&self, option: u32, value: T) -> Option<()> { (unsafe { WinHttpSetOption(self.0, option, (&raw const value).cast(), size_of::<T>() as u32) } != 0).then_some(()) }
}
impl Drop for Handle { fn drop(&mut self) { unsafe { WinHttpCloseHandle(self.0) }; } }

/// What WinHTTP writes to and tells from its own threads. It belongs to the request and goes
/// with its last word, which can come after nobody waits for it any more.
struct Line { tell: Sender<(u32, Vec<u8>)>, piece: std::cell::UnsafeCell<[u8; PIECE]> }
unsafe extern "system" fn told(_: *mut c_void, line: usize, what: u32, data: *mut c_void, length: u32) {
    let line = line as *mut Line;
    if line.is_null() { return; }
    unsafe {
        let piece = if what == WINHTTP_CALLBACK_STATUS_READ_COMPLETE && length > 0 { std::slice::from_raw_parts(data.cast::<u8>(), length as usize).to_vec() } else { vec![] };
        let _ = (*line).tell.send((what, piece));
        if what == WINHTTP_CALLBACK_STATUS_HANDLE_CLOSING { drop(Box::from_raw(line)); }
    }
}
struct Request { handle: Handle, line: *mut Line, told: Receiver<(u32, Vec<u8>)>, until: std::cell::Cell<Instant> }
impl Request {
    fn new(server: &Handle, at: &Address, until: Instant) -> Option<Self> {
        let safe = if cfg!(any(test, feature = "try-update")) && !at.secure { 0 } else { WINHTTP_FLAG_SECURE };
        let handle = Handle::new(unsafe { WinHttpOpenRequest(server.0, wide("GET").as_ptr(), wide(&at.path).as_ptr(), std::ptr::null(), std::ptr::null(), std::ptr::null(), safe) })?;
        // Where it is sent on to is looked at here (`Address::onward`), not by Windows.
        handle.set(WINHTTP_OPTION_DISABLE_FEATURE, WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_KEEP_ALIVE)?;
        unsafe { WinHttpSetStatusCallback(handle.0, Some(told), WINHTTP_CALLBACK_FLAG_ALL_NOTIFICATIONS, 0) };
        let (tell, told) = channel();
        let line = Box::into_raw(Box::new(Line { tell, piece: [0; PIECE].into() }));
        // From here on `told` lets it go.
        if handle.set(WINHTTP_OPTION_CONTEXT_VALUE, line as usize).is_none() { drop(unsafe { Box::from_raw(line) }); return None; }
        Some(Self { handle, line, told, until: until.into() })
    }
    /// Waits until a step is done. Nothing: it failed, or the time is up.
    fn done(&self, begun: i32, step: u32) -> Option<Vec<u8>> {
        if begun == 0 { return None; }
        loop {
            let (what, piece) = self.told.recv_timeout(self.until.get().saturating_duration_since(Instant::now())).ok()?;
            if what == step { return Some(piece); }
            if what == WINHTTP_CALLBACK_STATUS_REQUEST_ERROR { return None; }
        }
    }
    fn number(&self, which: u32) -> Option<u32> {
        let (mut n, mut size) = (0u32, 4u32);
        (unsafe { WinHttpQueryHeaders(self.handle.0, which | WINHTTP_QUERY_FLAG_NUMBER, std::ptr::null(), (&raw mut n).cast(), &mut size, std::ptr::null_mut()) } != 0).then_some(n)
    }
}

/// The file at this address, if it comes in time and is not larger than `most`.
pub fn get(address: &str, most: usize) -> Option<Vec<u8>> { within(WHOLE, address, most) }
fn within(time: Duration, address: &str, most: usize) -> Option<Vec<u8>> { ask_for(time, address, most, &mut |_| true, false) }
/// A large file: it may take as long as it needs, but no step longer than `SILENCE`. `so_far`
/// hears how much is there, and says whether to go on.
pub fn load(address: &str, most: usize, so_far: &mut dyn FnMut(usize) -> bool) -> Option<Vec<u8>> { ask_for(SILENCE, address, most, so_far, true) }
fn ask_for(time: Duration, address: &str, most: usize, so_far: &mut dyn FnMut(usize) -> bool, each: bool) -> Option<Vec<u8>> {
    let mut until = Instant::now() + time;
    let mut at = Address::read(address)?;
    // Looking for a proxy may ask the home network; the tests stay on this PC.
    let proxy = if cfg!(test) { WINHTTP_ACCESS_TYPE_NO_PROXY } else { WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY };
    let session = Handle::new(unsafe { WinHttpOpen(wide(crate::NAME).as_ptr(), proxy, std::ptr::null(), std::ptr::null(), WINHTTP_FLAG_ASYNC) })?;
    for _ in 0..=ONWARD {
        if each { until = Instant::now() + time; }
        match one(&session, &at, most, until, so_far, each.then_some(time))? {
            Answer::File(all) => return Some(all),
            Answer::Onward(to) => at = at.onward(&to)?,
        }
    }
    None
}
enum Answer { File(Vec<u8>), Onward(String) }
fn one(session: &Handle, at: &Address, most: usize, until: Instant, so_far: &mut dyn FnMut(usize) -> bool, each: Option<Duration>) -> Option<Answer> {
    let server = Handle::new(unsafe { WinHttpConnect(session.0, wide(&at.host).as_ptr(), at.port, 0) })?;
    let r = Request::new(&server, at, until)?;
    let line = r.line;
    r.done(unsafe { WinHttpSendRequest(r.handle.0, std::ptr::null(), 0, std::ptr::null(), 0, 0, line as usize) }, WINHTTP_CALLBACK_STATUS_SENDREQUEST_COMPLETE)?;
    r.done(unsafe { WinHttpReceiveResponse(r.handle.0, std::ptr::null_mut()) }, WINHTTP_CALLBACK_STATUS_HEADERS_AVAILABLE)?;
    match r.number(WINHTTP_QUERY_STATUS_CODE)? {
        200 => {}
        301 | 302 | 303 | 307 | 308 => {
            let mut to = vec![0u16; LONGEST + 1];
            let mut size = (to.len() * 2) as u32;
            if unsafe { WinHttpQueryHeaders(r.handle.0, WINHTTP_QUERY_LOCATION, std::ptr::null(), to.as_mut_ptr().cast(), &mut size, std::ptr::null_mut()) } == 0 { return None; }
            return String::from_utf16(to.get(..size as usize / 2)?).ok().map(Answer::Onward);
        }
        _ => return None,
    }
    let length = r.number(WINHTTP_QUERY_CONTENT_LENGTH);
    if length.is_some_and(|n| n as usize > most) { return None; }
    let mut all = Vec::new();
    loop {
        if !so_far(all.len()) { return None; }
        if let Some(t) = each { r.until.set(Instant::now() + t); }
        let piece = r.done(unsafe { WinHttpReadData(r.handle.0, (*line).piece.get().cast(), PIECE as u32, std::ptr::null_mut()) }, WINHTTP_CALLBACK_STATUS_READ_COMPLETE)?;
        if piece.is_empty() { break; }
        all.extend(piece);
        if all.len() > most { return None; }
    }
    // Half a file can be a good one that says something else: 0.3.1 of 0.3.12.
    length.is_none_or(|n| n as usize == all.len()).then_some(Answer::File(all))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{SocketAddr, TcpListener, TcpStream};
    use std::sync::{Arc, Mutex};

    const FILE: &str = "version 0.3.2\nwords Fixes a crash with many soldiers.\n";
    type Asked = Arc<Mutex<Vec<String>>>;

    /// A server on this PC that hands every visitor to `answer`; tells what each one asked.
    fn server(ip: &str, answer: impl Fn(&str, &mut TcpStream) + Clone + Send + 'static) -> (SocketAddr, Asked) {
        let listener = TcpListener::bind((ip, 0)).unwrap();
        let (address, asked) = (listener.local_addr().unwrap(), Asked::default());
        let all = asked.clone();
        std::thread::spawn(move || for visitor in listener.incoming() {
            let mut visitor = visitor.unwrap();
            let (all, answer) = (all.clone(), answer.clone());
            std::thread::spawn(move || {
            let mut lines = BufReader::new(visitor.try_clone().unwrap());
            let mut request = String::new();
            while lines.read_line(&mut request).is_ok_and(|n| n > 2) {}
            all.lock().unwrap().push(request.clone());
            answer(&request, &mut visitor);
            });
        });
        (address, asked)
    }
    fn send(to: &mut TcpStream, head: &str, body: &str) { let _ = write!(to, "HTTP/1.1 {head}\r\nContent-Length: {}\r\n\r\n{body}", body.len()); }
    fn text(b: Option<Vec<u8>>) -> Option<String> { b.map(|b| String::from_utf8(b).unwrap()) }

    #[test]
    fn addresses() {
        let a = Address::read("https://example.org/some/releases/latest/download/newest.txt").unwrap();
        assert_eq!((a.secure, a.host.as_str(), a.port, a.path.as_str()), (true, "example.org", 443, "/some/releases/latest/download/newest.txt"));
        assert_eq!(Address::read("https://example.org:8443").map(|a| (a.port, a.path)), Some((8443, "/".into())));
        // On to another server with a long signed address, or to another place there.
        let long = format!("https://files.example.org/x/1?sp=r&sig={}%3D", "a".repeat(1500));
        assert_eq!(a.onward(&long).map(|a| (a.host, a.path.len())), Some(("files.example.org".into(), 1517)));
        assert_eq!(a.onward("/x/newest.txt"), Address::read("https://example.org/x/newest.txt"));
        for bad in ["http://example.org/x", "http://127.0.0.1/x", "HTTP://example.org/x", "ftp://example.org/x", "file:///C:/x", "//example.org/x", "newest.txt", "", "https://", "https:///x", "https://example.org:0/x", "https://example.org:99999/x", "https://a@example.org/x", "https://example.org\\x", "https://example.org/a b", "https://example.org/\u{f6}", "https://example.org/x\r\nCookie: y", "https://[::1]/x", "javascript:alert(1)", &format!("https://example.org/{}", "a".repeat(LONGEST))] {
            assert_eq!((Address::read(bad), a.onward(bad)), (None, None), "{bad:?}");
        }
        // These tests may ask their own servers without https, but https never leads there.
        let own = Address::read("http://127.172.1.1:80/x").unwrap();
        assert_eq!((own.secure, a.onward("http://127.172.1.1:80/x")), (false, None));
        for other in ["http://127.0.0.1/x", "http://127.172.1.example.org/x", "http://192.168.1.2/x"] { assert_eq!((Address::read(other), own.onward(other)), (None, None), "{other}"); }
    }

    /// What the page learns about a player.
    #[test]
    fn a_file_and_what_is_sent() {
        let (there, asked) = server("127.172.1.1", |_, to| send(to, "200 OK", FILE));
        let woken = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let w = woken.clone();
        let answer = ask(Mode::On, &format!("http://{there}/x/newest.txt?a=b"), 2048, Arc::new(move || { w.fetch_add(1, std::sync::atomic::Ordering::SeqCst); }));
        assert_eq!(text(answer.recv_timeout(PATIENCE).unwrap()).as_deref(), Some(FILE));
        let all = asked.lock().unwrap().clone();
        println!("{all:?}");
        let mut lines: Vec<&str> = all[0].lines().filter(|l| !l.is_empty()).collect();
        assert_eq!((all.len(), lines.remove(0)), (1, "GET /x/newest.txt?a=b HTTP/1.1"));
        lines.sort_unstable();
        assert_eq!(lines, ["Connection: Close", &format!("Host: {there}"), "User-Agent: Conquest Launcher"]);
        while woken.load(std::sync::atomic::Ordering::SeqCst) == 0 { std::thread::sleep(Duration::from_millis(1)); }
    }
    #[test]
    fn sent_on_to_another_server() {
        let (last, asked_last) = server("127.172.1.3", |_, to| send(to, "200 OK", FILE));
        let (first, asked) = server("127.172.1.2", move |asked, to| {
            if asked.starts_with("GET /latest ") { send(to, "302 Found\r\nSet-Cookie: who=anna\r\nLocation: /0.3.2", "") } else { send(to, &format!("302 Found\r\nSet-Cookie: who=anna; Path=/\r\nLocation: http://{last}/file"), "gone") }
        });
        assert_eq!(text(get(&format!("http://{first}/latest"), 2048)).as_deref(), Some(FILE));
        let all = [asked.lock().unwrap().clone(), asked_last.lock().unwrap().clone()].concat();
        assert_eq!(all.len(), 3);
        for a in &all { assert!(!a.to_lowercase().contains("cookie") && !a.contains("anna") && !a.contains("Referer"), "{a}"); }
    }
    #[test]
    fn answers_that_are_none() {
        let (elsewhere, asked_elsewhere) = server("127.172.1.5", |_, to| send(to, "200 OK", FILE));
        let elsewhere = elsewhere.port();
        let (there, asked) = server("127.172.1.4", move |asked, to| match asked.split(' ').nth(1).unwrap() {
            "/missing" => send(to, "404 Not Found", FILE),
            "/who" => send(to, "401 Unauthorized\r\nWWW-Authenticate: Negotiate\r\nWWW-Authenticate: NTLM\r\nWWW-Authenticate: Basic realm=\"x\"", FILE),
            "/round" => send(to, "302 Found\r\nLocation: /round", ""),
            "/nowhere" => send(to, "302 Found", ""),
            // An address of this PC, but none that the tests may ask.
            "/away" => send(to, &format!("302 Found\r\nLocation: http://127.0.0.1:{elsewhere}/"), ""),
            "/file" => send(to, "302 Found\r\nLocation: file:///C:/Windows/win.ini", ""),
            "/large" => send(to, "200 OK", &"a".repeat(2049)),
            "/endless" => { let _ = write!(to, "HTTP/1.1 200 OK\r\n\r\n"); while to.write_all(&[b'a'; 512]).is_ok() {} }
            "/half" => { let _ = write!(to, "HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\nversion 0.3.1"); }
            "/rubbish" => { let _ = to.write_all(&[0xff; 600]); }
            "/closed" => {}
            "/just-fits" => send(to, "200 OK", &"a".repeat(2048)),
            other => panic!("{other}"),
        });
        let from = |path: &str| get(&format!("http://{there}{path}"), 2048);
        for path in ["/missing", "/who", "/round", "/nowhere", "/away", "/file", "/large", "/endless", "/half", "/rubbish"] { assert_eq!(from(path), None, "{path}"); }
        let count = |path: &str| asked.lock().unwrap().iter().filter(|a| a.starts_with(&format!("GET {path} "))).count();
        // Nobody logs in, and nobody goes round for ever.
        assert_eq!((count("/who"), count("/round"), asked_elsewhere.lock().unwrap().len()), (1, 1 + ONWARD, 0));
        assert_eq!(from("/closed"), None);
        assert_eq!(from("/just-fits").map(|b| b.len()), Some(2048));
    }
    /// A download: longer than a question may take, and stopped at any time.
    #[test]
    fn a_large_file() {
        let whole: Vec<u8> = (0..3_000_000u32).map(|n| (n * 7 >> 3) as u8).collect();
        let sent = whole.clone();
        let (there, _) = server("127.172.1.14", move |asked, to| {
            let _ = write!(to, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", sent.len());
            if asked.contains("/slow") { for part in sent[..60 * PIECE].chunks(PIECE) { if to.write_all(part).is_err() { return; } std::thread::sleep(Duration::from_millis(20)); } }
            let _ = to.write_all(if asked.contains("/half") { &sent[..1_000_000] } else if asked.contains("/slow") { &sent[60 * PIECE..] } else { &sent });
        });
        let from = |path: &str, most: usize| { let mut seen = vec![]; let all = load(&format!("http://{there}{path}"), most, &mut |n| { seen.push(n); true }); (all, seen) };
        for path in ["/all", "/slow"] {
            let (all, seen) = from(path, whole.len());
            assert!(all.as_deref() == Some(&whole[..]) && seen[0] == 0 && seen.last() == Some(&whole.len()) && seen.is_sorted(), "{path}");
        }
        assert_eq!((from("/all", whole.len() - 1).0, from("/half", whole.len()).0), (None, None));
        let mut calls = 0;
        assert_eq!(load(&format!("http://{there}/all"), whole.len(), &mut |n| { calls += 1; n < 100_000 }), None);
        assert!(calls < 40, "{calls}");
        // No step may take too long, but all of them together may.
        let step = Duration::from_millis(500);
        let begun = Instant::now();
        assert!(ask_for(step, &format!("http://{there}/slow"), whole.len(), &mut |_| true, true).is_some() && begun.elapsed() > step);
        assert!(ask_for(step, &format!("http://{there}/slow"), whole.len(), &mut |_| true, false).is_none());
    }
    /// A server that is not there, one that says nothing, and one that says it very slowly:
    /// with https, as the player's launcher asks, and without.
    #[test]
    fn in_time() {
        let silent = TcpListener::bind("127.172.1.6:0").unwrap();
        // This address belongs to nobody once the listener is gone.
        let refused = TcpListener::bind("127.172.1.7:0").unwrap().local_addr().unwrap();
        let (slow, _) = server("127.172.1.8", |asked, to| {
            let whole = format!("HTTP/1.1 200 OK\r\nX: {}\r\n\r\n{}", if asked.contains("/head") { "a".repeat(100) } else { "a".into() }, "a".repeat(2000));
            for b in whole.bytes() { if to.write_all(&[b]).is_err() { return; } std::thread::sleep(Duration::from_millis(500)); }
        });
        let (talks, _) = server("127.172.1.9", |_, _| ());
        // No server for https: it gets the first words of a safe connection and answers in plain ones.
        let odd = TcpListener::bind("127.172.1.10:0").unwrap();
        let odd_at = odd.local_addr().unwrap();
        std::thread::spawn(move || for v in odd.incoming() { let mut v = v.unwrap(); let mut b = [0; 64]; let _ = v.read(&mut b); let _ = v.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 13\r\n\r\nversion 9.9.9"); });
        let all: Vec<_> = [
            format!("https://{refused}/newest.txt"), format!("https://{}/newest.txt", silent.local_addr().unwrap()), format!("https://{odd_at}/newest.txt"), format!("https://{talks}/x"),
            format!("http://{refused}/"), format!("http://{}/", silent.local_addr().unwrap()), format!("http://{slow}/head"), format!("http://{slow}/body"),
        ].into_iter().map(|address| std::thread::spawn(move || {
            let from = Instant::now();
            assert_eq!(get(&address, 2048), None, "{address}");
            println!("{address}: {:?}", from.elapsed());
            assert!(from.elapsed() < PATIENCE, "{address}: {:?}", from.elapsed());
        })).collect();
        let failed = all.into_iter().filter_map(|t| t.join().err()).count();
        assert_eq!(failed, 0);
    }
    /// The time is up at any moment of an answer: what WinHTTP still writes and tells then
    /// must have its place.
    #[test]
    fn given_up_in_the_middle() {
        let (there, _) = server("127.172.1.13", |asked, to| {
            let n: u64 = asked.split(['/', ' ']).nth(2).unwrap().parse().unwrap();
            for part in ["HTTP/1.1 200 OK\r\nContent-Le", "ngth: 54\r\n\r\n", &FILE[..20], &FILE[20..]] { std::thread::sleep(Duration::from_millis(n % 7)); let _ = to.write_all(part.as_bytes()); }
        });
        let all: Vec<_> = (0..8).map(|t| std::thread::spawn(move || (0..150u64).filter(|n| {
            let got = text(within(Duration::from_millis((n * 13 + t) % 40), &format!("http://{there}/{}", n + t), 2048));
            assert!(got.is_none() || got.as_deref() == Some(FILE));
            got.is_some()
        }).count())).collect();
        let good: usize = all.into_iter().map(|t| t.join().unwrap()).sum();
        println!("{good} of 1200 in time");
        assert!((100..1150).contains(&good), "{good}");
    }
    #[test]
    fn a_locked_run_asks_nobody() {
        let (there, asked) = server("127.172.1.11", |_, to| send(to, "200 OK", FILE));
        let address = format!("http://{there}/");
        for lock in [Mode::Off, Mode::Test("127.172.1.11".parse().unwrap())] {
            // Nobody holds the other end any more: there is no thread.
            assert_eq!(ask(lock, &address, 2048, Arc::new(|| panic!("woken"))).try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected), "{lock:?}");
        }
        assert!(ask(Mode::On, &address, 2048, Arc::new(|| ())).recv_timeout(PATIENCE).unwrap().is_some());
        assert_eq!(asked.lock().unwrap().len(), 1);
    }

    const WAITS_AT: &str = "LAUNCHER_TEST_WAITS_AT";
    /// Whoever closes the launcher while a page does not answer does not wait for it: the
    /// test starts itself a second time, and that one ends in the middle of the question.
    #[test]
    fn nobody_waits_at_the_end() {
        use std::os::windows::process::CommandExt;
        if let Some(address) = std::env::var_os(WAITS_AT) {
            let _answer = ask(Mode::On, address.to_str().unwrap(), 2048, Arc::new(|| ()));
            std::thread::sleep(Duration::from_millis(700));
            std::process::exit(0);
        }
        for kind in ["http", "https"] {
            let silent = TcpListener::bind("127.172.1.12:0").unwrap();
            const NO_WINDOW: u32 = 0x0800_0000;
            let mut second = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", "web::tests::nobody_waits_at_the_end"]).env(WAITS_AT, format!("{kind}://{}/", silent.local_addr().unwrap())).stdout(std::process::Stdio::null()).creation_flags(NO_WINDOW).spawn().unwrap();
            let _visitor = silent.accept().unwrap();
            let from = Instant::now();
            assert!(second.wait().unwrap().success());
            println!("{kind}: ended {:?} after it had asked, and meant to end after 700 ms", from.elapsed());
            assert!(from.elapsed() < Duration::from_secs(2), "{:?}", from.elapsed());
        }
    }
}
