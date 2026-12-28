//! Translates one x86 instruction into Rust statements.

use crate::flags::{self, CF, OF, PF, SF, ZF};
use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use std::fmt::Write;

/// Appends the translation of `i` to `out`. `live` holds the flags something
/// later reads. Returns false when the instruction is not supported.
pub fn instruction(i: &Instruction, live: u32, out: &mut String) -> bool {
    Emit { i, live, out }.run().is_some()
}

struct Emit<'a> {
    i: &'a Instruction,
    live: u32,
    out: &'a mut String,
}

macro_rules! w { ($s:expr, $($a:tt)*) => { let _ = write!($s.out, $($a)*); }; }

pub fn full(r: Register) -> &'static str {
    match r.full_register32() {
        Register::EAX => "eax", Register::ECX => "ecx", Register::EDX => "edx", Register::EBX => "ebx",
        Register::ESP => "esp", Register::EBP => "ebp", Register::ESI => "esi", Register::EDI => "edi",
        _ => "eax",
    }
}
fn is_high8(r: Register) -> bool {
    matches!(r, Register::AH | Register::BH | Register::CH | Register::DH)
}
fn is_gpr(r: Register) -> bool {
    r.is_gpr32() || r.is_gpr16() || r.is_gpr8()
}
pub fn read_reg(r: Register) -> String {
    let f = full(r);
    if r.is_gpr32() { format!("{f}") }
    else if r.is_gpr16() { format!("({f} as u16)") }
    else if is_high8(r) { format!("(({f} >> 8) as u8)") }
    else { format!("({f} as u8)") }
}
pub fn write_reg(r: Register, v: &str) -> String {
    let f = full(r);
    if r.is_gpr32() { format!("{f} = {v};") }
    else if r.is_gpr16() { format!("{{ let v = {v}; set16(&mut {f}, v); }}") }
    else if is_high8(r) { format!("{{ let v = {v}; set8h(&mut {f}, v); }}") }
    else { format!("{{ let v = {v}; set8(&mut {f}, v); }}") }
}

/// Effective address without the segment base.
pub fn address(i: &Instruction) -> String {
    let mut parts: Vec<String> = Vec::new();
    if i.memory_base() != Register::None {
        parts.push(full(i.memory_base()).to_string());
    }
    if i.memory_index() != Register::None {
        let x = full(i.memory_index()).to_string();
        parts.push(match i.memory_index_scale() { 1 => x, 2 => format!("({x} << 1)"), 4 => format!("({x} << 2)"), _ => format!("({x} << 3)") });
    }
    let d = i.memory_displacement32();
    if parts.is_empty() {
        return format!("{d:#x}");
    }
    let mut s = parts.remove(0);
    for p in parts {
        s = format!("{s}.wrapping_add({p})");
    }
    if d != 0 {
        s = if d > 0x8000_0000 { format!("{s}.wrapping_sub({:#x})", d.wrapping_neg()) } else { format!("{s}.wrapping_add({d:#x})") };
    }
    s
}

fn sign(bits: u32) -> &'static str {
    match bits { 8 => "0x80", 16 => "0x8000", _ => "0x80000000" }
}

impl Emit<'_> {
    fn need(&self, f: u32) -> bool {
        self.live & f != 0
    }
    fn bits(&self, op: u32) -> u32 {
        match self.i.op_kind(op) {
            OpKind::Register => self.i.op_register(op).size() as u32 * 8,
            OpKind::Memory => self.i.memory_size().size() as u32 * 8,
            _ => 0,
        }
    }
    fn is_mem(&self, op: u32) -> bool {
        self.i.op_kind(op) == OpKind::Memory
    }
    /// 16-bit addressing never occurs in real code here; refuse it.
    fn mem_ok(&self) -> Option<()> {
        let i = self.i;
        // `xlat` is the one instruction indexed by a byte register.
        let has = (0..i.op_count()).any(|o| i.op_kind(o) == OpKind::Memory) && i.mnemonic() != Mnemonic::Xlatb;
        if has && ((i.memory_base() != Register::None && !i.memory_base().is_gpr32()) || (i.memory_index() != Register::None && !i.memory_index().is_gpr32())) {
            return None;
        }
        if has && i.memory_segment() == Register::GS { None } else { Some(()) }
    }
    fn load(&self, a: &str, bits: u32) -> Option<String> {
        if self.i.memory_segment() == Register::FS {
            return (bits == 32).then(|| format!("fs_r32({a})"));
        }
        Some(format!("r{bits}({a})"))
    }
    fn store(&self, a: &str, bits: u32, v: &str) -> Option<String> {
        if self.i.memory_segment() == Register::FS {
            return (bits == 32).then(|| format!("fs_w32({a}, {v});"));
        }
        Some(format!("w{bits}({a}, {v});"))
    }
    /// Reads an integer operand as an unsigned value of `bits`.
    fn get(&self, op: u32, bits: u32) -> Option<String> {
        Some(match self.i.op_kind(op) {
            OpKind::Register if is_gpr(self.i.op_register(op)) => read_reg(self.i.op_register(op)),
            OpKind::Memory => self.load(&address(self.i), bits)?,
            OpKind::Immediate8 | OpKind::Immediate16 | OpKind::Immediate32 | OpKind::Immediate8to16 | OpKind::Immediate8to32 | OpKind::Immediate8_2nd => {
                let v = self.i.immediate(op) as u32;
                format!("{:#x}", match bits { 8 => v & 0xff, 16 => v & 0xffff, _ => v })
            }
            _ => return None,
        })
    }
    fn put(&self, op: u32, bits: u32, v: &str) -> Option<String> {
        match self.i.op_kind(op) {
            OpKind::Register if is_gpr(self.i.op_register(op)) => Some(write_reg(self.i.op_register(op), v)),
            OpKind::Memory => self.store("ea", bits, v),
            _ => None,
        }
    }
    /// Opens a block with `ea` bound when operand 0 is memory, `a` = operand 0.
    fn begin_rmw(&mut self, bits: u32) -> Option<()> {
        if self.is_mem(0) {
            let (a, l) = (address(self.i), self.load("ea", bits)?);
            w!(self, "{{ let ea = {a}; let a: u{bits} = {l}; ");
        } else {
            let r = self.get(0, bits)?;
            w!(self, "{{ let a: u{bits} = {r}; ");
        }
        Some(())
    }
    fn szp(&mut self, r: &str, bits: u32) {
        if self.need(ZF) { w!(self, "zf = {r} == 0; "); }
        if self.need(SF) { w!(self, "sf = {r} & {} != 0; ", sign(bits)); }
        if self.need(PF) { w!(self, "pf = parity({r} as u32); "); }
    }
    fn end(&mut self) -> Option<()> {
        self.out.push('}');
        Some(())
    }

    fn run(mut self) -> Option<()> {
        use Mnemonic::*;
        self.mem_ok()?;
        let i = self.i;
        let bits = self.bits(0);
        match i.mnemonic() {
            Nop | Prefetchnta | Prefetcht0 | Prefetcht1 | Prefetcht2 | Emms | Wait | Fnop | Sfence => {}
            Mfence | Lfence => { w!(self, "fence();"); }
            Pause => { w!(self, "pause();"); }

            // ---- data movement ----
            // Only stored in crash reports; these are what Windows uses.
            Mov if i.op1_register().is_segment_register() && self.is_mem(0) => {
                let v = match i.op1_register() { Register::CS => 0x23, Register::FS => 0x53, _ => 0x2b };
                w!(self, "w16({}, {v});", address(i));
            }
            Mov => {
                if i.op0_register().is_segment_register() || i.op1_register().is_segment_register() { return None; }
                let v = self.get(1, bits)?;
                if self.is_mem(0) { let s = self.store(&address(i), bits, &v)?; w!(self, "{s}"); }
                else {
                    let to = i.op0_register().full_register32();
                    let v = if bits < 32 && self.is_mem(1) && (i.memory_base() == to || i.memory_index() == to) { format!("opaque({v} as u32) as u{bits}") } else { v };
                    let s = self.put(0, bits, &v)?;
                    w!(self, "{s}");
                }
            }
            Movzx | Movsx => {
                let from = self.bits(1);
                let v = self.get(1, from)?;
                let v = if i.mnemonic() == Movzx { format!("{v} as u{bits}") } else { format!("{v} as i{from} as i{bits} as u{bits}") };
                let s = self.put(0, bits, &v)?;
                w!(self, "{s}");
            }
            Lea => {
                let a = address(i);
                let s = self.put(0, bits, &if bits == 16 { format!("{a} as u16") } else { a })?;
                w!(self, "{s}");
            }
            Xchg => {
                if self.is_mem(0) || self.is_mem(1) {
                    let (m, r) = if self.is_mem(0) { (0, 1) } else { (1, 0) };
                    let bits = self.bits(m);
                    let v = self.get(r, bits)?;
                    let s = write_reg(i.op_register(r), "v");
                    w!(self, "{{ let v = xchg{bits}({}, {v}); {s} }}", address(i));
                } else {
                    let (a, b) = (self.get(0, bits)?, self.get(1, bits)?);
                    let (x, y) = (self.put(0, bits, "b")?, self.put(1, bits, "a")?);
                    w!(self, "{{ let a = {a}; let b = {b}; {x} {y} }}");
                }
            }
            Bswap => { let r = full(i.op0_register()); w!(self, "{r} = {r}.swap_bytes();"); }
            Push => {
                let v = if self.bits(0) == 16 { return None } else { self.get(0, 32)? };
                w!(self, "{{ let v = {v}; esp = esp.wrapping_sub(4); w32(esp, v); }}");
            }
            Pop => {
                if bits != 32 { return None; }
                if self.is_mem(0) { let s = self.store(&address(i), 32, "v")?; w!(self, "{{ let v = {{ let v = r32(esp); esp = esp.wrapping_add(4); v }}; {s} }}"); }
                else { let r = full(i.op0_register()); w!(self, "{{ let v = {{ let v = r32(esp); esp = esp.wrapping_add(4); v }}; {r} = v; }}"); }
            }
            Pushad => { w!(self, "{{ let sp = esp; for v in [eax, ecx, edx, ebx, sp, ebp, esi, edi] {{ esp = esp.wrapping_sub(4); w32(esp, v); }} }}"); }
            Popad => {
                w!(self, "{{ let sp = esp; edi = r32(sp); esi = r32(sp.wrapping_add(4)); ebp = r32(sp.wrapping_add(8)); ebx = r32(sp.wrapping_add(16)); edx = r32(sp.wrapping_add(20)); ecx = r32(sp.wrapping_add(24)); eax = r32(sp.wrapping_add(28)); esp = sp.wrapping_add(32); }}");
            }
            Leave => { w!(self, "esp = ebp; ebp = {{ let v = r32(esp); esp = esp.wrapping_add(4); v }};"); }
            Enter => {
                if i.immediate8_2nd() != 0 { return None; }
                w!(self, "{{ let v = ebp; esp = esp.wrapping_sub(4); w32(esp, v); ebp = esp; esp = esp.wrapping_sub({:#x}); }}", i.immediate16());
            }
            Cbw => { w!(self, "eax = (eax & 0xffff0000) | (eax as u8 as i8 as i16 as u16) as u32;"); }
            Cwde => { w!(self, "eax = eax as u16 as i16 as i32 as u32;"); }
            Cwd => { w!(self, "edx = (edx & 0xffff0000) | ((eax as u16 as i16) >> 15) as u16 as u32;"); }
            Cdq => { w!(self, "edx = ((eax as i32) >> 31) as u32;"); }

            // ---- arithmetic ----
            Add | Adc | Sub | Sbb | Cmp | And | Or | Xor | Test => self.alu(bits)?,
            Inc | Dec => {
                if i.has_lock_prefix() {
                    let (a, d) = (address(i), if i.mnemonic() == Inc { "1" } else { "!0" });
                    w!(self, "{{ let a: u{bits} = xadd{bits}({a}, {d}); ");
                } else { self.begin_rmw(bits)?; }
                let (op, edge) = if i.mnemonic() == Inc { ("wrapping_add", format!("r == {}", sign(bits))) } else { ("wrapping_sub", format!("a == {}", sign(bits))) };
                w!(self, "let r = a.{op}(1); ");
                self.szp("r", bits);
                if self.need(OF) { w!(self, "of = {edge}; "); }
                if !i.has_lock_prefix() { let s = self.put(0, bits, "r")?; w!(self, "{s}"); }
                self.end()?;
            }
            Neg => {
                self.begin_rmw(bits)?;
                w!(self, "let r = 0u{bits}.wrapping_sub(a); ");
                self.szp("r", bits);
                if self.need(CF) { w!(self, "cf = a != 0; "); }
                if self.need(OF) { w!(self, "of = a == {}; ", sign(bits)); }
                let s = self.put(0, bits, "r")?;
                w!(self, "{s}");
                self.end()?;
            }
            Not => { self.begin_rmw(bits)?; let s = self.put(0, bits, "!a")?; w!(self, "{s}"); self.end()?; }
            Imul if i.op_count() > 1 => {
                let last = if i.op_count() == 3 { (self.get(1, bits)?, self.get(2, bits)?) } else { (self.get(0, bits)?, self.get(1, bits)?) };
                w!(self, "{{ let a: u{bits} = {}; let b: u{bits} = {}; ", last.0, last.1);
                if self.need(CF | OF) {
                    w!(self, "let o = (a as i{bits}).overflowing_mul(b as i{bits}).1; ");
                    if self.need(CF) { w!(self, "cf = o; "); }
                    if self.need(OF) { w!(self, "of = o; "); }
                }
                // The other flags are undefined; only code saving all of them asks.
                let s = self.put(0, bits, "a.wrapping_mul(b)")?;
                w!(self, "{s}");
                self.end()?;
            }
            Mul | Imul => {
                let signed = i.mnemonic() == Imul;
                let v = self.get(0, bits)?;
                let (n, dbl) = (if signed { "i" } else { "u" }, bits * 2);
                let acc = match bits { 32 => "eax", 16 => "(eax as u16)", _ => "(eax as u8)" };
                let widen = |x: &str| if signed { format!("{x} as i{bits} as i{dbl}") } else { format!("{x} as u{dbl}") };
                w!(self, "{{ let a: u{bits} = {acc}; let b: u{bits} = {v}; let p = ({}).wrapping_mul({}); ", widen("a"), widen("b"));
                if self.need(CF | OF) {
                    w!(self, "let o = p != p as {n}{bits} as {n}{dbl}; ");
                    if self.need(CF) { w!(self, "cf = o; "); }
                    if self.need(OF) { w!(self, "of = o; "); }
                }
                match bits {
                    32 => { w!(self, "eax = p as u32; edx = (p >> 32) as u32; "); }
                    16 => { w!(self, "eax = (eax & 0xffff0000) | (p as u32 & 0xffff); edx = (edx & 0xffff0000) | ((p >> 16) as u32 & 0xffff); "); }
                    _ => { w!(self, "eax = (eax & 0xffff0000) | (p as u16) as u32; "); }
                }
                self.end()?;
            }
            Div | Idiv => {
                let v = self.get(0, bits)?;
                let f = if i.mnemonic() == Div { "div" } else { "idiv" };
                match bits {
                    32 => { w!(self, "{{ let (q, r) = {f}32(edx, eax, {v}); eax = q; edx = r; }}"); }
                    16 => { w!(self, "{{ let (q, r) = {f}16((edx << 16) | (eax & 0xffff), {v}); eax = (eax & 0xffff0000) | q as u32; edx = (edx & 0xffff0000) | r as u32; }}"); }
                    _ => { w!(self, "{{ let (q, r) = {f}8(eax as u16, {v}); eax = (eax & 0xffff0000) | (r as u32) << 8 | q as u32; }}"); }
                }
            }
            Shl | Sal | Shr | Sar | Rol | Ror | Rcl | Rcr => self.shift(bits)?,
            Shld | Shrd => {
                if bits != 32 { return None; }
                let left = i.mnemonic() == Shld;
                self.begin_rmw(32)?;
                let (b, n) = (self.get(1, 32)?, self.get(2, 8)?);
                w!(self, "let b: u32 = {b}; let n = ({n}) as u32 & 31; if n != 0 {{ ");
                if left { w!(self, "let r = (a << n) | (b >> (32 - n)); "); } else { w!(self, "let r = (a >> n) | (b << (32 - n)); "); }
                if self.need(CF) { w!(self, "cf = {} & 1 != 0; ", if left { "(a >> (32 - n))" } else { "(a >> (n - 1))" }); }
                if self.need(OF) { w!(self, "of = (a ^ r) & 0x80000000 != 0; "); }
                self.szp("r", 32);
                let s = self.put(0, 32, "r")?;
                w!(self, "{s} }}");
                self.end()?;
            }
            Bt | Bts | Btr | Btc => {
                if self.need(ZF | SF | OF | PF) { return None; }
                if self.is_mem(0) && i.op1_kind() == OpKind::Register {
                    // The bit offset can reach memory outside the operand.
                    if bits != 32 || i.has_lock_prefix() { return None; }
                    w!(self, "{{ let n = {}; let ea = {}.wrapping_add((n as i32 >> 5 << 2) as u32); let a = r32(ea); let m = 1u32 << (n & 31); ", self.get(1, 32)?, address(i));
                    if self.need(CF) { w!(self, "cf = a & m != 0; "); }
                    self.out.push_str(match i.mnemonic() { Bts => "w32(ea, a | m); ", Btr => "w32(ea, a & !m); ", Btc => "w32(ea, a ^ m); ", _ => "" });
                    self.end()?;
                    return Some(());
                }
                self.begin_rmw(bits)?;
                let n = self.get(1, 8).filter(|_| i.op1_kind() != OpKind::Register).or_else(|| self.get(1, bits))?;
                w!(self, "let m = 1u{bits} << (({n}) as u32 & {}); ", bits - 1);
                if self.need(CF) { w!(self, "cf = a & m != 0; "); }
                let v = match i.mnemonic() { Bts => "a | m", Btr => "a & !m", Btc => "a ^ m", _ => "" };
                if !v.is_empty() { let s = self.put(0, bits, v)?; w!(self, "{s}"); }
                self.end()?;
            }
            Bsf | Bsr => {
                let v = self.get(1, bits)?;
                w!(self, "{{ let b: u{bits} = {v}; ");
                if self.need(ZF) { w!(self, "zf = b == 0; "); }
                if self.need(CF | SF | OF | PF) { return None; }
                let n = if i.mnemonic() == Bsf { "b.trailing_zeros()".to_string() } else { format!("({} - b.leading_zeros())", bits - 1) };
                let s = self.put(0, bits, &if bits == 32 { n } else { format!("{n} as u{bits}") })?;
                w!(self, "if b != 0 {{ {s} }} ");
                self.end()?;
            }
            Xadd => {
                let b = self.get(1, bits)?;
                w!(self, "{{ let b: u{bits} = {b}; ");
                if self.is_mem(0) {
                    if i.has_lock_prefix() { w!(self, "let a = xadd{bits}({}, b); ", address(i)); }
                    else { w!(self, "let ea = {}; let a = r{bits}(ea); w{bits}(ea, a.wrapping_add(b)); ", address(i)); }
                } else { let a = self.get(0, bits)?; w!(self, "let a: u{bits} = {a}; "); }
                w!(self, "let r = a.wrapping_add(b); ");
                self.add_flags(bits, "");
                let s = self.put(1, bits, "a")?;
                w!(self, "{s}");
                if !self.is_mem(0) { let s = self.put(0, bits, "r")?; w!(self, "{s}"); }
                self.end()?;
            }
            Cmpxchg => {
                let acc = match bits { 32 => Register::EAX, 16 => Register::AX, _ => Register::AL };
                let new = self.get(1, bits)?;
                w!(self, "{{ let a: u{bits} = {}; ", read_reg(acc));
                if self.is_mem(0) { w!(self, "let b = cas{bits}({}, a, {new}); ", address(i)); }
                else {
                    let (d, s) = (self.get(0, bits)?, self.put(0, bits, &new)?);
                    w!(self, "let b: u{bits} = {d}; if a == b {{ {s} }} ");
                }
                w!(self, "let r = a.wrapping_sub(b); ");
                self.sub_flags(bits, "");
                w!(self, "if a != b {{ {} }} ", write_reg(acc, "b"));
                self.end()?;
            }

            Xlatb => { let s = write_reg(Register::AL, &format!("r8(ebx.wrapping_add(eax & 0xff))")); w!(self, "{s}"); }

            Cmpxchg8b => {
                if self.need(CF | SF | OF | PF) { return None; }
                w!(self, "{{ let old = (edx as u64) << 32 | eax as u64; let v = cmpxchg64({}, old, (ecx as u64) << 32 | ebx as u64); ", address(i));
                if self.need(ZF) { w!(self, "zf = v == old; "); }
                w!(self, "if v != old {{ eax = v as u32; edx = (v >> 32) as u32; }} ");
                self.end()?;
            }

            // ---- flags ----
            Stc => { if self.need(CF) { w!(self, "cf = true;"); } }
            Clc => { if self.need(CF) { w!(self, "cf = false;"); } }
            Cmc => { if self.need(CF) { w!(self, "cf = !cf;"); } }
            Std => { w!(self, "c.df = true;"); }
            Cld => { w!(self, "c.df = false;"); }
            Lahf => { w!(self, "eax = (eax & 0xffff00ff) | (cf as u32 | 2 | (pf as u32) << 2 | (zf as u32) << 6 | (sf as u32) << 7) << 8;"); }
            Sahf => {
                for (f, n, b) in [(CF, "cf", 8), (PF, "pf", 10), (ZF, "zf", 14), (SF, "sf", 15)] {
                    if self.need(f) { w!(self, "{n} = eax >> {b} & 1 != 0; "); }
                }
            }
            Pushfd => { w!(self, "{{ let v = 0x202 | cf as u32 | (pf as u32) << 2 | (zf as u32) << 6 | (sf as u32) << 7 | (c.df as u32) << 10 | (of as u32) << 11 | c.id_flag; esp = esp.wrapping_sub(4); w32(esp, v); }}"); }
            Popfd => {
                w!(self, "{{ let v = {{ let v = r32(esp); esp = esp.wrapping_add(4); v }}; c.df = v >> 10 & 1 != 0; c.id_flag = v & 0x20_0000; ");
                for (f, n, b) in [(CF, "cf", 0), (PF, "pf", 2), (ZF, "zf", 6), (SF, "sf", 7), (OF, "of", 11)] {
                    if self.need(f) { w!(self, "{n} = v >> {b} & 1 != 0; "); }
                }
                self.end()?;
            }
            m if is_family(m, "Set") => {
                let c = condition(i)?;
                if self.is_mem(0) { let s = self.store(&address(i), 8, &format!("({c}) as u8"))?; w!(self, "{s}"); }
                else { let s = self.put(0, 8, &format!("({c}) as u8"))?; w!(self, "{s}"); }
            }
            m if is_family(m, "Cmov") => {
                let (c, v) = (condition(i)?, self.get(1, bits)?);
                let s = self.put(0, bits, "v")?;
                w!(self, "{{ let v = {v}; if {c} {{ {s} }} }}");
            }

            // ---- strings ----
            Movsb | Movsw | Stosb | Stosw | Stosd | Lodsb | Lodsw | Lodsd => self.string_move()?,
            Movsd if i.is_string_instruction() => self.string_move()?,
            Cmpsb | Cmpsw | Scasb | Scasw | Scasd => self.string_compare()?,
            Cmpsd if i.is_string_instruction() => self.string_compare()?,

            // ---- system ----
            Rdtsc => { w!(self, "{{ let t = rdtsc(); eax = t as u32; edx = (t >> 32) as u32; }}"); }
            Cpuid => { w!(self, "{{ let r = cpuid(eax, ecx); eax = r.0; ebx = r.1; ecx = r.2; edx = r.3; }}"); }
            Ldmxcsr => { w!(self, "ldmxcsr(r32({}));", address(i)); }
            Stmxcsr => { w!(self, "w32({}, stmxcsr());", address(i)); }

            _ if self.uses_vector() => self.vector()?,
            _ => self.fpu()?,
        }
        Some(())
    }

    fn add_flags(&mut self, bits: u32, carry: &str) {
        if self.need(CF) {
            if carry.is_empty() { w!(self, "cf = r < a; "); } else { w!(self, "cf = r < a || (k != 0 && r == a); "); }
        }
        if self.need(OF) { w!(self, "of = (a ^ r) & (b ^ r) & {} != 0; ", sign(bits)); }
        self.szp("r", bits);
    }
    fn sub_flags(&mut self, bits: u32, borrow: &str) {
        if self.need(CF) {
            if borrow.is_empty() { w!(self, "cf = a < b; "); } else { w!(self, "cf = a < b || (k != 0 && a == b); "); }
        }
        if self.need(OF) { w!(self, "of = (a ^ b) & (a ^ r) & {} != 0; ", sign(bits)); }
        self.szp("r", bits);
    }

    fn alu(&mut self, bits: u32) -> Option<()> {
        use Mnemonic::*;
        let i = self.i;
        let m = i.mnemonic();
        // `xor r, r` and `sub r, r` are how compilers write zero.
        let same = i.op0_kind() == OpKind::Register && i.op1_kind() == OpKind::Register && i.op0_register() == i.op1_register();
        if same && matches!(m, Xor | Sub) {
            let s = self.put(0, bits, "0")?;
            w!(self, "{s}");
            for (f, n, v) in [(CF, "cf", false), (OF, "of", false), (SF, "sf", false), (ZF, "zf", true), (PF, "pf", true)] {
                if self.need(f) { w!(self, " {n} = {v};"); }
            }
            return Some(());
        }
        let b = self.get(1, bits)?;
        let write = !matches!(m, Cmp | Test);
        if !write && self.live == 0 {
            // The read could fault, but the result is unused.
            return Some(());
        }
        if i.has_lock_prefix() {
            let f = match m { Add | Sub => "xadd", And => "and", Or => "or", Xor => "xor", _ => return None };
            let v = if m == Sub { "b.wrapping_neg()" } else { "b" };
            w!(self, "{{ let b: u{bits} = {b}; let a = {f}{bits}({}, {v}); ", address(i));
        } else {
            self.begin_rmw(bits)?;
            w!(self, "let b: u{bits} = {b}; ");
        }
        match m {
            Add => { w!(self, "let r = a.wrapping_add(b); "); self.add_flags(bits, ""); }
            Sub | Cmp => { w!(self, "let r = a.wrapping_sub(b); "); self.sub_flags(bits, ""); }
            Adc => { w!(self, "let k = cf as u{bits}; let r = a.wrapping_add(b).wrapping_add(k); "); self.add_flags(bits, "k"); }
            Sbb => { w!(self, "let k = cf as u{bits}; let r = a.wrapping_sub(b).wrapping_sub(k); "); self.sub_flags(bits, "k"); }
            _ => {
                w!(self, "let r = a {} b; ", match m { And | Test => "&", Or => "|", _ => "^" });
                if self.need(CF) { w!(self, "cf = false; "); }
                if self.need(OF) { w!(self, "of = false; "); }
                self.szp("r", bits);
            }
        }
        if write && !i.has_lock_prefix() {
            let s = self.put(0, bits, "r")?;
            w!(self, "{s}");
        }
        self.end()
    }

    fn shift(&mut self, bits: u32) -> Option<()> {
        use Mnemonic::*;
        let m = self.i.mnemonic();
        let n = self.get(1, 8)?;
        let fixed = (self.i.op1_kind() != OpKind::Register).then(|| self.i.immediate(1) as u32 & 31);
        if fixed == Some(0) { return Some(()); }
        self.begin_rmw(bits)?;
        w!(self, "let n = ({n}) as u32 & 31; ");
        if fixed.is_none() { w!(self, "if n != 0 {{ "); }
        let (top, last) = (sign(bits), bits - 1);
        match m {
            Shl | Sal => {
                w!(self, "let x = (a as u64) << n; let r = x as u{bits}; ");
                if self.need(CF | OF) { w!(self, "let k = x >> {bits} & 1 != 0; "); }
                if self.need(CF) { w!(self, "cf = k; "); }
                if self.need(OF) { w!(self, "of = (r & {top} != 0) != k; "); }
                self.szp("r", bits);
            }
            Shr => {
                w!(self, "let r = ((a as u64) >> n) as u{bits}; ");
                if self.need(CF) { w!(self, "cf = (a as u64) >> (n - 1) & 1 != 0; "); }
                if self.need(OF) { w!(self, "of = a & {top} != 0; "); }
                self.szp("r", bits);
            }
            Sar => {
                w!(self, "let r = ((a as i{bits} as i64) >> n) as u{bits}; ");
                if self.need(CF) { w!(self, "cf = (a as i{bits} as i64) >> (n - 1) & 1 != 0; "); }
                if self.need(OF) { w!(self, "of = false; "); }
                self.szp("r", bits);
            }
            Rol => {
                w!(self, "let r = a.rotate_left(n); ");
                if self.need(CF) { w!(self, "cf = r & 1 != 0; "); }
                if self.need(OF) { w!(self, "of = (r >> {last} & 1 != 0) != (r & 1 != 0); "); }
            }
            Ror => {
                w!(self, "let r = a.rotate_right(n); ");
                if self.need(CF) { w!(self, "cf = r >> {last} & 1 != 0; "); }
                if self.need(OF) { w!(self, "of = (r >> {last} & 1) != (r >> {} & 1); ", last - 1); }
            }
            _ => {
                w!(self, "let (r, k) = {}{bits}(a, n, cf); ", if m == Rcl { "rcl" } else { "rcr" });
                if self.need(OF) {
                    if m == Rcl { w!(self, "of = (r & {top} != 0) != k; "); } else { w!(self, "of = (r >> {last} & 1) != (r >> {} & 1); ", last - 1); }
                }
                if self.need(CF) { w!(self, "cf = k; "); } else { w!(self, "let _ = k; "); }
            }
        }
        if matches!(m, Rol | Ror | Rcl | Rcr) && self.need(ZF | SF | PF) && !flags::may_keep_flags(self.i) {
            // Rotates leave these alone; liveness already routes them around.
        }
        let s = self.put(0, bits, "r")?;
        w!(self, "{s} ");
        if fixed.is_none() { w!(self, "}} "); }
        self.end()
    }

    fn string_move(&mut self) -> Option<()> {
        use Mnemonic::*;
        let i = self.i;
        if i.segment_prefix() != Register::None { return None; }
        let rep = i.has_rep_prefix() || i.has_repne_prefix();
        let (name, bits) = match i.mnemonic() {
            Movsb => ("movsb", 8), Movsw => ("movsw", 16), Movsd => ("movsd", 32),
            Stosb => ("stosb", 8), Stosw => ("stosw", 16), Stosd => ("stosd", 32),
            Lodsb => ("", 8), Lodsw => ("", 16), _ => ("", 32),
        };
        if name.is_empty() {
            if rep { return None; }
            let r = match bits { 8 => Register::AL, 16 => Register::AX, _ => Register::EAX };
            let s = write_reg(r, "v");
            w!(self, "{{ let v = r{bits}(esi); {s} esi = if c.df {{ esi.wrapping_sub({0}) }} else {{ esi.wrapping_add({0}) }}; }}", bits / 8);
        } else if rep {
            if name.starts_with('m') { w!(self, "{{ let (s, d) = {name}(esi, edi, ecx, c.df); esi = s; edi = d; ecx = 0; }}"); }
            else { w!(self, "edi = {name}(edi, eax, ecx, c.df); ecx = 0;"); }
        } else if name.starts_with('m') {
            w!(self, "{{ let (s, d) = {name}1(esi, edi, c.df); esi = s; edi = d; }}");
        } else {
            w!(self, "edi = {name}1(edi, eax, c.df);");
        }
        Some(())
    }

    fn string_compare(&mut self) -> Option<()> {
        use Mnemonic::*;
        let i = self.i;
        if i.segment_prefix() != Register::None { return None; }
        let (name, bits) = match i.mnemonic() {
            Cmpsb => ("cmpsb", 8), Cmpsw => ("cmpsw", 16), Cmpsd => ("cmpsd", 32),
            Scasb => ("scasb", 8), Scasw => ("scasw", 16), _ => ("scasd", 32),
        };
        let rep = if i.has_repne_prefix() { "Some(false)" } else if i.has_rep_prefix() { "Some(true)" } else { "None" };
        if name.starts_with('s') { w!(self, "{{ let (d, n, last) = {name}(edi, ecx, eax, c.df, {rep}); edi = d; ecx = n; "); }
        else { w!(self, "{{ let (s, d, n, last) = {name}(esi, edi, ecx, c.df, {rep}); esi = s; edi = d; ecx = n; "); }
        if self.live != 0 {
            w!(self, "if let Some((a, b)) = last {{ let r = a.wrapping_sub(b); ");
            self.sub_flags(bits, "");
            w!(self, "}} ");
        }
        self.end()
    }

    // ---- MMX and SSE ----
    fn uses_vector(&self) -> bool {
        if matches!(self.i.mnemonic(), Mnemonic::Cvttss2si | Mnemonic::Cvtss2si | Mnemonic::Cvttsd2si | Mnemonic::Cvtsd2si) { return true; }
        (0..self.i.op_count()).any(|o| {
            let r = self.i.op_register(o);
            self.i.op_kind(o) == OpKind::Register && (r.is_xmm() || r.is_mm())
        })
    }
    fn xmm(&self, op: u32) -> String {
        format!("x{}", self.i.op_register(op).number())
    }
    fn is_xmm(&self, op: u32) -> bool {
        self.i.op_kind(op) == OpKind::Register && self.i.op_register(op).is_xmm()
    }
    fn is_mm(&self, op: u32) -> bool {
        self.i.op_kind(op) == OpKind::Register && self.i.op_register(op).is_mm()
    }
    /// Vector source: a register, or memory zero-extended to a register.
    fn vsrc(&self, op: u32) -> Option<String> {
        if self.is_xmm(op) { return Some(self.xmm(op)); }
        if !self.is_mem(op) || self.i.memory_segment() == Register::FS { return None; }
        let a = address(self.i);
        Some(match self.bits(op) {
            32 => format!("sse::load32({a})"),
            64 => format!("sse::load64({a})"),
            128 => format!("r128({a})"),
            _ => return None,
        })
    }
    /// 64-bit source for MMX forms.
    fn msrc(&self, op: u32) -> Option<String> {
        if self.is_mm(op) { Some(format!("m{}", self.i.op_register(op).number())) }
        else if self.is_mem(op) { Some(format!("sse::load64({})", address(self.i))) }
        else { None }
    }

    fn vector(&mut self) -> Option<()> {
        use Mnemonic::*;
        let i = self.i;
        let m = i.mnemonic();
        let name = format!("{m:?}").to_lowercase();
        let a = address(i);
        match m {
            Movaps | Movups | Movapd | Movupd | Movdqa | Movdqu | Movntps | Movntpd | Movntdq | Lddqu => {
                if self.is_mem(0) { w!(self, "w128({a}, {});", self.xmm(1)); }
                else { let s = self.vsrc(1)?; w!(self, "{} = {s};", self.xmm(0)); }
            }
            Movss | Movsd => {
                let bits = if m == Movss { 32 } else { 64 };
                if self.is_mem(0) { w!(self, "sse::store{bits}({a}, {});", self.xmm(1)); }
                else if self.is_mem(1) { let s = self.vsrc(1)?; w!(self, "{} = {s};", self.xmm(0)); }
                else { w!(self, "{0} = sse::{name}({0}, {1});", self.xmm(0), self.xmm(1)); }
            }
            Movlps | Movlpd | Movhps | Movhpd => {
                let high = matches!(m, Movhps | Movhpd);
                if self.is_mem(0) { w!(self, "w64({a}, sse::{}({}));", if high { "high64" } else { "get64" }, self.xmm(1)); }
                else { w!(self, "{0} = sse::{1}({0}, r64({a}));", self.xmm(0), if high { "with_high64" } else { "with_low64" }); }
            }
            Movd => {
                if self.is_xmm(0) { let s = self.get(1, 32)?; w!(self, "{} = sse::low32({s});", self.xmm(0)); }
                else if self.is_mm(0) { let s = self.get(1, 32)?; w!(self, "m{} = sse::low32({s});", i.op0_register().number()); }
                else {
                    let v = if self.is_xmm(1) { format!("sse::get32({})", self.xmm(1)) } else { format!("sse::get32(m{})", i.op1_register().number()) };
                    if self.is_mem(0) { w!(self, "w32({a}, {v});"); } else { let s = self.put(0, 32, &v)?; w!(self, "{s}"); }
                }
            }
            Movq | Movntq => {
                if self.is_xmm(1) && self.is_mem(0) { w!(self, "sse::store64({a}, {});", self.xmm(1)); return Some(()); }
                if self.is_xmm(0) && self.is_mem(1) { w!(self, "{} = sse::load64({a});", self.xmm(0)); return Some(()); }
                let v = if self.is_xmm(1) { format!("sse::movq({})", self.xmm(1)) } else { self.msrc(1)? };
                if self.is_mem(0) { w!(self, "sse::store64({a}, {v});"); }
                else if self.is_xmm(0) { w!(self, "{} = sse::movq({v});", self.xmm(0)); }
                else { w!(self, "m{} = {v};", i.op0_register().number()); }
            }
            Movmskps | Movmskpd => { let s = self.put(0, 32, &format!("sse::{name}({})", self.xmm(1)))?; w!(self, "{s}"); }
            Pmovmskb => {
                let v = if self.is_xmm(1) { format!("sse::pmovmskb({})", self.xmm(1)) } else { format!("mmx::pmovmskb({})", self.msrc(1)?) };
                let s = self.put(0, 32, &v)?;
                w!(self, "{s}");
            }
            Comiss | Ucomiss | Comisd | Ucomisd => {
                if self.live == 0 { return Some(()); }
                let f = if matches!(m, Comiss | Ucomiss) { "f32_of" } else { "f64_of" };
                let b = self.vsrc(1)?;
                w!(self, "{{ let (z, p, k) = sse::compare(sse::{f}({}) as f64, sse::{f}({b}) as f64); ", self.xmm(0));
                self.compare_flags();
                self.end()?;
            }
            Cvtsi2ss | Cvtsi2sd => { let v = self.get(1, 32)?; w!(self, "{0} = sse::{name}({0}, {v});", self.xmm(0)); }
            Cvttss2si | Cvtss2si | Cvttsd2si | Cvtsd2si => {
                let v = self.vsrc(1)?;
                let s = self.put(0, 32, &format!("sse::{name}({v})"))?;
                w!(self, "{s}");
            }
            Cvtpi2ps => { let v = self.msrc(1)?; w!(self, "{0} = sse::cvtpi2ps({0}, {v});", self.xmm(0)); }
            Cvtps2pi | Cvttps2pi => { let v = self.vsrc(1)?; w!(self, "m{} = sse::{name}({v});", i.op0_register().number()); }
            Pextrw => {
                let n = i.immediate8();
                let v = if self.is_xmm(1) { format!("sse::pextrw::<{}>({})", n & 7, self.xmm(1)) } else { format!("sse::pextrw::<{}>({})", n & 3, self.msrc(1)?) };
                let s = self.put(0, 32, &v)?;
                w!(self, "{s}");
            }
            Pinsrw => {
                let v = if self.is_mem(1) { format!("r16({a}) as u32") } else { read_reg(i.op1_register().full_register32()) };
                let n = i.immediate8();
                if self.is_xmm(0) { w!(self, "{0} = sse::pinsrw::<{1}>({0}, {v});", self.xmm(0), n & 7); }
                else { let r = i.op0_register().number(); w!(self, "m{r} = sse::pinsrw::<{}>(m{r}, {v});", n & 3); }
            }
            Shufps | Shufpd | Pshufd | Pshuflw | Pshufhw | Cmpps | Cmpss | Cmppd | Cmpsd => {
                let b = self.vsrc(1)?;
                let n = i.immediate8() & match m { Shufpd => 3, Cmpps | Cmpss | Cmppd | Cmpsd => 7, _ => 255 };
                w!(self, "{0} = sse::{name}::<{n}>({0}, {b});", self.xmm(0));
            }
            Pshufw => { let b = self.msrc(1)?; w!(self, "m{} = mmx::pshufw::<{}>({b});", i.op0_register().number(), i.immediate8()); }
            Psrldq | Pslldq => { w!(self, "{0} = sse::{name}::<{1}>({0});", self.xmm(0), i.immediate8()); }
            _ => {
                if !KNOWN.contains(&name.as_str()) || i.op_count() != 2 { return None; }
                // Shift counts may be immediates.
                let count = (i.op1_kind() == OpKind::Immediate8).then(|| i.immediate8());
                if self.is_xmm(0) {
                    let b = match count { Some(n) => format!("sse::low64({n})"), None => self.vsrc(1)? };
                    w!(self, "{0} = sse::{name}({0}, {b});", self.xmm(0));
                } else {
                    if MMX_MISSING.contains(&name.as_str()) { return None; }
                    let b = match count { Some(n) => format!("sse::low64({n})"), None => self.msrc(1)? };
                    let r = i.op0_register().number();
                    let from = if MMX_OWN.contains(&name.as_str()) { "mmx" } else { "sse" };
                    w!(self, "m{r} = {from}::{name}(m{r}, {b});");
                }
            }
        }
        Some(())
    }

    fn compare_flags(&mut self) {
        for (f, n, v) in [(ZF, "zf", "z"), (PF, "pf", "p"), (CF, "cf", "k"), (OF, "of", "false"), (SF, "sf", "false")] {
            if self.need(f) { w!(self, "{n} = {v}; "); }
        }
        w!(self, "let _ = (z, p, k); ");
    }

    // ---- x87 ----
    fn st_index(&self, op: u32) -> Option<u32> {
        let r = self.i.op_register(op);
        (self.i.op_kind(op) == OpKind::Register && r.is_st()).then(|| r.number() as u32)
    }
    /// Suffix of the runtime function for the memory operand's type.
    fn fmem(&self) -> Option<&'static str> {
        use iced_x86::MemorySize::*;
        if self.i.memory_segment() == Register::FS { return None; }
        Some(match self.i.memory_size() {
            Float32 => "m32", Float64 => "m64", Float80 => "m80",
            Int16 => "i16", Int32 => "i32", Int64 => "i64",
            _ => return None,
        })
    }

    fn fpu(&mut self) -> Option<()> {
        use Mnemonic::*;
        let i = self.i;
        let a = address(i);
        let mem = i.op_count() > 0 && self.is_mem(0);
        let name = format!("{:?}", i.mnemonic()).to_lowercase();
        match i.mnemonic() {
            Fld | Fild if mem => {
                let f = match self.fmem()? { "m32" => "fld32", "m64" => "fld64", "m80" => "fld80", "i16" => "fild16", "i32" => "fild32", _ => "fild64" };
                w!(self, "c.{f}({a});");
            }
            Fld => { let n = self.st_index(0).or_else(|| self.st_index(1))?; w!(self, "c.fdup({n});"); }
            Fst | Fstp | Fist | Fistp | Fisttp if mem => {
                let chop = i.mnemonic() == Fisttp;
                let f = match self.fmem()? { "m32" => "fst32", "m64" => "fst64", "m80" => "fst80", "i16" => if chop { "fistt16" } else { "fist16" }, "i32" => if chop { "fistt32" } else { "fist32" }, _ => if chop { "fistt64" } else { "fist64" } };
                w!(self, "c.{f}({a});");
                if name.ends_with('p') { w!(self, " c.fpop();"); }
            }
            Fst | Fstp => {
                let n = self.st_index(0)?;
                if n != 0 { w!(self, "c.fst_st({n});"); }
                if i.mnemonic() == Fstp { w!(self, " c.fpop();"); }
            }
            Fxch => { let n = self.st_index(1).or_else(|| self.st_index(0))?; w!(self, "c.fxch({n});"); }
            Fld1 | Fldz | Fldpi | Fldl2e | Fldl2t | Fldlg2 | Fldln2 | Fchs | Fabs | Fsqrt | Frndint | Fsin | Fcos | Fsincos | Fptan | Fpatan
            | F2xm1 | Fyl2x | Fyl2xp1 | Fscale | Fprem | Fprem1 | Fxtract | Fxam | Ftst | Fdecstp => { w!(self, "c.{name}();"); }
            Fincstp => { w!(self, "c.fpop();"); }
            Fadd | Fsub | Fsubr | Fmul | Fdiv | Fdivr | Fiadd | Fisub | Fisubr | Fimul | Fidiv | Fidivr | Faddp | Fsubp | Fsubrp | Fmulp | Fdivp | Fdivrp => {
                let pop = name.ends_with('p');
                let core = name.trim_start_matches('f').trim_start_matches('i').trim_end_matches('p');
                if mem { let t = self.fmem()?; w!(self, "c.f{core}_{t}({a});"); }
                else { let (d, s) = (self.st_index(0)?, self.st_index(1)?); w!(self, "c.f{core}({d}, {s});"); }
                if pop { w!(self, " c.fpop();"); }
            }
            Fcom | Fcomp | Fucom | Fucomp | Ficom | Ficomp => {
                if mem { let t = self.fmem()?; w!(self, "c.fcom_{t}({a});"); }
                else {
                    let n = self.st_index(1).or_else(|| self.st_index(0))?;
                    w!(self, "c.{}({n});", if name.starts_with("fu") { "fucom" } else { "fcom" });
                }
                if name.ends_with('p') { w!(self, " c.fpop();"); }
            }
            Fcompp | Fucompp => { w!(self, "c.{}(1); c.fpop(); c.fpop();", if name.starts_with("fu") { "fucom" } else { "fcom" }); }
            Fcomi | Fcomip | Fucomi | Fucomip => {
                let n = self.st_index(1)?;
                if self.live != 0 {
                    w!(self, "{{ let (z, p, k) = c.{}({n}); ", if name.starts_with("fu") { "fucomi" } else { "fcomi" });
                    self.compare_flags();
                    self.end()?;
                }
                if name.ends_with('p') { w!(self, " c.fpop();"); }
            }
            Fnstsw | Fstsw => {
                if mem { w!(self, "w16({a}, c.fsw());"); } else { w!(self, "{{ let v = c.fsw(); set16(&mut eax, v); }}"); }
            }
            Fnstcw | Fstcw => { w!(self, "w16({a}, c.fcw());"); }
            Fldcw => { w!(self, "{{ let v = r16({a}); c.set_fcw(v); }}"); }
            Fninit | Finit => { w!(self, "c.fninit();"); }
            Fnclex | Fclex => { w!(self, "c.fnclex();"); }
            Fnstenv | Fstenv if i.memory_size() == iced_x86::MemorySize::FpuEnv28 => { w!(self, "c.fnstenv({a});"); }
            Fldenv if i.memory_size() == iced_x86::MemorySize::FpuEnv28 => { w!(self, "c.fldenv({a});"); }
            Fnsave | Fsave if i.memory_size() == iced_x86::MemorySize::FpuState108 => { w!(self, "c.fnsave({a});"); }
            Frstor if i.memory_size() == iced_x86::MemorySize::FpuState108 => { w!(self, "c.frstor({a});"); }
            // Frees a register the code is done with; only the tags change.
            Ffree => {}
            _ => return None,
        }
        Some(())
    }
}

/// Two-operand vector instructions with a function of the same name.
const KNOWN: &[&str] = &[
    "addps", "subps", "mulps", "divps", "minps", "maxps", "andps", "andnps", "orps", "xorps", "unpcklps", "unpckhps",
    "addss", "subss", "mulss", "divss", "minss", "maxss", "movhlps", "movlhps",
    "addpd", "subpd", "mulpd", "divpd", "minpd", "maxpd", "andpd", "andnpd", "orpd", "xorpd", "unpcklpd", "unpckhpd",
    "addsd", "subsd", "mulsd", "divsd", "minsd", "maxsd",
    "paddsb", "paddsw", "paddusb", "paddusw", "psubsb", "psubsw", "psubusb", "psubusw", "pavgb", "pavgw", "psadbw", "pmulhuw",
    "paddb", "paddw", "paddd", "paddq", "psubb", "psubw", "psubd", "psubq", "pand", "pandn", "por", "pxor",
    "pcmpeqb", "pcmpeqw", "pcmpeqd", "pcmpgtb", "pcmpgtw", "pcmpgtd",
    "punpcklbw", "punpcklwd", "punpckldq", "punpcklqdq", "punpckhbw", "punpckhwd", "punpckhdq", "punpckhqdq",
    "packsswb", "packssdw", "packuswb", "pmullw", "pmulhw", "pmuludq", "pmaddwd", "pmaxsw", "pminsw", "pmaxub", "pminub",
    "psllw", "pslld", "psllq", "psrlw", "psrld", "psrlq", "psraw", "psrad",
    "sqrtps", "rsqrtps", "rcpps", "sqrtpd", "sqrtss", "rsqrtss", "rcpss", "sqrtsd",
    "cvtss2sd", "cvtsd2ss", "cvtps2pd", "cvtpd2ps", "cvtdq2ps", "cvtdq2pd", "cvtps2dq", "cvttps2dq",
];
const MMX_MISSING: &[&str] = &["punpcklqdq", "punpckhqdq"];
/// Those whose MMX form is not the low half of the SSE2 one.
const MMX_OWN: &[&str] = &["punpckhbw", "punpckhwd", "punpckhdq", "packsswb", "packssdw", "packuswb"];

/// The Rust condition for a jcc, setcc, cmovcc or loop instruction.
pub fn condition(i: &Instruction) -> Option<String> {
    use iced_x86::ConditionCode::{a, ae, b, be, e, g, ge, l, le, ne, no, np, ns, o, p, s};
    Some(match i.condition_code() {
        o => "of", no => "!of", b => "cf", ae => "!cf", e => "zf", ne => "!zf",
        be => "cf || zf", a => "!(cf || zf)", s => "sf", ns => "!sf", p => "pf", np => "!pf",
        l => "sf != of", ge => "sf == of", le => "zf || sf != of", g => "!(zf || sf != of)",
        _ => return None,
    }.to_string())
}

/// Condition for the instruction ending a block, including `jecxz` and `loop`.
/// The first string runs before the test.
pub fn branch(i: &Instruction) -> Option<(String, String)> {
    if i.is_jcc_short_or_near() {
        return Some((String::new(), condition(i)?));
    }
    let dec = "ecx = ecx.wrapping_sub(1);".to_string();
    match i.mnemonic() {
        Mnemonic::Jecxz => Some((String::new(), "ecx == 0".into())),
        Mnemonic::Loop => Some((dec, "ecx != 0".into())),
        Mnemonic::Loope => Some((dec, "ecx != 0 && zf".into())),
        Mnemonic::Loopne => Some((dec, "ecx != 0 && !zf".into())),
        _ => None,
    }
}

fn is_family(m: Mnemonic, prefix: &str) -> bool {
    format!("{m:?}").starts_with(prefix)
}
