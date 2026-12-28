//! What the port needs from a file of the game, as text: the recompiler writes
//! it, the game and the launcher read it. It holds no byte of the file itself,
//! only places, sizes and checksums.
//!
//! The program's code is not needed, as it was translated; the port also brings
//! the few tables that lie between the code and that the translation looks up.
//! So only the data is compared. Left out of it is what only Windows reads when
//! it loads a program: the lists of imports and exports, notes for debuggers and
//! the table of exception handlers. Whoever packs a program writes those anew.

use crate::{Error, Export, Head, Image, Import, Result, Section, Symbol, err, u32_at};
use std::collections::BTreeMap;
use std::fmt::{self, Write};

pub const PAGE: usize = 0x1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// Compared, page by page.
    Data,
    /// Kept for crash reports, which look for calls in it.
    Code,
    /// Icons and texts, or places to correct if Windows moves the file.
    Free,
}

#[derive(Debug, Clone, Default)]
pub struct Needs {
    pub file: String,
    pub base: u32,
    pub size: u32,
    /// Where a library's start function is.
    pub entry: u32,
    /// Build time and length of the file the port was made from, and a checksum
    /// of its code. Another copy may differ in all three.
    pub time: u32,
    pub length: u32,
    pub code: u64,
    pub sections: Vec<(Use, Section)>,
    /// Places in the data that do not count, with their sizes. They are zero in the game.
    pub free: Vec<(u32, u32)>,
    /// Checksums of the data's pages, by address. All others hold only zeros.
    pub pages: BTreeMap<u32, u64>,
    pub imports: Vec<Import>,
    pub exports: Vec<Export>,
}

/// FNV-1a. One changed byte always changes it; it is not meant to withstand anybody.
pub fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

/// Places and sizes in order, with those that touch as one. The gap between two
/// may hold zeros: names begin at even places.
fn joined(mut list: Vec<(u32, u32)>, zeros: impl Fn(u32, u32) -> bool) -> Vec<(u32, u32)> {
    list.sort_unstable();
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (at, n) in list {
        match out.last_mut() {
            Some(l) if at <= l.0 + l.1 || at - (l.0 + l.1) < 4 && zeros(l.0 + l.1, at) => l.1 = l.1.max(at + n - l.0),
            _ => out.push((at, n)),
        }
    }
    out
}

impl Needs {
    /// Works them out from the file that is translated.
    pub fn of(name: &str, file: &[u8]) -> Result<Needs> {
        let (head, image) = (Head::read(file)?, Image::parse(file)?);
        if head.sections.iter().any(|s| s.rva.checked_add(s.size()).is_none_or(|end| end > head.image_size)) { return err("a section outside the image"); }
        let sections = head.sections.iter().map(|s| (match s {
            s if s.executable() => Use::Code,
            s if s.rva == head.directories[2].0 || s.rva == head.directories[5].0 => Use::Free,
            _ => Use::Data,
        }, s.clone())).collect();
        let mut n = Needs {
            file: name.into(), base: head.base, size: head.image_size, entry: head.entry_va, time: head.timestamp, length: file.len() as u32,
            sections, imports: image.imports.clone(), exports: image.exports.clone(), ..Default::default()
        };
        let in_data = |r: &(u32, u32)| n.data().any(|s| s.0 <= r.0 && r.0 as u64 + r.1 as u64 <= s.0 as u64 + s.1 as u64);
        n.free = joined(only_for_windows(&head, &image)?.into_iter().filter(in_data).collect(), |a, b| image.bytes(a, (b - a) as usize).is_some_and(|g| g.iter().all(|&b| b == 0)));
        let mapped = n.blanked(&image.mapped);
        n.code = n.code_sum(&image.mapped);
        n.pages = n.pages_of(&mapped).filter(|p| p.1.iter().any(|&b| b != 0)).map(|(at, p)| (at, sum(p))).collect();
        Ok(n)
    }

    /// Places and sizes of the sections that are compared.
    pub fn data(&self) -> impl Iterator<Item = (u32, u32)> {
        self.sections.iter().filter(|s| s.0 == Use::Data).map(|(_, s)| (self.base + s.rva, s.size()))
    }
    fn code_sum(&self, mapped: &[u8]) -> u64 {
        self.sections.iter().filter(|s| s.0 == Use::Code).fold(0, |h, (_, s)| h ^ sum(&mapped[s.rva as usize..][..s.size() as usize]))
    }
    /// Whether the code is that of the file the port was made from.
    pub fn same_code(&self, mapped: &[u8]) -> bool { self.code_sum(mapped) == self.code }
    /// The memory without what does not count.
    pub fn blanked(&self, mapped: &[u8]) -> Vec<u8> {
        let mut m = mapped.to_vec();
        for &(at, size) in &self.free { m[(at - self.base) as usize..][..size as usize].fill(0); }
        m
    }
    /// The pages of all data, by address.
    pub fn pages_of<'a>(&self, mapped: &'a [u8]) -> impl Iterator<Item = (u32, &'a [u8])> {
        let base = self.base;
        self.data().flat_map(move |(at, size)| mapped[(at - base) as usize..][..size as usize].chunks(PAGE).enumerate().map(move |(i, p)| (at + (i * PAGE) as u32, p)))
    }

    pub fn read(text: &str) -> Result<Needs> {
        let mut n = Needs::default();
        for line in text.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
            n.line(line).map_err(|e| Error(format!("{e} in the line {line:?}")))?;
        }
        // Everything that uses these numbers relies on this.
        let inside = |at: u32, size: u32| at >= n.base && size <= n.size && at - n.base <= n.size - size;
        let fine = n.size <= crate::MAX_IMAGE && n.base.checked_add(n.size).is_some()
            && n.sections.iter().all(|(_, s)| s.rva <= n.size && s.size() <= n.size - s.rva && s.rva >= PAGE as u32)
            && n.free.iter().all(|r| inside(r.0, r.1))
            && n.imports.iter().all(|i| inside(i.iat_va, 4));
        if n.sections.is_empty() || !fine { return err(format!("the list for {:?} makes no sense", n.file)); }
        Ok(n)
    }
    fn line(&mut self, line: &str) -> std::result::Result<(), String> {
        let mut w = line.split(' ');
        let mut word = || w.next().ok_or("something is missing");
        let hex = |s: &str| u32::from_str_radix(s, 16).map_err(|e| e.to_string());
        let long = |s: &str| u64::from_str_radix(s, 16).map_err(|e| e.to_string());
        match word()? {
            "file" => self.file = line[5..].into(),
            "base" => self.base = hex(word()?)?,
            "size" => self.size = hex(word()?)?,
            "entry" => self.entry = hex(word()?)?,
            "time" => self.time = hex(word()?)?,
            "length" => self.length = hex(word()?)?,
            "code" => self.code = long(word()?)?,
            "section" => {
                let kind = match word()? { "data" => Use::Data, "code" => Use::Code, "free" => Use::Free, k => return Err(format!("{k:?} is unknown")) };
                let rva = hex(word()?)?.checked_sub(self.base).ok_or("a place before the file")?;
                let (virtual_size, characteristics) = (hex(word()?)?, hex(word()?)?);
                self.sections.push((kind, Section { name: word().unwrap_or_default().into(), rva, virtual_size, raw_offset: 0, raw_size: 0, characteristics }));
            }
            "free" => self.free.push((hex(word()?)?, hex(word()?)?)),
            "pages" => {
                let at = hex(word()?)?;
                for (i, s) in w.enumerate() { self.pages.insert(at.wrapping_add((i * PAGE) as u32), long(s)?); }
            }
            "import" => {
                let (dll, at) = (word()?, hex(word()?)?);
                for (i, s) in w.enumerate() {
                    let symbol = match s.strip_prefix('#') { Some(o) => Symbol::Ordinal(o.parse().map_err(|_| "no number")?), None => Symbol::Name(s.into()) };
                    self.imports.push(Import { dll: dll.into(), symbol, iat_va: at.wrapping_add(i as u32 * 4) });
                }
            }
            "export" => self.exports.push(Export { va: hex(word()?)?, ordinal: word()?.parse().map_err(|_| "no number")?, name: w.next().map(str::to_string) }),
            k => return Err(format!("{k:?} is unknown")),
        }
        Ok(())
    }
}

impl fmt::Display for Needs {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "# Written by the recompiler: what the port needs from {}. See needs.rs.", self.file)?;
        writeln!(f, "file {}\nbase {:x}\nsize {:x}\nentry {:x}\ntime {:x}\nlength {:x}\ncode {:016x}", self.file, self.base, self.size, self.entry, self.time, self.length, self.code)?;
        for (kind, s) in &self.sections {
            writeln!(f, "section {} {:x} {:x} {:x} {}", format!("{kind:?}").to_lowercase(), self.base + s.rva, s.size(), s.characteristics, s.name)?;
        }
        for (at, size) in &self.free { writeln!(f, "free {at:x} {size:x}")?; }
        // Neighbours share a line.
        let mut lines: Vec<(u32, String, usize)> = Vec::new();
        for (&at, sum) in &self.pages {
            match lines.last_mut() {
                Some((from, text, n)) if *n < 8 && *from + (*n * PAGE) as u32 == at => { write!(text, " {sum:016x}")?; *n += 1; }
                _ => lines.push((at, format!("pages {at:x} {sum:016x}"), 1)),
            }
        }
        let mut last: Option<(&str, u32)> = None;
        for i in &self.imports {
            let same = last == Some((&i.dll, i.iat_va.wrapping_sub(4)));
            last = Some((&i.dll, i.iat_va));
            match lines.last_mut() {
                Some((_, text, _)) if same => write!(text, " {}", i.symbol)?,
                _ => lines.push((0, format!("import {} {:x} {}", i.dll, i.iat_va, i.symbol), 0)),
            }
        }
        for (_, text, _) in lines { writeln!(f, "{text}")?; }
        for e in &self.exports { writeln!(f, "export {:x} {}{}", e.va, e.ordinal, e.name.as_ref().map_or(String::new(), |n| format!(" {n}")))?; }
        Ok(())
    }
}

/// Places that only Windows reads, when it loads a program.
fn only_for_windows(head: &Head, image: &Image) -> Result<Vec<(u32, u32)>> {
    let (m, base) = (&image.mapped, image.base);
    let dir = |i: usize| Some(head.directories[i]).filter(|d| d.0 != 0 && d.1 != 0);
    // The linker writes a program's list of exports, names included, in one piece.
    let mut out: Vec<(u32, u32)> = [0, 12].into_iter().filter_map(dir).collect();
    let text = |rva: u32| -> Result<u32> { Ok(crate::cstr_at(m, rva as usize)?.len() as u32 + 1) };
    if let Some((at, _)) = dir(1) {
        for d in (at..).step_by(20).take(1000) {
            out.push((d, 20));
            let (lookup, name, slots) = (u32_at(m, d as usize)?, u32_at(m, d as usize + 12)?, u32_at(m, d as usize + 16)?);
            if name == 0 || slots == 0 { break; }
            let table = if lookup != 0 { lookup } else { slots };
            out.push((name, text(name)?));
            for i in (0..).step_by(4).take(10_000) {
                let v = u32_at(m, (table + i) as usize)?;
                // The first are filled in at run time.
                out.extend([(slots + i, 4), (table + i, 4)]);
                if v == 0 { break; }
                if v >> 31 == 0 { out.push((v, 2 + text(v + 2)?)); }
            }
        }
    }
    if let Some((at, size)) = dir(6) {
        out.push((at, size));
        out.extend(notes(m, at, size));
    }
    // Its own first number is its true size.
    if let Some((at, size)) = dir(10) { out.push((at, size.max(u32_at(m, at as usize)?.min(0x100)))); }
    Ok(out.into_iter().filter(|r| r.0.checked_add(r.1).is_some()).map(|(at, n)| (base.wrapping_add(at), n)).collect())
}

/// Where the notes for debuggers lie that a list of them names.
pub fn notes(mapped: &[u8], at: u32, size: u32) -> Vec<(u32, u32)> {
    (0..(size / 28).min(16)).filter_map(|i| {
        let o = (at + i * 28) as usize;
        let (size, rva) = (u32_at(mapped, o + 16).ok()?, u32_at(mapped, o + 20).ok()?);
        (rva != 0 && rva < crate::MAX_IMAGE && size != 0 && size < PAGE as u32).then_some((rva, size))
    }).collect()
}
