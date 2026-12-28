//! Whether Windows' firewall lets friends in to this program: read only, nothing is
//! changed or asked. Windows shows its question as soon as a port is open, perhaps
//! behind the game's window; until it is answered nobody gets in, whatever the router says.
//!
//! The rules stand in the registry, where everybody may read them. (The firewall's own
//! function for this, IsPortAllowed, says yes to every program, also to one without a rule.)

use crate::online::{Mode, mode};
use crate::{log, win::P};
use std::sync::Mutex;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Open,
    /// There is no rule for this program: the question waits.
    Asks,
    /// Somebody has said no, or Windows is told not to ask. There is no question.
    Refused,
}

/// What was read last, and for which run of `hosting`.
static NOW: Mutex<(u32, Option<Answer>)> = Mutex::new((0, None));
pub fn answer() -> Option<Answer> { NOW.lock().unwrap().1 }

/// Looks every few seconds, as long as `wanted` says so and Windows does not let friends
/// in, on a thread of its own: reading may hang, and hosting must not wait for it. `news`
/// gets the answer before and the new one; twice the same: that has been so for a while.
pub fn watch(run: u32, wanted: impl Fn() -> bool + Send + 'static, news: impl Fn(Option<Answer>, Option<Answer>) + Send + 'static) {
    let pretended = std::env::var_os("CONQUEST_FIREWALL");
    if match mode() { Mode::Off => true, Mode::On => false, Mode::Test(_) => pretended.is_none() } { return; }
    let test = pretended.filter(|_| mode() != Mode::On);
    NOW.lock().unwrap().0 = run;
    let work = move || {
        let mut since = Instant::now();
        let mut reminded = false;
        while wanted() {
            let new = match &test { Some(file) => pretend(&std::fs::read_to_string(file).unwrap_or_default()), None => read() };
            let old = {
                let mut now = NOW.lock().unwrap();
                if now.0 != run { return; }
                std::mem::replace(&mut now.1, new)
            };
            if old != new {
                since = Instant::now();
                log(format!("Windows' firewall: {}", match new { None => "cannot be read", Some(Answer::Open) => "friends can come in", Some(Answer::Asks) => "no rule for this program yet", Some(Answer::Refused) => "a rule keeps friends out" }));
                news(old, new);
            } else if new == Some(Answer::Refused) && !reminded && since.elapsed() > Duration::from_secs(15) {
                reminded = true;
                news(new, new);
            }
            if new == Some(Answer::Open) { return; }
            std::thread::sleep(Duration::from_millis(2500));
        }
        let mut now = NOW.lock().unwrap();
        if now.0 == run { now.1 = None; }
    };
    if let Err(e) = std::thread::Builder::new().name("firewall".into()).spawn(work) { log(format!("no thread for the firewall: {e}")); }
}
/// In a test a file says it: "open", "asks" or "refused".
fn pretend(text: &str) -> Option<Answer> {
    match text.trim() { "open" => Some(Answer::Open), "asks" => Some(Answer::Asks), "refused" => Some(Answer::Refused), _ => None }
}

/// The firewall in one kind of network.
#[derive(Debug, Clone, Copy)]
struct Profile { name: &'static str, on: bool, shut: bool, lets_all: bool, mute: bool }

/// None: not to be read, or not simple enough to say anything for sure.
fn read() -> Option<Answer> {
    // The rules of a company, or another maker's firewall: these here are not the whole truth.
    if key(r"SOFTWARE\Policies\Microsoft\WindowsFirewall").is_some() || com::number("HNetCfg.FwProducts", "Count")? != 0 { return None; }
    let networks = com::number("HNetCfg.FwPolicy2", "CurrentProfileTypes")?;
    let mut profiles = Vec::new();
    for (bit, name, place) in [(1, "Domain", "DomainProfile"), (2, "Private", "StandardProfile"), (4, "Public", "PublicProfile")] {
        if networks & bit == 0 { continue; }
        let k = key(&format!(r"{POLICY}\{place}"))?;
        profiles.push(Profile { name, on: k.number("EnableFirewall")? != 0, shut: k.number("DoNotAllowExceptions").unwrap_or(0) != 0, lets_all: k.number("DefaultInboundAction") == Some(0), mute: k.number("DisableNotifications") == Some(1) });
    }
    let exe = std::env::current_exe().ok()?;
    let mut names = vec![exe.to_string_lossy().into_owned()];
    // The same without short names of folders.
    if let Ok(long) = exe.canonicalize() { names.push(plain(&long.to_string_lossy())); }
    judge(&key(&format!(r"{POLICY}\FirewallRules"))?.texts(), &profiles, &names, tunnel::PORT)
}
/// \\?\C:\a.exe and \\?\UNC\server\a.exe as everybody writes them.
fn plain(path: &str) -> String {
    match path.strip_prefix(r"\\?\UNC\") { Some(p) => format!(r"\\{p}"), None => path.trim_start_matches(r"\\?\").into() }
}
const POLICY: &str = r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy";

fn judge(rules: &[String], profiles: &[Profile], names: &[String], port: u16) -> Option<Answer> {
    let mut all = profiles.iter().map(|p| {
        if !p.on { return Some(Answer::Open); }
        if p.shut { return Some(Answer::Refused); }
        let (mut yes, mut no) = (p.lets_all, false);
        for r in rules { match rule(r, p.name, names, port) { Rule::Other => {} Rule::Unclear => return None, Rule::Allow => yes = true, Rule::Block => no = true } }
        Some(if no { Answer::Refused } else if yes { Answer::Open } else if p.mute { Answer::Refused } else { Answer::Asks })
    });
    // Two networks at once: which of them friends come through is not known here.
    let first = all.next()??;
    all.try_fold(first, |a, b| match (a, b?) { (a, b) if a == b => Some(a), (Answer::Open, _) | (_, Answer::Open) => None, _ => Some(Answer::Refused) })
}
#[derive(Debug, PartialEq)]
enum Rule { Other, Allow, Block, Unclear }
/// What a rule says about UDP packets to this program in this kind of network. Like
/// "v2.10|Action=Allow|Active=TRUE|Dir=In|Protocol=17|Profile=Private|App=C:\...\a.exe|Name=a.exe|Defer=User|"
fn rule(text: &str, profile: &str, names: &[String], port: u16) -> Rule {
    let (mut allow, mut app, mut ports, mut profiles, mut narrow) = (None, None, Vec::new(), Vec::new(), false);
    for (k, v) in text.split('|').filter_map(|w| w.split_once('=')) {
        match k {
            "Action" => allow = match v { "Allow" => Some(true), "Block" => Some(false), _ => None },
            "Active" => if !v.eq_ignore_ascii_case("true") { return Rule::Other; },
            "Dir" => if v != "In" { return Rule::Other; },
            "Protocol" => if v != "17" { return Rule::Other; },
            "Profile" => profiles.push(v),
            "App" => app = Some(expand(v)),
            "LPort" | "LPort2_10" | "LPort2_20" => ports.push(v),
            "Name" | "Desc" | "EmbedCtxt" | "Defer" | "Edge" => {}
            _ => narrow = true,
        }
    }
    let inside = |p: &&str| { let (a, b) = p.split_once('-').unwrap_or((p, p)); matches!((a.parse::<u16>(), b.parse::<u16>()), (Ok(a), Ok(b)) if (a..=b).contains(&port)) };
    if !profiles.is_empty() && !profiles.contains(&profile) || !ports.is_empty() && !ports.iter().any(inside) { return Rule::Other; }
    match &app {
        Some(a) => if !names.iter().any(|n| n.to_lowercase() == a.to_lowercase()) { return Rule::Other; },
        // For every program: only if it names the port, and nothing that is not known here.
        None => if ports.is_empty() || narrow { return Rule::Other; },
    }
    if narrow { return Rule::Unclear; }
    match allow { Some(true) => Rule::Allow, Some(false) => Rule::Block, None => Rule::Unclear }
}
/// %ProgramFiles%\a.exe
fn expand(path: &str) -> String {
    let parts: Vec<&str> = path.split('%').collect();
    if parts.len() % 2 == 0 { return path.into(); }
    parts.iter().enumerate().map(|(n, p)| if n % 2 == 0 { p.to_string() } else { std::env::var(p).unwrap_or_else(|_| format!("%{p}%")) }).collect()
}

// ---- the registry ----

#[link(name = "advapi32")]
unsafe extern "system" {
    fn RegOpenKeyExW(root: isize, path: *const u16, options: u32, access: u32, key: *mut isize) -> i32;
    fn RegEnumValueW(key: isize, n: u32, name: *mut u16, name_len: *mut u32, reserved: P, kind: *mut u32, data: *mut u8, len: *mut u32) -> i32;
    fn RegQueryValueExW(key: isize, name: *const u16, reserved: P, kind: *mut u32, data: *mut u8, len: *mut u32) -> i32;
    fn RegCloseKey(key: isize) -> i32;
}
fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
struct Key(isize);
impl Drop for Key { fn drop(&mut self) { unsafe { RegCloseKey(self.0) }; } }
/// A key of HKEY_LOCAL_MACHINE, for reading only (KEY_READ).
fn key(path: &str) -> Option<Key> {
    let mut k = 0;
    (unsafe { RegOpenKeyExW(0x8000_0002_u32 as i32 as isize, wide(path).as_ptr(), 0, 0x2_0019, &mut k) } == 0).then_some(Key(k))
}
impl Key {
    fn number(&self, name: &str) -> Option<u32> {
        let (mut v, mut kind, mut len) = (0u32, 0, 4);
        let r = unsafe { RegQueryValueExW(self.0, wide(name).as_ptr(), core::ptr::null_mut(), &mut kind, (&raw mut v).cast(), &mut len) };
        (r == 0 && kind == 4).then_some(v)
    }
    fn texts(&self) -> Vec<String> {
        let (mut all, mut data) = (Vec::new(), vec![0u16; 8 << 10]);
        // Some hundred rules; the end comes with error 259.
        for n in 0..20_000 {
            loop {
                let (mut name, mut name_len, mut kind, mut len) = ([0u16; 512], 512, 0, data.len() as u32 * 2);
                match unsafe { RegEnumValueW(self.0, n, name.as_mut_ptr(), &mut name_len, core::ptr::null_mut(), &mut kind, data.as_mut_ptr().cast(), &mut len) } {
                    0 => { if kind == 1 { all.push(String::from_utf16_lossy(&data[..len as usize / 2]).trim_end_matches('\0').to_string()); } break; }
                    234 if data.len() < 1 << 20 => data.resize(data.len() * 2, 0),
                    234 => break,
                    _ => return all,
                }
            }
        }
        all
    }
}

/// One property of one of Windows' objects, asked for by its name: a wrong number in the
/// table of its functions could call one that changes the firewall.
mod com {
    use super::{P, wide};
    type Id = [u32; 4];
    /// IID_IDispatch
    const DISPATCH: Id = [0x2_0400, 0, 0xc0, 0x4600_0000];
    #[repr(C)]
    struct Parameters { values: P, names: P, n: u32, named: u32 }
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(p: P, how: u32) -> i32;
        fn CoUninitialize();
        fn CLSIDFromProgID(name: *const u16, id: *mut Id) -> i32;
        fn CoCreateInstance(class: *const Id, outer: P, place: u32, id: *const Id, object: *mut P) -> u32;
    }
    type Release = unsafe extern "system" fn(P) -> u32;
    type Names = unsafe extern "system" fn(P, *const Id, *const *const u16, u32, u32, *mut i32) -> i32;
    type Invoke = unsafe extern "system" fn(P, i32, *const Id, u32, u16, *const Parameters, *mut u64, P, *mut u32) -> i32;

    pub fn number(object: &str, property: &str) -> Option<i32> {
        unsafe {
            // Only a thread of its own comes here; it may ask for several.
            if CoInitializeEx(core::ptr::null_mut(), 0) < 0 { return None; }
            let v = ask(object, property);
            CoUninitialize();
            v
        }
    }
    unsafe fn ask(object: &str, property: &str) -> Option<i32> {
        unsafe {
            let (mut class, mut o) = (Id::default(), core::ptr::null_mut());
            if CLSIDFromProgID(wide(object).as_ptr(), &mut class) < 0 || CoCreateInstance(&class, core::ptr::null_mut(), 1, &DISPATCH, &mut o) >> 31 != 0 || o.is_null() { return None; }
            // IDispatch, as every such object begins: 2 Release, 5 GetIDsOfNames, 6 Invoke.
            let table = *o.cast::<*const [usize; 7]>();
            let (release, names, invoke): (Release, Names, Invoke) = (core::mem::transmute((*table)[2]), core::mem::transmute((*table)[5]), core::mem::transmute((*table)[6]));
            let (name, mut n) = (wide(property), 0);
            // A VARIANT: its kind, then from byte 8 the value.
            let mut value = [0u64; 3];
            let none = Parameters { values: core::ptr::null_mut(), names: core::ptr::null_mut(), n: 0, named: 0 };
            let good = names(o, &Id::default(), &name.as_ptr(), 1, 0, &mut n) >= 0 && invoke(o, n, &Id::default(), 0, 2, &none, value.as_mut_ptr(), core::ptr::null_mut(), core::ptr::null_mut()) >= 0;
            release(o);
            // VT_I4, and no text or object that would have to be freed.
            (good && value[0] as u16 == 3).then_some(value[1] as i32)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const APP: &str = r"C:\Games\Play\Conquest Rust.exe";
    fn r(what: &str) -> String { format!("v2.33|{what}|Name=x|Desc=x|Defer=User|") }
    fn says(rules: &[String], profiles: &[Profile]) -> Option<Answer> { judge(rules, profiles, &[APP.into()], 2350) }

    #[test]
    fn rules() {
        assert_eq!([plain(r"\\?\C:\a.exe"), plain(r"\\?\UNC\pc\games\a.exe"), plain(r"C:\a.exe")], [r"C:\a.exe", r"\\pc\games\a.exe", r"C:\a.exe"]);
        let on = |name| Profile { name, on: true, shut: false, lets_all: false, mute: false };
        let (home, cafe) = (on("Private"), on("Public"));
        let given = |action: &str, more: &str| r(&format!("Action={action}|Active=TRUE|Dir=In|Protocol=17|Profile=Private|App={}{more}", APP.to_lowercase()));
        let allow = given("Allow", "");
        assert_eq!(says(&[], &[home]), Some(Answer::Asks));
        assert_eq!(says(&[allow.clone()], &[home]), Some(Answer::Open));
        assert_eq!(says(&[allow.clone()], &[cafe]), Some(Answer::Asks), "Allow holds for this kind of network only");
        assert_eq!(says(&[allow.clone(), given("Block", "")], &[home]), Some(Answer::Refused), "a no is stronger");
        // Not about this: TCP, going out, switched off, another program or port.
        for (a, b) in [("Protocol=17", "Protocol=6"), ("Dir=In", "Dir=Out"), ("Active=TRUE", "Active=FALSE"), ("rust.exe", "launcher.exe")] { assert_eq!(says(&[allow.replace(a, b)], &[home]), Some(Answer::Asks), "{b}"); }
        assert_eq!(says(&[given("Allow", "|LPort=80")], &[home]), Some(Answer::Asks));
        assert_eq!(says(&[given("Allow", "|LPort=80|LPort2_10=2300-2400")], &[home]), Some(Answer::Open));
        // Only for some far addresses: who knows.
        assert_eq!(says(&[given("Allow", "|RA4=LocalSubnet")], &[home]), None);
        // For every program: a port opened by hand; but not the rules of Windows' own services.
        assert_eq!(says(&[r("Action=Allow|Active=TRUE|Dir=In|Protocol=17|LPort=2350")], &[cafe]), Some(Answer::Open));
        assert_eq!(says(&[r("Action=Allow|Active=TRUE|Dir=In|Protocol=17|LPort=2350|Svc=x"), r("Action=Allow|Active=TRUE|Dir=In|PFN=some.app")], &[cafe]), Some(Answer::Asks));
        // The firewall is off, lets nobody in at all, or lets everybody in.
        assert_eq!(says(&[], &[Profile { on: false, ..home }]), Some(Answer::Open));
        assert_eq!(says(&[allow.clone()], &[Profile { shut: true, ..home }]), Some(Answer::Refused));
        assert_eq!(says(&[], &[Profile { lets_all: true, ..home }]), Some(Answer::Open));
        assert_eq!(says(&[], &[Profile { mute: true, ..home }]), Some(Answer::Refused));
        // Two networks: only what holds in both. None: nothing to say.
        assert_eq!(says(&[allow.clone()], &[home, cafe]), None);
        assert_eq!(says(&[], &[home, cafe]), Some(Answer::Asks));
        assert_eq!(says(&[allow], &[]), None);
        for bad in ["", "|", "v2|Action", "=|=|", "Action=Bypass|Dir=In"] { assert_eq!(says(&[bad.into()], &[home]), Some(Answer::Asks), "{bad}"); }
    }
    /// Reads what this PC has. The test program itself has no rule, and never gets one.
    #[test]
    fn this_pc() {
        let t = Instant::now();
        let all = key(&format!(r"{POLICY}\FirewallRules")).map_or(0, |k| k.texts().len());
        println!("{all} rules; products {:?}, networks {:?}, this program: {:?}; {} ms", com::number("HNetCfg.FwProducts", "Count"), com::number("HNetCfg.FwPolicy2", "CurrentProfileTypes"), read(), t.elapsed().as_millis());
        assert_eq!(com::number("HNetCfg.FwPolicy2", "NoSuchThing"), None);
    }
}
