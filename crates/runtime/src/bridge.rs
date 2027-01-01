//! Crossing between recompiled code and native code.
//!
//! Guest code uses the thread's real stack as its stack, so native functions
//! find their arguments where they expect them, and structured exception
//! frames stay inside the limits Windows checks. The Rust frames of recompiled
//! functions live on a separate stack that each thread gets on first use.

use crate::frames::Frame;
use crate::win::*;
use conquest_cpu::{Cpu, F80, r32, w32};
use core::arch::naked_asm;
use core::mem::offset_of;
use std::cell::Cell;
use std::sync::Mutex;

const HOST_STACK: u32 = 8 << 20;
const HOST_STACK_OTHER: u32 = 2 << 20;

#[repr(C)]
pub struct Thread {
    /// First, so a `*mut Cpu` is also a `*mut Thread`.
    pub cpu: Cpu,
    /// A float result crossing the boundary, if `has_st` is not zero.
    st: F80,
    has_st: u32,
    /// Not zero if the last native function left the direction flag set.
    backwards: u32,
    stack: u32,
    /// Running functions that can be resumed part way, innermost first.
    pub frames: *mut Frame,
}

// No destructor: Windows runs callbacks of the game while a thread ends, after
// Rust has destroyed its thread locals.
thread_local!(static CURRENT: Cell<*mut Thread> = const { Cell::new(core::ptr::null_mut()) });
/// (handle, state) of every thread that has run recompiled code.
static THREADS: Mutex<Vec<(u32, u32)>> = Mutex::new(Vec::new());

/// This thread's machine state, created on first use.
pub extern "C" fn thread() -> *mut Thread {
    let t = CURRENT.get();
    if t.is_null() { create() } else { t }
}

#[cold]
fn create() -> *mut Thread {
    let mut threads = THREADS.lock().unwrap();
    let size = if threads.is_empty() { HOST_STACK } else { HOST_STACK_OTHER };
    unsafe {
        // Threads that have ended no longer need theirs.
        threads.retain(|&(handle, state)| {
            if WaitForSingleObject(handle as _, 0) != 0 { return true; }
            CloseHandle(handle);
            let t = state as *mut Thread;
            VirtualFree((*t).stack, 0, 0x8000);
            drop(Box::from_raw(t));
            false
        });
        let stack = VirtualAlloc(0, size, COMMIT_RESERVE, PAGE_READWRITE);
        assert!(stack != 0, "no memory for a host stack");
        let mut old = 0;
        VirtualProtect(stack, 4096, PAGE_NOACCESS, &mut old);
        let mut t = Box::new(Thread { cpu: Cpu::new(), st: F80::ZERO, has_st: 0, backwards: 0, stack, frames: core::ptr::null_mut() });
        t.cpu.host_esp = stack + size - 64;
        let t = Box::into_raw(t);
        threads.push((OpenThread(0x10_0000, 0, GetCurrentThreadId()), t as u32));
        CURRENT.set(t);
        t
    }
}
/// The state if this thread has one; safe to use while handling a crash.
pub fn existing_thread() -> Option<*mut Thread> {
    Some(CURRENT.get()).filter(|p| !p.is_null())
}

/// Calls native code at `target` on the guest stack. The guest has already
/// pushed a return address; the real one takes its slot. Whatever the callee
/// removes from the stack is reflected in `esp`, so any convention works.
#[unsafe(naked)]
unsafe extern "C" fn native_call(_t: *mut Thread, _target: u32) {
    naked_asm!(
        "push ebp", "push ebx", "push esi", "push edi",
        "mov esi, [esp+20]", "mov eax, [esp+24]",
        "push dword ptr [esi+{host}]", "mov [esi+{host}], esp",
        "mov ecx, [esi+{ecx}]", "mov edx, [esi+{edx}]",
        "mov esp, [esi+{esp}]", "add esp, 4",
        "call eax",
        "mov [esi+{esp}], esp", "mov esp, [esi+{host}]", "pop dword ptr [esi+{host}]",
        "mov [esi+{eax}], eax", "mov [esi+{edx}], edx",
        // The direction flag has to be clear here, or the next filled or copied block of
        // memory goes downwards, over what lies below it.
        "pushfd", "cld", "pop ecx", "and ecx, 0x400", "mov [esi+{back}], ecx",
        // A float result is left on the x87 stack; empty means there is none.
        "xor ecx, ecx", "fxam", "fnstsw ax", "and ah, 0x45", "cmp ah, 0x41", "je 2f",
        "fstp tbyte ptr [esi+{st}]", "inc ecx",
        "2:", "mov [esi+{has}], ecx",
        "pop edi", "pop esi", "pop ebx", "pop ebp", "ret",
        host = const offset_of!(Cpu, host_esp), esp = const offset_of!(Cpu, esp),
        eax = const offset_of!(Cpu, eax), ecx = const offset_of!(Cpu, ecx), edx = const offset_of!(Cpu, edx),
        st = const offset_of!(Thread, st), has = const offset_of!(Thread, has_st), back = const offset_of!(Thread, backwards),
    )
}

pub unsafe fn call_native(c: &mut Cpu, target: u32) {
    let t = c as *mut Cpu as *mut Thread;
    unsafe {
        native_call(t, target);
        if (*t).backwards != 0 { crate::went_backwards(|| format!("{target:#010x} in {}", crate::module_at(target))); }
        if (*t).has_st != 0 {
            (*t).cpu.fpush((*t).st);
        }
    }
}

/// Where native code lands when it calls a guest address, which is in `eax`.
#[unsafe(naked)]
pub unsafe extern "C" fn guest_entry() {
    naked_asm!(
        "push ebp", "push ebx", "push esi", "push edi", "push edx", "push ecx", "push eax",
        "cld", "mov ebx, esp",
        "call {thread}", "mov esi, eax",
        "mov esp, [esi+{host}]", "push ebx", "push esi",
        "call {enter}",
        "mov esp, eax",
        "cmp dword ptr [esi+{has}], 0", "je 2f", "fld tbyte ptr [esi+{st}]", "mov dword ptr [esi+{has}], 0", "2:",
        "pop edi", "pop esi", "pop ebx", "pop ebp", "pop edx", "pop eax", "ret",
        thread = sym thread, enter = sym enter_guest, host = const offset_of!(Cpu, host_esp),
        st = const offset_of!(Thread, st), has = const offset_of!(Thread, has_st),
    )
}

unsafe extern "C" fn enter_guest(c: *mut Cpu, frame: *const [u32; 7]) -> u32 {
    unsafe {
        let c = &mut *c;
        let [va, ecx, edx, edi, esi, ebx, ebp] = *frame;
        let esp = frame as u32 + 28;
        let ret = r32(esp);
        let saved = [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi];
        let (df, top) = (c.df, c.ftop());
        (c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi, c.df) = (ecx, edx, ebx, esp, ebp, esi, edi, false);
        crate::call_guest(c, va);
        // One value more on the x87 stack is a float result.
        if c.ftop() == top.wrapping_sub(1) & 7 {
            let t = c as *mut Cpu as *mut Thread;
            (*t).st = c.st(0);
            (*t).has_st = 1;
            c.fpop();
        }
        let out = c.esp - 28;
        for (n, v) in [edi, esi, ebx, ebp, c.edx, c.eax, ret].into_iter().enumerate() {
            w32(out + n as u32 * 4, v);
        }
        [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi] = saved;
        c.df = df;
        out
    }
}

/// Enters a guest function that takes no arguments.
#[unsafe(naked)]
pub unsafe extern "C" fn start_guest(_va: u32) {
    naked_asm!("mov eax, [esp+4]", "jmp {entry}", entry = sym guest_entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As a driver with this fault would.
    #[unsafe(naked)]
    unsafe extern "C" fn leaves_it_set() { naked_asm!("std", "mov eax, 7", "ret") }

    #[test]
    fn the_direction_flag_is_clear_after_native_code() {
        let mut stack = [0u32; 1024];
        unsafe {
            let c = &mut (*thread()).cpu;
            c.esp = stack.as_mut_ptr().add(1000) as u32;
            native_call(thread(), leaves_it_set as *const () as u32);
            let mut flags: u32;
            core::arch::asm!("pushfd", "pop {}", out(reg) flags);
            assert_eq!(flags & 0x400, 0);
            assert_eq!((c.eax, (*thread()).backwards), (7, 0x400));
            c.esp = stack.as_mut_ptr().add(1000) as u32;
            core::arch::asm!("std");
            crate::forwards("a test");
            core::arch::asm!("pushfd", "pop {}", out(reg) flags);
            assert_eq!(flags & 0x400, 0);
        }
    }
}
