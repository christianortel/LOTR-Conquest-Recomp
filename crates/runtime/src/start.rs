//! Start-up: maps the game's files at their original addresses and enters it.

use crate::win::*;
use crate::{GAME, Game, INDEX, LOG, Program, bridge, imports, log, screen, seh, settings, slot, system};
use conquest_cpu::GuestFn;
use conquest_pe::{Image, Needs};
use std::path::{Path, PathBuf};

const CHILD: &str = "CONQUEST_RECOMP_CHILD";
pub const TITLE: &str = "The Lord of the Rings: Conquest";
/// Without these the game cannot get to its menus.
const NEEDED: [&str; 8] = ["levels/legal.bin", "levels/legal.pak", "levels/shell.bin", "levels/shell.pak", "levels/level_info.dat", "flash/filler.gfx", "flash/loadscreen.gfx", "flash/systemdialog.gfx"];
const SHADERS: [&str; 3] = ["Shaders_PC_nvidia.bin", "Shaders_PC_ati.bin", "Shaders_PC_generic.bin"];
/// Without these it runs, but something is missing.
const USEFUL: [&str; 2] = ["audio/WWiseIDTable.bin", "audio/sound.pck"];
const LEVEL_INFO: &str = "levels/level_info.dat";

/// Runs the game found in the folder given on the command line.
pub fn run(program: &'static Program) -> ! {
    // Only says which build this is; nothing opens.
    if std::env::args_os().nth(1).is_some_and(|a| a == "--fingerprint") {
        println!("{}", program.build);
        std::process::exit(0)
    }
    crate::watch_panics();
    // The first thread's stack is placed before the address range of the game's library
    // can be reserved and must stay small, so the game gets a thread of its own.
    let game = std::thread::Builder::new().stack_size(system::STACK as usize).spawn(move || start(program));
    match game.map_err(|e| e.to_string()).and_then(|t| t.join().unwrap_or_else(|_| Err("the port itself failed".into()))) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            screen::tell(TITLE, &e, 0x10);
            std::process::exit(1)
        }
    }
}

fn start(program: &'static Program) -> Result<i32, String> {
    screen::use_real_pixels();
    let home = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)).unwrap_or_default();
    settings::load(&home);
    crate::overlay::load(&home, &settings::settings().mods);
    let dir = find_game(program, &home)?;
    let user = home.join("user");
    // For tests: the game's two programs from another folder; and no access to their code,
    // so that whatever still uses it is found.
    let copies = std::env::var_os("CONQUEST_COPY").map_or(dir.clone(), PathBuf::from);
    let closed = std::env::var_os("CONQUEST_CLOSED").is_some();
    let (mut images, mut odd, mut same_code) = (Vec::new(), Vec::new(), !closed);
    for m in program.modules {
        let needs = Needs::read(m.needs).map_err(|e| e.to_string())?;
        let fit = conquest_pe::look(&copies.join(m.file), &needs).map_err(|e| {
            let text = e.text(&copies.display().to_string(), needs.time);
            // For a report. The log is not open yet.
            let kept = std::fs::create_dir_all(&user).and_then(|_| std::fs::write(user.join("conquest.log"), format!("{}\n{e}\n", program.build))).is_ok();
            if kept && e.is_other() { format!("{text}\n\nDetails are in {}.", user.join("conquest.log").display()) } else { text }
        })?;
        let mut image = fit.image;
        for (at, table) in m.tables { image.mapped[(at - image.base) as usize..][..table.len()].copy_from_slice(table); }
        images.push(image);
        same_code &= fit.same_code;
        if !fit.odd.is_empty() { odd.push(format!("this {} is another copy than the one the port was made from, but its data is the same: {}", m.file, fit.odd.join(", "))); }
    }
    if !is_child() {
        let code = relaunch(&images)?;
        // Codes of this kind are crashes that got past the game's own report.
        if program.is_game() && (code as u32 == crate::STOPPED || code as u32 >= 0xc000_0000) { tell_why(&user.join("conquest.log")); }
        return Ok(code);
    }

    system::exact_sleep();
    // The game expects its settings folder to exist already.
    std::fs::create_dir_all(user.join("The Lord of the Rings - Conquest")).map_err(|e| format!("cannot create {}: {e}", user.display()))?;
    if program.is_game() {
        screen::first_settings(&user.join("The Lord of the Rings - Conquest/pc.ini")).map_err(|e| format!("cannot write the first settings: {e}"))?;
    }
    // A second copy of the game must not empty the log of the first.
    use std::os::windows::fs::OpenOptionsExt;
    *LOG.lock().unwrap() = std::fs::OpenOptions::new().write(true).create(true).truncate(true).share_mode(1).open(user.join("conquest.log")).ok();
    if program.is_game() {
        for (d, may_be_empty) in [(&dir, true), (&user, false)] {
            if !imports::usable(d, may_be_empty) { return Err(format!("The game cannot work in this folder because of the letters in its name:\n{}\n\nMove it to a folder with plain letters, such as C:\\Games.", d.display())); }
        }
    }

    // Functions of the runtime that need the guest's registers and stack get
    // addresses of their own, in memory nothing else can use.
    let reserved = unsafe { VirtualAlloc(0, 0x1_0000, 0x2000, PAGE_NOACCESS) };
    let mut table = program.table.to_vec();
    let mut next = reserved;
    let mut add = |f: GuestFn| {
        next += 16;
        table.push((next, f));
        next
    };
    let nested = add(seh::nested_handler);
    let collided = add(seh::collided_handler);
    let raise_exception = add(seh::raise_exception);
    let rtl_unwind = add(seh::rtl_unwind);

    let mut index = vec![0u32; INDEX].into_boxed_slice();
    for (n, &(va, _)) in table.iter().enumerate() {
        let mut s = slot(va);
        while index[s] != 0 {
            s = (s + 1) % INDEX;
        }
        index[s] = n as u32 + 1;
    }
    for &(va, f) in &table {
        let at = va.wrapping_sub(conquest_link::FIRST) as usize;
        // Jumps to a resume point have to go through the runtime.
        if at < conquest_link::SPAN && !program.is_resume(va) {
            unsafe { conquest_link::DIRECT[at] = Some(f) };
        }
    }
    let resources = resources(&images[0]);
    if is_around(&images[0]) { keep_to_room(&mut images[0]); }
    let mut code = Vec::new();
    for image in &images {
        code.extend(image.sections.iter().filter(|s| s.executable()).map(|s| (image.base + s.rva, image.base + s.rva + s.size())));
    }
    let _ = GAME.set(Game {
        program, range: (images[0].base, images[0].base + images[0].mapped.len() as u32), resources, table, index: index.try_into().map_err(|_| "index size")?, code,
        same_code, dir: dir.clone(), user: user.clone(), nested, collided, raise_exception, rtl_unwind,
    });

    unsafe {
        for image in &images {
            // This program's own header stays: Windows works with it.
            let skip = if is_around(image) { 0x1000 } else { 0 };
            let mut info: MemoryInfo = core::mem::zeroed();
            VirtualQuery(image.base + skip, &mut info, 28);
            if info.alloc_base != image.base || info.state != 0x1000 || ((skip + info.size) as usize) < image.mapped.len() {
                return Err(format!("the address range the game needs is taken (state {:#x}, size {:#x})", info.state, info.size));
            }
            core::ptr::copy_nonoverlapping(image.mapped.as_ptr().add(skip as usize), (image.base + skip) as *mut u8, image.mapped.len() - skip as usize);
            if skip != 0 { list_sections(image)?; }
        }
        let lacking = imports::bind(&images);
        if !lacking.is_empty() {
            return Err(format!("Windows does not have: {}\n\nFiles whose names begin with d3dx9 or xinput1 belong to Microsoft's \"DirectX End-User Runtimes (June 2010)\".", lacking.join(", ")));
        }
        (program.prepare)();
        for (image, m) in images.iter().zip(program.modules) {
            for s in &image.sections {
                // Never executable: see `on_exception`.
                let p = if s.writable() { PAGE_READWRITE } else { PAGE_READONLY };
                let mut old = 0;
                VirtualProtect(image.base + s.rva, s.size(), p, &mut old);
                if !closed || !s.executable() { continue; }
                for page in (image.base + s.rva..image.base + s.rva + s.size()).step_by(0x1000) {
                    let table = m.tables.iter().any(|t| t.0 < page + 0x1000 && t.0 + t.1.len() as u32 > page);
                    if !table { VirtualProtect(page, 0x1000, PAGE_NOACCESS, &mut old); }
                }
            }
        }
        AddVectoredExceptionHandler(1, crate::on_exception);
        SetUnhandledExceptionFilter(Some(crate::on_unhandled));
    }
    std::env::set_current_dir(&dir).map_err(|e| e.to_string())?;
    log(program.build);
    log(format!("{} functions, entry {:#010x}, game folder {}", program.table.len(), program.entry, dir.display()));
    odd.iter().for_each(log);
    crate::overlay::note();
    if program.is_game() { check_files(&dir, &user)?; }
    unsafe {
        for image in &images[1..] {
            // DllMain(module, DLL_PROCESS_ATTACH, 0), through the bridge like
            // any other native call into the game's code.
            let main: extern "system" fn(u32, u32, u32) -> u32 = core::mem::transmute(image.entry_va);
            if main(image.base, 1, 0) == 0 {
                return Err(format!("the library at {:#x} did not start", image.base));
            }
        }
        (program.ready)();
        bridge::start_guest(program.entry)
    };
    log("the game's entry point returned");
    Ok(0)
}

/// The game's folder: from the command line, the settings, or beside this program.
fn find_game(program: &Program, home: &Path) -> Result<PathBuf, String> {
    let given = std::env::args_os().nth(1).map(PathBuf::from).or_else(|| settings::settings().game_folder.clone().map(|p| home.join(p)));
    let has = |d: &Path| d.join(program.modules[0].file).is_file();
    let places = match given {
        Some(d) => vec![d],
        None => vec![home.to_path_buf(), home.join("game"), home.join(TITLE.replace(':', "")), home.join("..").join(TITLE.replace(':', ""))],
    };
    let dir = places.iter().find(|d| has(d)).ok_or_else(|| {
        let list: Vec<String> = places.iter().map(|d| std::path::absolute(d).unwrap_or(d.clone()).display().to_string()).collect();
        format!("{} was not found in:\n{}\n\nWrite the folder with the game's files after \"game_folder =\" in {}.", program.modules[0].file, list.join("\n"), home.join("conquest.ini").display())
    })?;
    std::path::absolute(dir).map_err(|e| e.to_string())
}

/// Size of a file, 0 if there is none.
pub fn size(file: &Path) -> u64 {
    std::fs::metadata(file).map_or(0, |m| if m.is_file() { m.len() } else { 0 })
}

/// Says which files are missing or empty instead of letting the game fail on
/// them: it hardly ever looks whether it could open or read one.
fn check_files(dir: &Path, user: &Path) -> Result<(), String> {
    let lacks = |f: &&str| size(&dir.join(f)) == 0;
    let name = |f: &str| if dir.join(f).exists() { format!("{f} (empty)") } else { f.to_string() };
    let mut missing: Vec<String> = NEEDED.into_iter().filter(lacks).map(name).collect();
    if SHADERS.iter().all(|f| lacks(f) && size(&user.join(f)) == 0) { missing.insert(0, name(SHADERS[0])); }
    if !lacks(&LEVEL_INFO) && !fits(&std::fs::read(dir.join(LEVEL_INFO)).unwrap_or_default()) { missing.push(format!("{LEVEL_INFO} (damaged or of another version)")); }
    let useful: Vec<String> = USEFUL.into_iter().filter(lacks).map(name).collect();
    if !useful.is_empty() { log(format!("not there, but not essential: {}", useful.join(", "))); }

    // Each level is a pair of files. Without one half only that level is lost.
    let mut levels = std::collections::BTreeMap::<String, [u64; 2]>::new();
    let mut cut = Vec::new();
    for file in std::fs::read_dir(dir.join("levels")).into_iter().flatten().flatten() {
        let name = file.file_name().to_string_lossy().to_ascii_lowercase();
        let Some((level, kind)) = name.rsplit_once('.') else { continue };
        let Some(half) = ["bin", "pak"].iter().position(|k| *k == kind) else { continue };
        levels.entry(level.to_string()).or_default()[half] = size(&file.path());
        if ends_early(&file.path(), half == 0) { cut.push(format!("levels/{name}")); }
    }
    for (name, file) in crate::overlay::active().levels() { if ends_early(file, name.ends_with(".bin")) { cut.push(format!("{name} (of a mod)")); } }
    log(format!("levels, bytes of .bin and .pak: {}", levels.iter().map(|(n, s)| format!("{n} {} {}", s[0], s[1])).collect::<Vec<_>>().join(", ")));
    if !cut.is_empty() { log(format!("{CUT}{}", cut.join(", "))); }
    let mut halves: Vec<String> = levels.iter().flat_map(|(n, s)| [(".bin", s[0]), (".pak", s[1])].into_iter().filter(|x| x.1 == 0).map(move |x| format!("levels/{n}{}", x.0)))
        .filter(|f| !NEEDED.contains(&f.as_str())).collect();
    // While it loads, a level shows its own picture or else this one, and waits
    // for ever if there is neither (0091748a).
    if lacks(&"flash/loadscreen_default.dds") {
        halves.extend(levels.keys().filter(|n| !["legal", "shell"].contains(&n.as_str())).map(|n| format!("flash/loadscreen_{n}.dds")).filter(|f| lacks(&f.as_str())));
    }
    if !halves.is_empty() {
        log(format!("INCOMPLETE LEVELS: {}", halves.join(", ")));
        let more = if halves.len() > 15 { "\n..." } else { "" };
        if missing.is_empty() { screen::tell(TITLE, &format!("These files are missing or empty in\n{}\n\n{}{more}\n\nTheir levels cannot be played: the game stops, or loads for ever. The others work.", dir.display(), halves[..halves.len().min(15)].join("\n")), 0x30); }
    }

    if missing.is_empty() { return Ok(()); }
    let text = format!("Part of the game's files is missing in\n{}\n\n{}\n\nThe game needs its complete installation (levels, audio, flash, video and shader files).", dir.display(), missing.join("\n"));
    // For tests: go on regardless and see how far it gets.
    if std::env::var_os("CONQUEST_ANYWAY").is_some() { log(format!("MISSING FILES: {}", missing.join(", "))); return Ok(()); }
    Err(text)
}
/// Whether the game takes this level_info.dat (007437a1). If not, it waits for
/// ever in front of a black screen.
fn fits(info: &[u8]) -> bool {
    info.len() >= 0x38 && info[..4] == [4, 0, 0, 0]
}
/// Begins the line with level files that end before the last thing in them.
const CUT: &str = "  files that end too early: ";
/// Whether a level file's own table names places behind its end. Only noted,
/// to be shown after a crash: the table may hold things the game never reads.
fn ends_early(path: &Path, bin: bool) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return false };
    let mut head = [0u8; 0x38];
    let len = size(path);
    if len == 0 { return false; }
    if f.read_exact(&mut head).is_err() { return true; }
    let at = |b: &[u8], n: usize| u32::from_le_bytes(b[n..n + 4].try_into().unwrap()) as u64;
    // A place, the size there and the size in the file if it is packed.
    let behind = |place: u64, whole: u64, packed: u64| place + if packed == 0 { whole } else { packed.min(whole) } > len;
    if !bin { return behind(at(&head, 0x1c), at(&head, 0x20), at(&head, 0x24)) || behind(at(&head, 0x2c), at(&head, 0x30), at(&head, 0x34)); }
    let (count, table) = (at(&head, 0x14), at(&head, 0x18));
    if count == 0 { return false; }
    if table + count * 0x14 > len { return true; }
    let mut entries = vec![0u8; count as usize * 0x14];
    if f.seek(SeekFrom::Start(table)).is_err() || f.read_exact(&mut entries).is_err() { return true; }
    entries.chunks_exact(0x14).any(|e| behind(at(e, 4), at(e, 8), at(e, 0xc) & 0xff_ffff))
}

pub fn is_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

/// What lies in a range of another process, for a report.
unsafe fn first_taken(process: P, base: u32, size: u32) -> String {
    let mut at = base;
    while at < base + size {
        let mut info: MemoryInfo = unsafe { core::mem::zeroed() };
        if unsafe { VirtualQueryEx(process, at, &mut info, 28) } == 0 || info.size == 0 { break; }
        if info.state != 0x1_0000 { return format!("; taken from {:#x}, {:#x} bytes, kind {:#x}", info.alloc_base, info.base + info.size - info.alloc_base, info.kind); }
        at = info.base + info.size;
    }
    String::new()
}

/// Tells the player that the game could not go on.
fn tell_why(path: &Path) {
    let text = std::fs::read(path).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
    let mut message = format!("The game has stopped because of an error. Details are in {}.", path.display());
    if let Some((_, why)) = text.lines().rev().find_map(|l| l.split_once("FATAL: ")) { message += &format!("\n\n{why}"); }
    if let Some((_, files)) = text.lines().rev().find_map(|l| l.split_once(crate::MISSING)) {
        let last: Vec<&str> = files.split(", ").collect();
        message += &format!("\n\nFiles it did not find:\n{}", last.iter().rev().take(8).copied().collect::<Vec<_>>().join("\n"));
    }
    if let Some((_, files)) = text.lines().find_map(|l| l.split_once(CUT)) {
        message += &format!("\n\nFiles that look incomplete:\n{}", files.split(", ").take(8).collect::<Vec<_>>().join("\n"));
    }
    if let Some((_, file)) = text.lines().rev().find_map(|l| l.split_once(system::UNREAD)) { message += &format!("\n\nWindows could not read:\n{file}"); }
    if let Some((_, mods)) = text.lines().find_map(|l| l.split_once(crate::overlay::ON)) { message += &format!("\n\nMods were on: {mods}. Try it without them."); }
    screen::tell(TITLE, &message, 0x10);
}

/// Whether this program is linked around the range of an image (see game_build.rs).
fn is_around(image: &Image) -> bool {
    unsafe { GetModuleHandleA(core::ptr::null()) == image.base }
}

/// A player's copy may have larger icons than there is room for (`conquest_pe` allows it).
/// Windows gets them from `resources`; at the game's address they would lie on this program.
fn keep_to_room(image: &mut Image) {
    // The room is the first section of this program.
    let room = unsafe {
        let pe = image.base + ((image.base + 0x3c) as *const u32).read_unaligned();
        let first = pe + 24 + u32::from(((pe + 20) as *const u16).read_unaligned());
        0x1000 + ((first + 8) as *const u32).read_unaligned()
    };
    image.mapped.truncate(room as usize);
    for s in &mut image.sections {
        let left = room.saturating_sub(s.rva);
        (s.virtual_size, s.raw_size) = (s.virtual_size.min(left), s.raw_size.min(left));
    }
}

/// The game looks itself up in the list of sections in its header, for example whether one
/// of its addresses can be written to. So this program's header lists the game's sections
/// in place of the room for them.
unsafe fn list_sections(image: &Image) -> Result<(), String> {
    const ENTRY: usize = 40;
    unsafe {
        let list = |header: *const u8| {
            let pe = header.add(0x3c).cast::<u32>().read_unaligned() as usize;
            (pe + 6, header.add(pe + 6).cast::<u16>().read_unaligned() as usize, pe + 24 + header.add(pe + 20).cast::<u16>().read_unaligned() as usize)
        };
        let own = image.base as *mut u8;
        let (count_at, count, at) = list(own);
        // `Head::read` has checked that the game's list lies in its file.
        let (_, games, from) = list(image.mapped.as_ptr());
        let entries = image.mapped.get(from..from + games * ENTRY).filter(|_| at + (count - 1 + games) * ENTRY <= 0x1000 && own.add(at + 12).cast::<u32>().read_unaligned() == 0x1000);
        let entries = entries.ok_or("the list of the game's sections does not fit")?;
        let mut old = 0;
        if VirtualProtect(image.base, 0x1000, PAGE_READWRITE, &mut old) == 0 { return Err(format!("cannot change the program's header (error {})", GetLastError())); }
        core::ptr::copy(own.add(at + ENTRY), own.add(at + games * ENTRY), (count - 1) * ENTRY);
        core::ptr::copy_nonoverlapping(entries.as_ptr(), own.add(at), entries.len());
        for (i, s) in image.sections.iter().enumerate().take(games) { own.add(at + i * ENTRY + 8).cast::<u32>().write_unaligned(s.virtual_size); }
        own.add(count_at).cast::<u16>().write_unaligned((count - 1 + games) as u16);
        VirtualProtect(image.base, 0x1000, old, &mut old);
    }
    Ok(())
}

/// Where Windows finds the game's texts and icon: at the game's address, or in a copy of its
/// header and resources if the header there is this program's.
fn resources(image: &Image) -> u32 {
    if !is_around(image) { return image.base; }
    let size = image.mapped.len() as u32;
    unsafe {
        let copy = VirtualAlloc(0, size, 0x2000, PAGE_READWRITE);
        if copy == 0 { return image.base; }
        let header = image.sections.iter().map(|s| s.rva).min().unwrap_or(0x1000);
        for (at, len) in [(0, header)].into_iter().chain(image.sections.iter().filter(|s| s.name == ".rsrc").map(|s| (s.rva, s.size()))) {
            let len = len.min(size.saturating_sub(at));
            if len == 0 || VirtualAlloc(copy + at, len, 0x1000, PAGE_READWRITE) == 0 { continue; }
            core::ptr::copy_nonoverlapping(image.mapped.as_ptr().add(at as usize), (copy + at) as *mut u8, len as usize);
        }
        copy
    }
}

/// Starts this program again with the address ranges of the game's libraries reserved
/// before anything else in the new process can claim them. The game's own is part of this
/// program. The first process stays and tells the player if the game stops.
fn relaunch(images: &[Image]) -> Result<i32, String> {
    unsafe {
        std::env::set_var(CHILD, "1");
        let mut path = [0u16; 1024];
        GetModuleFileNameW(0, path.as_mut_ptr(), 1024);
        let si = StartupInfo { cb: 68, rest: [0; 16] };
        let mut pi: ProcessInfo = core::mem::zeroed();
        let null = core::ptr::null_mut();
        // The child must not outlive this process.
        let job = CreateJobObjectW(null, core::ptr::null());
        let mut limits = [0u32; 28];
        limits[4] = 0x2000;
        SetInformationJobObject(job, 9, limits.as_ptr() as _, 112);
        if CreateProcessW(path.as_ptr(), GetCommandLineW(), null, null, 1, 4, null, core::ptr::null(), &si, &mut pi) == 0 {
            return Err(format!("cannot start the game process (error {})", GetLastError()));
        }
        AssignProcessToJobObject(job, pi.process);
        for image in images.iter().filter(|i| !is_around(i)) {
            let size = (image.mapped.len() as u32 + 0xfff) & !0xfff;
            if VirtualAllocEx(pi.process, image.base, size, COMMIT_RESERVE, PAGE_READWRITE) != image.base {
                let e = GetLastError();
                let taken = first_taken(pi.process, image.base, size);
                TerminateProcess(pi.process, 1);
                return Err(format!("cannot reserve the game's address range at {:#x} (error {e}{taken})", image.base));
            }
        }
        crate::screen::pass_on_front(pi.pid);
        ResumeThread(pi.thread);
        WaitForSingleObject(pi.process, u32::MAX);
        let mut code = 0;
        GetExitCodeProcess(pi.process, &mut code);
        Ok(code as i32)
    }
}
