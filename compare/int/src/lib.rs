//! Integer, stack, string, flag and control-flow instructions of the reference
//! interpreter, written from Intel's manual. Where the manual leaves a flag or
//! result undefined, it does what the CPU does (see src/bin/cpu.rs).

use base::{ESP, Flow, Kind, Machine, Origin, Run, Stop, number};
use iced_x86::{Code, ConditionCode, Instruction, Mnemonic, OpKind, Register};

mod alu;
mod steer;
mod string;

/// A value, zero-extended to 32 bits, and where it came from.
type Value = (u32, Origin);

/// Runs one instruction. On `Err` registers and flags are as before it, except
/// after a fault inside a repeated string instruction, which stops half-way as
/// on the CPU. x87, MMX and SSE give `Unsupported`.
pub fn step(m: &mut Machine, i: &Instruction) -> Run<Flow> {
    if i.is_string_instruction() && !i.is_privileged() { return string::step(m, i); }
    let before = (m.r, m.from, alu::flags(m), m.id);
    let done = run(m, i);
    if done.is_err() {
        (m.r, m.from, m.id) = (before.0, before.1, before.3);
        alu::set_flags(m, before.2);
    }
    done
}

fn run(m: &mut Machine, i: &Instruction) -> Run<Flow> {
    use Mnemonic::*;
    let ip = i.ip32();
    let unsupported = Err(Stop::Unsupported(ip));
    let next = i.next_ip32();
    // hlt, cli, sti, in, out, ins, outs ... are not for programs.
    if i.is_invalid() || i.is_privileged() { return Err(Stop::Trap(ip)); }
    // 16-bit addresses wrap around differently, gs leads to the 64-bit side of
    // Windows, and nothing can be written through cs. The game has none of them.
    let memory = (0..i.op_count()).any(|n| i.op_kind(n) == OpKind::Memory) && !matches!(i.mnemonic(), Lea | Nop);
    if memory && (i.memory_base().size() == 2 || i.memory_index().size() == 2 || matches!(i.segment_prefix(), Register::CS | Register::GS)) { return unsupported; }
    match i.mnemonic() {
        Nop | Pause | Wait => {}

        // ---- moves ----
        Mov if segment(i, 0) => return unsupported,
        Mov => { let v = read(m, i, 1)?; write(m, i, 0, v)?; }
        Movzx => { let v = read(m, i, 1)?; write(m, i, 0, v)?; }
        Movsx => { let (v, from) = read(m, i, 1)?; write(m, i, 0, (alu::extend(v, size(i, 1)), from))?; }
        Lea => {
            let same = match (i.memory_base(), i.memory_index()) { (b, Register::None) => b, (Register::None, x) if i.memory_index_scale() == 1 => x, _ => Register::None };
            let from = if same != Register::None && i.memory_displacement32() == 0 { m.from[number(same)] } else { Origin::None };
            // The segment does not count, and 16-bit addresses wrap around.
            let mut plain = *i;
            plain.set_segment_prefix(Register::None);
            let short = i.memory_base().size() == 2 || i.memory_index().size() == 2;
            let at = m.address(&plain) & if short { 0xffff } else { !0 };
            write(m, i, 0, (at, from))?;
        }
        Xchg => {
            let (a, b) = (read(m, i, 0)?, read(m, i, 1)?);
            // Memory first: it is operand 0 if there is any, and its address may need the register.
            write(m, i, 0, b)?;
            write(m, i, 1, a)?;
        }
        Bswap => {
            let r = i.op0_register();
            // Of a 16-bit register the CPU makes 0.
            let v = if r.size() == 4 { m.get(r).swap_bytes() } else { 0 };
            m.set(r, v);
        }
        Xlatb => { let v = m.load::<1>(i)?[0]; let from = m.memory.origin(m.address(i)); put(m, Register::AL, (v as u32, from)); }
        Cbw => { let v = part(m, Register::AL); put(m, Register::AX, (alu::extend(v.0, 1), v.1)); }
        Cwde => { let v = part(m, Register::AX); put(m, Register::EAX, (alu::extend(v.0, 2), v.1)); }
        Cwd => { let v = alu::extend(m.get(Register::AX), 2); m.set(Register::DX, v >> 16); }
        Cdq => { let v = m.r[0] as i32 >> 31; m.set(Register::EDX, v as u32); }
        Lahf => {
            let v = (m.sf as u32) << 7 | (m.zf as u32) << 6 | (m.af as u32) << 4 | (m.pf as u32) << 2 | 2 | m.cf as u32;
            m.set(Register::AH, v);
        }
        Sahf => { let v = m.get(Register::AH); (m.cf, m.pf, m.af, m.zf, m.sf) = (v & 1 != 0, v & 4 != 0, v & 0x10 != 0, v & 0x40 != 0, v & 0x80 != 0); }
        Salc => { let v = if m.cf { 0xff } else { 0 }; m.set(Register::AL, v); }

        // ---- arithmetic ----
        Add | Adc | Sub | Sbb | Cmp => {
            let (s, a, b) = (size(i, 0), read(m, i, 0)?, read(m, i, 1)?);
            let carry = matches!(i.mnemonic(), Adc | Sbb) && m.cf;
            if matches!(i.mnemonic(), Add | Adc) {
                steer::sum(m, i, s, a, b, carry);
                let r = alu::add(m, a.0, b.0, carry, s);
                write(m, i, 0, (r, Origin::None))?;
            } else {
                steer::minus(m, i, s, a, b, carry);
                let r = alu::sub(m, a.0, b.0, carry, s);
                if i.mnemonic() != Cmp { write(m, i, 0, (r, Origin::None))?; }
            }
        }
        And | Or | Xor | Test => {
            let (s, a, b) = (size(i, 0), read(m, i, 0)?, read(m, i, 1)?);
            // "or eax, eax" and "and eax, eax" only set flags.
            let same = i.op0_kind() == OpKind::Register && i.op1_kind() == OpKind::Register && i.op0_register() == i.op1_register();
            steer::logic(m, i, s, a, b, same);
            let r = match i.mnemonic() { Or => a.0 | b.0, Xor => a.0 ^ b.0, _ => a.0 & b.0 };
            alu::logic(m, r, s);
            if i.mnemonic() != Test { write(m, i, 0, (r, if same && r == a.0 { a.1 } else { Origin::None }))?; }
        }
        Inc | Dec => {
            let (s, a, cf) = (size(i, 0), read(m, i, 0)?, m.cf);
            let r = if i.mnemonic() == Inc { alu::add(m, a.0, 1, false, s) } else { alu::sub(m, a.0, 1, false, s) };
            m.cf = cf;
            let other = if i.mnemonic() == Inc { alu::mask(s) } else { 1 };
            steer::record(m, i, Kind::Difference, s, a, (other, Origin::None));
            write(m, i, 0, (r, Origin::None))?;
        }
        Neg => {
            let (s, a) = (size(i, 0), read(m, i, 0)?);
            if steer::wanted(m, i) != 0 { steer::record(m, i, Kind::Difference, s, a, (0, Origin::None)); }
            let r = alu::sub(m, 0, a.0, false, s);
            write(m, i, 0, (r, Origin::None))?;
        }
        Not => { let a = read(m, i, 0)?; write(m, i, 0, (!a.0, Origin::None))?; }
        Shl | Sal | Shr | Sar | Rol | Ror | Rcl | Rcr => {
            let (s, a, n) = (size(i, 0), read(m, i, 0)?, read(m, i, 1)?);
            if matches!(i.mnemonic(), Shl | Sal | Shr | Sar) { steer::shift(m, i, s, a, n.0); }
            let fixed = i.op0_kind() == OpKind::Register && i.op1_kind() != OpKind::Register;
            let r = match i.mnemonic() {
                Shl | Sal => alu::shl(m, a.0, n.0, s),
                Shr => alu::shr(m, a.0, n.0, s),
                Sar => alu::sar(m, a.0, n.0, s),
                Rol => alu::rol(m, a.0, n.0, s, fixed),
                Ror => alu::ror(m, a.0, n.0, s, fixed),
                Rcl => alu::rcl(m, a.0, n.0, s),
                _ => alu::rcr(m, a.0, n.0, s),
            };
            write(m, i, 0, (r, if n.0 & 31 == 0 { a.1 } else { Origin::None }))?;
        }
        Shld | Shrd => {
            let (s, a, b, n) = (size(i, 0), read(m, i, 0)?, read(m, i, 1)?, read(m, i, 2)?);
            let r = if i.mnemonic() == Shld { alu::shld(m, a.0, b.0, n.0, s) } else { alu::shrd(m, a.0, b.0, n.0, s) };
            write(m, i, 0, (r, if n.0 & 31 == 0 { a.1 } else { Origin::None }))?;
        }
        Mul | Imul if i.op_count() == 1 => {
            let (s, b) = (size(i, 0), read(m, i, 0)?);
            let a = (m.r[0] & alu::mask(s), m.from[0]);
            if i.mnemonic() == Mul { steer::product(m, i, s, a, b); }
            let r = alu::mul(m, a.0, b.0, s, i.mnemonic() == Imul);
            match s {
                1 => m.set(Register::AX, r as u32),
                2 => { m.set(Register::AX, r as u32); m.set(Register::DX, (r >> 16) as u32); }
                _ => { m.set(Register::EAX, r as u32); m.set(Register::EDX, (r >> 32) as u32); }
            }
        }
        Imul => {
            let (s, a, b) = (size(i, 0), read(m, i, if i.op_count() == 3 { 1 } else { 0 })?, read(m, i, i.op_count() - 1)?);
            let r = alu::mul(m, a.0, b.0, s, true) as u32;
            write(m, i, 0, (r, Origin::None))?;
        }
        Div | Idiv => {
            let (s, b) = (size(i, 0), read(m, i, 0)?);
            let a = match s { 1 => m.get(Register::AX) as u64, 2 => (m.get(Register::DX) << 16 | m.get(Register::AX)) as u64, _ => (m.r[2] as u64) << 32 | m.r[0] as u64 };
            let Some((q, r)) = alu::div(a, b.0, s, i.mnemonic() == Idiv) else {
                steer::record(m, i, Kind::Difference, s, b, (0, Origin::None));
                return Err(Stop::Divide(ip));
            };
            match s {
                1 => m.set(Register::AX, r << 8 | q & 0xff),
                2 => { m.set(Register::AX, q); m.set(Register::DX, r); }
                _ => { m.set(Register::EAX, q); m.set(Register::EDX, r); }
            }
        }
        Bt | Bts | Btr | Btc => {
            let (s, n) = (size(i, 0), read(m, i, 1)?);
            let bit = n.0 & (s * 8 - 1);
            // With a register as bit number, memory is one long row of bits.
            let mut place = *i;
            if i.op0_kind() == OpKind::Memory && i.op1_kind() == OpKind::Register {
                let words = alu::extend(n.0, s) as i32 >> (s * 8).trailing_zeros();
                place.set_memory_displacement32(i.memory_displacement32().wrapping_add((words as u32).wrapping_mul(s)));
            }
            let a = read(m, &place, 0)?;
            steer::record(m, i, Kind::Bits, s, a, (1 << bit, Origin::None));
            m.cf = a.0 >> bit & 1 != 0;
            match i.mnemonic() {
                Bts => write(m, &place, 0, (a.0 | 1 << bit, Origin::None))?,
                Btr => write(m, &place, 0, (a.0 & !(1 << bit), Origin::None))?,
                Btc => write(m, &place, 0, (a.0 ^ 1 << bit, Origin::None))?,
                _ => {}
            }
        }
        Bsf | Bsr => {
            let a = read(m, i, 1)?;
            if steer::wanted(m, i) != 0 { steer::record(m, i, Kind::Difference, size(i, 1), a, (0, Origin::None)); }
            // Of 0 the target keeps its value.
            if let Some(n) = alu::scan(m, a.0, i.mnemonic() == Bsf) { write(m, i, 0, (n, Origin::None))?; }
        }
        Cmpxchg => {
            let (s, a, b) = (size(i, 0), read(m, i, 0)?, read(m, i, 1)?);
            let acc = match s { 1 => Register::AL, 2 => Register::AX, _ => Register::EAX };
            let old = part(m, acc);
            steer::record(m, i, Kind::Difference, s, old, a);
            alu::sub(m, old.0, a.0, false, s);
            // Memory is written in both cases.
            if m.zf { write(m, i, 0, b)?; } else { write(m, i, 0, a)?; put(m, acc, a); }
        }
        Cmpxchg8b => {
            let (at, old) = (m.address(i), u64::from_le_bytes(m.load::<8>(i)?));
            let (have, new) = ((m.r[2] as u64) << 32 | m.r[0] as u64, (m.r[1] as u64) << 32 | m.r[3] as u64);
            let from = [m.memory.origin(at), m.memory.origin(at.wrapping_add(4))];
            m.compares.push(base::Compare { at: ip, kind: Kind::Difference, size: 8, a: (old, from[0]), b: (have, m.from[0]) });
            m.zf = old == have;
            if m.zf {
                m.store(i, &new.to_le_bytes())?;
                for (n, r) in [(0, 3), (4, 1)] { m.memory.stored.insert(at.wrapping_add(n), m.from[r]); }
            } else {
                m.store(i, &old.to_le_bytes())?;
                for (n, r) in [(0, 0), (1, 2)] { m.r[r] = (old >> (32 * n)) as u32; m.from[r] = from[n]; m.memory.stored.insert(at.wrapping_add(4 * n as u32), from[n]); }
            }
        }
        Xadd => {
            let (s, a, b) = (size(i, 0), read(m, i, 0)?, read(m, i, 1)?);
            steer::sum(m, i, s, a, b, false);
            let r = alu::add(m, a.0, b.0, false, s);
            if i.op0_kind() == OpKind::Memory { write(m, i, 0, (r, Origin::None))?; write(m, i, 1, a)?; } else { write(m, i, 1, a)?; write(m, i, 0, (r, Origin::None))?; }
        }
        Aaa | Aas | Daa | Das | Aad | Aam => alu::decimal(m, i)?,
        Arpl => {
            let (a, b) = (read(m, i, 0)?, read(m, i, 1)?);
            m.zf = a.0 & 3 < b.0 & 3;
            if m.zf { write(m, i, 0, (a.0 & !3 | b.0 & 3, Origin::None))?; }
        }
        Bound => {
            let (s, at) = (size(i, 0), m.address(i));
            let v = alu::extend(m.get(i.op0_register()), s) as i32;
            let limit = |at: u32| -> Run<i32> { Ok(if s == 4 { m.explain(i, m.memory.read32(at))? } else { alu::extend(u16::from_le_bytes(m.explain(i, m.memory.read(at))?) as u32, 2) } as i32) };
            if v < limit(at)? || v > limit(at.wrapping_add(s))? { return Err(Stop::Trap(ip)); }
        }
        Clc => m.cf = false,
        Stc => m.cf = true,
        Cmc => m.cf = !m.cf,
        Cld => m.df = false,
        Std => m.df = true,

        // ---- stack ----
        Push => {
            let v = read(m, i, 0)?;
            match i.stack_pointer_increment() {
                -4 if segment(i, 0) => {
                    // The CPU leaves the upper half in memory alone.
                    let at = m.r[ESP].wrapping_sub(4);
                    let r = m.memory.allowed(at, 4, true).then_some(()).ok_or(Stop::Fault { at, write: true, via: [m.from[ESP], Origin::None] });
                    r.and_then(|_| m.memory.write(at, &(v.0 as u16).to_le_bytes()))?;
                    m.r[ESP] = at;
                }
                -4 => m.push(v.0, v.1)?,
                _ => push16(m, v.0)?,
            }
        }
        Pop => {
            if segment(i, 0) { return unsupported; }
            // An address with esp counts from the new esp; "pop esp" keeps the value.
            let v = if i.stack_pointer_increment() == 4 { m.pop()? } else { (pop16(m)?, Origin::None) };
            write(m, i, 0, v)?;
        }
        Pushad => {
            let (r, from, at) = (m.r, m.from, m.r[ESP].wrapping_sub(32));
            if !m.memory.allowed(at, 32, true) { return Err(Stop::Fault { at, write: true, via: [from[ESP], Origin::None] }); }
            for n in 0..8 { m.push(r[n], from[n])?; }
        }
        Popad => for n in (0..8).rev() { let (v, from) = m.pop()?; if n != ESP { (m.r[n], m.from[n]) = (v, from); } },
        Pusha => { let r = m.r; for v in r { push16(m, v)?; } }
        Popa => for n in (0..8).rev() { let v = pop16(m)?; if n != ESP { m.r[n] = m.r[n] & !0xffff | v; m.from[n] = Origin::None; } },
        Pushfd => { let v = alu::word(m); m.push(v, Origin::None)?; }
        Pushf => { let v = alu::word(m); push16(m, v)?; }
        // The trap flag would stop behind the next instruction, and the nested-task and alignment flags are kept nowhere.
        Popfd | Popf => {
            let long = i.mnemonic() == Popfd;
            let v = if long { m.pop()?.0 } else { pop16(m)? };
            if v & 0x4_4100 != 0 { return unsupported; }
            alu::set_word(m, v);
            if long { m.id = v & 0x20_0000 != 0; }
        }
        Enter if i.code() == Code::Enterd_imm16_imm8 => {
            let (bytes, level) = (i.immediate(0) as u32, i.immediate(1) as u32 & 31);
            m.push(m.r[5], m.from[5])?;
            let frame = m.r[ESP];
            for n in 1..level {
                let at = m.r[5].wrapping_sub(4 * n);
                let v = m.memory.read32(at)?;
                m.push(v, m.memory.origin(at))?;
            }
            if level > 0 { m.push(frame, Origin::None)?; }
            (m.r[5], m.from[5]) = (frame, Origin::None);
            let at = m.r[ESP].wrapping_sub(bytes);
            // The CPU tries whether the end of the frame can be written.
            if !m.memory.allowed(at, 1, true) { return Err(Stop::Fault { at, write: true, via: [Origin::None; 2] }); }
            (m.r[ESP], m.from[ESP]) = (at, Origin::None);
        }
        Leave if i.code() == Code::Leaved => {
            (m.r[ESP], m.from[ESP]) = (m.r[5], m.from[5]);
            (m.r[5], m.from[5]) = m.pop()?;
        }

        // ---- order of execution ----
        Jmp | Call => {
            let to = match i.op0_kind() {
                OpKind::NearBranch32 => i.near_branch32(),
                OpKind::Register | OpKind::Memory if size(i, 0) == 4 && !i.is_jmp_far_indirect() && !i.is_call_far_indirect() => read(m, i, 0)?.0,
                _ => return unsupported,
            };
            if i.mnemonic() == Jmp { return Ok(Flow::Jump(to)); }
            m.push(next, Origin::None)?;
            return Ok(Flow::Call(to));
        }
        Ret if matches!(i.code(), Code::Retnd | Code::Retnd_imm16) => {
            let (to, _) = m.pop()?;
            if i.op_count() == 1 { m.r[ESP] = m.r[ESP].wrapping_add(i.immediate(0) as u32 & 0xffff); }
            return Ok(Flow::Return(to));
        }
        Loop | Loope | Loopne | Jecxz | Jcxz => {
            if i.op0_kind() != OpKind::NearBranch32 { return unsupported; }
            // An address-size prefix makes it count in cx.
            let short = matches!(i.code(), Code::Loop_rel8_32_CX | Code::Loope_rel8_32_CX | Code::Loopne_rel8_32_CX | Code::Jcxz_rel8_32);
            let (r, s) = if short { (Register::CX, 2) } else { (Register::ECX, 4) };
            let (mut count, from) = part(m, r);
            let jump = matches!(i.mnemonic(), Jecxz | Jcxz);
            steer::record(m, i, Kind::Difference, s, (count, from), (!jump as u32, Origin::None));
            if !jump { count = count.wrapping_sub(1) & alu::mask(s); m.set(r, count); }
            let taken = match i.mnemonic() { Loop => count != 0, Loope => count != 0 && m.zf, Loopne => count != 0 && !m.zf, _ => count == 0 };
            return Ok(Flow::Branch { taken, to: i.near_branch32() });
        }
        Int | Int1 | Int3 | Ud0 | Ud1 | Ud2 => return Err(Stop::Trap(ip)),
        Into => if m.of { return Err(Stop::Trap(ip)); },
        Cpuid | Rdtsc | Rdtscp | Rdpmc | Rdrand | Rdseed | Xgetbv | Sldt | Str | Smsw | Sgdt | Sidt => return Err(Stop::Unsteady(ip)),

        // ---- by condition ----
        _ if i.condition_code() != ConditionCode::None => {
            let yes = holds(m, i.condition_code());
            if i.is_jcc_short_or_near() {
                if i.op0_kind() != OpKind::NearBranch32 { return unsupported; }
                return Ok(Flow::Branch { taken: yes, to: i.near_branch32() });
            }
            match i.op_count() {
                1 => write(m, i, 0, (yes as u32, Origin::None))?,
                // cmov reads memory in any case.
                2 if i.op0_register().is_gpr() => { let v = read(m, i, 1)?; if yes { write(m, i, 0, v)?; } }
                _ => return unsupported,
            }
        }
        _ => return unsupported,
    }
    Ok(Flow::Next)
}

fn holds(m: &Machine, c: ConditionCode) -> bool {
    use ConditionCode::*;
    match c {
        o => m.of, no => !m.of,
        b => m.cf, ae => !m.cf,
        e => m.zf, ne => !m.zf,
        be => m.cf || m.zf, a => !m.cf && !m.zf,
        s => m.sf, ns => !m.sf,
        p => m.pf, np => !m.pf,
        l => m.sf != m.of, ge => m.sf == m.of,
        le => m.zf || m.sf != m.of, g => !m.zf && m.sf == m.of,
        None => true,
    }
}

/// Bytes of operand `n`; of an immediate those of operand 0.
fn size(i: &Instruction, n: u32) -> u32 {
    match i.op_kind(n) {
        OpKind::Register => i.op_register(n).size() as u32,
        OpKind::Memory => i.memory_size().size() as u32,
        _ if n > 0 => size(i, 0),
        _ => 4,
    }
}
fn segment(i: &Instruction, n: u32) -> bool { i.op_kind(n) == OpKind::Register && i.op_register(n).is_segment_register() }

/// A register with its origin. ah and its like are one byte further on.
fn part(m: &Machine, r: Register) -> Value {
    let from = m.from[number(r)];
    let high = matches!(r, Register::AH | Register::CH | Register::DH | Register::BH);
    (m.get(r), match from { Origin::Memory(at) if high => Origin::Memory(at.wrapping_add(1)), _ if high => Origin::None, from => from })
}
/// Changes a register. The origin of al or ax counts for all of eax: only a hint.
fn put(m: &mut Machine, r: Register, v: Value) {
    m.set(r, v.0);
    if !matches!(r, Register::AH | Register::CH | Register::DH | Register::BH) { m.from[number(r)] = v.1; }
}

fn read(m: &Machine, i: &Instruction, n: u32) -> Run<Value> {
    Ok(match i.op_kind(n) {
        // The selectors every 32-bit program has.
        OpKind::Register if segment(i, n) => (match i.op_register(n) { Register::CS => 0x23, Register::FS => 0x53, _ => 0x2b }, Origin::None),
        OpKind::Register => part(m, i.op_register(n)),
        OpKind::Memory => {
            let v = match size(i, n) { 1 => m.load::<1>(i)?[0] as u32, 2 => u16::from_le_bytes(m.load(i)?) as u32, 4 => u32::from_le_bytes(m.load(i)?), _ => return Err(Stop::Unsupported(i.ip32())) };
            (v, m.memory.origin(m.address(i)))
        }
        _ => (i.immediate(n) as u32 & alu::mask(size(i, 0)), Origin::None),
    })
}

fn write(m: &mut Machine, i: &Instruction, n: u32, v: Value) -> Run<()> {
    if i.op_kind(n) == OpKind::Register { put(m, i.op_register(n), v); return Ok(()); }
    let s = size(i, n) as usize;
    m.store(i, &v.0.to_le_bytes()[..s])?;
    let at = m.address(i);
    m.memory.stored.insert(at, v.1);
    Ok(())
}

fn push16(m: &mut Machine, v: u32) -> Run<()> {
    let at = m.r[ESP].wrapping_sub(2);
    let r = m.memory.write(at, &(v as u16).to_le_bytes());
    via_stack(m, r)?;
    m.r[ESP] = at;
    Ok(())
}
fn pop16(m: &mut Machine) -> Run<u32> {
    let r = m.memory.read(m.r[ESP]);
    let v = via_stack(m, r)?;
    m.r[ESP] = m.r[ESP].wrapping_add(2);
    Ok(u16::from_le_bytes(v) as u32)
}
fn via_stack<T>(m: &Machine, r: Run<T>) -> Run<T> {
    r.map_err(|s| match s { Stop::Fault { at, write, .. } => Stop::Fault { at, write, via: [m.from[ESP], Origin::None] }, s => s })
}
