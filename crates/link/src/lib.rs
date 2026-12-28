//! What generated code may call. The runtime crate defines these; declaring
//! them here lets the generated crates build without depending on it.
#![no_std]
use conquest_cpu::{Cpu, GuestFn};

/// Addresses of the executable's code that `DIRECT` covers.
pub const FIRST: u32 = 0x40_0000;
pub const SPAN: usize = 0x58_0000;
/// The recompiled function at each of those addresses, if there is one. Filled
/// before any of them runs. Most calls through pointers need nothing else.
pub static mut DIRECT: [Option<GuestFn>; SPAN] = [None; SPAN];

#[inline(always)]
unsafe fn direct(target: u32) -> Option<GuestFn> {
    let at = target.wrapping_sub(FIRST) as usize;
    if at < SPAN { unsafe { (&raw const DIRECT).cast::<Option<GuestFn>>().add(at).read() } } else { None }
}
/// Calls the function at `target`; its return address is already pushed.
#[inline(always)]
pub unsafe fn call_indirect(c: &mut Cpu, target: u32) {
    match unsafe { direct(target) } {
        Some(f) => unsafe { f(c) },
        None => unsafe { call_other(c, target) },
    }
}
/// Same, for a `jmp` at `from` that leaves the function.
#[inline(always)]
pub unsafe fn jump_indirect(c: &mut Cpu, target: u32, from: u32) {
    match unsafe { direct(target) } {
        Some(f) => unsafe { f(c) },
        None => unsafe { jump_other(c, target, from) },
    }
}

/// A direct call as the comparison of whole functions writes it (../../compare):
/// its engine decides whether `f` really runs. The game never uses this.
#[inline(always)]
pub unsafe fn via(c: &mut Cpu, va: u32, f: GuestFn) { unsafe { on_call(c, va, f) } }

unsafe extern "Rust" {
    /// Only defined, and only needed, by compare/run.
    pub fn on_call(c: &mut Cpu, va: u32, f: GuestFn);
    /// Targets `DIRECT` does not know: libraries, Windows, resume points.
    pub fn call_other(c: &mut Cpu, target: u32);
    pub fn jump_other(c: &mut Cpu, target: u32, from: u32);
    /// Runs a function whose frame an exception or `longjmp` can return to.
    pub fn resumable(c: &mut Cpu, entry: u32, body: GuestFn);
    pub fn bad_switch(at: u32) -> !;
    pub fn stop(at: u32) -> !;
    pub fn unsupported(at: u32) -> !;
    pub fn returned_from_noreturn(at: u32) -> !;
}
