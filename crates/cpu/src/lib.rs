//! The x86 machine model that recompiled code runs against.
//!
//! Guest addresses are host addresses: the process is 32-bit and the game image
//! is mapped where it was linked, so memory operands are plain pointers.
//!
//! Every function here is the meaning of one x86 instruction (or part of one)
//! and is checked against the real CPU by the `conformance` crate.
#![allow(clippy::missing_safety_doc, clippy::too_many_arguments)]

#[cfg(not(target_arch = "x86"))]
compile_error!("the recompiled game is 32-bit: build with --target i686-pc-windows-msvc");

use core::arch::asm;
use core::arch::x86::*;
use core::ptr::{read_volatile, write_volatile};

pub mod mmx;
pub mod sse;
pub mod x87;

pub use x87::F80;

pub type X = __m128;
pub type GuestFn = unsafe fn(&mut Cpu);

pub const TRACE_LEN: usize = 256;

#[repr(C, align(16))]
pub struct Cpu {
    pub eax: u32,
    pub ecx: u32,
    pub edx: u32,
    pub ebx: u32,
    pub esp: u32,
    pub ebp: u32,
    pub esi: u32,
    pub edi: u32,
    /// Host stack pointer while native code runs on the guest stack.
    pub host_esp: u32,
    pub df: bool,
    /// Flags passed between functions; inside one they are local variables.
    pub flags: u32,
    /// Bit 21 of EFLAGS, which programs toggle to find out if CPUID exists.
    pub id_flag: u32,
    pub xmm: [X; 8],
    /// The low halves are the MMX registers.
    pub mm: [X; 8],
    st: [F80; 8],
    top: u32,
    /// Condition bits of the x87 status word.
    fcc: u16,
    pub trace: [u32; TRACE_LEN],
    pub trace_at: usize,
}

impl Cpu {
    pub fn new() -> Self {
        Cpu {
            eax: 0, ecx: 0, edx: 0, ebx: 0, esp: 0, ebp: 0, esi: 0, edi: 0,
            host_esp: 0,
            df: false,
            flags: 0,
            id_flag: 0,
            xmm: [sse::zero(); 8],
            mm: [sse::zero(); 8],
            st: [F80::ZERO; 8],
            top: 0,
            fcc: 0,
            trace: [0; TRACE_LEN],
            trace_at: 0,
        }
    }

    #[inline(always)]
    pub fn enter(&mut self, _va: u32) {
        #[cfg(feature = "trace")]
        {
            self.trace[self.trace_at % TRACE_LEN] = _va;
            self.trace_at = self.trace_at.wrapping_add(1);
        }
    }

    #[inline(always)]
    pub unsafe fn push(&mut self, v: u32) {
        self.esp = self.esp.wrapping_sub(4);
        unsafe { w32(self.esp, v) }
    }
    #[inline(always)]
    pub unsafe fn pop(&mut self) -> u32 {
        let v = unsafe { r32(self.esp) };
        self.esp = self.esp.wrapping_add(4);
        v
    }

}

impl Default for Cpu {
    fn default() -> Self {
        Self::new()
    }
}

// ---- memory ----
// Accesses are volatile so the compiler never merges, drops or reorders what
// other threads can observe. Loads go through a packed wrapper because the
// address may be unaligned. Stores name the plain type: a wrapped value would
// take a detour over the stack every time, and the instructions used for these
// sizes accept any address.

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct P<T: Copy>(T);

macro_rules! mem {
    ($($r:ident $w:ident $t:ty),+ $(,)?) => {$(
        #[inline(always)]
        pub unsafe fn $r(a: u32) -> $t { unsafe { read_volatile(a as *const P<$t>).0 } }
        #[inline(always)]
        pub unsafe fn $w(a: u32, v: $t) { unsafe { write_volatile(a as *mut $t, v) } }
    )+};
}
mem!(r8 w8 u8, r16 w16 u16, r32 w32 u32, r64 w64 u64, rf32 wf32 f32, rf64 wf64 f64);
// Volatile 16-byte accesses are split into four, so these are ordinary ones.
#[inline(always)]
pub unsafe fn r128(a: u32) -> X {
    unsafe { _mm_loadu_ps(a as *const f32) }
}
#[inline(always)]
pub unsafe fn w128(a: u32, v: X) {
    unsafe { _mm_storeu_ps(a as *mut f32, v) }
}

/// Thread block access (`fs:[...]`) goes to the real one.
#[inline(always)]
pub unsafe fn fs_r32(a: u32) -> u32 {
    let v: u32;
    unsafe { asm!("mov {v}, fs:[{a}]", v = out(reg) v, a = in(reg) a, options(nostack, preserves_flags)) };
    v
}
#[inline(always)]
pub unsafe fn fs_w32(a: u32, v: u32) {
    unsafe { asm!("mov fs:[{a}], {v}", v = in(reg) v, a = in(reg) a, options(nostack, preserves_flags)) };
}

// ---- atomics (lock-prefixed instructions and xchg) ----
macro_rules! atomics {
    ($($t:ident $a:ident $xchg:ident $xadd:ident $and:ident $or:ident $xor:ident $cas:ident),+) => {$(
        #[inline(always)] pub unsafe fn $xchg(a: u32, v: $t) -> $t { unsafe { core::sync::atomic::$a::from_ptr(a as *mut $t) }.swap(v, core::sync::atomic::Ordering::SeqCst) }
        #[inline(always)] pub unsafe fn $xadd(a: u32, v: $t) -> $t { unsafe { core::sync::atomic::$a::from_ptr(a as *mut $t) }.fetch_add(v, core::sync::atomic::Ordering::SeqCst) }
        #[inline(always)] pub unsafe fn $and(a: u32, v: $t) -> $t { unsafe { core::sync::atomic::$a::from_ptr(a as *mut $t) }.fetch_and(v, core::sync::atomic::Ordering::SeqCst) }
        #[inline(always)] pub unsafe fn $or(a: u32, v: $t) -> $t { unsafe { core::sync::atomic::$a::from_ptr(a as *mut $t) }.fetch_or(v, core::sync::atomic::Ordering::SeqCst) }
        #[inline(always)] pub unsafe fn $xor(a: u32, v: $t) -> $t { unsafe { core::sync::atomic::$a::from_ptr(a as *mut $t) }.fetch_xor(v, core::sync::atomic::Ordering::SeqCst) }
        /// Returns the previous value, which equals `old` on success.
        #[inline(always)] pub unsafe fn $cas(a: u32, old: $t, new: $t) -> $t {
            match unsafe { core::sync::atomic::$a::from_ptr(a as *mut $t) }.compare_exchange(old, new, core::sync::atomic::Ordering::SeqCst, core::sync::atomic::Ordering::SeqCst) { Ok(v) | Err(v) => v }
        }
    )+};
}
atomics!(u8 AtomicU8 xchg8 xadd8 and8 or8 xor8 cas8, u16 AtomicU16 xchg16 xadd16 and16 or16 xor16 cas16, u32 AtomicU32 xchg32 xadd32 and32 or32 xor32 cas32);

// ---- integer helpers ----
#[inline(always)]
pub fn parity(v: u32) -> bool {
    (v as u8).count_ones() & 1 == 0
}

macro_rules! rcx {
    ($l:ident $r:ident $t:ty, $bits:expr) => {
        pub fn $l(v: $t, count: u32, cf: bool) -> ($t, bool) {
            let (mut v, mut cf) = (v, cf);
            for _ in 0..(count & 31) % ($bits + 1) { let out = v >> ($bits - 1) != 0; v = (v << 1) | cf as $t; cf = out; }
            (v, cf)
        }
        pub fn $r(v: $t, count: u32, cf: bool) -> ($t, bool) {
            let (mut v, mut cf) = (v, cf);
            for _ in 0..(count & 31) % ($bits + 1) { let out = v & 1 != 0; v = (v >> 1) | ((cf as $t) << ($bits - 1)); cf = out; }
            (v, cf)
        }
    };
}
rcx!(rcl8 rcr8 u8, 8);
rcx!(rcl16 rcr16 u16, 16);
rcx!(rcl32 rcr32 u32, 32);

#[cold]
#[inline(never)]
fn divide_error() -> ! {
    // Same exception the instruction raises.
    unsafe { asm!("xor ecx, ecx", "div ecx", options(noreturn)) }
}

// The real instructions, which raise the real exception.
#[inline(always)]
pub fn div32(hi: u32, lo: u32, d: u32) -> (u32, u32) {
    let (q, r);
    unsafe { asm!("div {d:e}", d = in(reg) d, inout("eax") lo => q, inout("edx") hi => r, options(nomem, nostack)) };
    (q, r)
}
#[inline(always)]
pub fn idiv32(hi: u32, lo: u32, d: u32) -> (u32, u32) {
    let (q, r);
    unsafe { asm!("idiv {d:e}", d = in(reg) d, inout("eax") lo => q, inout("edx") hi => r, options(nomem, nostack)) };
    (q, r)
}
pub fn div16(n: u32, d: u16) -> (u16, u16) {
    if d == 0 || n / d as u32 > 0xffff { divide_error() }
    ((n / d as u32) as u16, (n % d as u32) as u16)
}
pub fn idiv16(n: u32, d: u16) -> (u16, u16) {
    let (n, d) = (n as i32 as i64, d as i16 as i64);
    if d == 0 || n / d != (n / d) as i16 as i64 { divide_error() }
    ((n / d) as u16, (n % d) as u16)
}
pub fn div8(n: u16, d: u8) -> (u8, u8) {
    if d == 0 || n / d as u16 > 0xff { divide_error() }
    ((n / d as u16) as u8, (n % d as u16) as u8)
}
pub fn idiv8(n: u16, d: u8) -> (u8, u8) {
    let (n, d) = (n as i16 as i32, d as i8 as i32);
    if d == 0 || n / d != (n / d) as i8 as i32 { divide_error() }
    ((n / d) as u8, (n % d) as u8)
}

/// Returns what was there; equal to `old` if `new` was stored.
pub unsafe fn cmpxchg64(a: u32, old: u64, new: u64) -> u64 {
    let (lo, hi): (u32, u32);
    // ebx cannot be named as an operand, so swap it in and out.
    unsafe {
        asm!("xchg ebx, {lo}", "lock cmpxchg8b [edi]", "mov ebx, {lo}",
            lo = inout(reg) new as u32 => _, in("ecx") (new >> 32) as u32, in("edi") a,
            inout("eax") old as u32 => lo, inout("edx") (old >> 32) as u32 => hi, options(nostack));
    }
    (hi as u64) << 32 | lo as u64
}

// ---- machine state ----
#[inline(always)]
pub fn rdtsc() -> u64 {
    unsafe { _rdtsc() }
}
/// Leaves out features whose instructions the recompiler does not translate,
/// so programs that look for them take their older code path.
/// Returns eax, ebx, ecx and edx.
pub fn cpuid(leaf: u32, sub: u32) -> (u32, u32, u32, u32) {
    #[allow(unused_unsafe)]
    let r = unsafe { __cpuid_count(leaf, sub) };
    match leaf {
        1 => (r.eax, r.ebx, r.ecx & 1, r.edx), // SSE3 is the newest one
        7 => (0, 0, 0, 0),
        _ => (r.eax, r.ebx, r.ecx, r.edx),
    }
}
pub unsafe fn ldmxcsr(v: u32) {
    unsafe { asm!("ldmxcsr dword ptr [{}]", in(reg) &v, options(nostack, readonly)) }
}
pub fn stmxcsr() -> u32 {
    let mut v = 0u32;
    unsafe { asm!("stmxcsr dword ptr [{}]", in(reg) &mut v, options(nostack)) };
    v
}
#[inline(always)]
pub fn fence() {
    core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
}
#[inline(always)]
pub fn pause() {
    core::hint::spin_loop();
}

// ---- string instructions ----
/// Runs a string instruction `n` times. The hardware's direction flag is
/// always clear outside of here. esi cannot be named as an operand, yet the
/// compiler may choose it for `s`: exchanging is right either way, whereas
/// saving and restoring it would throw the new pointer away.
macro_rules! repeat {
    ($code:literal, $back:expr, $n:expr, $d:ident $(, $s:ident)? $(; $v:expr)?) => {
        unsafe {
            if $back { repeat!(@run concat!("std\nrep ", $code, "\ncld"), $n, $d $(, $s)? $(; $v)?) }
            else { repeat!(@run concat!("rep ", $code), $n, $d $(, $s)? $(; $v)?) }
        }
    };
    (@run $code:expr, $n:expr, $d:ident, $s:ident) => {
        asm!("xchg {s}, esi", $code, "xchg {s}, esi", s = inout(reg) $s, inout("edi") $d, inout("ecx") $n => _, options(nostack))
    };
    (@run $code:expr, $n:expr, $d:ident; $v:expr) => {
        asm!($code, inout("edi") $d, inout("ecx") $n => _, in("eax") $v, options(nostack))
    };
}
macro_rules! strings {
    ($($t:ty, $n:expr, $r:ident $w:ident, $movs:ident $movs1:ident $stos:ident $stos1:ident $scas:ident $cmps:ident, $movc:literal $stoc:literal);+ $(;)?) => {$(
        /// Returns esi and edi, as do the other forms that use both.
        #[inline(always)]
        pub unsafe fn $movs(mut s: u32, mut d: u32, n: u32, back: bool) -> (u32, u32) {
            repeat!($movc, back, n, d, s);
            (s, d)
        }
        #[inline(always)]
        pub unsafe fn $movs1(s: u32, d: u32, back: bool) -> (u32, u32) {
            let step = if back { 0u32.wrapping_sub($n) } else { $n };
            unsafe { $w(d, $r(s)) };
            (s.wrapping_add(step), d.wrapping_add(step))
        }
        #[inline(always)]
        pub unsafe fn $stos(mut d: u32, v: u32, n: u32, back: bool) -> u32 {
            repeat!($stoc, back, n, d; v);
            d
        }
        #[inline(always)]
        pub unsafe fn $stos1(d: u32, v: u32, back: bool) -> u32 {
            unsafe { $w(d, v as $t) };
            d.wrapping_add(if back { 0u32.wrapping_sub($n) } else { $n })
        }
        /// Returns edi, ecx and the last pair compared as (accumulator, memory).
        pub unsafe fn $scas(mut d: u32, mut n: u32, v: u32, back: bool, rep: Option<bool>) -> (u32, u32, Option<($t, $t)>) {
            let step = if back { 0u32.wrapping_sub($n) } else { $n };
            let mut last = None;
            loop {
                if rep.is_some() { if n == 0 { return (d, n, last); } n -= 1; }
                let p = (v as $t, unsafe { $r(d) });
                d = d.wrapping_add(step);
                last = Some(p);
                match rep { Some(eq) if (p.0 == p.1) == eq => {} _ => return (d, n, last) }
            }
        }
        /// Returns esi, edi, ecx and the last pair compared as ([esi], [edi]).
        pub unsafe fn $cmps(mut s: u32, mut d: u32, mut n: u32, back: bool, rep: Option<bool>) -> (u32, u32, u32, Option<($t, $t)>) {
            let step = if back { 0u32.wrapping_sub($n) } else { $n };
            let mut last = None;
            loop {
                if rep.is_some() { if n == 0 { return (s, d, n, last); } n -= 1; }
                let p = unsafe { ($r(s), $r(d)) };
                s = s.wrapping_add(step); d = d.wrapping_add(step);
                last = Some(p);
                match rep { Some(eq) if (p.0 == p.1) == eq => {} _ => return (s, d, n, last) }
            }
        }
    )+};
}
strings! {
    u8, 1, r8 w8, movsb movsb1 stosb stosb1 scasb cmpsb, "movsb" "stosb";
    u16, 2, r16 w16, movsw movsw1 stosw stosw1 scasw cmpsw, "movsw" "stosw";
    u32, 4, r32 w32, movsd movsd1 stosd stosd1 scasd cmpsd, "movsd" "stosd";
}

// ---- partial registers ----
/// Hides where a value comes from. rustc 1.100.1 (LLVM 23.1.5) loses the upper
/// part of a register when a narrow load into it has its address in the same
/// register, as in `mov si, [esi]`. It cannot see such a load through this.
#[inline(always)]
pub fn opaque(mut v: u32) -> u32 {
    unsafe { asm!("/* {0} */", inout(reg) v, options(pure, nomem, nostack, preserves_flags)) };
    v
}
#[inline(always)]
pub fn set16(r: &mut u32, v: u16) {
    unsafe { (r as *mut u32 as *mut u16).write(v) }
}
#[inline(always)]
pub fn set8(r: &mut u32, v: u8) {
    unsafe { (r as *mut u32 as *mut u8).write(v) }
}
#[inline(always)]
pub fn set8h(r: &mut u32, v: u8) {
    unsafe { (r as *mut u32 as *mut u8).add(1).write(v) }
}
