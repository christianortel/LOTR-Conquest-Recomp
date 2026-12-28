//! Structured exception handling for recompiled code.
//!
//! The game registers its handlers in the thread's real handler list, but
//! Windows refuses to call them because guest code is not executable memory.
//! So exceptions the game raises, and faults in its code, are dispatched here
//! the way Windows does it: offer the exception to each handler, innermost
//! first, and on request unwind the list up to one of them. The C++ and `__try`
//! logic itself is in the game's own C runtime.
//!
//! Nothing here may own memory across a handler call: a handler that takes the
//! exception never returns.

use crate::win::*;
use crate::{game, log};
use conquest_cpu::{Cpu, fs_r32, fs_w32, r32, w32};

const LAST: u32 = !0;
const NONCONTINUABLE: u32 = 1;
const UNWINDING: u32 = 2;
const EXIT_UNWIND: u32 = 4;
const NESTED: u32 = 0x10;
const CPP: u32 = 0xe06d_7363;

const RECORD: u32 = 80;
const CONTEXT: u32 = 0x2cc;

/// Handler results.
const CONTINUE_EXECUTION: u32 = 0;
const CONTINUE_SEARCH: u32 = 1;
const NESTED_EXCEPTION: u32 = 2;
const COLLIDED_UNWIND: u32 = 3;

unsafe fn arg(c: &Cpu, n: u32) -> u32 {
    unsafe { r32(c.esp + 4 + n * 4) }
}
unsafe fn leave(c: &mut Cpu, args: u32) {
    c.esp += 4 + args * 4;
}

/// `RaiseException(code, flags, count, arguments)`
pub unsafe fn raise_exception(c: &mut Cpu) {
    unsafe {
        let (code, flags, count, list) = (arg(c, 0), arg(c, 1), arg(c, 2).min(15), arg(c, 3));
        let from = r32(c.esp);
        describe(code, count, list, from);
        let saved = registers(c);
        c.esp -= RECORD;
        let record = c.esp;
        let count = if list == 0 { 0 } else { count };
        for (n, v) in [code, flags & NONCONTINUABLE, 0, from, count].into_iter().enumerate() {
            w32(record + n as u32 * 4, v);
        }
        for n in 0..15 {
            w32(record + 20 + n * 4, if n < count { r32(list + n * 4) } else { 0 });
        }
        raise(c, record, saved, from);
        restore(c, saved);
        leave(c, 4);
    }
}

/// Offers an exception to the game's handlers; ends the game if none takes it.
unsafe fn raise(c: &mut Cpu, record: u32, regs: [u32; 8], eip: u32) {
    unsafe {
        c.esp -= CONTEXT;
        let context = c.esp;
        fill_context(context, regs, eip);
        if !dispatch(c, record, context) {
            unhandled(c, record, context);
        }
    }
}

unsafe fn unhandled(c: &mut Cpu, record: u32, context: u32) -> ! {
    unsafe {
        let mut p = ExceptionPointers { record: record as _, context: context as _ };
        let _ = c;
        crate::report(&mut p, "exception that nothing in the game handles")
    }
}

/// A fault in recompiled code. Returns whether to run the instruction again;
/// does not return at all if a handler takes over.
pub unsafe fn fault(c: &mut Cpu, native: &ExceptionRecord, guest_address: u32) -> bool {
    unsafe {
        let saved = registers(c);
        // The compiler may not have stored the latest stack pointer yet, so
        // leave room for what the function could have pushed since.
        let limit = c.esp - 0x1_0000;
        let mut page = c.esp & !0xfff;
        while page > limit {
            page -= 0x1000;
            core::ptr::read_volatile(page as *const u8);
        }
        c.esp = limit - RECORD;
        let record = c.esp;
        for (n, v) in [native.code, native.flags & NONCONTINUABLE, 0, guest_address, native.count.min(15)].into_iter().enumerate() {
            w32(record + n as u32 * 4, v);
        }
        for n in 0..15 {
            w32(record + 20 + n * 4, native.info[n as usize]);
        }
        c.esp -= CONTEXT;
        let context = c.esp;
        fill_context(context, saved, guest_address);
        let again = dispatch(c, record, context);
        restore(c, saved);
        again
    }
}

fn registers(c: &Cpu) -> [u32; 8] {
    [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi]
}
fn restore(c: &mut Cpu, r: [u32; 8]) {
    [c.eax, c.ecx, c.edx, c.ebx, c.esp, c.ebp, c.esi, c.edi] = r;
}

unsafe fn fill_context(at: u32, r: [u32; 8], eip: u32) {
    let [eax, ecx, edx, ebx, esp, ebp, esi, edi] = r;
    unsafe {
        core::ptr::write_bytes(at as *mut u8, 0, CONTEXT as usize);
        w32(at, 0x1_0007);
        for (offset, v) in [
            (0x8c, 0x2b), (0x90, 0x53), (0x94, 0x2b), (0x98, 0x2b),
            (0x9c, edi), (0xa0, esi), (0xa4, ebx), (0xa8, edx), (0xac, ecx), (0xb0, eax),
            (0xb4, ebp), (0xb8, eip), (0xbc, 0x23), (0xc0, 0x202), (0xc4, esp), (0xc8, 0x2b),
        ] {
            w32(at + offset, v);
        }
    }
}

/// Whether a handler is the game's. The outermost ones on a thread belong to
/// Windows and only end the process.
pub fn is_guest(handler: u32) -> bool {
    game().find(handler).is_some() || game().is_code(handler)
}

/// Returns true to continue where the exception happened.
unsafe fn dispatch(c: &mut Cpu, record: u32, context: u32) -> bool {
    unsafe {
        let mut frame = fs_r32(0);
        let mut nested = 0;
        while frame != LAST && frame > 0x1_0000 && frame & 3 == 0 && is_guest(r32(frame + 4)) {
            let (result, inner) = call_handler(c, record, frame, context, game().nested);
            if frame == nested {
                w32(record + 4, r32(record + 4) & !NESTED);
                nested = 0;
            }
            match result {
                CONTINUE_EXECUTION if r32(record + 4) & NONCONTINUABLE != 0 => {
                    log(format!("a handler tried to continue after an exception that cannot be continued ({:#x})", r32(record)));
                    return false;
                }
                CONTINUE_EXECUTION => return true,
                CONTINUE_SEARCH => {}
                NESTED_EXCEPTION => {
                    w32(record + 4, r32(record + 4) | NESTED);
                    nested = nested.max(inner);
                }
                _ => return false,
            }
            frame = r32(frame);
        }
        false
    }
}

/// `RtlUnwind(target frame, target ip, record, return value)`
pub unsafe fn rtl_unwind(c: &mut Cpu) {
    unsafe {
        let (target, mut record, value) = (arg(c, 0), arg(c, 2), arg(c, 3));
        let from = r32(c.esp);
        let saved = registers(c);
        if record == 0 {
            c.esp -= RECORD;
            record = c.esp;
            core::ptr::write_bytes(record as *mut u8, 0, RECORD as usize);
            w32(record, 0xc000_0027);
            w32(record + 12, from);
        }
        w32(record + 4, r32(record + 4) | UNWINDING | if target == 0 { EXIT_UNWIND } else { 0 });
        c.esp -= CONTEXT;
        let context = c.esp;
        fill_context(context, saved, from);
        let mut frame = fs_r32(0);
        while frame != target {
            if frame == LAST || (target != 0 && target < frame) || !is_guest(r32(frame + 4)) {
                crate::fatal(c, &format!("unwinding to a handler at {target:#x} that is not in the list (reached {frame:#x})"));
            }
            match call_handler(c, record, frame, context, game().collided) {
                (CONTINUE_SEARCH, _) => {}
                (COLLIDED_UNWIND, inner) => frame = inner,
                (other, _) => crate::fatal(c, &format!("an exception handler returned {other} while unwinding")),
            }
            frame = r32(frame);
            fs_w32(0, frame);
        }
        restore(c, saved);
        c.eax = value;
        leave(c, 4);
    }
}

/// Calls one handler, with a handler of our own in front of the list that
/// notices exceptions raised meanwhile. Returns the result and, for nested
/// exceptions and collided unwinds, the frame that was being handled.
unsafe fn call_handler(c: &mut Cpu, record: u32, frame: u32, context: u32, guard: u32) -> (u32, u32) {
    unsafe {
        let esp = c.esp;
        let handler = r32(frame + 4);
        c.push(frame);
        c.push(guard);
        c.push(fs_r32(0));
        let own = c.esp;
        fs_w32(0, own);
        c.push(0);
        let inner = c.esp;
        for v in [inner, context, frame, record, 0] {
            c.push(v);
        }
        crate::call_guest(c, handler);
        fs_w32(0, r32(own));
        c.esp = esp;
        (c.eax, r32(inner))
    }
}

/// Guards for `call_handler`, called as (record, frame, context, inner).
pub unsafe fn nested_handler(c: &mut Cpu) {
    unsafe { guard(c, false, NESTED_EXCEPTION) }
}
pub unsafe fn collided_handler(c: &mut Cpu) {
    unsafe { guard(c, true, COLLIDED_UNWIND) }
}
unsafe fn guard(c: &mut Cpu, when_unwinding: bool, result: u32) {
    unsafe {
        let unwinding = r32(arg(c, 0) + 4) & (UNWINDING | EXIT_UNWIND) != 0;
        if unwinding == when_unwinding {
            w32(arg(c, 3), r32(arg(c, 1) + 8));
            c.eax = result;
        } else {
            c.eax = CONTINUE_SEARCH;
        }
        leave(c, 0);
    }
}

unsafe fn describe(code: u32, count: u32, list: u32, from: u32) {
    unsafe {
        match code {
            // Names a thread for the debugger.
            0x406d_1388 => {}
            CPP if count >= 3 && list != 0 => {
                // The thrown object's type, from the tables beside the throw.
                let info = r32(list + 8);
                let name = if info == 0 { "(rethrown)".into() } else {
                    let first = r32(r32(info + 12) + 4);
                    crate::imports::text((r32(first + 4) + 8) as *const u8)
                };
                log(format!("the game throws {name} from {from:#010x}"));
            }
            _ => log(format!("the game raises exception {code:#010x} from {from:#010x}")),
        }
    }
}
