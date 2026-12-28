//! Minimal, bounds-checked PE32 (x86) reader.
//!
//! Only what the recompiler and the runtime loader need: sections, imports,
//! exports and the mapped image. The file is treated as untrusted input, so
//! every read is checked and malformed data becomes an `Error`. `needs` tells
//! whether a player's copy of a file can be used, and in words why not.

mod fit;
mod needs;
#[cfg(test)]
mod tests;
mod words;

pub use fit::{Fit, look};
pub use needs::Needs;
pub use words::{Misfit, Why, day};

/// What the port needs from the game's program, written by the recompiler.
pub const CONQUEST: &str = include_str!("Conquest.exe.txt");
/// The same for the library that plays the films.
pub const BINK: &str = include_str!("binkw32.dll.txt");

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error(pub String);

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

fn err<T>(m: impl Into<String>) -> Result<T> {
    Err(Error(m.into()))
}

const MAX_IMAGE: u32 = 0x1000_0000;
const MAX_ENTRIES: u32 = 65_536;

#[derive(Debug, Clone)]
pub struct Section {
    pub name: String,
    pub rva: u32,
    pub virtual_size: u32,
    pub raw_offset: u32,
    pub raw_size: u32,
    pub characteristics: u32,
}

impl Section {
    pub fn executable(&self) -> bool {
        self.characteristics & 0x2000_0000 != 0
    }
    pub fn writable(&self) -> bool {
        self.characteristics & 0x8000_0000 != 0
    }
    pub fn size(&self) -> u32 {
        self.virtual_size.max(self.raw_size)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Symbol {
    Name(String),
    Ordinal(u16),
}

impl fmt::Display for Symbol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Symbol::Name(n) => f.write_str(n),
            Symbol::Ordinal(o) => write!(f, "#{o}"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Import {
    pub dll: String,
    pub symbol: Symbol,
    /// Virtual address of the IAT slot the game reads the pointer from.
    pub iat_va: u32,
}

#[derive(Debug, Clone)]
pub struct Export {
    pub name: Option<String>,
    pub ordinal: u32,
    pub va: u32,
}

/// What a file's header says about it.
#[derive(Debug, Clone)]
pub struct Head {
    pub base: u32,
    pub entry_va: u32,
    pub timestamp: u32,
    pub image_size: u32,
    pub headers_size: u32,
    pub sections: Vec<Section>,
    /// Place and size of the 16 tables for Windows, places counted from `base`.
    pub directories: Vec<(u32, u32)>,
}

#[derive(Debug, Clone)]
pub struct Image {
    pub base: u32,
    pub entry_va: u32,
    pub timestamp: u32,
    pub sections: Vec<Section>,
    pub imports: Vec<Import>,
    pub exports: Vec<Export>,
    pub tls_directory_va: Option<u32>,
    /// The image laid out as the Windows loader would map it.
    pub mapped: Vec<u8>,
}

fn u16_at(b: &[u8], o: usize) -> Result<u16> {
    match b.get(o..o.saturating_add(2)) {
        Some(s) => Ok(u16::from_le_bytes([s[0], s[1]])),
        None => err(format!("read past end at {o:#x}")),
    }
}

fn u32_at(b: &[u8], o: usize) -> Result<u32> {
    match b.get(o..o.saturating_add(4)) {
        Some(s) => Ok(u32::from_le_bytes([s[0], s[1], s[2], s[3]])),
        None => err(format!("read past end at {o:#x}")),
    }
}

fn cstr_at(b: &[u8], o: usize) -> Result<String> {
    let tail = b.get(o..).ok_or_else(|| Error(format!("string past end at {o:#x}")))?;
    let tail = &tail[..tail.len().min(4096)];
    match tail.iter().position(|&c| c == 0) {
        Some(n) => Ok(String::from_utf8_lossy(&tail[..n]).into_owned()),
        None => err(format!("unterminated string at {o:#x}")),
    }
}

impl Head {
    pub fn read(file: &[u8]) -> Result<Head> {
        if file.get(..2) != Some(b"MZ") {
            return err("not an MZ file");
        }
        let pe = u32_at(file, 0x3c)? as usize;
        if file.get(pe..pe.saturating_add(4)) != Some(b"PE\0\0") {
            return err("missing PE signature");
        }
        let machine = u16_at(file, pe + 4)?;
        if machine != 0x14c {
            return err(format!("machine {machine:#x} is not x86"));
        }
        let section_count = u16_at(file, pe + 6)? as usize;
        let opt_size = u16_at(file, pe + 20)? as usize;
        let opt = pe + 24;
        if u16_at(file, opt)? != 0x10b {
            return err("not a PE32 optional header");
        }
        let base = u32_at(file, opt + 28)?;
        let image_size = u32_at(file, opt + 56)?;
        if image_size == 0 || image_size > MAX_IMAGE || base.checked_add(image_size).is_none() {
            return err(format!("unreasonable image size {image_size:#x}"));
        }
        let dir_count = u32_at(file, opt + 92)?;
        let directories = (0..16).map(|i| {
            let o = opt + 96 + i as usize * 8;
            if i < dir_count { Ok((u32_at(file, o)?, u32_at(file, o + 4)?)) } else { Ok((0, 0)) }
        }).collect::<Result<_>>()?;

        let mut sections = Vec::with_capacity(section_count);
        for i in 0..section_count {
            let o = opt + opt_size + i * 40;
            let raw = file.get(o..o + 40).ok_or_else(|| Error("section table past end".into()))?;
            let end = raw[..8].iter().position(|&c| c == 0).unwrap_or(8);
            sections.push(Section {
                name: String::from_utf8_lossy(&raw[..end]).into_owned(),
                virtual_size: u32_at(raw, 8)?,
                rva: u32_at(raw, 12)?,
                raw_size: u32_at(raw, 16)?,
                raw_offset: u32_at(raw, 20)?,
                characteristics: u32_at(raw, 36)?,
            });
        }
        Ok(Head {
            base,
            entry_va: base.wrapping_add(u32_at(file, opt + 16)?),
            timestamp: u32_at(file, pe + 8)?,
            image_size,
            headers_size: u32_at(file, opt + 60)?,
            sections,
            directories,
        })
    }
}

impl Image {
    pub fn parse(file: &[u8]) -> Result<Image> {
        let head = Head::read(file)?;
        let mut mapped = vec![0u8; head.image_size as usize];
        let h = (head.headers_size as usize).min(file.len()).min(mapped.len());
        mapped[..h].copy_from_slice(&file[..h]);
        for s in &head.sections {
            // The loader never maps more than the section's virtual size.
            let n = if s.virtual_size == 0 { s.raw_size } else { s.raw_size.min(s.virtual_size) } as usize;
            let src = file
                .get(s.raw_offset as usize..(s.raw_offset as usize).saturating_add(n))
                .ok_or_else(|| Error(format!("section {} data past end of file", s.name)))?;
            let dst = mapped
                .get_mut(s.rva as usize..(s.rva as usize).saturating_add(n))
                .ok_or_else(|| Error(format!("section {} outside the image", s.name)))?;
            dst.copy_from_slice(src);
        }

        let (base, directories) = (head.base, head.directories);
        let mut image = Image {
            base,
            entry_va: head.entry_va,
            timestamp: head.timestamp,
            sections: head.sections,
            imports: Vec::new(),
            exports: Vec::new(),
            tls_directory_va: None,
            mapped,
        };
        let (export_rva, import_rva, tls_rva) = (directories[0].0, directories[1].0, directories[9].0);
        if export_rva != 0 {
            image.exports = image.read_exports(export_rva)?;
        }
        if import_rva != 0 {
            image.imports = image.read_imports(import_rva)?;
        }
        if tls_rva != 0 {
            image.tls_directory_va = Some(base.wrapping_add(tls_rva));
        }
        Ok(image)
    }

    fn read_imports(&self, rva: u32) -> Result<Vec<Import>> {
        let m = &self.mapped;
        let mut out = Vec::new();
        for d in 0..MAX_ENTRIES {
            let o = rva as usize + d as usize * 20;
            let lookup = u32_at(m, o)?;
            let name = u32_at(m, o + 12)?;
            let iat = u32_at(m, o + 16)?;
            if name == 0 || iat == 0 {
                return Ok(out);
            }
            let dll = cstr_at(m, name as usize)?;
            let table = if lookup != 0 { lookup } else { iat };
            for i in 0..MAX_ENTRIES {
                let v = u32_at(m, table as usize + i as usize * 4)?;
                if v == 0 {
                    break;
                }
                let symbol = if v & 0x8000_0000 != 0 {
                    Symbol::Ordinal(v as u16)
                } else {
                    Symbol::Name(cstr_at(m, v as usize + 2)?)
                };
                out.push(Import { dll: dll.clone(), symbol, iat_va: self.base.wrapping_add(iat).wrapping_add(i * 4) });
            }
        }
        err("import table is not terminated")
    }

    fn read_exports(&self, rva: u32) -> Result<Vec<Export>> {
        let m = &self.mapped;
        let o = rva as usize;
        let ordinal_base = u32_at(m, o + 16)?;
        let functions = u32_at(m, o + 20)?;
        let names = u32_at(m, o + 24)?;
        if functions > MAX_ENTRIES || names > MAX_ENTRIES {
            return err("export table too large");
        }
        let (f, n, r) = (
            u32_at(m, o + 28)? as usize,
            u32_at(m, o + 32)? as usize,
            u32_at(m, o + 36)? as usize,
        );
        let mut out = Vec::new();
        for i in 0..functions {
            let target = u32_at(m, f + i as usize * 4)?;
            if target != 0 {
                out.push(Export { name: None, ordinal: ordinal_base.wrapping_add(i), va: self.base.wrapping_add(target) });
            }
        }
        for i in 0..names as usize {
            let name = cstr_at(m, u32_at(m, n + i * 4)? as usize)?;
            let ordinal = ordinal_base.wrapping_add(u16_at(m, r + i * 2)? as u32);
            if let Some(e) = out.iter_mut().find(|e| e.ordinal == ordinal) {
                e.name = Some(name);
            }
        }
        Ok(out)
    }

    pub fn end(&self) -> u32 {
        self.base + self.mapped.len() as u32
    }

    pub fn section_at(&self, va: u32) -> Option<&Section> {
        let rva = va.checked_sub(self.base)?;
        self.sections.iter().find(|s| rva >= s.rva && rva - s.rva < s.size())
    }

    pub fn is_code(&self, va: u32) -> bool {
        self.section_at(va).is_some_and(Section::executable)
    }

    pub fn bytes(&self, va: u32, len: usize) -> Option<&[u8]> {
        let o = va.checked_sub(self.base)? as usize;
        self.mapped.get(o..o.checked_add(len)?)
    }

    pub fn read_u32(&self, va: u32) -> Option<u32> {
        self.bytes(va, 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn cstr(&self, va: u32) -> Option<String> {
        cstr_at(&self.mapped, va.checked_sub(self.base)? as usize).ok()
    }
}
