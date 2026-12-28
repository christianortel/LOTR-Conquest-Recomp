//! MMX, SSE and SSE2 for the reference interpreter; the other parts are
//! described in ../../README.md.
//!
//! Integer and move instructions are written out from the manual. Everything
//! that rounds, compares or converts floating-point numbers is done by the CPU
//! itself, with the same instruction, the operands in the same order (which
//! decides what NaN comes out) and the guest's `mxcsr`. `src/bin/cpu.rs`
//! compares every form with the CPU.
//!
//! What differs from a CPU:
//! - 16-byte operands that must lie on a multiple of 16 but do not are read and
//!   written all the same; the CPU would raise an access violation. `UNALIGNED`
//!   counts them and `UNALIGNED_AT` keeps the address of the last such instruction.
//!   A run in which that happened proves nothing if it differs from the translation: the
//!   game would have stopped there, and NaNs, which need not have the same bits on both
//!   sides, are not recognised in memory when they lie across two words.
//! - A floating-point exception that `mxcsr` does not mask is `Stop::Unsupported`, as in
//!   the x87 part. Nothing has been changed then.
//! - Loading `mxcsr` with reserved bits set is a fault at !0: that is how Windows reports
//!   it, and so `Ending::Fault` in `run` has it.
//! - `emms` does nothing, and using MMX leaves the x87 registers alone, as in the port.

use base::{Compare, Kind, Machine, Origin, Run, Stop, number};
use iced_x86::{CpuidFeature, EncodingKind, Instruction, Mnemonic, OpKind};
use std::arch::{asm, x86::__m128i};
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

/// How often the CPU would have refused an unaligned operand.
pub static UNALIGNED: AtomicU32 = AtomicU32::new(0);
/// The last instruction counted in `UNALIGNED`.
pub static UNALIGNED_AT: AtomicU32 = AtomicU32::new(0);

/// A whole operand; shorter ones are zero-extended.
type V = [u8; 16];

/// Whether `step` knows this instruction. Tells `movsd` and `cmpsd` of this
/// part from the string instructions of the same name.
pub fn owns(i: &Instruction) -> bool {
    use CpuidFeature::*;
    i.encoding() == EncodingKind::Legacy && i.cpuid_features().iter().any(|f| matches!(f, MMX | SSE | SSE2 | CLFSH | PAUSE))
}

fn count_unaligned(i: &Instruction, at: u32, size: usize) {
    use Mnemonic::*;
    if size == 16 && at % 16 != 0 && !matches!(i.mnemonic(), Movups | Movupd | Movdqu) {
        UNALIGNED.fetch_add(1, Relaxed);
        UNALIGNED_AT.store(i.ip32(), Relaxed);
    }
}

/// Operand `n` and where its low 32 bits came from.
fn source(m: &Machine, i: &Instruction, n: u32) -> Run<(V, Origin)> {
    let mut v = [0; 16];
    let r = i.op_register(n);
    let from = match i.op_kind(n) {
        OpKind::Memory => {
            let (at, size) = (m.address(i), i.memory_size().size());
            match size {
                2 => v[..2].copy_from_slice(&m.load::<2>(i)?),
                4 => v[..4].copy_from_slice(&m.load::<4>(i)?),
                8 => v[..8].copy_from_slice(&m.load::<8>(i)?),
                16 => v = m.load(i)?,
                _ => return Err(Stop::Unsupported(i.ip32())),
            }
            count_unaligned(i, at, size);
            if size == 2 { Origin::None } else { m.memory.origin(at) }
        }
        OpKind::Register if r.is_xmm() => { v = m.xmm[r.number()]; m.xmm_from[r.number()] }
        OpKind::Register if r.is_mm() => { v[..8].copy_from_slice(&m.mm[r.number()]); Origin::None }
        OpKind::Register => { v[..4].copy_from_slice(&m.get(r).to_le_bytes()); m.from[number(r)] }
        _ => { v[0] = i.immediate(n) as u8; Origin::None }
    };
    Ok((v, from))
}

/// Writes the first operand, or as much of `v` as fits it.
fn put(m: &mut Machine, i: &Instruction, v: V, from: Origin) -> Run<()> {
    let r = i.op0_register();
    if i.op0_kind() == OpKind::Memory {
        let (at, size) = (m.address(i), i.memory_size().size());
        m.store(i, &v[..size])?;
        m.memory.stored.insert(at, from);
        count_unaligned(i, at, size);
    } else if r.is_xmm() {
        m.xmm[r.number()] = v;
        m.xmm_from[r.number()] = from;
    } else if r.is_mm() {
        m.mm[r.number()].copy_from_slice(&v[..8]);
    } else {
        m.set(r, lane(&v, 4, 0) as u32);
        m.from[number(r)] = from;
    }
    Ok(())
}

/// Number `n` of the parts of `w` bytes, zero-extended.
fn lane(v: &V, w: usize, n: usize) -> u64 {
    let mut b = [0; 8];
    b[..w].copy_from_slice(&v[n * w..(n + 1) * w]);
    u64::from_le_bytes(b)
}
fn set_lane(v: &mut V, w: usize, n: usize, x: u64) { v[n * w..(n + 1) * w].copy_from_slice(&x.to_le_bytes()[..w]); }

/// Applies `f` to each pair of parts of `w` bytes, zero-extended. MMX values
/// have rubbish in the upper half afterwards, which `put` drops.
fn unsigned(w: usize, a: V, b: V, f: impl Fn(u64, u64) -> u64) -> V {
    let mut out = [0; 16];
    for n in 0..16 / w { set_lane(&mut out, w, n, f(lane(&a, w, n), lane(&b, w, n))); }
    out
}
/// The same, sign-extended.
fn signed(w: usize, a: V, b: V, f: impl Fn(i64, i64) -> i64) -> V {
    let wide = |x: u64| (x << (64 - 8 * w)) as i64 >> (64 - 8 * w);
    unsigned(w, a, b, |x, y| f(wide(x), wide(y)) as u64)
}
fn mask(yes: bool) -> u64 { if yes { !0 } else { 0 } }

/// Shifts each part of `w` bytes by the 64-bit number in `b`; `f` sees counts that leave something.
fn shift(w: usize, a: V, b: V, f: impl Fn(u64, u64) -> u64) -> V {
    let by = lane(&b, 8, 0);
    unsigned(w, a, a, |x, _| if by >= 8 * w as u64 { 0 } else { f(x, by) })
}
fn shift_signed(w: usize, a: V, b: V) -> V {
    let by = lane(&b, 8, 0).min(8 * w as u64 - 1);
    signed(w, a, a, |x, _| x >> by)
}
/// Takes turns with the parts of `w` bytes from the lower or upper halves of operands of `size` bytes.
fn unpack(size: usize, w: usize, upper: bool, a: V, b: V) -> V {
    let (mut out, half) = ([0; 16], size / 2 / w);
    for n in 0..half {
        let k = if upper { half + n } else { n };
        set_lane(&mut out, w, 2 * n, lane(&a, w, k));
        set_lane(&mut out, w, 2 * n + 1, lane(&b, w, k));
    }
    out
}
/// Halves the signed parts of `w` bytes of both operands, limiting them to `low..=high`.
fn pack(size: usize, w: usize, low: i64, high: i64, a: V, b: V) -> V {
    let (a, b) = (signed(w, a, a, |x, _| x.clamp(low, high)), signed(w, b, b, |x, _| x.clamp(low, high)));
    let (mut out, each) = ([0; 16], size / w);
    for n in 0..each {
        set_lane(&mut out, w / 2, n, lane(&a, w, n));
        set_lane(&mut out, w / 2, each + n, lane(&b, w, n));
    }
    out
}
/// Four parts of `w` bytes starting at part `at`, chosen by two bits of `order` each; the rest of `v` stays.
fn choose(v: V, w: usize, at: usize, order: u8) -> V {
    let mut out = v;
    for n in 0..4 { set_lane(&mut out, w, at + n, lane(&v, w, at + (order >> (2 * n) & 3) as usize)); }
    out
}
/// The low `n` bytes of `b` with the rest of `a`.
fn low(n: usize, a: V, b: V) -> V {
    let mut out = a;
    out[..n].copy_from_slice(&b[..n]);
    out
}
/// The highest bit of each part of `w` bytes.
fn signs(size: usize, w: usize, v: V) -> V {
    let bits = (0..size / w).fold(0u32, |all, n| all | (v[n * w + w - 1] as u32 >> 7) << n);
    low(4, [0; 16], (bits as u128).to_le_bytes())
}

/// Carries out a floating-point instruction with all exceptions masked. Returns
/// the result, the exceptions (as in the low six bits of mxcsr) and what `lahf` reads.
fn native(op: Mnemonic, predicate: u8, mxcsr: u32, a: V, b: V) -> (V, u32, u8) {
    use Mnemonic::*;
    // The host's value and the guest's.
    let mut csr = [0u32, mxcsr & 0xe040 | 0x1f80];
    let (mut a, b): (__m128i, __m128i) = unsafe { (std::mem::transmute(a), std::mem::transmute(b)) };
    let mut flags: u32;
    macro_rules! run { ($text:expr) => {
        unsafe { asm!("stmxcsr [{s}]", "ldmxcsr [{s} + 4]", $text, "lahf", "stmxcsr [{s} + 4]", "ldmxcsr [{s}]",
            a = inout(xmm_reg) a, b = in(xmm_reg) b, s = in(reg) csr.as_mut_ptr(), out("eax") flags, options(nostack)) }
    }; }
    macro_rules! all { ($($n:ident $text:literal)+; $($cmp:ident $name:literal)+) => {
        match (op, predicate & 7) {
            $( ($n, _) => run!(concat!($text, " {a}, {b}")), )+
            $( ($cmp, 0) => run!(concat!($name, " {a}, {b}, 0")), ($cmp, 1) => run!(concat!($name, " {a}, {b}, 1")),
               ($cmp, 2) => run!(concat!($name, " {a}, {b}, 2")), ($cmp, 3) => run!(concat!($name, " {a}, {b}, 3")),
               ($cmp, 4) => run!(concat!($name, " {a}, {b}, 4")), ($cmp, 5) => run!(concat!($name, " {a}, {b}, 5")),
               ($cmp, 6) => run!(concat!($name, " {a}, {b}, 6")), ($cmp, _) => run!(concat!($name, " {a}, {b}, 7")), )+
            _ => unreachable!(),
        }
    }; }
    all! {
        Addps "addps" Addpd "addpd" Addss "addss" Addsd "addsd" Subps "subps" Subpd "subpd" Subss "subss" Subsd "subsd"
        Mulps "mulps" Mulpd "mulpd" Mulss "mulss" Mulsd "mulsd" Divps "divps" Divpd "divpd" Divss "divss" Divsd "divsd"
        Minps "minps" Minpd "minpd" Minss "minss" Minsd "minsd" Maxps "maxps" Maxpd "maxpd" Maxss "maxss" Maxsd "maxsd"
        Sqrtps "sqrtps" Sqrtpd "sqrtpd" Sqrtss "sqrtss" Sqrtsd "sqrtsd" Rcpps "rcpps" Rcpss "rcpss" Rsqrtps "rsqrtps" Rsqrtss "rsqrtss"
        Cvtps2pd "cvtps2pd" Cvtpd2ps "cvtpd2ps" Cvtss2sd "cvtss2sd" Cvtsd2ss "cvtsd2ss" Cvtdq2ps "cvtdq2ps" Cvtdq2pd "cvtdq2pd"
        Cvtps2dq "cvtps2dq" Cvttps2dq "cvttps2dq" Cvtpd2dq "cvtpd2dq" Cvttpd2dq "cvttpd2dq"
        Comiss "comiss" Comisd "comisd" Ucomiss "ucomiss" Ucomisd "ucomisd";
        Cmpps "cmpps" Cmppd "cmppd" Cmpss "cmpss" Cmpsd "cmpsd"
    }
    (unsafe { std::mem::transmute(a) }, csr[1] & 0x3f, (flags >> 8) as u8)
}

/// `native` with the guest's exceptions: notes masked ones and stops at others.
fn float(m: &mut Machine, i: &Instruction, op: Mnemonic, a: V, b: V) -> Run<(V, u8)> {
    let predicate = if i.op_count() == 3 { i.immediate8() } else { 0 };
    let (v, mut raised, flags) = native(op, predicate, m.mxcsr, a, b);
    // An exact result too small for a normal number only counts as underflow while that is
    // not masked. Flushing such results to zero shows them.
    if m.mxcsr & 0x800 == 0 { raised |= native(op, predicate, m.mxcsr | 0x8000, a, b).1 & 0x10; }
    if raised & !(m.mxcsr >> 7) != 0 { return Err(Stop::Unsupported(i.ip32())); }
    m.mxcsr |= raised;
    Ok((v, flags))
}

/// `maskmovq` and `maskmovdqu`: stores the bytes whose mask byte has its highest bit set, at edi.
fn masked_store(m: &mut Machine, i: &Instruction) -> Run<()> {
    if i.op0_kind() != OpKind::MemorySegEDI { return Err(Stop::Unsupported(i.ip32())); }
    let ((v, _), (chosen, _)) = (source(m, i, 1)?, source(m, i, 2)?);
    let at = m.r[7].wrapping_add(if i.memory_segment() == iced_x86::Register::FS { m.teb } else { 0 });
    let size = i.memory_size().size() as u32;
    // The manual leaves it open, but CPUs want all of the memory, whatever is chosen.
    if !m.memory.allowed(at, size, true) { return Err(Stop::Fault { at, write: true, via: [m.from[7], Origin::None] }); }
    for n in (0..size).filter(|&n| chosen[n as usize] & 0x80 != 0) { m.memory.write(at + n, &[v[n as usize]])?; }
    Ok(())
}

/// Carries out one instruction, or changes nothing and says why not.
pub fn step(m: &mut Machine, i: &Instruction) -> Run<()> {
    use Mnemonic::*;
    if !owns(i) { return Err(Stop::Unsupported(i.ip32())); }
    let op = i.mnemonic();
    match op {
        // Prefetching what is not there does nothing either, but `clflush` faults like a read.
        Emms | Pause | Lfence | Mfence | Sfence | Prefetchnta | Prefetcht0 | Prefetcht1 | Prefetcht2 => return Ok(()),
        Clflush => return m.load::<1>(i).map(|_| ()),
        Ldmxcsr => {
            let v = u32::from_le_bytes(m.load(i)?);
            if v >> 16 != 0 { return Err(Stop::Fault { at: !0, write: false, via: [Origin::None; 2] }); }
            m.mxcsr = v;
            return Ok(());
        }
        Stmxcsr => { let v = m.mxcsr.to_le_bytes(); return m.store(i, &v); }
        Maskmovq | Maskmovdqu => return masked_store(m, i),
        _ => {}
    }

    // Moves of a whole operand, the rest of a register becoming zero.
    let (b, from_b) = source(m, i, 1)?;
    let (to_memory, memory) = (i.op0_kind() == OpKind::Memory, i.op0_kind() == OpKind::Memory || i.op1_kind() == OpKind::Memory);
    match op {
        Movaps | Movups | Movapd | Movupd | Movdqa | Movdqu | Movntps | Movntpd | Movntdq | Movntq | Movnti | Movd | Movq2dq | Movdq2q => return put(m, i, b, from_b),
        Movss | Movsd if memory => return put(m, i, b, from_b),
        Movlps | Movlpd if to_memory => return put(m, i, b, from_b),
        Movhps | Movhpd if to_memory => return put(m, i, unpack(16, 8, true, b, b), Origin::None),
        Movq => return put(m, i, low(8, [0; 16], b), from_b),
        _ => {}
    }

    let (a, from_a) = source(m, i, 0)?;
    let size = if i.op0_register().is_mm() { 8 } else { 16 };
    let order = i.immediate8();
    let word = |x: i64| x.clamp(-0x8000, 0x7fff);
    let byte = |x: i64| x.clamp(-0x80, 0x7f);
    // Of the low 32 bits of the result, where the instruction does not change them.
    let mut from = Origin::None;
    let v = match op {
        Movss | Movsd => { from = from_b; low(if op == Movss { 4 } else { 8 }, a, b) }
        Movlps | Movlpd => { from = from_b; low(8, a, b) }
        Movhps | Movhpd | Movlhps => { from = from_a; unpack(16, 8, false, a, b) }
        Movhlps => low(8, a, unpack(16, 8, true, b, b)),

        Addps | Addpd | Addss | Addsd | Subps | Subpd | Subss | Subsd | Mulps | Mulpd | Mulss | Mulsd | Divps | Divpd | Divss | Divsd
        | Minps | Minpd | Minss | Minsd | Maxps | Maxpd | Maxss | Maxsd | Sqrtps | Sqrtpd | Sqrtss | Sqrtsd | Rcpps | Rcpss | Rsqrtps | Rsqrtss
        | Cvtps2pd | Cvtpd2ps | Cvtss2sd | Cvtsd2ss | Cvtdq2ps | Cvtdq2pd | Cvtps2dq | Cvttps2dq | Cvtpd2dq | Cvttpd2dq => float(m, i, op, a, b)?.0,
        // The others convert like these, on fewer numbers; zeros in the rest raise nothing.
        Cvtsi2ss => low(4, a, float(m, i, Cvtdq2ps, a, b)?.0),
        Cvtpi2ps => low(8, a, float(m, i, Cvtdq2ps, a, b)?.0),
        Cvtsi2sd => low(8, a, float(m, i, Cvtdq2pd, a, b)?.0),
        Cvtpi2pd => float(m, i, Cvtdq2pd, a, b)?.0,
        Cvtss2si | Cvtps2pi => float(m, i, Cvtps2dq, a, low(if op == Cvtss2si { 4 } else { 8 }, [0; 16], b))?.0,
        Cvttss2si | Cvttps2pi => float(m, i, Cvttps2dq, a, low(if op == Cvttss2si { 4 } else { 8 }, [0; 16], b))?.0,
        Cvtsd2si => float(m, i, Cvtpd2dq, a, low(8, [0; 16], b))?.0,
        Cvttsd2si => float(m, i, Cvttpd2dq, a, low(8, [0; 16], b))?.0,
        Cvtpd2pi => float(m, i, Cvtpd2dq, a, b)?.0,
        Cvttpd2pi => float(m, i, Cvttpd2dq, a, b)?.0,

        Comiss | Ucomiss | Comisd | Ucomisd | Cmpss | Cmpps | Cmpsd | Cmppd => {
            let (v, flags) = float(m, i, op, a, b)?;
            // Of packed ones only the lowest pair, the only one with origins.
            let w = if matches!(op, Comiss | Ucomiss | Cmpss | Cmpps) { 4 } else { 8 };
            m.compares.push(Compare { at: i.ip32(), kind: Kind::Float, size: w as u8, a: (lane(&a, w, 0), from_a), b: (lane(&b, w, 0), from_b) });
            if matches!(op, Comiss | Ucomiss | Comisd | Ucomisd) {
                (m.sf, m.zf, m.af, m.pf, m.cf, m.of) = (flags & 0x80 != 0, flags & 0x40 != 0, flags & 0x10 != 0, flags & 4 != 0, flags & 1 != 0, false);
                return Ok(());
            }
            v
        }

        Andps | Andpd | Pand => unsigned(8, a, b, |x, y| x & y),
        Andnps | Andnpd | Pandn => unsigned(8, a, b, |x, y| !x & y),
        Orps | Orpd | Por => unsigned(8, a, b, |x, y| x | y),
        Xorps | Xorpd | Pxor => unsigned(8, a, b, |x, y| x ^ y),

        Shufps => {
            if order & 3 == 0 { from = from_a; }
            unpack(16, 8, false, choose(a, 4, 0, order), choose(b, 4, 0, order >> 4))
        }
        Shufpd => {
            if order & 1 == 0 { from = from_a; }
            let mut v = [0; 16];
            set_lane(&mut v, 8, 0, lane(&a, 8, (order & 1) as usize));
            set_lane(&mut v, 8, 1, lane(&b, 8, (order >> 1 & 1) as usize));
            v
        }
        Pshufd => { if order & 3 == 0 { from = from_b; } choose(b, 4, 0, order) }
        Pshuflw | Pshufw => choose(b, 2, 0, order),
        Pshufhw => { from = from_b; choose(b, 2, 4, order) }
        Pslldq => { let by = b[0] as usize; std::array::from_fn(|n| if n >= by { a[n - by] } else { 0 }) }
        Psrldq => { let by = b[0] as usize; std::array::from_fn(|n| if n + by < 16 { a[n + by] } else { 0 }) }
        Pextrw => low(2, [0; 16], (lane(&b, 2, order as usize & (if i.op1_register().is_mm() { 3 } else { 7 })) as u128).to_le_bytes()),
        Pinsrw => {
            let n = order as usize & (size / 2 - 1);
            if n > 1 { from = from_a; }
            let mut v = a;
            set_lane(&mut v, 2, n, lane(&b, 2, 0));
            v
        }
        Movmskps => signs(16, 4, b),
        Movmskpd => signs(16, 8, b),
        Pmovmskb => signs(if i.op1_register().is_mm() { 8 } else { 16 }, 1, b),

        Punpcklbw => unpack(size, 1, false, a, b),
        Punpcklwd => unpack(size, 2, false, a, b),
        Punpckldq | Unpcklps => { from = from_a; unpack(size, 4, false, a, b) }
        Punpcklqdq | Unpcklpd => { from = from_a; unpack(size, 8, false, a, b) }
        Punpckhbw => unpack(size, 1, true, a, b),
        Punpckhwd => unpack(size, 2, true, a, b),
        Punpckhdq | Unpckhps => unpack(size, 4, true, a, b),
        Punpckhqdq | Unpckhpd => unpack(size, 8, true, a, b),
        Packsswb => pack(size, 2, -0x80, 0x7f, a, b),
        Packssdw => pack(size, 4, -0x8000, 0x7fff, a, b),
        Packuswb => pack(size, 2, 0, 0xff, a, b),

        Paddb => unsigned(1, a, b, |x, y| x + y),
        Paddw => unsigned(2, a, b, |x, y| x + y),
        Paddd => unsigned(4, a, b, |x, y| x + y),
        Paddq => unsigned(8, a, b, u64::wrapping_add),
        Psubb => unsigned(1, a, b, u64::wrapping_sub),
        Psubw => unsigned(2, a, b, u64::wrapping_sub),
        Psubd => unsigned(4, a, b, u64::wrapping_sub),
        Psubq => unsigned(8, a, b, u64::wrapping_sub),
        Paddsb => signed(1, a, b, |x, y| byte(x + y)),
        Paddsw => signed(2, a, b, |x, y| word(x + y)),
        Psubsb => signed(1, a, b, |x, y| byte(x - y)),
        Psubsw => signed(2, a, b, |x, y| word(x - y)),
        Paddusb => unsigned(1, a, b, |x, y| (x + y).min(0xff)),
        Paddusw => unsigned(2, a, b, |x, y| (x + y).min(0xffff)),
        Psubusb => unsigned(1, a, b, u64::saturating_sub),
        Psubusw => unsigned(2, a, b, u64::saturating_sub),
        Pmullw => unsigned(2, a, b, |x, y| x * y),
        Pmulhw => signed(2, a, b, |x, y| x * y >> 16),
        Pmulhuw => unsigned(2, a, b, |x, y| x * y >> 16),
        Pmuludq => unsigned(8, a, b, |x, y| (x & 0xffff_ffff) * (y & 0xffff_ffff)),
        Pmaddwd => unsigned(4, a, b, |x, y| {
            let product = |by: u32| (x >> by) as i16 as i64 * (y >> by) as i16 as i64;
            (product(0) + product(16)) as u64
        }),
        Pavgb => unsigned(1, a, b, |x, y| (x + y + 1) >> 1),
        Pavgw => unsigned(2, a, b, |x, y| (x + y + 1) >> 1),
        Psadbw => unsigned(8, a, b, |x, y| (0..8).map(|n| (x >> (8 * n) & 0xff).abs_diff(y >> (8 * n) & 0xff)).sum()),
        Pminub => unsigned(1, a, b, u64::min),
        Pmaxub => unsigned(1, a, b, u64::max),
        Pminsw => signed(2, a, b, i64::min),
        Pmaxsw => signed(2, a, b, i64::max),
        Pcmpeqb => unsigned(1, a, b, |x, y| mask(x == y)),
        Pcmpeqw => unsigned(2, a, b, |x, y| mask(x == y)),
        Pcmpeqd => unsigned(4, a, b, |x, y| mask(x == y)),
        Pcmpgtb => signed(1, a, b, |x, y| mask(x > y) as i64),
        Pcmpgtw => signed(2, a, b, |x, y| mask(x > y) as i64),
        Pcmpgtd => signed(4, a, b, |x, y| mask(x > y) as i64),
        Psllw => shift(2, a, b, |x, by| x << by),
        Pslld => shift(4, a, b, |x, by| x << by),
        Psllq => shift(8, a, b, |x, by| x << by),
        Psrlw => shift(2, a, b, |x, by| x >> by),
        Psrld => shift(4, a, b, |x, by| x >> by),
        Psrlq => shift(8, a, b, |x, by| x >> by),
        Psraw => shift_signed(2, a, b),
        Psrad => shift_signed(4, a, b),
        _ => return Err(Stop::Unsupported(i.ip32())),
    };
    put(m, i, v, from)
}
