//! Notes in the log what the game does not say: errors in its scripts, and
//! named files that no loaded level contains.

use conquest_cpu::*;
use conquest_runtime::log;
use std::collections::BTreeSet;
use std::sync::Mutex;

unsafe extern "Rust" {
    fn o_0054a860(c: &mut Cpu);
    fn o_00546920(c: &mut Cpu);
    fn o_0067a957(c: &mut Cpu);
}

/// The text on top of a Lua stack. Numbers are floats in this build, so a
/// value has 8 bytes: the value and its type.
unsafe fn top_text(state: u32) -> String {
    let top = r32(state + 8);
    if r32(top - 4) != 4 { return "no message".into(); }
    let s = r32(top - 8);
    let n = r32(s + 12).min(500);
    String::from_utf8_lossy(core::slice::from_raw_parts((s + 16) as *const u8, n as usize)).into_owned()
}

/// luaL_loadbuffer(state, text, size, name)
#[unsafe(no_mangle)]
unsafe fn f_0054a860(c: &mut Cpu) {
    let state = r32(c.esp + 4);
    o_0054a860(c);
    if c.eax != 0 { log(format!("a script cannot be read: {}", top_text(state))); }
}
/// lua_pcall(state, arguments, results, handler)
#[unsafe(no_mangle)]
unsafe fn f_00546920(c: &mut Cpu) {
    let state = r32(c.esp + 4);
    o_00546920(c);
    if c.eax != 0 { log(format!("a script failed: {}", top_text(state))); }
}
/// Finds a named file by the hash on the stack.
#[unsafe(no_mangle)]
unsafe fn f_0067a957(c: &mut Cpu) {
    static MISSED: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());
    let (hash, caller) = (r32(c.esp + 4), r32(c.esp));
    o_0067a957(c);
    if c.eax == 0 && MISSED.lock().unwrap().insert(hash) { log(format!("no loaded level contains the file {hash:08x} (asked for at {caller:08x})")); }
}
