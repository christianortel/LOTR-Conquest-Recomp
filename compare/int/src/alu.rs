//! Arithmetic with flags. `s` is the size in bytes; values are zero-extended.

use base::{Machine, Run, Stop};
use iced_x86::{Instruction, Mnemonic, Register};

pub fn mask(s: u32) -> u32 { match s { 1 => 0xff, 2 => 0xffff, _ => !0 } }
/// The sign bit.
fn top(s: u32) -> u32 { 1 << (s * 8 - 1) }
/// Sign-extends.
pub fn extend(v: u32, s: u32) -> u32 { match s { 1 => v as i8 as u32, 2 => v as i16 as u32, _ => v } }

/// cf pf af zf sf of df
pub type Flags = [bool; 7];
pub fn flags(m: &Machine) -> Flags { [m.cf, m.pf, m.af, m.zf, m.sf, m.of, m.df] }
pub fn set_flags(m: &mut Machine, f: Flags) { [m.cf, m.pf, m.af, m.zf, m.sf, m.of, m.df] = f; }
const PLACES: [u32; 7] = [0, 2, 4, 6, 7, 11, 10];
/// EFLAGS as pushfd shows them: bit 1 and the interrupt flag are always set. The one thing
/// that is not as on the CPU: AF is always 0, as in the port, which does not keep it.
/// Nothing in the game's code looks at it, but some functions store the word.
pub fn word(m: &Machine) -> u32 {
    flags(m).iter().zip(PLACES).filter(|p| p.1 != 4).fold(0x202 | (m.id as u32) << 21, |v, (&f, n)| v | (f as u32) << n)
}
/// All but the ID flag, which popfw cannot reach.
pub fn set_word(m: &mut Machine, v: u32) { set_flags(m, PLACES.map(|n| v >> n & 1 != 0)); }

fn result(m: &mut Machine, r: u32, s: u32) {
    m.zf = r & mask(s) == 0;
    m.sf = r & top(s) != 0;
    m.pf = (r as u8).count_ones() % 2 == 0;
}

pub fn add(m: &mut Machine, a: u32, b: u32, carry: bool, s: u32) -> u32 {
    let wide = a as u64 + b as u64 + carry as u64;
    let r = wide as u32 & mask(s);
    m.cf = wide >> (s * 8) != 0;
    m.af = (a ^ b ^ r) & 0x10 != 0;
    m.of = (a ^ r) & (b ^ r) & top(s) != 0;
    result(m, r, s);
    r
}
pub fn sub(m: &mut Machine, a: u32, b: u32, carry: bool, s: u32) -> u32 {
    let r = a.wrapping_sub(b).wrapping_sub(carry as u32) & mask(s);
    m.cf = (a as u64) < b as u64 + carry as u64;
    m.af = (a ^ b ^ r) & 0x10 != 0;
    m.of = (a ^ b) & (a ^ r) & top(s) != 0;
    result(m, r, s);
    r
}
/// Flags of and, or, xor, test.
pub fn logic(m: &mut Machine, r: u32, s: u32) {
    (m.cf, m.of, m.af) = (false, false, false);
    result(m, r, s);
}

// The manual defines OF only for shifts by 1. The big cores of current Intel
// CPUs give OF of the first of the steps, the small cores that of the last;
// here it is the first. AF becomes 0 (rotates leave it alone).

/// Whether the two highest bits differ: OF of one step to the left.
fn turns(a: u32, s: u32) -> bool { (a ^ a << 1) & top(s) != 0 }

pub fn shl(m: &mut Machine, a: u32, n: u32, s: u32) -> u32 {
    let n = n & 31;
    if n == 0 { return a; }
    let wide = (a as u64) << n;
    let r = wide as u32 & mask(s);
    (m.cf, m.of, m.af) = (wide >> (s * 8) & 1 != 0, turns(a, s), false);
    result(m, r, s);
    r
}
pub fn shr(m: &mut Machine, a: u32, n: u32, s: u32) -> u32 {
    let n = n & 31;
    if n == 0 { return a; }
    let r = a >> n;
    (m.cf, m.of, m.af) = (a >> (n - 1) & 1 != 0, a & top(s) != 0, false);
    result(m, r, s);
    r
}
pub fn sar(m: &mut Machine, a: u32, n: u32, s: u32) -> u32 {
    let n = n & 31;
    if n == 0 { return a; }
    let a = extend(a, s) as i32;
    let r = (a >> n) as u32 & mask(s);
    (m.cf, m.of, m.af) = (a >> (n - 1) & 1 != 0, false, false);
    result(m, r, s);
    r
}
/// `fixed`: a register by a count in the instruction. Then OF changes only for 1.
pub fn rol(m: &mut Machine, a: u32, n: u32, s: u32, fixed: bool) -> u32 {
    let (n, bits) = (n & 31, s * 8);
    if n == 0 { return a; }
    let k = n % bits;
    let r = if k == 0 { a } else { (a << k | a >> (bits - k)) & mask(s) };
    m.cf = r & 1 != 0;
    if n == 1 || !fixed { m.of = turns(a, s); }
    r
}
pub fn ror(m: &mut Machine, a: u32, n: u32, s: u32, fixed: bool) -> u32 {
    let (n, bits) = (n & 31, s * 8);
    if n == 0 { return a; }
    let k = n % bits;
    let r = if k == 0 { a } else { (a >> k | a << (bits - k)) & mask(s) };
    m.cf = r & top(s) != 0;
    if n == 1 || !fixed { m.of = (a & 1 != 0) != (a & top(s) != 0); }
    r
}
/// Through the carry: a ring of one bit more, and whole turns change nothing.
pub fn rcl(m: &mut Machine, a: u32, n: u32, s: u32) -> u32 {
    let mut r = a;
    for step in 0..(n & 31) % (s * 8 + 1) {
        let out = r & top(s) != 0;
        if step == 0 { m.of = turns(a, s); }
        r = (r << 1 | m.cf as u32) & mask(s);
        m.cf = out;
    }
    r
}
pub fn rcr(m: &mut Machine, a: u32, n: u32, s: u32) -> u32 {
    let mut r = a;
    for step in 0..(n & 31) % (s * 8 + 1) {
        let out = r & 1 != 0;
        if step == 0 { m.of = m.cf != (a & top(s) != 0); }
        r = r >> 1 | if m.cf { top(s) } else { 0 };
        m.cf = out;
    }
    r
}
/// By more than 16, the 16-bit forms go on with the first operand.
pub fn shld(m: &mut Machine, a: u32, b: u32, n: u32, s: u32) -> u32 {
    let n = n & 31;
    if n == 0 { return a; }
    let row = if s == 2 { (a as u64) << 32 | (b as u64) << 16 | a as u64 } else { (a as u64) << 32 | b as u64 };
    let wide = (row as u128) << n >> 32;
    let r = wide as u32 & mask(s);
    (m.cf, m.of, m.af) = (wide >> (s * 8) & 1 != 0, turns(a, s), false);
    result(m, r, s);
    r
}
pub fn shrd(m: &mut Machine, a: u32, b: u32, n: u32, s: u32) -> u32 {
    let n = n & 31;
    if n == 0 { return a; }
    let row = if s == 2 { (a as u64) << 32 | (b as u64) << 16 | a as u64 } else { (b as u64) << 32 | a as u64 };
    let r = (row >> n) as u32 & mask(s);
    (m.cf, m.of, m.af) = (row >> (n - 1) & 1 != 0, (b & 1 != 0) != (a & top(s) != 0), false);
    result(m, r, s);
    r
}

/// The whole product, low `2 * s` bytes.
pub fn mul(m: &mut Machine, a: u32, b: u32, s: u32, signed: bool) -> u64 {
    let r = if signed { (extend(a, s) as i32 as i64 * extend(b, s) as i32 as i64) as u64 } else { a as u64 * b as u64 };
    let low = r as u32 & mask(s);
    m.cf = if signed { extend(low, s) as i32 as i64 as u64 != r } else { r >> (s * 8) != 0 };
    m.of = m.cf;
    result(m, low, s);
    m.zf = false;
    m.af = false;
    r
}
/// Quotient and remainder, zero-extended; none if the CPU would fault.
pub fn div(a: u64, b: u32, s: u32, signed: bool) -> Option<(u32, u32)> {
    if b == 0 { return None; }
    if !signed {
        let (q, r) = (a / b as u64, a % b as u64);
        return (q <= mask(s) as u64).then_some((q as u32, r as u32));
    }
    let a = match s { 1 => a as i16 as i64, 2 => a as i32 as i64, _ => a as i64 };
    let b = extend(b, s) as i32 as i64;
    let (q, r) = (a.checked_div(b)?, a.checked_rem(b)?);
    (extend(q as u32, s) as i32 as i64 == q).then_some((q as u32 & mask(s), r as u32 & mask(s)))
}

/// Number of the lowest or highest set bit; none in 0.
pub fn scan(m: &mut Machine, a: u32, lowest: bool) -> Option<u32> {
    (m.cf, m.of, m.sf, m.af) = (false, false, false, false);
    m.zf = a == 0;
    let n = if a == 0 { None } else if lowest { Some(a.trailing_zeros()) } else { Some(31 - a.leading_zeros()) };
    m.pf = n.unwrap_or(0).count_ones() % 2 == 0;
    n
}

/// The instructions for decimal digits. The game has them only where data is
/// mistaken for code.
pub fn decimal(m: &mut Machine, i: &Instruction) -> Run<()> {
    use Mnemonic::*;
    let (al, ah) = (m.get(Register::AL), m.get(Register::AH));
    let (cf, low) = (m.cf, al & 15 > 9 || m.af);
    match i.mnemonic() {
        Daa | Das => {
            let high = al > 0x99 || cf;
            let by = if low { 6 } else { 0 } + if high { 0x60 } else { 0 };
            let r = if i.mnemonic() == Daa { al + by } else { al.wrapping_sub(by) } & 0xff;
            m.set(Register::AL, r);
            result(m, r, 1);
            (m.af, m.cf, m.of) = (low, high || (i.mnemonic() == Das && low && al < 6), false);
        }
        Aaa | Aas => {
            let ax = m.get(Register::AX);
            let r = if !low { ax } else if i.mnemonic() == Aaa { ax.wrapping_add(0x106) } else { ax.wrapping_sub(0x106) } & 0xff0f;
            result(m, r, 1);
            m.set(Register::AX, r);
            (m.af, m.cf, m.of) = (low, low, false);
        }
        Aad => {
            let r = add(m, al, ah * (i.immediate(0) as u32 & 0xff) & 0xff, false, 1);
            m.set(Register::AX, r);
        }
        _ => {
            let by = i.immediate(0) as u32 & 0xff;
            if by == 0 { return Err(Stop::Divide(i.ip32())); }
            m.set(Register::AX, al / by << 8 | al % by);
            logic(m, al % by, 1);
        }
    }
    Ok(())
}
