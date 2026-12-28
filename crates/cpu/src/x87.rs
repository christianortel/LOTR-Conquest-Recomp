//! The x87 unit.
//!
//! The register stack lives in memory as 80-bit values. Every operation loads
//! its operands into the real unit, runs the real instruction and stores the
//! result, so precision, rounding, NaNs and exception flags are the CPU's own.
//! The control word and the sticky exception flags stay in the real unit:
//! Direct3D lowers the precision for the thread that creates a device, and the
//! game's arithmetic has to follow.
//!
//! Each block leaves the hardware stack empty, which is what the compiler and
//! native functions expect.

use super::Cpu;
use core::arch::asm;

/// An 80-bit value in a slot whose size keeps indexing cheap.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C, align(16))]
pub struct F80(pub [u8; 16]);

impl F80 {
    pub const ZERO: F80 = F80([0; 16]);
    pub fn from_f64(v: f64) -> F80 {
        let mut r = F80::ZERO;
        hw!(["fld qword ptr [{v}]", "fstp tbyte ptr [{r}]"] v = in(reg) &v, r = in(reg) &mut r);
        r
    }
    pub fn to_f64(self) -> f64 {
        let mut r = 0f64;
        hw!(["fld tbyte ptr [{v}]", "fstp qword ptr [{r}]"] v = in(reg) &self, r = in(reg) &mut r);
        r
    }
}

/// C0, C1, C2 and C3 in the status word.
const CC: u16 = 0x4700;

macro_rules! hw {
    ([$($code:literal),+] $($operands:tt)*) => {
        // SAFETY: the operands point at live values or at guest memory the
        // original instruction would access.
        unsafe {
            asm!($($code),+, $($operands)*,
                out("st(0)") _, out("st(1)") _, out("st(2)") _, out("st(3)") _,
                out("st(4)") _, out("st(5)") _, out("st(6)") _, out("st(7)") _, options(nostack))
        }
    };
}
use hw;

/// Loads from memory: push the converted value.
macro_rules! loads {
    ($($name:ident $code:literal)+) => {$(
        #[inline(always)]
        pub unsafe fn $name(&mut self, a: u32) {
            self.top = self.top.wrapping_sub(1) & 7;
            hw!([$code, "fstp tbyte ptr [{s}]"] a = in(reg) a, s = in(reg) self.slot(0));
        }
    )+};
}
/// Stores to memory: convert st(0) as the control word says.
macro_rules! stores {
    ($($name:ident $code:literal)+) => {$(
        #[inline(always)]
        pub unsafe fn $name(&mut self, a: u32) {
            hw!(["fld tbyte ptr [{s}]", $code] a = in(reg) a, s = in(reg) self.slot(0));
        }
    )+};
}
macro_rules! constants {
    ($($name:ident $code:literal)+) => {$(
        #[inline(always)]
        pub fn $name(&mut self) {
            self.top = self.top.wrapping_sub(1) & 7;
            hw!([$code, "fstp tbyte ptr [{s}]"] s = in(reg) self.slot(0));
        }
    )+};
}
/// The four forms of one arithmetic operation.
macro_rules! arithmetic {
    ($($st:ident $m32:ident $m64:ident $i16:ident $i32:ident $cst:literal $c32:literal $c64:literal $ci16:literal $ci32:literal;)+) => {$(
        /// st(d) = st(d) op st(s)
        #[inline(always)]
        pub fn $st(&mut self, d: u32, s: u32) {
            hw!(["fld tbyte ptr [{d}]", "fld tbyte ptr [{s}]", $cst, "fstp tbyte ptr [{d}]"] d = in(reg) self.slot(d), s = in(reg) self.slot(s));
        }
        arithmetic!(@mem $m32 $c32);
        arithmetic!(@mem $m64 $c64);
        arithmetic!(@mem $i16 $ci16);
        arithmetic!(@mem $i32 $ci32);
    )+};
    (@mem $name:ident $code:literal) => {
        #[inline(always)]
        pub unsafe fn $name(&mut self, a: u32) {
            hw!(["fld tbyte ptr [{s}]", $code, "fstp tbyte ptr [{s}]"] a = in(reg) a, s = in(reg) self.slot(0));
        }
    };
}
/// st(0) = op st(0). The mask names the condition bits the instruction sets.
macro_rules! unary {
    ($($name:ident $code:literal $mask:literal)+) => {$(
        pub fn $name(&mut self) {
            let sw: u16;
            hw!(["fld tbyte ptr [{s}]", $code, "fnstsw ax", "fstp tbyte ptr [{s}]"] s = in(reg) self.slot(0), out("ax") sw);
            self.conditions(sw, $mask);
        }
    )+};
}
/// st(1) = op(st(1), st(0)), pop.
macro_rules! binary_pop {
    ($($name:ident $code:literal)+) => {$(
        pub fn $name(&mut self) {
            hw!(["fld tbyte ptr [{y}]", "fld tbyte ptr [{x}]", $code, "fstp tbyte ptr [{y}]"] y = in(reg) self.slot(1), x = in(reg) self.slot(0));
            self.fpop();
        }
    )+};
}
/// st(0) = op(st(0), st(1)); both stay.
macro_rules! binary_keep {
    ($($name:ident $code:literal $mask:literal)+) => {$(
        pub fn $name(&mut self) {
            let sw: u16;
            hw!(["fld tbyte ptr [{y}]", "fld tbyte ptr [{x}]", $code, "fnstsw ax", "fstp tbyte ptr [{x}]", "fstp st(0)"] y = in(reg) self.slot(1), x = in(reg) self.slot(0), out("ax") sw);
            self.conditions(sw, $mask);
        }
    )+};
}
/// Compares st(0) with a value in memory.
macro_rules! compares {
    ($($name:ident $code:literal)+) => {$(
        #[inline(always)]
        pub unsafe fn $name(&mut self, a: u32) {
            let sw: u16;
            hw!(["fld tbyte ptr [{s}]", $code, "fnstsw ax"] a = in(reg) a, s = in(reg) self.slot(0), out("ax") sw);
            self.fcc = sw & CC;
        }
    )+};
}

impl Cpu {
    #[inline(always)]
    fn slot(&mut self, i: u32) -> *mut F80 {
        &mut self.st[(self.top.wrapping_add(i) & 7) as usize]
    }
    /// The value of a register, and a way to set up tests and return values.
    pub fn st(&self, i: u32) -> F80 {
        self.st[(self.top.wrapping_add(i) & 7) as usize]
    }
    pub fn fpush(&mut self, v: F80) {
        self.top = self.top.wrapping_sub(1) & 7;
        self.st[self.top as usize] = v;
    }
    #[inline(always)]
    pub fn fpop(&mut self) {
        self.top = (self.top + 1) & 7;
    }
    pub fn fdecstp(&mut self) {
        self.top = self.top.wrapping_sub(1) & 7;
    }
    pub fn ftop(&self) -> u32 {
        self.top
    }
    /// Takes over the condition bits an instruction defines. The rest are
    /// whatever this program's own code left in the real unit.
    fn conditions(&mut self, sw: u16, mask: u16) {
        self.fcc = self.fcc & !mask | sw & mask;
    }

    loads! {
        fld32 "fld dword ptr [{a}]" fld64 "fld qword ptr [{a}]" fld80 "fld tbyte ptr [{a}]"
        fild16 "fild word ptr [{a}]" fild32 "fild dword ptr [{a}]" fild64 "fild qword ptr [{a}]"
    }
    stores! {
        fst32 "fstp dword ptr [{a}]" fst64 "fstp qword ptr [{a}]" fst80 "fstp tbyte ptr [{a}]"
        fist16 "fistp word ptr [{a}]" fist32 "fistp dword ptr [{a}]" fist64 "fistp qword ptr [{a}]"
        fistt16 "fisttp word ptr [{a}]" fistt32 "fisttp dword ptr [{a}]" fistt64 "fisttp qword ptr [{a}]"
    }
    constants! {
        fld1 "fld1" fldz "fldz" fldpi "fldpi" fldl2e "fldl2e" fldl2t "fldl2t" fldlg2 "fldlg2" fldln2 "fldln2"
    }
    arithmetic! {
        fadd fadd_m32 fadd_m64 fadd_i16 fadd_i32 "faddp st(1), st" "fadd dword ptr [{a}]" "fadd qword ptr [{a}]" "fiadd word ptr [{a}]" "fiadd dword ptr [{a}]";
        fmul fmul_m32 fmul_m64 fmul_i16 fmul_i32 "fmulp st(1), st" "fmul dword ptr [{a}]" "fmul qword ptr [{a}]" "fimul word ptr [{a}]" "fimul dword ptr [{a}]";
        fsub fsub_m32 fsub_m64 fsub_i16 fsub_i32 "fsubp st(1), st" "fsub dword ptr [{a}]" "fsub qword ptr [{a}]" "fisub word ptr [{a}]" "fisub dword ptr [{a}]";
        fsubr fsubr_m32 fsubr_m64 fsubr_i16 fsubr_i32 "fsubrp st(1), st" "fsubr dword ptr [{a}]" "fsubr qword ptr [{a}]" "fisubr word ptr [{a}]" "fisubr dword ptr [{a}]";
        fdiv fdiv_m32 fdiv_m64 fdiv_i16 fdiv_i32 "fdivp st(1), st" "fdiv dword ptr [{a}]" "fdiv qword ptr [{a}]" "fidiv word ptr [{a}]" "fidiv dword ptr [{a}]";
        fdivr fdivr_m32 fdivr_m64 fdivr_i16 fdivr_i32 "fdivrp st(1), st" "fdivr dword ptr [{a}]" "fdivr qword ptr [{a}]" "fidivr word ptr [{a}]" "fidivr dword ptr [{a}]";
    }
    unary! { fsqrt "fsqrt" 0x200 frndint "frndint" 0x200 f2xm1 "f2xm1" 0x200 fsin "fsin" 0x600 fcos "fcos" 0x600 }
    binary_pop! { fpatan "fpatan" fyl2x "fyl2x" fyl2xp1 "fyl2xp1" }
    binary_keep! { fprem "fprem" 0x4700 fprem1 "fprem1" 0x4700 fscale "fscale" 0x200 }
    compares! {
        fcom_m32 "fcomp dword ptr [{a}]" fcom_m64 "fcomp qword ptr [{a}]"
        fcom_i16 "ficomp word ptr [{a}]" fcom_i32 "ficomp dword ptr [{a}]"
    }

    // Sign changes touch one bit and raise nothing, whatever the value.
    #[inline(always)]
    pub fn fchs(&mut self) {
        unsafe { (*self.slot(0)).0[9] ^= 0x80 }
    }
    #[inline(always)]
    pub fn fabs(&mut self) {
        unsafe { (*self.slot(0)).0[9] &= 0x7f }
    }
    /// `fld st(i)`
    #[inline(always)]
    pub fn fdup(&mut self, i: u32) {
        let from = self.slot(i);
        self.top = self.top.wrapping_sub(1) & 7;
        hw!(["fld tbyte ptr [{a}]", "fstp tbyte ptr [{s}]"] a = in(reg) from, s = in(reg) self.slot(0));
    }
    /// `fst st(i)`
    #[inline(always)]
    pub fn fst_st(&mut self, i: u32) {
        hw!(["fld tbyte ptr [{s}]", "fstp tbyte ptr [{d}]"] s = in(reg) self.slot(0), d = in(reg) self.slot(i));
    }
    #[inline(always)]
    pub fn fxch(&mut self, i: u32) {
        hw!(["fld tbyte ptr [{a}]", "fld tbyte ptr [{b}]", "fstp tbyte ptr [{a}]", "fstp tbyte ptr [{b}]"] a = in(reg) self.slot(0), b = in(reg) self.slot(i));
    }

    /// Compares st(0) with st(i).
    pub fn fcom(&mut self, i: u32) {
        let sw: u16;
        hw!(["fld tbyte ptr [{b}]", "fld tbyte ptr [{a}]", "fcompp", "fnstsw ax"] a = in(reg) self.slot(0), b = in(reg) self.slot(i), out("ax") sw);
        self.fcc = sw & CC;
    }
    /// As `fcom`, but a quiet NaN is not an invalid operation.
    pub fn fucom(&mut self, i: u32) {
        let sw: u16;
        hw!(["fld tbyte ptr [{b}]", "fld tbyte ptr [{a}]", "fucompp", "fnstsw ax"] a = in(reg) self.slot(0), b = in(reg) self.slot(i), out("ax") sw);
        self.fcc = sw & CC;
    }
    pub fn ftst(&mut self) {
        let sw: u16;
        hw!(["fld tbyte ptr [{a}]", "ftst", "fnstsw ax", "fstp st(0)"] a = in(reg) self.slot(0), out("ax") sw);
        self.fcc = sw & CC;
    }
    pub fn fxam(&mut self) {
        let sw: u16;
        hw!(["fld tbyte ptr [{a}]", "fxam", "fnstsw ax", "fstp st(0)"] a = in(reg) self.slot(0), out("ax") sw);
        self.fcc = sw & CC;
    }
    /// Compares st(0) with st(i); returns ZF, PF and CF.
    #[inline(always)]
    pub fn fcomi(&mut self, i: u32) -> (bool, bool, bool) {
        let f: u32;
        hw!(["fld tbyte ptr [{b}]", "fld tbyte ptr [{a}]", "fcomip st, st(1)", "lahf", "fstp st(0)"] a = in(reg) self.slot(0), b = in(reg) self.slot(i), out("eax") f);
        (f & 0x4000 != 0, f & 0x400 != 0, f & 0x100 != 0)
    }
    #[inline(always)]
    pub fn fucomi(&mut self, i: u32) -> (bool, bool, bool) {
        let f: u32;
        hw!(["fld tbyte ptr [{b}]", "fld tbyte ptr [{a}]", "fucomip st, st(1)", "lahf", "fstp st(0)"] a = in(reg) self.slot(0), b = in(reg) self.slot(i), out("eax") f);
        (f & 0x4000 != 0, f & 0x400 != 0, f & 0x100 != 0)
    }

    /// Replaces st(0) with its tangent and pushes 1.0. An argument out of
    /// range sets C2 and changes nothing, so there is nothing to push.
    pub fn fptan(&mut self) {
        let sw: u16;
        hw!(["fld tbyte ptr [{s}]", "fptan", "fnstsw ax", "test ah, 4", "jnz 2f", "fstp st(0)", "2:", "fstp tbyte ptr [{s}]"] s = in(reg) self.slot(0), out("ax") sw);
        self.conditions(sw, 0x600);
        if sw & 0x400 == 0 {
            // A NaN argument is pushed twice instead.
            let nan = unsafe { let v = (*self.slot(0)).0; v[9] & 0x7f == 0x7f && v[8] == 0xff };
            if nan { self.fdup(0) } else { self.fld1() }
        }
    }
    pub fn fsincos(&mut self) {
        let sw: u16;
        let mut cos = F80::ZERO;
        hw!(["fld tbyte ptr [{s}]", "fsincos", "fnstsw ax", "test ah, 4", "jnz 2f", "fstp tbyte ptr [{k}]", "2:", "fstp tbyte ptr [{s}]"] s = in(reg) self.slot(0), k = in(reg) &mut cos, out("ax") sw);
        self.conditions(sw, 0x600);
        if sw & 0x400 == 0 {
            self.fpush(cos);
        }
    }
    /// Splits st(0) into its exponent and, pushed on top, its significand.
    pub fn fxtract(&mut self) {
        let mut significand = F80::ZERO;
        hw!(["fld tbyte ptr [{s}]", "fxtract", "fstp tbyte ptr [{m}]", "fstp tbyte ptr [{s}]"] s = in(reg) self.slot(0), m = in(reg) &mut significand);
        self.fpush(significand);
    }

    // ---- control and status ----
    #[inline(always)]
    pub fn fcw(&self) -> u16 {
        let mut v = 0u16;
        hw!(["fnstcw word ptr [{v}]"] v = in(reg) &mut v);
        v
    }
    #[inline(always)]
    pub fn set_fcw(&mut self, v: u16) {
        hw!(["fldcw word ptr [{v}]"] v = in(reg) &v);
    }
    /// The status word: real exception flags, modelled stack and conditions.
    pub fn fsw(&self) -> u16 {
        let sw: u16;
        hw!(["fnstsw ax"] out("ax") sw);
        (sw & 0x80ff) | self.fcc | ((self.top as u16) << 11)
    }
    pub fn fninit(&mut self) {
        hw!(["fninit"] in("eax") 0);
        self.top = 0;
        self.fcc = 0;
    }
    pub fn fnclex(&mut self) {
        hw!(["fnclex"] in("eax") 0);
    }
    /// `fnstenv`: control, status and tag words. The instruction and operand
    /// pointers have no meaning here and read as zero.
    pub unsafe fn fnstenv(&mut self, a: u32) {
        let words = [self.fcw() as u32 | 0xffff_0000, self.fsw() as u32 | 0xffff_0000, 0xffff_ffff, 0, 0, 0, 0xffff_0000];
        for (n, w) in words.into_iter().enumerate() {
            unsafe { super::w32(a + n as u32 * 4, w) };
        }
        // Storing the environment masks every exception.
        let masked = self.fcw() | 0x3f;
        self.set_fcw(masked);
    }
    /// `fnsave`: the environment and all eight registers, then a fresh unit.
    pub unsafe fn fnsave(&mut self, a: u32) {
        unsafe { self.fnstenv(a) };
        for i in 0..8 {
            let v = self.st(i).0;
            unsafe { core::ptr::copy_nonoverlapping(v.as_ptr(), (a + 28 + i * 10) as *mut u8, 10) };
        }
        self.fninit();
    }
    pub unsafe fn frstor(&mut self, a: u32) {
        unsafe { self.fldenv(a) };
        for i in 0..8 {
            let mut v = F80::ZERO;
            unsafe { core::ptr::copy_nonoverlapping((a + 28 + i * 10) as *const u8, v.0.as_mut_ptr(), 10) };
            unsafe { *self.slot(i) = v };
        }
    }
    pub unsafe fn fldenv(&mut self, a: u32) {
        let (cw, sw) = unsafe { (super::r16(a), super::r16(a + 4)) };
        self.top = (sw >> 11 & 7) as u32;
        self.fcc = sw & CC;
        // The hardware stack is empty, whatever the game's looks like.
        let env = [cw as u32, (sw & (CC | 0xff)) as u32, 0xffff, 0, 0, 0, 0];
        hw!(["fldenv [{e}]"] e = in(reg) &env);
    }
}
