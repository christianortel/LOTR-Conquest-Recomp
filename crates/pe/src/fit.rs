//! Whether a player's copy of a file has what the port needs, and the memory
//! the game gets from it. For every copy that fits this memory is the same,
//! except for the code, which nothing reads, and for icons and texts.

use crate::needs::{Needs, PAGE, Use, notes, sum};
use crate::{Head, Image, Misfit, Section, Why, day, u32_at};
use std::io::{ErrorKind, Read};
use std::path::Path;

/// More than any program of the game; nobody has to wait for a film to be read.
const LONGEST: u64 = 0x1000_0000;
/// Memory for a program with large icons. They are left out if they need more.
const LARGEST: usize = 0x200_0000;

pub struct Fit {
    pub image: Image,
    /// Whether its code is that of the file the port was made from.
    pub same_code: bool,
    /// What differs from the file the port was made from. None of it is used.
    pub odd: Vec<String>,
}

/// Reads a player's file and compares it.
pub fn look(path: &Path, needs: &Needs) -> Result<Fit, Misfit> {
    let mut file = Vec::new();
    let done = std::fs::File::open(path).and_then(|f| f.take(LONGEST).read_to_end(&mut file));
    match done {
        Ok(_) => needs.fit(&file),
        // Windows does not let anybody read a folder of that name either.
        Err(e) => Err(needs.misfit(if path.is_dir() { Why::Missing } else { reason(&e) }, e.to_string())),
    }
}
pub(crate) fn reason(e: &std::io::Error) -> Why {
    match (e.kind(), e.raw_os_error()) {
        (ErrorKind::NotFound, _) => Why::Missing,
        (ErrorKind::PermissionDenied, _) => Why::Locked,
        // ERROR_VIRUS_INFECTED and ERROR_VIRUS_DELETED.
        (_, Some(225 | 226)) => Why::Blocked,
        _ => Why::Unreadable,
    }
}

impl Needs {
    fn misfit(&self, why: Why, facts: String) -> Misfit {
        Misfit { file: self.file.clone(), why, facts }
    }

    /// Compares the content of a file.
    pub fn fit(&self, file: &[u8]) -> Result<Fit, Misfit> {
        let is = file.len() as u64;
        if is == 0 { return Err(self.misfit(Why::Empty, "0 bytes".into())); }
        if is >= LONGEST { return Err(self.misfit(Why::NoProgram, format!("{is} bytes or more"))); }
        let head = match Head::read(file) {
            Ok(h) => h,
            // The header lies in the first 4 KB.
            Err(e) if file.starts_with(b"MZ") && file.len() < PAGE => return Err(self.misfit(Why::CutOff { is, should: 0 }, format!("{is} bytes, {e}"))),
            // A program for 64 bits, or for another kind of processor.
            Err(e) if other_kind(file) => return Err(self.misfit(Why::OtherBuild { time: 0 }, format!("{is} bytes, {e}"))),
            Err(e) => return Err(self.misfit(Why::NoProgram, format!("{is} bytes, {e}"))),
        };
        let should = head.sections.iter().filter(|s| s.raw_size != 0).map(|s| s.raw_offset as u64 + s.raw_size as u64).max().unwrap_or(0);
        if should > is { return Err(self.misfit(Why::CutOff { is, should }, format!("{is} bytes of {should}"))); }

        let mut mapped = vec![0u8; self.size as usize];
        for s in &head.sections {
            let from = inside(file, s);
            if let Some(to) = mapped.get_mut(s.rva as usize..) {
                let n = from.len().min(to.len());
                to[..n].copy_from_slice(&from[..n]);
            }
        }
        // Notes for debuggers do not count, wherever this copy has them.
        let (at, size) = head.directories[6];
        for (at, size) in notes(&mapped, at, size) {
            if let Some(n) = mapped.get_mut(at as usize..(at + size) as usize).filter(|n| n.starts_with(b"RSDS") || n.starts_with(b"NB10")) { n.fill(0); }
        }
        let mut mapped = self.blanked(&mapped);
        let mut all = 0;
        let pages: Vec<u32> = self.pages_of(&mapped).inspect(|_| all += 1).filter(|(at, p)| match self.pages.get(at) {
            Some(&s) => sum(p) != s,
            None => p.iter().any(|&b| b != 0),
        }).map(|p| p.0).collect();

        let same_code = self.same_code(&mapped);
        let names: Vec<&str> = head.sections.iter().map(|s| s.name.as_str()).collect();
        if !pages.is_empty() {
            let odd: Vec<&str> = names.iter().copied().filter(|n| !USUAL.contains(n) && !self.sections.iter().any(|s| s.1.name == *n)).collect();
            let packed: Vec<&str> = head.sections.iter().filter(|s| s.rva != head.directories[2].0 && packed(inside(file, s))).map(|s| s.name.as_str()).collect();
            let why = if !packed.is_empty() { Why::Protected }
                // A changed file keeps its sections; one that was wrapped has new ones.
                else if !odd.is_empty() { Why::Protected }
                // So few that somebody has changed the right file.
                else if head.timestamp == self.time && pages.len() * 4 <= self.pages.len().max(4) { Why::Changed }
                else { Why::OtherBuild { time: head.timestamp } };
            let list: Vec<String> = pages.iter().take(16).map(|a| format!("{a:x}")).collect();
            return Err(self.misfit(why, format!("{is} bytes, built {} ({:08x}), sections {}; differs in {} of {all} pages of data: {}{}{}",
                day(head.timestamp), head.timestamp, names.join(" "), pages.len(), list.join(" "), if pages.len() > list.len() { " ..." } else { "" },
                if packed.is_empty() { String::new() } else { format!("; not readable: {}", packed.join(" ")) })));
        }

        for (kind, s) in &self.sections {
            if *kind == Use::Free { mapped[s.rva as usize..][..s.size() as usize].fill(0); }
        }
        let mut sections: Vec<Section> = self.sections.iter().map(|s| s.1.clone()).collect();
        let resources = self.resources(file, &head, &mut mapped, &mut sections);
        let mut odd = Vec::new();
        if is != self.length as u64 { odd.push(format!("{is} bytes instead of {}", self.length)); }
        if head.timestamp != self.time { odd.push(format!("built {} ({:08x})", day(head.timestamp), head.timestamp)); }
        if !names.iter().eq(self.sections.iter().map(|s| &s.1.name)) { odd.push(format!("sections {}", names.join(" "))); }
        if !same_code { odd.push("other code".into()); }
        if resources.0 == 0 && self.resource_section().is_some() { odd.push("no icons and texts".into()); }
        let header = header(self, &sections, resources, mapped.len());
        mapped[..header.len()].copy_from_slice(&header);
        Ok(Fit {
            image: Image { base: self.base, entry_va: self.entry, timestamp: self.time, sections, imports: self.imports.clone(), exports: self.exports.clone(), tls_directory_va: None, mapped },
            same_code,
            odd,
        })
    }

    fn resource_section(&self) -> Option<usize> { self.sections.iter().position(|s| s.0 == Use::Free && s.1.name == ".rsrc") }

    /// Takes over the icons and texts of this copy, if they are whole and lie
    /// where nothing else is. Returns the place and size of their list.
    fn resources(&self, file: &[u8], head: &Head, mapped: &mut Vec<u8>, sections: &mut [Section]) -> (u32, u32) {
        let none = (0, 0);
        let Some(own) = self.resource_section() else { return none };
        let (at, size) = head.directories[2];
        let Some(s) = head.sections.iter().find(|s| s.rva != 0 && at >= s.rva && at - s.rva < s.size()) else { return none };
        let bytes = inside(file, s);
        if s.rva as usize > LARGEST || bytes.len() > LARGEST { return none; }
        let (from, to) = (s.rva as usize, s.rva as usize + bytes.len());
        let used = |u: &Section| (u.rva as usize) < to && from < (u.rva + u.size()) as usize;
        // The last section of the known file may lie where larger icons need room; only its addresses are used.
        if to > LARGEST || from < PAGE || self.sections.iter().enumerate().any(|(i, (kind, u))| used(u) && (*kind == Use::Data || *kind == Use::Code && i < own)) { return none; }
        if whole(bytes, (at - s.rva) as usize, 0, s.rva, 0, &mut 4096).is_none() { return none; }
        if to > mapped.len() { mapped.resize(to.next_multiple_of(PAGE), 0); }
        mapped[from..to].copy_from_slice(bytes);
        sections[own] = Section { rva: s.rva, virtual_size: bytes.len() as u32, ..sections[own].clone() };
        (at, size)
    }
}

/// Names that linkers give to sections.
const USUAL: [&str; 18] = [".text", ".rdata", ".data", ".rsrc", ".reloc", ".idata", ".edata", ".tls", ".bss", ".textbss", ".sxdata", ".CRT", ".code", ".itext", ".didat", "CODE", "DATA", "BSS"];

fn other_kind(file: &[u8]) -> bool {
    let at = u32_at(file, 0x3c).unwrap_or(0) as usize;
    file.get(at..at.saturating_add(6)).is_some_and(|h| h.starts_with(b"PE\0\0") && h[4..] != [0x4c, 1])
}

/// The part of a file that belongs to a section.
fn inside<'a>(file: &'a [u8], s: &Section) -> &'a [u8] {
    // Windows never maps more than the section's size in memory.
    let n = if s.virtual_size == 0 { s.raw_size } else { s.raw_size.min(s.virtual_size) } as usize;
    file.get(s.raw_offset as usize..).map_or(&[], |b| &b[..n.min(b.len())])
}

/// Whether bytes are packed or encrypted. Then all values are about as frequent:
/// nearly 8 bits of information in each byte. Code has less than 7, and a small
/// table of the film library 7.6.
fn packed(bytes: &[u8]) -> bool {
    if bytes.len() < 0x8000 { return false; }
    let mut count = [0u32; 256];
    for &b in bytes { count[b as usize] += 1; }
    let bits: f64 = count.iter().filter(|&&c| c > 0).map(|&c| { let p = c as f64 / bytes.len() as f64; -p * p.log2() }).sum();
    bits > 7.8
}

/// Follows a list of icons and texts and everything it names. `None` if one of
/// them lies outside the section or there are too many. Lists count places from
/// the first list's own, `root`.
fn whole(b: &[u8], root: usize, at: usize, rva: u32, depth: u32, left: &mut u32) -> Option<()> {
    let (b, all) = (b.get(root..)?, b);
    let count = |o: usize| b.get(o..o + 2).map(|n| u16::from_le_bytes([n[0], n[1]]) as usize);
    let entries = count(at + 12)? + count(at + 14)?;
    for i in 0..entries {
        *left = left.checked_sub(1)?;
        let (name, to) = (u32_at(b, at + 16 + i * 8).ok()?, u32_at(b, at + 20 + i * 8).ok()?);
        if name >> 31 != 0 {
            let o = (name & 0x7fff_ffff) as usize;
            b.get(o..o + 2 + count(o)? * 2)?;
        }
        let o = (to & 0x7fff_ffff) as usize;
        if to >> 31 != 0 {
            if depth == 2 { return None; }
            whole(all, root, o, rva, depth + 1, left)?;
        } else {
            let (data, size) = (u32_at(b, o).ok()?.checked_sub(rva)? as usize, u32_at(b, o + 4).ok()? as usize);
            all.get(data..data.checked_add(size)?)?;
        }
    }
    Some(())
}

/// The header as the game and Windows look at it in memory: which sections there
/// are, whether they can be written to, and where the icons and texts are.
fn header(needs: &Needs, sections: &[Section], resources: (u32, u32), size: usize) -> Vec<u8> {
    const AT: usize = 0x80;
    let mut h = vec![0u8; AT + 24 + 0xe0 + sections.len() * 40];
    let mut put = |o: usize, v: &[u8]| h[o..o + v.len()].copy_from_slice(v);
    let long = |v: u32| v.to_le_bytes();
    put(0, b"MZ");
    put(0x3c, &long(AT as u32));
    put(AT, b"PE\0\0\x4c\x01");
    put(AT + 6, &(sections.len() as u16).to_le_bytes());
    put(AT + 8, &long(needs.time));
    // Size of what follows; a 32-bit program without places to correct.
    put(AT + 20, &[0xe0, 0, 3, 1]);
    let opt = AT + 24;
    for (o, v) in [(0, 0x8010b), (16, needs.entry.wrapping_sub(needs.base)), (28, needs.base), (32, PAGE as u32), (36, 0x200), (40, 4), (48, 4), (56, size as u32), (60, 0x400), (68, 2), (92, 16), (112, resources.0), (116, resources.1)] { put(opt + o, &long(v)); }
    for (i, s) in sections.iter().enumerate() {
        let o = opt + 0xe0 + i * 40;
        put(o, &s.name.as_bytes()[..s.name.len().min(8)]);
        for (k, v) in [(8, s.size()), (12, s.rva), (16, s.size()), (20, s.rva), (36, s.characteristics)] { put(o + k, &long(v)); }
    }
    h
}
