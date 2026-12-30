//! The talk with the meeting server (crate `meet`), through the same port as the
//! game: only so the server sees the address that the others have to use.
//!
//! In this library a packet that goes by the server has an address too, one that
//! exists nowhere else: `[100:0:x:x::1]:1`, with the guest's channel in it. So a
//! connection can change between the server and a direct way like between any two.
use crate::wire::{Wire, Wires};
use meet::client::{Client, Heard, Role, Status};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

/// The server as long as the player enters none (`use_server = no` in launcher.ini: none at all).
/// Empty: there is none, and everything works without. A name, so that it can move. "meet.example.org" or "203.0.113.7:2370".
pub const SERVER: &str = "conquest-recomp.duckdns.org";

pub fn by_server(channel: u32) -> SocketAddr { (Ipv6Addr::new(0x100, 0, (channel >> 16) as u16, channel as u16, 0, 0, 0, 1), 1).into() }
pub fn channel(a: SocketAddr) -> Option<u32> {
    match a.ip() { IpAddr::V6(ip) if ip.segments()[..2] == [0x100, 0] => { let s = ip.segments(); Some(u32::from(s[2]) << 16 | u32::from(s[3])) } _ => None }
}
/// Only a name or address with an optional port, for the settings and invites.
pub fn server_name(text: &str) -> Option<String> {
    let t = text.trim();
    let (name, port) = match t.parse::<IpAddr>() {
        Ok(IpAddr::V6(ip)) => (format!("[{ip}]"), None),
        Ok(_) => (t.to_string(), None),
        Err(_) => match t.rsplit_once(':') { Some((n, p)) => (n.to_string(), Some(p.parse::<u16>().ok().filter(|p| *p > 0)?)), None => (t.to_string(), None) },
    };
    let plain = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')).map_or_else(|| name.len() <= 60 && name.contains(['.']) && !name.starts_with(['.', '-']) && name.chars().all(|c| c.is_ascii_alphanumeric() || ".-".contains(c)), |n| n.parse::<Ipv6Addr>().is_ok());
    plain.then(|| match port { Some(p) if p != meet::PORT => format!("{name}:{p}"), _ => name })
}

/// Asks Windows for the server's addresses. None: not asked, because a test that is confined
/// to this PC (`confined`) must not ask the internet for a name.
fn find(name: &str, confined: bool) -> Option<Vec<SocketAddr>> {
    let whole = if name.parse::<SocketAddr>().is_ok() || !name.ends_with(']') && name.contains(':') { name.to_string() } else { format!("{name}:{}", meet::PORT) };
    if confined && whole.parse::<SocketAddr>().is_err() { return None; }
    Some(whole.to_socket_addrs().map(|a| a.collect()).unwrap_or_default())
}

pub struct Meeting { pub name: String, client: Mutex<Client>, at: Mutex<Option<SocketAddr>>, silent_since: AtomicU64, closed: AtomicBool, /** Its name leads nowhere: perhaps it is mistyped. Whether that was told. */ lost: AtomicBool, told: AtomicBool }
/// So long a name may take: Windows needs seconds for it when the PC has just woken up.
const FOUND: u64 = 8000;
impl Meeting {
    /// `may`: which addresses the server may have.
    pub fn new(name: String, private: [u8; 32], role: Role, may: impl Fn(IpAddr) -> bool + Send + 'static) -> Arc<Self> {
        let me = Arc::new(Self { name, client: Mutex::new(Client::new(private, role)), at: Mutex::default(), silent_since: AtomicU64::new(0), closed: AtomicBool::new(false), lost: AtomicBool::new(false), told: AtomicBool::new(false) });
        // Windows may need seconds to find an address, or be offline at first. Without
        // this thread it is as if the server did not answer.
        let weak = Arc::downgrade(&me);
        let _ = crate::thread("tunnel name", move || {
            // An address on the internet that belongs to nobody.
            let confined = !may(Ipv4Addr::new(203, 0, 113, 1).into());
            let (mut failed, start) = (0, crate::now());
            while let Some(me) = weak.upgrade() {
            if me.closed.load(Relaxed) { break; }
            let since = me.silent_since.load(Relaxed);
            if me.at.lock().unwrap().is_none() || since != 0 && crate::now() > since + 30_000 {
                me.silent_since.store(0, Relaxed);
                let mut all = find(&me.name, confined).unwrap_or_default();
                all.retain(|a| may(a.ip()));
                // Nearly everybody has the older kind of address, and two sides can
                // meet directly only with the same kind.
                all.sort_by_key(|a: &SocketAddr| a.is_ipv6());
                if let Some(a) = all.first() { let mut at = me.at.lock().unwrap(); if *at != Some(*a) { *at = Some(*a); drop(at); me.client.lock().unwrap().again(); } failed = 0; me.lost.store(false, Relaxed); } else { failed += 1; if me.at.lock().unwrap().is_none() && crate::now() > start + FOUND { me.lost.store(true, Relaxed); } }
            }
            drop(me);
            // A name that is not found: soon again at first, then rarely.
            std::thread::sleep(std::time::Duration::from_millis(if failed > 3 { 5000 } else { 500 }));
            }
        });
        me
    }
    /// Nobody uses it any more: no name is looked up from now on.
    pub fn close(&self) { self.closed.store(true, Relaxed); }
    pub fn is(&self, from: SocketAddr) -> bool { *self.at.lock().unwrap() == Some(from) }
    pub fn status(&self) -> Status { if self.lost.load(Relaxed) { Status::Silent } else { self.client.lock().unwrap().status() } }
    /// The server knows this PC, and for a guest also the game.
    pub fn ready(&self) -> bool { matches!(self.status(), Status::Ready(h) if h.good()) }

    fn send(&self, wires: &[Arc<dyn Wire>], p: &[u8]) -> bool {
        let Some(at) = *self.at.lock().unwrap() else { return false };
        wires.iter().filter(|w| w.reaches(at)).any(|w| w.send(at, p).is_ok())
    }
    pub fn relay(&self, wires: &[Arc<dyn Wire>], channel: u32, data: &[u8]) -> bool {
        let p = self.client.lock().unwrap().wrap(channel, data);
        p.is_some_and(|p| self.send(wires, &p))
    }
    /// Does something with the client and sends what comes of it.
    pub fn with<T>(&self, wires: &Wires, work: impl FnOnce(&mut Client) -> T) -> T {
        let mut c = self.client.lock().unwrap();
        let t = work(&mut c);
        let out = c.take();
        drop(c);
        for p in out { self.send(&wires.0, &p); }
        t
    }
    /// True: the player should hear of it.
    pub fn tick(&self, wires: &Wires) -> bool {
        // Before the address is known nothing counts as asked.
        let lost = self.lost.load(Relaxed);
        if self.at.lock().unwrap().is_none() { return self.told.swap(lost, Relaxed) != lost; }
        let (before, after) = self.with(wires, |c| { let b = c.status(); c.tick(crate::now()); (b, c.status()) });
        if after != Status::Silent { self.silent_since.store(0, Relaxed); } else if self.silent_since.load(Relaxed) == 0 { self.silent_since.store(crate::now(), Relaxed); }
        before != after
    }
    pub fn heard(&self, wires: &Wires, p: &[u8]) -> Heard { self.with(wires, |c| c.heard(crate::now(), p)) }
}

#[test]
fn names() {
    for (a, b) in [("meet.example.org", Some("meet.example.org")), (" meet.example.org:2370 ", Some("meet.example.org")), ("meet.example.org:99", Some("meet.example.org:99")), ("203.0.113.7", Some("203.0.113.7")), ("203.0.113.7:5", Some("203.0.113.7:5")), ("2001:db8::7", Some("[2001:db8::7]")), ("[2001:db8::7]:5", Some("[2001:db8::7]:5")),
        ("", None), ("hello", None), ("a b.c", None), ("x.y:z", None), ("x.y:0", None), ("http://x.y/", None), ("[x]", None), ("\u{e4}.de", None)] { assert_eq!(server_name(a).as_deref(), b, "{a}"); }
    for c in [0, 1, 70_000, u32::MAX] { assert_eq!(channel(by_server(c)), Some(c)); }
    assert_eq!(channel("[2001:db8::1]:1".parse().unwrap()), None);
}

/// A server that is not found is looked for seldom, and not at all once nobody needs it.
/// An address that may not be used takes the same way as a name that is not found.
#[test]
fn a_name_that_leads_nowhere() {
    let looks = Arc::new(AtomicU64::new(0));
    let count = looks.clone();
    let m = Meeting::new("203.0.113.9".into(), [1; 32], Role::Reader, move |ip| { if ip != IpAddr::from([203, 0, 113, 1]) { count.fetch_add(1, Relaxed); } false });
    std::thread::sleep(std::time::Duration::from_secs(8));
    let n = looks.load(Relaxed);
    assert!((4..=6).contains(&n), "{n} in 8 s");
    m.close();
    std::thread::sleep(std::time::Duration::from_secs(6));
    assert!(looks.load(Relaxed) <= n + 1);
    assert_eq!(find("meet.example.org", true), None);
    assert_eq!(find("meet.example.org:99", true), None);
    assert_eq!(find("127.0.0.1:5", true), Some(vec![([127, 0, 0, 1], 5).into()]));
}

/// Whoever has mistyped the address must not read for ever that the list is on its way. (A test
/// asks nobody for a name: here none is ever found.)
#[test]
fn a_mistyped_address() {
    let told = Arc::new(AtomicU64::new(0));
    let count = told.clone();
    let t = crate::now();
    let list = crate::Public::look(crate::Settings { notify: Some(Arc::new(move || { count.fetch_add(1, Relaxed); })), ..crate::Settings::on_this_pc(Ipv4Addr::new(127, 81, 9, 1)) }, "meet.example.org").unwrap();
    while list.answers().is_none() { assert!(crate::now() < t + 15_000); std::thread::sleep(std::time::Duration::from_millis(50)); }
    println!("after {} ms", crate::now() - t);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert_eq!((list.answers(), list.other_version(), told.load(Relaxed)), (Some(false), false, 1));
    assert!(crate::now() > t + FOUND, "but not before Windows had its time");
}
