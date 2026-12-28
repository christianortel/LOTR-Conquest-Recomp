//! Which addresses this PC has, and which of them may help a friend to reach it.
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mine {
    pub ip: IpAddr,
    /// Bits that all PCs of the same network share.
    pub prefix: u8,
    /// The router of this network, if it leads anywhere.
    pub router: Option<IpAddr>,
    /// Packets to the internet leave by this address: Windows chooses it, one of each
    /// kind. A guest's router lets in only answers from where he has asked, so this is
    /// the one that friends on the internet must know.
    pub out: bool,
}
/// The way out comes first, then the others in a fixed order, whatever Windows' order
/// is, so that a comparison shows real changes.
fn order(mut found: Vec<Mine>, out: &[IpAddr]) -> Vec<Mine> {
    for m in &mut found { m.out = out.contains(&m.ip); }
    found.sort_by_key(|m| (m.router.is_none(), m.ip.is_ipv6(), !m.out));
    found
}
/// The router of a card, if one can ask it to let friends in: that of a VPN or of a
/// virtual home network cannot be asked, and mostly there is none.
fn asks(ip: IpAddr, router: Option<IpAddr>, virtual_card: bool) -> Option<IpAddr> {
    router.filter(|r| !virtual_card && (!r.is_unspecified() || is_public(ip)))
}
/// But if this PC goes out through such a card and none has another router, it is asked
/// after all: some real cards look like virtual ones. `spare`: addresses and their routers.
fn last_hope(found: &mut [Mine], spare: &[(IpAddr, IpAddr)], out: &[IpAddr]) {
    if found.iter().any(|m| m.ip.is_ipv4() && m.router.is_some()) { return; }
    for m in found.iter_mut().filter(|m| out.is_empty() || out.contains(&m.ip)) { m.router = m.router.or(spare.iter().find(|s| s.0 == m.ip).map(|s| s.1)); }
}
/// Everything leaves through a VPN, past the router at home: what is opened there
/// leads nobody here, as the answers come from another place.
pub fn by_vpn(mine: &[Mine]) -> bool {
    let v4 = |m: &&Mine| m.ip.is_ipv4();
    mine.iter().filter(v4).any(|m| m.out && m.router.is_none()) && mine.iter().filter(v4).any(|m| m.router.is_some())
}
/// The routers at home that lead to this PC, each with this PC's address there. If
/// Windows' way out is known it is only that one: with cable and Wi-Fi both on, a port
/// that leads to the other card is of no use.
pub fn routers(mine: &[Mine]) -> Vec<(Ipv4Addr, Ipv4Addr)> {
    let known = mine.iter().any(|m| m.out && m.ip.is_ipv4());
    mine.iter().filter(|m| m.out || !known).filter_map(|m| match (m.ip, m.router) { (IpAddr::V4(a), Some(IpAddr::V4(b))) => Some((a, b)), _ => None }).take(3).collect()
}

/// Only inside a home, a company or a provider's network. If the *router* has such
/// an address outside, the provider shares the real one among customers
/// (100.64.0.0/10) or there is a second router: opening a port there does not help.
/// Hamachi and Radmin VPN use 25 and 26 for their virtual home networks.
pub fn is_shared(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || (a == 100 && b & 0xC0 == 64) || a == 25 || a == 26
        // Providers that carry IPv4 inside IPv6 give every router the same 192.0.0.2.
        || (a, b, c) == (192, 0, 0) || a == 0 || a >= 240
}
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !is_shared(v4) && !v4.is_broadcast() && !v4.is_multicast(),
        IpAddr::V6(v6) => v6.segments()[0] & 0xE000 == 0x2000,
    }
}
fn same(a: IpAddr, b: IpAddr, prefix: u8) -> bool {
    let cut = |x: u128, all: u32| x >> all.saturating_sub(prefix.into()).min(127);
    match (a, b) {
        (IpAddr::V4(a), IpAddr::V4(b)) => cut(u32::from(a).into(), 32) == cut(u32::from(b).into(), 32),
        (IpAddr::V6(a), IpAddr::V6(b)) => cut(a.into(), 128) == cut(b.into(), 128),
        _ => false,
    }
}
/// Somebody in the same home. Also the PC itself. A network with outer addresses of
/// the older kind is a provider's or a university's: its other PCs are strangers. So
/// are most in the large networks of Hamachi, Radmin VPN and providers that share
/// addresses; friends there use an invite. But a small network with such addresses can
/// be a home: some providers' routers give them out.
pub fn at_home(mine: &[Mine], who: IpAddr) -> bool {
    who.is_loopback() || mine.iter().any(|m| m.prefix > 0 && !matches!(m.ip, IpAddr::V4(v4) if is_public(m.ip) || m.prefix < 24 && matches!(v4.octets(), [25 | 26, ..] | [100, 64..=127, ..])) && same(m.ip, who, m.prefix))
}
/// Somebody in a network as homes have it: only he is let in without an invite.
/// Virtual, providers' and large networks are full of strangers, and so is everything
/// with the newer addresses, which the home search never uses.
pub fn own_home(mine: &[Mine], who: IpAddr) -> bool {
    who.is_loopback() || mine.iter().any(|m| matches!(m.ip, IpAddr::V4(ip) if !is_public(m.ip) && m.prefix >= if ip.is_private() { 22 } else { 24 }) && same(m.ip, who, m.prefix))
}
/// Where a question to a whole home network goes.
pub fn broadcast(m: &Mine) -> Option<Ipv4Addr> {
    match m.ip { IpAddr::V4(ip) if m.prefix < 31 && !ip.is_loopback() => Some((u32::from(ip) | u32::MAX.checked_shr(m.prefix.into()).unwrap_or(0)).into()), _ => None }
}

/// The addresses that reach every PC of an own network at once: no host has such a one.
pub fn everybody(mine: &[Mine]) -> Vec<IpAddr> { mine.iter().filter_map(broadcast).map(IpAddr::V4).collect() }

/// The addresses for the invite: this PC's own on the internet, then those at home
/// and of virtual home networks (Radmin VPN, Tailscale and the like).
pub fn useful(mine: &[Mine]) -> Vec<IpAddr> {
    let mut v4: Vec<&Mine> = mine.iter().filter(|m| m.ip.is_ipv4()).collect();
    v4.sort_by_key(|m| (!is_public(m.ip), m.router.is_none()));
    let v6 = mine.iter().find(|m| m.ip.is_ipv6() && is_public(m.ip) && m.router.is_some());
    let (open, home): (Vec<_>, Vec<_>) = v4.into_iter().take(4).partition(|m| is_public(m.ip));
    open.into_iter().chain(v6).chain(home).map(|m| m.ip).collect()
}

/// By which address packets to the internet leave. Connecting a UDP socket sends
/// nothing: Windows only looks up the way. The far addresses belong to nobody.
fn way_out() -> Vec<IpAddr> {
    [("0.0.0.0:0", "192.0.2.1:9"), ("[::]:0", "[2001:db8::1]:9")].into_iter().filter_map(|(own, far)| {
        let s = std::net::UdpSocket::bind(own).ok()?;
        s.connect(far).ok()?;
        Some(s.local_addr().ok()?.ip()).filter(|ip| !ip.is_unspecified() && !ip.is_loopback())
    }).collect()
}
#[cfg(windows)]
pub fn mine() -> Vec<Mine> { let out = way_out(); order(cards(&out), &out) }
#[cfg(windows)]
fn cards(out: &[IpAddr]) -> Vec<Mine> {
    use windows_sys::Win32::NetworkManagement::IpHelper::*;
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::*;
    unsafe fn ip(a: &SOCKET_ADDRESS) -> Option<IpAddr> {
        unsafe {
            if a.lpSockaddr.is_null() { return None; }
            match (*a.lpSockaddr).sa_family {
                AF_INET => Some(Ipv4Addr::from(u32::from_be((*a.lpSockaddr.cast::<SOCKADDR_IN>()).sin_addr.S_un.S_addr)).into()),
                AF_INET6 => Some(Ipv6Addr::from((*a.lpSockaddr.cast::<SOCKADDR_IN6>()).sin6_addr.u.Byte).into()),
                _ => None,
            }
        }
    }
    let (mut found, mut spare): (Vec<Mine>, Vec<(IpAddr, IpAddr)>) = Default::default();
    let mut size = 32 << 10;
    for _ in 0..4 {
        // Eight bytes each, for the alignment of the structures.
        let mut room = vec![0u64; size as usize / 8 + 1];
        let first = room.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let r = unsafe { GetAdaptersAddresses(AF_UNSPEC.into(), GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER, std::ptr::null(), first, &mut size) };
        // 111: more adapters than expected; `size` says how much is needed.
        if r == 111 { continue; }
        if r != 0 { break; }
        let mut a = first;
        while let Some(x) = unsafe { a.as_ref() } {
            a = x.Next;
            let about = unsafe { wide(x.Description) };
            if x.OperStatus != IfOperStatusUp || x.IfType == IF_TYPE_SOFTWARE_LOOPBACK { continue; }
            // Networks that exist only between this PC and its virtual ones, unless it goes
            // out through one: some PCs have their real card behind such a one.
            let inner = ["Hyper-V", "VirtualBox", "VMware"].iter().any(|v| about.contains(v));
            let virtual_card = matches!(x.IfType, IF_TYPE_PROP_VIRTUAL | IF_TYPE_TUNNEL) || ["TAP-", "WireGuard", "VPN"].iter().any(|v| about.contains(v));
            let (mut routers, mut g) = (Vec::new(), x.FirstGatewayAddress);
            while let Some(y) = unsafe { g.as_ref() } { routers.extend(unsafe { ip(&y.Address) }); g = y.Next; }
            let mut u = x.FirstUnicastAddress;
            if inner {
                let mut a = u;
                let mut leaves = false;
                while let Some(y) = unsafe { a.as_ref() } { leaves |= unsafe { ip(&y.Address) }.is_some_and(|ip| out.contains(&ip)); a = y.Next; }
                if !leaves { continue; }
            }
            while let Some(y) = unsafe { u.as_ref() } {
                u = y.Next;
                let Some(ip) = (unsafe { ip(&y.Address) }) else { continue };
                let local = match ip { IpAddr::V4(v) => v.is_link_local() || v.is_loopback(), IpAddr::V6(v) => v.segments()[0] & 0xFFC0 == 0xFE80 || v.is_loopback() };
                if local || y.DadState != IpDadStatePreferred { continue; }
                let router = routers.iter().copied().find(|r| r.is_ipv4() == ip.is_ipv4());
                let mine = Mine { ip, prefix: y.OnLinkPrefixLength, router: asks(ip, router, virtual_card), out: false };
                if mine.router.is_none() && let Some(r) = asks(ip, router, false) { spare.push((ip, r)); }
                // Windows changes its random IPv6 addresses every day; the others stay.
                if y.SuffixOrigin == IpSuffixOriginRandom { found.push(mine); } else { found.insert(0, mine); }
            }
        }
        break;
    }
    last_hope(&mut found, &spare, out);
    found
}
#[cfg(windows)]
unsafe fn wide(p: *const u16) -> String {
    if p.is_null() { return String::new(); }
    let n = (0..500).take_while(|&i| unsafe { *p.add(i) } != 0).count();
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
}
#[cfg(not(windows))]
pub fn mine() -> Vec<Mine> { Vec::new() }

#[cfg(test)]
mod tests {
    use super::*;
    fn m(ip: &str, prefix: u8, router: Option<&str>) -> Mine { Mine { ip: ip.parse().unwrap(), prefix, router: router.map(|r| r.parse().unwrap()), out: false } }
    fn text(all: Vec<impl ToString>) -> Vec<String> { all.iter().map(|i| i.to_string()).collect() }

    /// Pretended cards. Windows lists the cable first here, the Wi-Fi after it.
    #[test]
    fn the_way_out() {
        let (cable, wifi) = (m("192.168.1.20", 24, Some("192.168.1.1")), m("192.168.1.30", 24, Some("192.168.1.1")));
        for (out, other) in [("192.168.1.20", "192.168.1.30"), ("192.168.1.30", "192.168.1.20")] {
            for found in [vec![cable.clone(), wifi.clone()], vec![wifi.clone(), cable.clone()]] {
                let all = order(found, &[out.parse().unwrap()]);
                assert_eq!(text(useful(&all)), [out, other], "the way out comes first in the invite");
                assert_eq!(routers(&all), [(out.parse().unwrap(), "192.168.1.1".parse().unwrap())], "and only its router is asked");
                assert!(!by_vpn(&all));
            }
        }
        // Windows does not say it: as before, all are asked.
        assert_eq!(routers(&order(vec![cable.clone(), wifi.clone()], &[])).len(), 2);
        // The guest's packets come to the lasting address, but Windows answers from the other one.
        let all = order(vec![wifi.clone(), m("2a02:1:2:3::7", 64, Some("fe80::1")), m("2a02:1:2:3:9:8:7:6", 64, Some("fe80::1"))], &["192.168.1.30".parse().unwrap(), "2a02:1:2:3:9:8:7:6".parse().unwrap()]);
        assert_eq!(text(useful(&all)), ["2a02:1:2:3:9:8:7:6", "192.168.1.30"]);
        assert_eq!(all.iter().filter(|m| m.out).count(), 2);
    }
    #[test]
    fn a_vpn() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let (home, vpn, radmin) = (m("192.168.1.30", 24, Some("192.168.1.1")), m("10.8.0.6", 24, None), m("26.1.2.3", 8, None));
        let all = order(vec![vpn.clone(), radmin.clone(), home.clone()], &[ip("10.8.0.6")]);
        assert!(by_vpn(&all) && routers(&all).is_empty());
        assert_eq!(useful(&all)[0], ip("192.168.1.30"), "at home it still works");
        // Switched off, or one that carries only its own traffic.
        for found in [vec![home.clone()], vec![vpn, radmin, home.clone()]] {
            let all = order(found, &[ip("192.168.1.30")]);
            assert!(!by_vpn(&all) && routers(&all).len() == 1);
        }
        // No router at all: mobile internet, or a network without the internet.
        assert!(!by_vpn(&order(vec![m("10.20.30.40", 32, None)], &[ip("10.20.30.40")])) && !by_vpn(&[]) && !by_vpn(&[home]));
        // Which cards have a router that can be asked.
        assert_eq!(asks(ip("192.168.1.30"), Some(ip("192.168.1.1")), false), Some(ip("192.168.1.1")));
        assert_eq!(asks(ip("26.1.2.3"), Some(ip("26.0.0.1")), true), None);
        assert_eq!(asks(ip("10.9.0.2"), Some(ip("0.0.0.0")), false), None);
        assert!(asks(ip("203.0.113.7"), Some(ip("0.0.0.0")), false).is_some(), "dialled in directly: on the internet itself");
    }

    #[test]
    fn shared_addresses() {
        for (a, b) in [("100.64.0.1", true), ("100.127.255.254", true), ("100.128.0.1", false), ("100.63.0.1", false), ("192.168.1.1", true), ("172.31.0.1", true), ("172.32.0.1", false), ("203.0.113.5", false), ("26.1.2.3", true), ("0.0.0.0", true), ("192.0.0.2", true), ("192.0.1.2", false), ("240.0.0.1", true)] {
            assert_eq!(is_shared(a.parse().unwrap()), b, "{a}");
        }
        assert!(is_public("2a02:8108::1".parse().unwrap()) && !is_public("fd00::1".parse().unwrap()) && !is_public("fe80::1".parse().unwrap()));
    }
    #[test]
    fn home_and_order() {
        let mine = [m("192.168.178.23", 24, Some("192.168.178.1")), m("26.1.2.3", 8, None), m("2a02:1:2:3::7", 64, Some("fe80::1")), m("fd00::7", 64, None)];
        assert!(at_home(&mine, "192.168.178.99".parse().unwrap()) && at_home(&mine, "2a02:1:2:3::9".parse().unwrap()) && at_home(&mine, "127.0.0.1".parse().unwrap()));
        assert!(!at_home(&mine, "192.168.179.99".parse().unwrap()) && !at_home(&mine, "2a02:1:2:4::9".parse().unwrap()) && !at_home(&mine, "8.8.8.8".parse().unwrap()));
        assert!(!at_home(&[m("10.0.0.1", 0, None)], "8.8.8.8".parse().unwrap()));
        assert!(!at_home(&[m("203.0.113.5", 20, Some("203.0.113.1"))], "203.0.113.6".parse().unwrap()), "another customer");
        assert!(!at_home(&mine, "26.9.9.9".parse().unwrap()), "a stranger in Radmin VPN");
        assert!(!at_home(&[m("100.72.3.4", 10, None)], "100.72.3.5".parse().unwrap()), "another customer of the provider");
        // Seen in a real home: the router gives out such addresses, for 62 PCs.
        assert!(at_home(&[m("100.110.3.10", 26, Some("100.110.3.1"))], "100.110.3.20".parse().unwrap()));
        // The home search is for homes only.
        for (own, prefix, who, home) in [("192.168.178.23", 24, "192.168.178.99", true), ("10.0.0.5", 22, "10.0.3.9", true), ("10.0.0.5", 16, "10.0.3.9", false), ("100.110.3.10", 26, "100.110.3.20", true),
            ("100.110.3.10", 26, "100.110.3.70", false), ("100.72.3.4", 10, "100.72.3.5", false), ("26.1.2.3", 8, "26.9.9.9", false), ("203.0.113.5", 24, "203.0.113.6", false), ("2a02:1:2:3::7", 64, "2a02:1:2:3::9", false), ("fd00::7", 64, "fd00::9", false)] {
            assert_eq!(own_home(&[m(own, prefix, None)], who.parse().unwrap()), home, "{own}/{prefix} {who}");
        }
        assert_eq!(broadcast(&mine[0]), Some("192.168.178.255".parse().unwrap()));
        assert_eq!(broadcast(&mine[1]), Some("26.255.255.255".parse().unwrap()));
        assert_eq!(broadcast(&mine[2]), None);
        assert_eq!(text(everybody(&mine)), ["192.168.178.255", "26.255.255.255"]);
        assert_eq!(useful(&mine).iter().map(|i| i.to_string()).collect::<Vec<_>>(), ["2a02:1:2:3::7", "192.168.178.23", "26.1.2.3"]);
    }
    #[test]
    fn a_real_card_that_looks_virtual() {
        let ip = |s: &str| s.parse::<IpAddr>().unwrap();
        let (odd, home) = (m("192.168.1.30", 24, None), m("192.168.7.2", 24, Some("192.168.7.1")));
        let spare = [(ip("192.168.1.30"), ip("192.168.1.1"))];
        for out in [vec![ip("192.168.1.30")], vec![]] {
            let mut all = vec![odd.clone()];
            last_hope(&mut all, &spare, &out);
            assert_eq!((routers(&order(all.clone(), &out)).len(), by_vpn(&order(all, &out))), (1, false));
        }
        // A VPN before a real router stays one, and so does a card that nothing leaves by.
        let mut all = vec![odd.clone(), home];
        last_hope(&mut all, &spare, &[ip("192.168.1.30")]);
        assert!(by_vpn(&order(all, &[ip("192.168.1.30")])));
        let mut all = vec![odd];
        last_hope(&mut all, &spare, &[ip("10.1.1.1")]);
        assert_eq!(all[0].router, None);
    }
    /// Reads only what Windows knows; sends nothing.
    #[test]
    fn this_pc() {
        let all = order(cards(&[]), &[]);
        println!("{} addresses, {} with a router, {} useful", all.len(), all.iter().filter(|m| m.router.is_some()).count(), useful(&all).len());
        assert!(all.iter().all(|m| !m.ip.is_loopback()));
        assert_eq!(all, order(cards(&[]), &[]));
    }
}
