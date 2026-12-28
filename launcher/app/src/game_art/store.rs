//! Keeps pictures that take long to make in the launcher's own folder, as
//! `shots.rs` does with the battlefields, but row by row in both directions.

use super::read::{Kind, Rows, Unpacked, half, step};
use egui::Color32;
use miniz_oxide::deflate::core::{CompressorOxide, create_comp_flags_from_zip_params};
use miniz_oxide::deflate::stream::deflate;
use miniz_oxide::{MZFlush, MZStatus};
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

/// Another number when the way they are made changes.
const KIND: &[u8; 8] = b"CLart001";

/// Changes when one of the files does.
pub fn stamp(files: &[PathBuf]) -> Option<u64> {
    files.iter().try_fold(0u64, |sum, f| {
        let m = std::fs::metadata(f).ok().filter(|m| m.is_file())?;
        let time = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos() as u64);
        Some([m.len(), time].iter().fold(sum, |s, v| (s ^ v).wrapping_mul(0x100_0000_01b3).rotate_left(29)))
    })
}
/// One that was kept, if it was made from the files as they are now.
pub fn open(file: &Path, stamp: u64) -> Option<Rows<'static>> { rows(File::open(file).ok()?, stamp) }
pub fn rows<'a>(mut from: impl Read + 'a, stamp: u64) -> Option<Rows<'a>> {
    let mut head = [0; 24];
    from.read_exact(&mut head).ok()?;
    if head[..8] != *KIND || head[8..16] != stamp.to_le_bytes() { return None; }
    let size = [half(&head, 16)?, half(&head, 18)?];
    Rows::new(Box::new(BufReader::with_capacity(32 << 10, Unpacked::new(from))), Kind::Kept { opacity: head[20] == 1 }, size, size)
}

/// Writes one row after the other. Until `end` the file has another name, so
/// that nobody finds half of it; if it cannot be written, nothing is kept.
pub struct Keep { to: Option<File>, new: PathBuf, file: PathBuf, opacity: bool, packer: Box<CompressorOxide>, row: Vec<u8>, out: Vec<u8> }
impl Keep {
    pub fn new(file: &Path, stamp: u64, size: [usize; 2], opacity: bool) -> Keep {
        if let Some(folder) = file.parent() { let _ = std::fs::create_dir_all(folder); }
        let new = file.with_extension(format!("new{}", std::process::id()));
        let mut head = KIND.to_vec();
        head.extend(stamp.to_le_bytes());
        for n in size { head.extend((n as u16).to_le_bytes()); }
        head.extend([opacity as u8, 0, 0, 0]);
        let to = File::create(&new).ok().and_then(|mut f| f.write_all(&head).is_ok().then_some(f));
        let packer = Box::new(CompressorOxide::new(create_comp_flags_from_zip_params(3, 15, 0)));
        Keep { to, new, file: file.into(), opacity, packer, row: vec![], out: vec![0; 64 << 10] }
    }
    pub fn row(&mut self, row: &[Color32]) {
        let mut d = std::mem::take(&mut self.row);
        d.clear();
        for c in row { d.extend(&c.to_array()[..if self.opacity { 4 } else { 3 }]); }
        step(&mut d, self.opacity);
        self.pack(&d, MZFlush::None);
        self.row = d;
    }
    fn pack(&mut self, mut d: &[u8], flush: MZFlush) {
        while let Some(to) = &mut self.to {
            let r = deflate(&mut self.packer, d, &mut self.out, flush);
            d = &d[r.bytes_consumed..];
            let fine = to.write_all(&self.out[..r.bytes_written]).is_ok() && r.status.is_ok();
            if !fine { self.to = None; }
            let end = if flush == MZFlush::Finish { r.status == Ok(MZStatus::StreamEnd) } else { d.is_empty() };
            if end { break; }
        }
    }
    pub fn end(mut self, whole: bool) {
        self.pack(&[], MZFlush::Finish);
        let fine = self.to.take().is_some() && whole;
        if !fine || std::fs::rename(&self.new, &self.file).is_err() { let _ = std::fs::remove_file(&self.new); }
    }
}
