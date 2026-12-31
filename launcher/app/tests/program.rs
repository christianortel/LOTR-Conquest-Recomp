//! Starts the finished program as Windows would, on a desktop of its own that is
//! never shown, and looks at it, types into it and closes it:
//!   CONQUEST_QUIET=1 LAUNCHER_EXE=<program> LAUNCHER_WORK=<empty folder> cargo test --test program -- --ignored --nocapture
//! Only locked (`lock.rs`): it must not reach the network. `a_walk` does what is in
//! LAUNCHER_STEPS and looks all the time which connections the program has.

use launcher::win::wide;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::Storage::Xps::PrintWindow;
use windows_sys::Win32::System::StationsAndDesktops::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

// In place of one more feature of the crate for the tests.
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateJobObjectW(a: *const u8, name: *const u16) -> HANDLE;
    fn SetInformationJobObject(job: HANDLE, class: i32, info: *const u8, len: u32) -> i32;
    fn AssignProcessToJobObject(job: HANDLE, process: HANDLE) -> i32;
}
/// The process ends with this one, also when a test fails.
unsafe fn end_with_me(process: HANDLE) {
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut limits = [0u32; 36];
        limits[4] = 0x2000; // JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
        assert!(SetInformationJobObject(job, 9, limits.as_ptr().cast(), 144) != 0 && AssignProcessToJobObject(job, process) != 0);
    }
}

unsafe extern "system" fn look(w: HWND, found: LPARAM) -> i32 {
    let mut title = [0u16; 64];
    unsafe {
        let n = GetWindowTextW(w, title.as_mut_ptr(), 64);
        if IsWindowVisible(w) != 0 && String::from_utf16_lossy(&title[..n as usize]) == launcher::NAME { *(found as *mut HWND) = w; return 0; }
    }
    1
}
fn window(desk: HDESK) -> Option<HWND> {
    let mut w: HWND = std::ptr::null_mut();
    unsafe { EnumDesktopWindows(desk, Some(look), &mut w as *mut HWND as LPARAM) };
    (!w.is_null()).then_some(w)
}
fn wait<T>(what: &str, mut so: impl FnMut() -> Option<T>) -> T {
    let from = Instant::now();
    loop {
        if let Some(t) = so() { println!("{:?}: {what}", from.elapsed()); return t; }
        assert!(from.elapsed() < Duration::from_secs(20), "not in 20 s: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
/// What is in the window, as a picture.
fn picture(w: HWND, file: &std::path::Path) -> Vec<u8> {
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        GetClientRect(w, &mut r);
        let (width, height) = (r.right as usize, r.bottom as usize);
        let screen = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: 40, biWidth: r.right, biHeight: -r.bottom, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let mut bits = std::ptr::null_mut();
        let map = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, std::ptr::null_mut(), 0);
        SelectObject(dc, map as _);
        // 1: without the frame, 2: also what the graphics card holds.
        assert!(PrintWindow(w, dc, 3) != 0);
        let rgb: Vec<u8> = std::slice::from_raw_parts(bits as *const u8, width * height * 4).chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        DeleteDC(dc);
        DeleteObject(map as _);
        ReleaseDC(std::ptr::null_mut(), screen);
        let mut e = png::Encoder::new(std::fs::File::create(file).unwrap(), width as u32, height as u32);
        e.set_color(png::ColorType::Rgb);
        e.write_header().unwrap().write_image_data(&rgb).unwrap();
        rgb
    }
}

/// Local and other ends of all sockets of this process, UDP and TCP, old and new addresses.
fn sockets(pid: u32) -> Vec<String> {
    use windows_sys::Win32::NetworkManagement::IpHelper::*;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
    // Numbers of 32 bits in a row, places of address and process in it: udp4, udp6, tcp4, tcp6.
    let mut all = Vec::new();
    for (tcp, family, len, address, long, owner) in [(false, AF_INET, 3, 0, 1, 2), (false, AF_INET6, 7, 0, 4, 6), (true, AF_INET, 6, 1, 1, 5), (true, AF_INET6, 14, 0, 4, 13)] {
        let mut b = vec![0u32; 1 << 18];
        let mut size = (b.len() * 4) as u32;
        let e = unsafe { if tcp { GetExtendedTcpTable(b.as_mut_ptr().cast(), &mut size, 0, family as u32, TCP_TABLE_OWNER_PID_ALL, 0) } else { GetExtendedUdpTable(b.as_mut_ptr().cast(), &mut size, 0, family as u32, UDP_TABLE_OWNER_PID, 0) } };
        assert_eq!(e, 0);
        for r in b[1..].chunks_exact(len).take(b[0] as usize).filter(|r| r[owner] == pid) {
            let ip: Vec<u8> = r[address..address + long].iter().flat_map(|n| n.to_ne_bytes()).collect();
            let words = if long == 1 { std::net::Ipv4Addr::from(<[u8; 4]>::try_from(ip).unwrap()).to_string() } else { std::net::Ipv6Addr::from(<[u8; 16]>::try_from(ip).unwrap()).to_string() };
            all.push(format!("{} {words}", if tcp { "tcp" } else { "udp" }));
        }
    }
    all
}
#[test]
fn sees_its_own_sockets() {
    let (_a, _b) = (std::net::UdpSocket::bind("127.82.70.1:0").unwrap(), std::net::TcpListener::bind("127.82.70.2:0").unwrap());
    let _c = std::net::UdpSocket::bind("[::1]:0").unwrap();
    let all = sockets(std::process::id());
    for s in ["udp 127.82.70.1", "tcp 127.82.70.2", "udp ::1"] { assert!(all.iter().any(|a| a == s), "{s} in {all:?}"); }
}

/// LAUNCHER_WORK holds the program and its `user` folder. LAUNCHER_STEPS: a file with a step
/// per line: click <x> <y>, key <number>, wait <ms>, pic <name>, copy <file> <file>.
#[test]
#[ignore = "needs the finished program"]
fn a_walk() {
    use launcher::lock::Mode;
    let lock = launcher::lock::mode();
    assert!(lock != Mode::On, "CONQUEST_QUIET or CONQUEST_ONLINE is needed");
    let work = std::path::PathBuf::from(std::env::var_os("LAUNCHER_WORK").unwrap());
    let steps = std::fs::read_to_string(std::env::var_os("LAUNCHER_STEPS").unwrap()).unwrap();
    unsafe {
        let name = wide(format!("launcher walk {}", std::process::id()));
        let desk = CreateDesktopW(name.as_ptr(), std::ptr::null(), std::ptr::null(), 0, GENERIC_ALL, std::ptr::null());
        assert!(!desk.is_null() && SetThreadDesktop(desk) != 0);
        let mut desk_name = name.clone();
        let mut start: STARTUPINFOW = std::mem::zeroed();
        start.cb = size_of::<STARTUPINFOW>() as u32;
        start.lpDesktop = desk_name.as_mut_ptr();
        let mut p: PROCESS_INFORMATION = std::mem::zeroed();
        let mut line = wide(format!("\"{}\"", work.join("Conquest Launcher.exe").display()));
        assert!(CreateProcessW(std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, 0, std::ptr::null(), wide(&work).as_ptr(), &start, &mut p) != 0);
        end_with_me(p.hProcess);
        let (seen, over) = (std::sync::Arc::new(std::sync::Mutex::new(std::collections::BTreeMap::<String, u32>::new())), std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let (all, end, pid, handle) = (seen.clone(), over.clone(), p.dwProcessId, p.hProcess as usize);
        let outside = move |s: &str| match lock { Mode::Test(_) => !s.contains(" 127.162.") && !s.contains(" 127.82."), _ => true };
        let watch = std::thread::spawn(move || {
            let mut looks = 0;
            while !end.load(std::sync::atomic::Ordering::Relaxed) {
                let now = sockets(pid);
                // It may not go on for a moment with a connection that it should not have.
                if let Some(s) = now.iter().find(|s| outside(s)) { TerminateProcess(handle as HANDLE, 9); return Err(s.clone()); }
                for s in now { *all.lock().unwrap().entry(s).or_default() += 1; }
                looks += 1;
                std::thread::sleep(Duration::from_millis(50));
            }
            Ok(looks)
        });
        let w = wait("the window is there", || window(desk));
        std::thread::sleep(Duration::from_secs(3));
        PostMessageW(w, WM_NCACTIVATE, 1, 0);
        PostMessageW(w, WM_SETFOCUS, 0, 0);
        let mut last = Vec::new();
        for step in steps.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            let words: Vec<&str> = step.split_whitespace().collect();
            let number = |n: usize| words[n].parse::<usize>().unwrap();
            match words[0] {
                "click" => {
                    // The real pointer is on another desktop, so after each move Windows says at once that it
                    // has left the window. The window's thread (the first one) waits until all four are in its
                    // queue, so that this comes after them. A move to the same place would not count.
                    let at = |x: usize| (number(2) << 16 | x) as LPARAM;
                    let x = number(1);
                    assert!(SuspendThread(p.hThread) != u32::MAX);
                    for (message, down, x) in [(WM_MOUSEMOVE, 0, x + 1), (WM_LBUTTONDOWN, 1, x + 1), (WM_MOUSEMOVE, 1, x), (WM_LBUTTONUP, 0, x)] { PostMessageW(w, message, down, at(x)); }
                    ResumeThread(p.hThread);
                    std::thread::sleep(Duration::from_millis(400));
                }
                "key" => { PostMessageW(w, WM_KEYDOWN, number(1), 1); std::thread::sleep(Duration::from_millis(60)); PostMessageW(w, WM_KEYUP, number(1), 0xc000_0001u32 as LPARAM); std::thread::sleep(Duration::from_millis(300)); }
                "wait" => std::thread::sleep(Duration::from_millis(number(1) as u64)),
                "pic" => {
                    let now = picture(w, &work.join(format!("{}.png", words[1])));
                    assert!(now != last, "nothing has changed since the last picture: {step}");
                    last = now;
                }
                "copy" => { std::fs::copy(work.join(words[1]), work.join(words[2])).unwrap(); }
                other => panic!("{other}"),
            }
            assert_eq!(WaitForSingleObject(p.hProcess, 0), WAIT_TIMEOUT, "it ended at: {step}; sockets {:?}", seen.lock().unwrap());
        }
        PostMessageW(w, WM_CLOSE, 0, 0);
        // A host is asked first whether he really wants to close.
        if WaitForSingleObject(p.hProcess, 6000) != WAIT_OBJECT_0 { picture(w, &work.join("closing.png")); TerminateProcess(p.hProcess, 0); println!("it asked before it closed"); }
        over.store(true, std::sync::atomic::Ordering::Relaxed);
        let looks = watch.join().unwrap().unwrap_or_else(|s| panic!("it opened {s}"));
        println!("{looks} looks, sockets: {:#?}", seen.lock().unwrap());
        if lock == Mode::Off { assert!(seen.lock().unwrap().is_empty()); }
        CloseDesktop(desk);
    }
}

#[test]
#[ignore = "needs the finished program"]
fn on_a_hidden_desktop() {
    assert!(launcher::lock::mode() != launcher::lock::Mode::On, "CONQUEST_QUIET or CONQUEST_ONLINE is needed");
    let work = std::path::PathBuf::from(std::env::var_os("LAUNCHER_WORK").unwrap());
    let exe = work.join("Conquest Launcher.exe");
    std::fs::copy(std::env::var_os("LAUNCHER_EXE").unwrap(), &exe).unwrap();
    // As long as it knows no page for newer versions it cannot even ask one (src/web.rs).
    let asks = std::fs::read(&exe).unwrap().windows(7).any(|w| w.eq_ignore_ascii_case(b"winhttp"));
    assert_eq!(asks, launcher::newest::AWAKE);
    unsafe {
        // One of its own for every run: two at the same time would find each other's windows.
        let name = wide(format!("launcher test {}", std::process::id()));
        let desk = CreateDesktopW(name.as_ptr(), std::ptr::null(), std::ptr::null(), 0, GENERIC_ALL, std::ptr::null());
        assert!(!desk.is_null());
        // This thread too, else it may not speak to the window.
        assert!(SetThreadDesktop(desk) != 0);
        let mut desk_name = name.clone();
        let mut start: STARTUPINFOW = std::mem::zeroed();
        start.cb = size_of::<STARTUPINFOW>() as u32;
        start.lpDesktop = desk_name.as_mut_ptr();
        let run = || {
            let mut p: PROCESS_INFORMATION = std::mem::zeroed();
            let mut line = wide(format!("\"{}\"", exe.display()));
            assert!(CreateProcessW(std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, 0, std::ptr::null(), wide(&work).as_ptr(), &start, &mut p) != 0);
            p
        };
        let p = run();
        let w = wait("the window is there", || window(desk));
        // It draws as soon as it is shown; a busy PC may need a moment for that.
        wait("something is drawn in it", || (picture(w, &work.join("first.png")).chunks(3).collect::<std::collections::HashSet<_>>().len() > 50).then_some(()));
        // The game's files may be found meanwhile; then a name is asked for.
        std::thread::sleep(Duration::from_secs(3));
        picture(w, &work.join("later.png"));
        // Only with keys: go on, a name, and to the second column. Then the list of sizes.
        let key = |code: usize| {
            let scan = (windows_sys::Win32::UI::Input::KeyboardAndMouse::MapVirtualKeyW(code as u32, 0) << 16) as LPARAM;
            PostMessageW(w, WM_KEYDOWN, code, scan | 1);
            // Windows makes the letter only now, and it has to come before the key goes up.
            std::thread::sleep(Duration::from_millis(60));
            PostMessageW(w, WM_KEYUP, code, scan | 0xc000_0001u32 as LPARAM);
            std::thread::sleep(Duration::from_millis(150));
        };
        // Windows gives the keyboard only to the desktop that is shown; the window is told so.
        PostMessageW(w, WM_NCACTIVATE, 1, 0);
        PostMessageW(w, WM_SETFOCUS, 0, 0);
        std::thread::sleep(Duration::from_millis(200));
        const TAB: usize = 9;
        const ENTER: usize = 13;
        for code in [ENTER, 0x42, 0x45, 0x4e] { key(code); }
        picture(w, &work.join("name.png"));
        key(ENTER);
        for n in 0..5 { key(TAB); picture(w, &work.join(format!("tab{n}.png"))); }
        // A second start shows the first window and ends.
        let second = run();
        assert_eq!(WaitForSingleObject(second.hProcess, 10_000), WAIT_OBJECT_0);
        let mut times: [FILETIME; 4] = std::mem::zeroed();
        let [a, b, k, u] = &mut times;
        let spent = |a: &mut FILETIME, b: &mut FILETIME, k: &mut FILETIME, u: &mut FILETIME| { GetProcessTimes(p.hProcess, a, b, k, u); (k.dwLowDateTime + u.dwLowDateTime) / 10_000 };
        // The second start may not take the foreground, so Windows lets the first window flash for some
        // seconds, and it draws itself each time. After that it has to be at rest.
        println!("{} ms of the processor so far", spent(a, b, k, u));
        wait("at rest", || {
            let before = spent(a, b, k, u);
            std::thread::sleep(Duration::from_secs(5));
            let used = spent(a, b, k, u) - before;
            println!("{used} ms of the processor in 5 s of waiting");
            (used < 100).then_some(())
        });
        PostMessageW(w, WM_CLOSE, 0, 0);
        assert_eq!(WaitForSingleObject(p.hProcess, 10_000), WAIT_OBJECT_0);
        let mut code = 1;
        GetExitCodeProcess(p.hProcess, &mut code);
        assert_eq!(code, 0);
        let own = std::fs::read_to_string(work.join("user/launcher.ini")).unwrap().to_lowercase();
        assert!(own.contains("name = ben"), "{own}");
        CloseDesktop(desk);
    }
}

/// One launcher brings itself up to date, from a server in this test (`tests/update.sh` builds
/// the programs and says what LAUNCHER_WORK, LAUNCHER_RELEASE, LAUNCHER_KEY and LAUNCHER_END are).
#[test]
#[ignore = "needs programs of its own"]
fn an_update() {
    use std::io::{BufRead, Write};
    let given = |n: &str| std::env::var(n).unwrap();
    let (work, release, good) = (std::path::PathBuf::from(given("LAUNCHER_WORK")), std::path::PathBuf::from(given("LAUNCHER_RELEASE")), given("LAUNCHER_END") == "new");
    assert!(matches!(launcher::lock::mode(), launcher::lock::Mode::Test(_)), "CONQUEST_ONLINE is needed");
    let server = std::net::TcpListener::bind("127.172.3.1:0").unwrap();
    let at = server.local_addr().unwrap();
    // Else a button that was missed would count as an old version that came back.
    let taken = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let sent = taken.clone();
    std::thread::spawn(move || for v in server.incoming() {
        let (mut v, release, sent) = (v.unwrap(), release.clone(), sent.clone());
        std::thread::spawn(move || {
            let mut lines = std::io::BufReader::new(v.try_clone().unwrap());
            let mut asked = String::new();
            while lines.read_line(&mut asked).is_ok_and(|n| n > 2) {}
            let path = asked.split(' ').nth(1).unwrap().to_string();
            println!("asked: {path}");
            let Ok(all) = std::fs::read(release.join(path.rsplit('/').next().unwrap())) else { let _ = write!(v, "HTTP/1.1 404 No\r\nContent-Length: 0\r\n\r\n"); return };
            let _ = write!(v, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", all.len());
            // Slowly enough to be seen on its way.
            for part in all.chunks(all.len() / 40 + 1) { if v.write_all(part).is_err() { return; } std::thread::sleep(Duration::from_millis(50)); }
            if path.ends_with(".zip") { sent.store(true, std::sync::atomic::Ordering::SeqCst); }
        });
    });
    // The programs get it from here. No other thread reads or writes the environment.
    unsafe { std::env::set_var("CONQUEST_TRY_UPDATE", format!("http://{at}|{}", given("LAUNCHER_KEY"))); }
    let text = |name: &str| std::fs::read(work.join(name)).unwrap();
    let before = [text("Conquest Launcher.exe"), text("Conquest Rust.exe"), text("conquest.ini")];
    unsafe {
        let name = wide(format!("launcher update {}", std::process::id()));
        let desk = CreateDesktopW(name.as_ptr(), std::ptr::null(), std::ptr::null(), 0, GENERIC_ALL, std::ptr::null());
        assert!(!desk.is_null() && SetThreadDesktop(desk) != 0);
        let mut desk_name = name.clone();
        let mut start: STARTUPINFOW = std::mem::zeroed();
        start.cb = size_of::<STARTUPINFOW>() as u32;
        start.lpDesktop = desk_name.as_mut_ptr();
        let mut p: PROCESS_INFORMATION = std::mem::zeroed();
        let mut line = wide(format!("\"{}\"", work.join("Conquest Launcher.exe").display()));
        assert!(CreateProcessW(std::ptr::null(), line.as_mut_ptr(), std::ptr::null(), std::ptr::null(), 0, 0, std::ptr::null(), wide(&work).as_ptr(), &start, &mut p) != 0);
        // Its children too: the new launcher.
        end_with_me(p.hProcess);
        let w = wait("the window is there", || window(desk));
        std::thread::sleep(Duration::from_secs(3));
        picture(w, &work.join("1-told.png"));
        let at = given("LAUNCHER_BUTTON").split(',').map(|n| n.parse::<usize>().unwrap()).collect::<Vec<_>>();
        let place = |x: usize| (at[1] << 16 | x) as LPARAM;
        assert!(SuspendThread(p.hThread) != u32::MAX);
        for (message, down, x) in [(WM_MOUSEMOVE, 0, at[0] + 1), (WM_LBUTTONDOWN, 1, at[0] + 1), (WM_MOUSEMOVE, 1, at[0]), (WM_LBUTTONUP, 0, at[0])] { PostMessageW(w, message, down, place(x)); }
        ResumeThread(p.hThread);
        std::thread::sleep(Duration::from_millis(1200));
        picture(w, &work.join("2-on-its-way.png"));
        wait("everything is downloaded", || taken.load(std::sync::atomic::Ordering::SeqCst).then_some(()));
        let left = || std::fs::read_dir(&work).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).filter(|n| n.ends_with(".old") || n.ends_with(".new")).collect::<Vec<_>>();
        let now = || [text("Conquest Launcher.exe"), text("Conquest Rust.exe"), text("conquest.ini")];
        let last = if good {
            wait("the old launcher has ended", || (WaitForSingleObject(p.hProcess, 0) == WAIT_OBJECT_0).then_some(()));
            let new = wait("the new one is there", || window(desk));
            wait("the old files are gone", || left().is_empty().then_some(()));
            let after = now();
            assert!(after[0] != before[0] && after[1] != before[1] && after[2] == before[2]);
            new
        } else {
            wait("the old launcher was put aside", || (std::fs::read(work.join("Conquest Launcher.exe")).ok().as_ref() != Some(&before[0]) || !left().is_empty()).then_some(()));
            wait("the old files are back", || (!work.join("user/updating.txt").exists() && left().is_empty()).then_some(()));
            std::thread::sleep(Duration::from_millis(500));
            assert!(WaitForSingleObject(p.hProcess, 0) == WAIT_TIMEOUT && now() == before);
            w
        };
        assert!(!work.join("user/updating.txt").exists() && std::fs::read_to_string(work.join("user/launcher.ini")).unwrap().contains("name = Anna"));
        std::thread::sleep(Duration::from_secs(2));
        picture(last, &work.join("3-after.png"));
        PostMessageW(last, WM_CLOSE, 0, 0);
        wait("it is closed", || window(desk).is_none().then_some(()));
        CloseDesktop(desk);
    }
}
