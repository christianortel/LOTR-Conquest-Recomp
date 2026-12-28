//! Asks the router to let the other players' packets through to this PC: UPnP,
//! and the two simpler protocols NAT-PMP and PCP. Each is a `Way`; all look side
//! by side, then the first that can opens the port. What was opened is closed
//! again at the end, and closes by itself after twenty minutes if the PC is switched off.
use crate::addresses::{Mine, is_public, is_shared, routers};
use crate::seal::random;
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, TcpStream, UdpSocket};
use std::time::{Duration, Instant};

/// One way by which others reach this PC. A meeting server or a relay would be
/// further ones: they too end in addresses for the invite.
pub trait Way: Send {
    /// For the report.
    fn name(&self) -> &'static str;
    /// Looks whether it could work, without changing anything. `over` says when to give up.
    fn look(&mut self, over: &(dyn Fn() -> bool + Sync)) -> bool;
    /// Opens the way to this PC's port, or keeps it open.
    fn open(&mut self, port: u16) -> Result<Opened, Closed>;
    fn close(&mut self);
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opened {
    /// Where others reach this PC now.
    pub addresses: Vec<SocketAddr>,
    /// Must be opened again before this time is over.
    pub seconds: u32,
}
/// Not opened. `outside`: the router's own address, if it says it; with a port that
/// is open by hand the invite works all the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Closed { pub outside: Option<Ipv4Addr> }

/// Where routers are asked. Only tests change it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouterPlace { upnp: SocketAddrV4, pmp: u16, pretended: Option<Mine> }
impl Default for RouterPlace {
    fn default() -> Self { Self { upnp: SocketAddrV4::new(Ipv4Addr::new(239, 255, 255, 250), 1900), pmp: 5351, pretended: None } }
}
impl RouterPlace {
    /// A pretended router on this PC.
    pub fn pretend(router: Ipv4Addr, upnp: u16, pmp: u16, me: Ipv4Addr) -> Self {
        assert!(router.is_loopback() && me.is_loopback());
        Self { upnp: SocketAddrV4::new(router, upnp), pmp, pretended: Some(Mine { ip: me.into(), prefix: 0, router: Some(router.into()), out: true }) }
    }
    fn mine(&self) -> Vec<Mine> { self.pretended.clone().map_or_else(crate::addresses::mine, |m| vec![m]) }
    /// This PC's address and the router's, for the network by which it goes out.
    fn routers(&self) -> Vec<(Ipv4Addr, Ipv4Addr)> { routers(&self.mine()) }
    pub fn ways(&self) -> Vec<Box<dyn Way>> {
        vec![Box::new(Pmp { place: self.clone(), found: Vec::new(), open: None, nonce: random() }), Box::new(Upnp { place: self.clone(), found: Vec::new(), open: None, pinhole: None })]
    }
}

/// Asked for again every five minutes. Who crashes cannot close it any more; nothing
/// listens there then, but it should not stay open for long.
const LEASE: u32 = 1200;
/// Other ports outside if another PC at home has this one.
fn ports(port: u16) -> [u16; 4] { let r = u16::from_le_bytes(random()); [port, port.wrapping_add(1).max(1024), 20000 + r % 20000, 40000 + r % 20000] }

// ---------------------------------------------------------------- NAT-PMP, PCP

struct Pmp { place: RouterPlace, found: Vec<Pm>, open: Option<(Pm, u16, u16)>, nonce: [u8; 12] }
#[derive(Clone, Copy)]
struct Pm { me: Ipv4Addr, router: Ipv4Addr, pcp: bool }

fn mapped(ip: Ipv4Addr) -> [u8; 16] { ip.to_ipv6_mapped().octets() }
impl Pmp {
    /// Sends questions up to three times; the answer must come from the router.
    fn ask(&self, r: Pm, questions: &[&[u8]], good: impl Fn(&[u8]) -> bool) -> Option<Vec<u8>> {
        let s = UdpSocket::bind((r.me, 0)).ok()?;
        let to = SocketAddr::from((r.router, self.place.pmp));
        let mut b = [0u8; 1100];
        for wait in [250, 500, 750] {
            for q in questions { let _ = s.send_to(q, to); }
            let end = Instant::now() + Duration::from_millis(wait);
            while let Some(left) = end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero()) {
                let _ = s.set_read_timeout(Some(left));
                match s.recv_from(&mut b) { Ok((n, from)) if from == to && good(&b[..n]) => return Some(b[..n].to_vec()), Ok(_) => {} Err(_) => break }
            }
        }
        None
    }
    fn outside(&self, r: Pm) -> Option<Ipv4Addr> {
        let a = self.ask(r, &[&[0, 0]], |b| b.len() >= 12 && b[..4] == [0, 128, 0, 0])?;
        Some(Ipv4Addr::new(a[8], a[9], a[10], a[11]))
    }
    fn map(&self, r: Pm, inside: u16, outside: u16, seconds: u32) -> Option<(SocketAddrV4, u32)> {
        if r.pcp {
            let mut q = vec![2, 1, 0, 0];
            q.extend(seconds.to_be_bytes());
            q.extend(mapped(r.me));
            q.extend(self.nonce);
            q.extend([17, 0, 0, 0]);
            q.extend(inside.to_be_bytes());
            q.extend(outside.to_be_bytes());
            q.extend(mapped(Ipv4Addr::UNSPECIFIED));
            let a = self.ask(r, &[&q], |b| b.len() >= 60 && b[..2] == [2, 0x81] && b[24..36] == self.nonce)?;
            if a[3] != 0 { return None; }
            let ip = Ipv6Addr::from(<[u8; 16]>::try_from(&a[44..60]).unwrap()).to_ipv4_mapped()?;
            return Some((SocketAddrV4::new(ip, u16::from_be_bytes([a[42], a[43]])), u32::from_be_bytes(a[4..8].try_into().unwrap())));
        }
        let mut q = vec![0, 1, 0, 0];
        q.extend(inside.to_be_bytes());
        q.extend(outside.to_be_bytes());
        q.extend(seconds.to_be_bytes());
        let a = self.ask(r, &[&q], |b| b.len() >= 16 && b[..2] == [0, 129] && b[8..10] == inside.to_be_bytes())?;
        if a[2..4] != [0, 0] { return None; }
        let port = u16::from_be_bytes([a[10], a[11]]);
        let ip = if seconds == 0 { Ipv4Addr::UNSPECIFIED } else { self.outside(r)? };
        Some((SocketAddrV4::new(ip, port), u32::from_be_bytes(a[12..16].try_into().unwrap())))
    }
}
impl Way for Pmp {
    fn name(&self) -> &'static str { "PCP/NAT-PMP" }
    fn look(&mut self, _over: &(dyn Fn() -> bool + Sync)) -> bool {
        self.found.clear();
        for (me, router) in self.place.routers() {
            // Both versions at once: most routers know neither, and nobody wants to wait twice.
            let newer = [&[2, 0, 0, 0, 0, 0, 0, 0][..], &mapped(me)].concat();
            if let Some(a) = self.ask(Pm { me, router, pcp: false }, &[&[0, 0], &newer], |b| b.len() >= 8 && (b[0] == 0 || b[0] == 2) && b[1] == 128 && b[2..4] == [0, 0]) {
                self.found.push(Pm { me, router, pcp: a[0] == 2 });
                return true;
            }
        }
        false
    }
    fn open(&mut self, port: u16) -> Result<Opened, Closed> {
        let mut closed = Closed::default();
        // From cable to Wi-Fi or back: the port still leads to the old address. Only from
        // there can it be closed, if that card is still on; else it closes by itself.
        if let Some((old, inside, _)) = self.open && self.found.iter().any(|r| r.router == old.router && r.me != old.me) && !self.found.iter().any(|r| r.me == old.me) {
            self.map(old, inside, 0, 0);
            // The new address asks for the same port outside: friends have it in their invite.
            if let Some(o) = &mut self.open { o.0.me = self.found[0].me; }
        }
        for r in self.found.clone() {
            // PCP first; a router may know only its predecessor after all.
            for r in [Some(r), r.pcp.then_some(Pm { pcp: false, ..r })].into_iter().flatten() {
                let want = self.open.map_or(port, |o| o.2);
                let Some((at, seconds)) = self.map(r, port, want, LEASE) else { continue };
                closed.outside = Some(*at.ip());
                self.open = Some((r, port, at.port()));
                if !is_shared(*at.ip()) && at.port() != 0 { return Ok(Opened { addresses: vec![at.into()], seconds: seconds.clamp(60, LEASE) }); }
                self.close();
                return Err(closed);
            }
            if closed.outside.is_none() { closed.outside = self.outside(Pm { pcp: false, ..r }); }
        }
        Err(closed)
    }
    fn close(&mut self) {
        if let Some((r, inside, _)) = self.open.take() { self.map(r, inside, 0, 0); }
    }
}

// ---------------------------------------------------------------- UPnP

struct Upnp { place: RouterPlace, found: Vec<Gateway>, open: Option<(Gateway, u16)>, pinhole: Option<(Gateway, String, IpAddr)> }
/// A service of a router and where to talk to it.
#[derive(Clone, Debug, PartialEq)]
struct Gateway { at: SocketAddr, path: String, service: String, me: Ipv4Addr }

impl Way for Upnp {
    fn name(&self) -> &'static str { "UPnP" }
    fn look(&mut self, over: &(dyn Fn() -> bool + Sync)) -> bool {
        self.found.clear();
        let sockets: Vec<(Ipv4Addr, Ipv4Addr, UdpSocket)> = self.place.routers().into_iter().filter_map(|(me, router)| {
            let s = UdpSocket::bind((me, 0)).ok()?;
            s.set_read_timeout(Some(Duration::from_millis(60))).ok()?;
            Some((me, router, s))
        }).collect();
        let (start, mut asked, mut seen) = (Instant::now(), 0, Vec::new());
        while start.elapsed() < Duration::from_millis(2500) && !over() && !sockets.is_empty() {
            // Packets get lost, and slow routers wake up at the first one.
            if start.elapsed() >= Duration::from_millis(asked * 700) {
                asked += 1;
                for (_, router, s) in &sockets {
                    for what in ["urn:schemas-upnp-org:device:InternetGatewayDevice:1", "urn:schemas-upnp-org:service:WANIPConnection:1", "urn:schemas-upnp-org:device:InternetGatewayDevice:2"] {
                        let q = format!("M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 1\r\nST: {what}\r\n\r\n");
                        let _ = s.send_to(q.as_bytes(), self.place.upnp);
                        // Some routers hear only what is meant for them alone.
                        let _ = s.send_to(q.as_bytes(), (*router, self.place.upnp.port()));
                    }
                }
            }
            for (me, router, s) in &sockets {
                let mut b = [0u8; 2048];
                while !over() && start.elapsed() < Duration::from_millis(2500) && seen.len() < 16 && let Ok((n, from)) = s.recv_from(&mut b) {
                    let answer = String::from_utf8_lossy(&b[..n]);
                    let Some(url) = answer.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.trim().eq_ignore_ascii_case("location")).map(|(_, v)| v.trim().to_string())) else { continue };
                    // Anything at home may answer; only the router itself is believed.
                    if from.ip() != IpAddr::V4(*router) || seen.contains(&url) { continue; }
                    seen.push(url.clone());
                    let Some((at, path)) = split(&url, None).filter(|(at, _)| at.ip() == from.ip()) else { continue };
                    if let Some((_, page)) = http(at, &format!("GET {path} HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n")) { self.found.extend(services(&page, at, *me)); }
                }
            }
            if self.found.iter().any(|g| !g.service.contains("IPv6")) { return true; }
        }
        !self.found.is_empty()
    }

    fn open(&mut self, port: u16) -> Result<Opened, Closed> {
        let (mut closed, mut addresses, mut seconds) = (Closed::default(), Vec::new(), LEASE);
        let found = self.found.clone();
        let inside = port.to_string();
        for g in found.iter().filter(|g| !g.service.contains("IPv6")) {
            let Some(outside) = ask(g, "GetExternalIPAddress", &[]).ok().and_then(|p| tag(&p, "NewExternalIPAddress")?.parse::<Ipv4Addr>().ok()).filter(|a| !a.is_unspecified()) else { continue };
            closed.outside = Some(outside);
            if is_shared(outside) { continue; }
            let own = self.open.as_ref().filter(|(o, _)| o == g).map(|o| o.1);
            // From cable to Wi-Fi or back: the port still leads to the old address. The
            // router would call it taken, and friends have just this one in their invite.
            let moved = self.open.take_if(|(o, _)| o.at == g.at && o.service == g.service && o.me != g.me).map(|(old, p)| { close(&old, p); p });
            let own = own.or(moved);
            let mut lease = LEASE.to_string();
            let mut todo: Vec<u16> = own.into_iter().chain(ports(port)).rev().collect();
            while let Some(p) = todo.pop() {
                let (me, out) = (g.me.to_string(), p.to_string());
                let r = ask(g, "AddPortMapping", &[("NewRemoteHost", ""), ("NewExternalPort", &out), ("NewProtocol", "UDP"), ("NewInternalPort", &inside), ("NewInternalClient", &me),
                    ("NewEnabled", "1"), ("NewPortMappingDescription", "Conquest Rust"), ("NewLeaseDuration", &lease)]);
                match r {
                    Ok(_) => { self.open = Some((g.clone(), p)); addresses.push(SocketAddr::from((outside, p))); break; }
                    // Only without an end; then `close` alone ends it.
                    Err(725) if lease != "0" => { lease = "0".into(); todo.push(p); }
                    // Taken by another PC, or not this port: another one.
                    Err(718 | 729 | 501 | 402 | 716 | 724) => {}
                    Err(_) => break,
                }
            }
            if !addresses.is_empty() { break; }
        }
        // IPv6 has no shared addresses; the router only has to let packets in.
        let lease = LEASE.to_string();
        if let Some(me) = self.place.mine().iter().find(|m| m.ip.is_ipv6() && is_public(m.ip) && m.router.is_some()) {
            for g in found.iter().filter(|g| g.service.contains("IPv6")) {
                // It leads to one address, and Windows changes some of them every day.
                if let Some((old, id, _)) = self.pinhole.take_if(|p| p.2 != me.ip) { let _ = ask(&old, "DeletePinhole", &[("UniqueID", &id)]); }
                let r = match &self.pinhole {
                    Some((_, id, _)) => ask(g, "UpdatePinhole", &[("UniqueID", id), ("NewLeaseTime", &lease)]).map(|_| id.clone()),
                    None => ask(g, "AddPinhole", &[("RemoteHost", ""), ("RemotePort", "0"), ("InternalClient", &me.ip.to_string()), ("InternalPort", &inside), ("Protocol", "17"), ("LeaseTime", &lease)])
                        .and_then(|p| tag(&p, "UniqueID").ok_or(0)),
                };
                match r { Ok(id) => { self.pinhole = Some((g.clone(), id, me.ip)); addresses.push(SocketAddr::new(me.ip, port)); break; } Err(_) => self.pinhole = None }
            }
        }
        if addresses.is_empty() { return Err(closed); }
        if addresses.iter().all(|a| a.is_ipv6()) { seconds = LEASE / 2; }
        Ok(Opened { addresses, seconds })
    }

    fn close(&mut self) {
        if let Some((g, p)) = self.open.take() { close(&g, p); }
        if let Some((g, id, _)) = self.pinhole.take() { let _ = ask(&g, "DeletePinhole", &[("UniqueID", &id)]); }
    }
}

fn close(g: &Gateway, port: u16) { let _ = ask(g, "DeletePortMapping", &[("NewRemoteHost", ""), ("NewExternalPort", &port.to_string()), ("NewProtocol", "UDP")]); }

/// http://1.2.3.4:5/path in parts. Names are not looked up: a router has a number.
fn split(url: &str, base: Option<SocketAddr>) -> Option<(SocketAddr, String)> {
    let Some(rest) = url.get(..7).filter(|h| h.eq_ignore_ascii_case("http://")).map(|_| &url[7..]) else {
        return Some((base?, format!("/{}", url.trim_start_matches('/'))));
    };
    let (host, path) = rest.find('/').map_or((rest, "/"), |i| rest.split_at(i));
    let at = host.parse().ok().or_else(|| Some(SocketAddr::new(host.parse().ok()?, 80)))?;
    // Nothing that could start a second request.
    path.bytes().all(|b| b.is_ascii_graphic()).then(|| (at, path.to_string()))
}
/// The content of the first <name>, whatever prefix or attributes the tag has.
fn tag(page: &str, name: &str) -> Option<String> {
    let mut rest = page;
    while let Some(i) = rest.find('<') {
        rest = &rest[i + 1..];
        let end = rest.find('>')?;
        let word = rest[..end].split_whitespace().next().unwrap_or("");
        if word.rsplit(':').next() == Some(name) && !word.starts_with('/') {
            let inside = &rest[end + 1..];
            let text = inside[..inside.find('<').unwrap_or(inside.len())].trim();
            return Some(text.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&"));
        }
    }
    None
}
fn services(page: &str, at: SocketAddr, me: Ipv4Addr) -> Vec<Gateway> {
    let base = tag(page, "URLBase").and_then(|u| split(&u, None)).map(|b| b.0).filter(|b| b.ip() == at.ip()).unwrap_or(at);
    let mut found: Vec<Gateway> = page.split("<service>").skip(1).filter_map(|s| {
        let service = tag(s, "serviceType")?;
        let known = ["WANIPConnection:2", "WANIPConnection:1", "WANPPPConnection:1", "WANIPv6FirewallControl:1"].iter().any(|k| service == format!("urn:schemas-upnp-org:service:{k}"));
        let (to, path) = split(&tag(s, "controlURL")?, Some(base))?;
        (known && to.ip() == at.ip() && path.bytes().all(|b| b.is_ascii_graphic())).then_some(Gateway { at: to, path, service, me })
    }).collect();
    found.truncate(8);
    found
}
/// Calls a function of the router. Err: its number for what is wrong, 0 = no answer.
fn ask(g: &Gateway, what: &str, with: &[(&str, &str)]) -> Result<String, u32> {
    let with: String = with.iter().map(|(k, v)| format!("<{k}>{v}</{k}>")).collect();
    let body = format!("<?xml version=\"1.0\"?>\r\n<s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:{what} xmlns:u=\"{}\">{with}</u:{what}></s:Body></s:Envelope>\r\n", g.service);
    let head = format!("POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: text/xml; charset=\"utf-8\"\r\nSOAPAction: \"{}#{what}\"\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", g.path, g.at, g.service, body.len());
    let (code, page) = http(g.at, &(head + &body)).ok_or(0u32)?;
    if code == 200 { Ok(page) } else { Err(tag(&page, "errorCode").and_then(|e| e.parse().ok()).unwrap_or(0)) }
}
/// One request, one answer: at most 256 KB and three seconds.
fn http(at: SocketAddr, request: &str) -> Option<(u16, String)> {
    let end = Instant::now() + Duration::from_secs(3);
    let mut s = TcpStream::connect_timeout(&at, Duration::from_millis(1500)).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(1))).ok()?;
    s.write_all(request.as_bytes()).ok()?;
    let (mut all, mut b) = (Vec::new(), [0u8; 4096]);
    let whole = |all: &[u8]| {
        let i = all.windows(4).position(|w| w == b"\r\n\r\n")?;
        let head = String::from_utf8_lossy(&all[..i]).to_ascii_lowercase();
        let body = &all[i + 4..];
        let value = |k: &str| head.lines().find_map(|l| l.strip_prefix(k).map(|v| v.trim().to_string()));
        let done = if value("transfer-encoding:").is_some_and(|v| v.contains("chunked")) { body.ends_with(b"0\r\n\r\n") } else { value("content-length:").and_then(|v| v.parse().ok()).is_some_and(|n: usize| body.len() >= n) };
        Some((i, head, done))
    };
    while all.len() < 256 << 10 {
        if whole(&all).is_some_and(|w| w.2) { break; }
        s.set_read_timeout(Some(end.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())?)).ok()?;
        match s.read(&mut b) { Ok(0) => break, Ok(n) => all.extend(&b[..n]), Err(_) => break }
    }
    let (i, head, _) = whole(&all)?;
    let mut body = all[i + 4..].to_vec();
    if head.contains("chunked") {
        let (mut rest, mut out) = (&body[..], Vec::new());
        while let Some(n) = rest.windows(2).position(|w| w == b"\r\n") {
            let len = usize::from_str_radix(String::from_utf8_lossy(&rest[..n]).split(';').next()?.trim(), 16).ok()?;
            let Some(part) = rest.get(n + 2..n.checked_add(2)?.checked_add(len)?).filter(|p| !p.is_empty()) else { break };
            out.extend(part);
            rest = rest.get(n + 2 + len + 2..).unwrap_or(&[]);
        }
        body = out;
    }
    Some((head.split_whitespace().nth(1)?.parse().ok()?, String::from_utf8_lossy(&body).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;
    /// The PC changes from Wi-Fi to cable: the port that friends know leads to the new
    /// address, also if the router gives nobody a port that belongs to somebody else.
    #[test]
    fn another_card() {
        use std::collections::HashMap;
        use std::sync::{Arc, Mutex};
        let l = std::net::TcpListener::bind((Ipv4Addr::new(127, 81, 9, 10), 0)).unwrap();
        let (at, ports) = (l.local_addr().unwrap(), Arc::new(Mutex::new(HashMap::<String, (String, String)>::new())));
        let (p, stubborn) = (ports.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let s = stubborn.clone();
        std::thread::spawn(move || while let Ok((mut c, _)) = l.accept() {
            let (mut text, mut b) = (String::new(), [0; 4096]);
            while !text.contains("</s:Envelope>") && let Ok(n) = c.read(&mut b) && n > 0 { text += &String::from_utf8_lossy(&b[..n]); }
            let (mut p, port, who) = (p.lock().unwrap(), tag(&text, "NewExternalPort").unwrap_or_default(), tag(&text, "NewInternalClient").unwrap_or_default());
            let mut error = 0;
            if text.contains("#AddPortMapping") {
                if p.get(&port).is_some_and(|o| o.0 != who) { error = 718; } else { p.insert(port, (who, tag(&text, "NewLeaseDuration").unwrap())); }
            } else if text.contains("#DeletePortMapping") { if s.load(std::sync::atomic::Ordering::Relaxed) { error = 606; } else { p.remove(&port); } }
            let page = if error > 0 { format!("<errorCode>{error}</errorCode>") } else { "<NewExternalIPAddress>203.0.113.9</NewExternalIPAddress>".into() };
            let _ = c.write_all(format!("HTTP/1.1 {} X\r\nContent-Length: {}\r\n\r\n{page}", if error > 0 { 500 } else { 200 }, page.len()).as_bytes());
        });
        let (wifi, cable) = (Ipv4Addr::new(127, 81, 9, 11), Ipv4Addr::new(127, 81, 9, 12));
        let g = |me| Gateway { at, path: "/ip".into(), service: "urn:schemas-upnp-org:service:WANIPConnection:1".into(), me };
        let mut u = Upnp { place: RouterPlace::pretend(Ipv4Addr::new(127, 81, 9, 10), 9, 9, wifi), found: vec![g(wifi)], open: None, pinhole: None };
        let first = u.open(2350).unwrap();
        assert_eq!(first, Opened { addresses: vec!["203.0.113.9:2350".parse().unwrap()], seconds: LEASE });
        assert_eq!(ports.lock().unwrap()["2350"], (wifi.to_string(), LEASE.to_string()));
        for me in [cable, cable, wifi] {
            u.found = vec![g(me)];
            assert_eq!(u.open(2350).unwrap(), first, "the invite stays good");
            let p = ports.lock().unwrap();
            assert_eq!((p.len(), p["2350"].0.clone()), (1, me.to_string()));
        }
        // It lets nobody close what another address has opened: then another port, as before.
        stubborn.store(true, std::sync::atomic::Ordering::Relaxed);
        u.found = vec![g(cable)];
        assert_eq!(u.open(2350).unwrap().addresses, ["203.0.113.9:2351".parse().unwrap()]);
        stubborn.store(false, std::sync::atomic::Ordering::Relaxed);
        u.close();
        assert_eq!(ports.lock().unwrap().keys().collect::<Vec<_>>(), ["2350"], "its own one is closed; the other ends by itself");
    }
    /// The same with the simpler protocol, where a port belongs to who has asked for it.
    #[test]
    fn another_card_simpler() {
        let router = UdpSocket::bind((Ipv4Addr::new(127, 81, 9, 20), 0)).unwrap();
        let place = RouterPlace::pretend(Ipv4Addr::new(127, 81, 9, 20), 9, router.local_addr().unwrap().port(), Ipv4Addr::new(127, 81, 9, 21));
        std::thread::spawn(move || {
            let (mut b, mut open) = ([0; 100], std::collections::HashMap::<u16, IpAddr>::new());
            while let Ok((n, from)) = router.recv_from(&mut b) {
                let q = b[..n].to_vec();
                let mut a = vec![0, 128 + q[1], 0, 0, 0, 0, 0, 1];
                if q[1] == 0 { a.extend([203, 0, 113, 9]); } else {
                    let (mut port, time) = (u16::from_be_bytes([q[6], q[7]]), u32::from_be_bytes(q[8..12].try_into().unwrap()));
                    if time == 0 { open.retain(|_, who| *who != from.ip()); } else { while open.get(&port).is_some_and(|w| *w != from.ip()) { port += 1; } open.insert(port, from.ip()); }
                    a.extend([q[4], q[5]]);
                    a.extend(port.to_be_bytes());
                    a.extend(time.to_be_bytes());
                }
                let _ = router.send_to(&a, from);
            }
        });
        let pm = |n| Pm { me: Ipv4Addr::new(127, 81, 9, n), router: Ipv4Addr::new(127, 81, 9, 20), pcp: false };
        let mut w = Pmp { place, found: vec![pm(21)], open: None, nonce: random() };
        for n in [21, 22, 22, 21] {
            w.found = vec![pm(n)];
            assert_eq!(w.open(2350).unwrap(), Opened { addresses: vec!["203.0.113.9:2350".parse().unwrap()], seconds: LEASE }, "{n}");
        }
    }
    /// A router, or something that pretends to be one, may answer anything.
    #[test]
    fn mad_answers() {
        use crate::rubbish::{Dice, rounds};
        let mut d = Dice::new();
        let l = std::net::TcpListener::bind(("127.81.9.3", 0)).unwrap();
        let at = l.local_addr().unwrap();
        let n = rounds(400);
        let body = "<s:Envelope><errorCode>725</errorCode><NewExternalIPAddress>203.0.113.9</NewExternalIPAddress></s:Envelope>";
        let good = [
            format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{body}", body.len()),
            format!("HTTP/1.1 500 Internal\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len()),
        ];
        assert!(http_of(&good[0]).is_none(), "nothing listens there");
        std::thread::spawn(move || for _ in 0..n {
            let Ok((mut s, _)) = l.accept() else { return };
            let mut b = [0; 2000];
            let _ = s.read(&mut b);
            let g = &good[d.below(2)];
            let _ = s.write_all(&match d.below(8) { 0 => g.clone().into_bytes(), 1 => format!("HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{}\r\n{body}\r\n0\r\n\r\n", ["FFFFFFFF", "ffffffffffffffff", "7fffffff", "-1", "+5", "", ";", "0"][d.below(8)]).into_bytes(), _ => d.spoil(g.as_bytes()) });
        });
        let g = Gateway { at, path: "/x".into(), service: "urn:y".into(), me: Ipv4Addr::LOCALHOST };
        let mut answers = 0;
        for _ in 0..n { answers += usize::from(ask(&g, "GetExternalIPAddress", &[]).is_ok_and(|p| tag(&p, "NewExternalIPAddress").is_some())); }
        println!("{answers} of {n} answers could still be used");
        assert!(answers > n / 10);
    }
    fn http_of(_: &str) -> Option<()> { http("127.81.9.4:9".parse().unwrap(), "GET / HTTP/1.1\r\n\r\n").map(|_| ()) }
    #[test]
    fn pages() {
        let at: SocketAddr = "192.168.1.1:5000".parse().unwrap();
        let page = "<root><URLBase>http://192.168.1.1:5555/</URLBase><service><serviceType>urn:schemas-upnp-org:service:Layer3Forwarding:1</serviceType><controlURL>/l3</controlURL></service>\
            <service>\n<serviceType> urn:schemas-upnp-org:service:WANIPConnection:1 </serviceType><SCPDURL>/x</SCPDURL><controlURL>ctl/ip?a=1&amp;b=2</controlURL></service>\
            <service><serviceType>urn:schemas-upnp-org:service:WANPPPConnection:1</serviceType><controlURL>http://10.9.9.9/evil</controlURL></service></root>";
        let me = Ipv4Addr::new(192, 168, 1, 7);
        assert_eq!(services(page, at, me), [Gateway { at: "192.168.1.1:5555".parse().unwrap(), path: "/ctl/ip?a=1&b=2".into(), service: "urn:schemas-upnp-org:service:WANIPConnection:1".into(), me }]);
        assert_eq!(tag("<a:b x='1'> 5 </a:b>", "b").as_deref(), Some("5"));
        assert_eq!(tag("<x", "x"), None);
        assert_eq!(split("http://1.2.3.4/a", None).unwrap().0.port(), 80);
        assert!(split("http://router.local/a", None).is_none() && split("http://1.2.3.4/a b", None).is_none() && split("\u{e4}\u{e4}\u{e4}\u{e4}\u{e4}", None).is_none());
        // Cut off anywhere, or with letters changed: less or nothing, never a crash.
        for n in 0..page.len() {
            let _ = (services(&page[..n], at, me), services(&page[n..], at, me));
            let mut b = page.as_bytes().to_vec();
            for _ in 0..4 { let r = u16::from_le_bytes(random()) as usize; b[r % page.len()] = (r >> 8) as u8; }
            let _ = services(&String::from_utf8_lossy(&b), at, me);
        }
    }
}
