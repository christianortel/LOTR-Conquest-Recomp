//! Returning to the middle of a function that is still running.
//!
//! A C++ `catch`, an `__except` block and the second return of `setjmp` all
//! abandon the functions called since and carry on in an outer one. The game's
//! own code restores its stack and registers and then jumps; here the matching
//! host stack is cut back to the same function, which goes on at the new place.
//!
//! The recompiler marks the few functions this can happen in. Each keeps a
//! `Frame` on the host stack while it runs.

use crate::bridge::Thread;
use conquest_cpu::{Cpu, GuestFn};
use core::arch::naked_asm;

#[repr(C)]
pub struct Frame {
    /// Host stack pointer to cut back to. First: `enter` and `cut` rely on it.
    sp: u32,
    outer: *mut Frame,
    entry: u32,
    /// Guest stack pointer on entry, at the return address.
    guest_esp: u32,
    host_esp: u32,
}

#[unsafe(no_mangle)]
unsafe fn resumable(c: &mut Cpu, entry: u32, body: GuestFn) {
    let t = c as *mut Cpu as *mut Thread;
    unsafe {
        let mut frame = Frame { sp: 0, outer: (*t).frames, entry, guest_esp: c.esp, host_esp: c.host_esp };
        let here = &raw mut frame;
        (*t).frames = here;
        let mut next = enter(here, c, body as *const ());
        // Not zero when something jumped back in instead of returning.
        while next != 0 {
            c.host_esp = (*here).host_esp;
            let f = crate::game().find(next).expect("resume points are recompiled functions");
            next = enter(here, c, f as *const ());
        }
        (*t).frames = (*here).outer;
    }
}

/// Continues at `target`, inside one of `owners` that is still running.
pub unsafe fn resume(c: &mut Cpu, target: u32, owners: impl Fn(u32) -> bool) -> ! {
    let t = c as *mut Cpu as *mut Thread;
    unsafe {
        let mut f = (*t).frames;
        // The guest stack pointer is already the target frame's, so functions
        // called from it started lower down.
        while !f.is_null() && !((*f).guest_esp > c.esp && owners((*f).entry)) {
            f = (*f).outer;
        }
        if f.is_null() {
            crate::fatal(c, &format!("jump back to {target:#010x}, but no function it belongs to is running"));
        }
        (*t).frames = f;
        cut(f, target)
    }
}

/// `body` is a `GuestFn`.
unsafe extern "C" fn run(c: *mut Cpu, body: *const ()) {
    unsafe { core::mem::transmute::<*const (), GuestFn>(body)(&mut *c) }
}

/// Runs `body`. Returns 0 when it returns, or the target given to `cut`.
#[unsafe(naked)]
unsafe extern "C" fn enter(_f: *mut Frame, _c: *mut Cpu, _body: *const ()) -> u32 {
    naked_asm!(
        "push ebp", "push ebx", "push esi", "push edi",
        "mov eax, [esp+20]", "mov [eax], esp",
        "push dword ptr [esp+28]", "push dword ptr [esp+28]",
        "call {run}", "add esp, 8", "xor eax, eax",
        "pop edi", "pop esi", "pop ebx", "pop ebp", "ret",
        run = sym run,
    )
}

/// Drops everything `enter` called and makes it return `target`.
#[unsafe(naked)]
unsafe extern "C" fn cut(_f: *mut Frame, _target: u32) -> ! {
    naked_asm!(
        "mov ecx, [esp+4]", "mov eax, [esp+8]", "mov esp, [ecx]",
        "pop edi", "pop esi", "pop ebx", "pop ebp", "ret",
    )
}
