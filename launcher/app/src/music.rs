//! Music while the launcher is open: the long pieces in the player's own
//! `Audio/sound.pck`. They lie there as plain samples (16 bits, stereo, 44100 a
//! second), so nothing has to be decoded, and nothing of the game is in the launcher.

use std::fs::File;
use std::os::windows::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::Duration;

const RATE: u32 = 44100;
/// Bytes of one moment: two channels of 16 bits.
const FRAME: usize = 4;
/// Shorter pieces are single phrases for a moment of a battle.
const LONG: u64 = 75 * RATE as u64 * FRAME as u64;
/// So much goes to Windows at once, and so many of those wait there.
const PART: usize = RATE as usize / 10 * FRAME;
const PARTS: usize = 4;
/// From silence to full, in moments.
const FADE: f32 = RATE as f32 * 1.5;

/// What the player chose, in percent; the words are those of the settings.
pub const LOUDNESS: [(&str, &str); 5] = [("0", "Off"), ("20", "Quiet"), ("40", "Medium"), ("70", "Loud"), ("100", "Loudest")];
pub const USUAL: &str = "40";
/// Ears hear a half as much more than a half.
fn gain(percent: f64) -> f32 { (percent.clamp(0.0, 100.0) as f32 / 100.0).powi(2) }

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Piece { at: u64, size: u64 }

fn number(b: &[u8], at: usize) -> Option<u32> { Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?)) }
fn part(file: &File, at: u64, size: usize) -> Option<Vec<u8>> {
    let mut b = vec![0; size];
    let mut done = 0;
    while done < size {
        match file.seek_read(&mut b[done..], at + done as u64) { Ok(n) if n > 0 => done += n, _ => return None }
    }
    Some(b)
}

/// The long pieces, each once. Empty if the file is not as expected.
pub fn pieces(file: &File) -> Vec<Piece> { find(file).unwrap_or_default() }
fn find(file: &File) -> Option<Vec<Piece>> {
    let start = part(file, 0, 24)?;
    if &start[..4] != b"AKPK" { return None; }
    let size = number(&start, 4)? as usize;
    if size > 16 << 20 { return None; }
    let all = part(file, 0, size + 8)?;
    // Three tables: languages, banks, single sounds. Language 0 is none: no speech.
    let sounds = 24usize.checked_add(number(&all, 12)? as usize)?.checked_add(number(&all, 16)? as usize)?;
    let mut found: Vec<Piece> = Vec::new();
    for row in all.get(sounds + 4..)?.chunks_exact(24).take(number(&all, sounds)? as usize) {
        let of = |n: usize| number(row, 4 * n).unwrap_or(0) as u64;
        if of(5) != 0 || of(2) < LONG { continue; }
        // Some pieces are there twice, under two numbers.
        if let Some(p) = samples(file, of(4) * of(1), of(2)) && !found.iter().any(|f| f.size == p.size) { found.push(p); }
    }
    Some(found)
}
/// Where the samples of one sound are, if it is long and plain.
fn samples(file: &File, at: u64, size: u64) -> Option<Piece> {
    let head = part(file, at, 4096)?;
    if &head[..4] != b"RIFF" { return None; }
    let (mut i, mut plain) = (12usize, false);
    loop {
        let long = number(&head, i + 4)? as u64;
        match head.get(i..i + 4)? {
            b"fmt " => {
                let word = |n: usize| head.get(i + 8 + n..i + 10 + n).map(|b| u16::from_le_bytes([b[0], b[1]]));
                plain = matches!(word(0)?, 1 | 0xfffe) && word(2)? == 2 && number(&head, i + 12)? == RATE && word(14)? == 16;
            }
            b"data" => {
                let from = i as u64 + 8;
                let size = long.min(size.checked_sub(from)?) / FRAME as u64 * FRAME as u64;
                return (plain && size >= LONG).then_some(Piece { at: at + from, size });
            }
            _ => {}
        }
        i = i.checked_add(8 + long as usize + (long & 1) as usize)?;
    }
}

/// Goes from one loudness to another without a crack.
struct Fader { now: f32, to: f32 }
impl Fader {
    fn over(&mut self, samples: &mut [u8]) {
        for moment in samples.chunks_exact_mut(FRAME) {
            self.now += (self.to - self.now).clamp(-1.0 / FADE, 1.0 / FADE);
            for s in moment.chunks_exact_mut(2) {
                let v = (i16::from_le_bytes([s[0], s[1]]) as f32 * self.now) as i16;
                s.copy_from_slice(&v.to_le_bytes());
            }
        }
    }
    fn silent(&self) -> bool { self.now <= 0.0 && self.to <= 0.0 }
}

/// The pieces one after another, for ever, each from its beginning.
struct Reel { file: File, pieces: Vec<Piece>, now: usize, at: u64 }
impl Reel {
    fn open(game: &Path, first: usize) -> Option<Self> {
        let file = File::open(game.join("Audio/sound.pck")).ok()?;
        let pieces = pieces(&file);
        (!pieces.is_empty()).then(|| Self { file, now: first % pieces.len(), pieces, at: 0 })
    }
    fn next(&mut self) -> Option<Vec<u8>> {
        let p = self.pieces[self.now];
        let size = (p.size - self.at).min(PART as u64) as usize;
        let mut b = part(&self.file, p.at + self.at, size)?;
        b.resize(PART, 0);
        self.at += size as u64;
        if self.at >= p.size { (self.now, self.at) = ((self.now + 1) % self.pieces.len(), 0); }
        Some(b)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
struct Wish { game: Option<PathBuf>, gain: f32 }

/// Plays in a thread of its own, which ends with it.
pub struct Player { to: Sender<Wish>, last: Wish }
impl Player {
    pub fn new() -> Self {
        let (to, from) = channel();
        let _ = std::thread::Builder::new().name("music".into()).spawn(move || play(&from));
        Self { to, last: Wish::default() }
    }
    /// May be called as often as one likes. `game` is None while there should be silence.
    pub fn wish(&mut self, game: Option<&Path>, percent: f64) {
        let game = game.filter(|_| percent > 0.0);
        let gain = if game.is_some() { gain(percent) } else { 0.0 };
        if self.last.gain == gain && (game.is_none() || self.last.game.as_deref() == game) { return; }
        self.last = Wish { game: game.map(Path::to_path_buf).or(self.last.game.take()), gain };
        let _ = self.to.send(self.last.clone());
    }
}
impl Default for Player { fn default() -> Self { Self::new() } }

fn play(from: &Receiver<Wish>) {
    let mut fader = Fader { now: 0.0, to: 0.0 };
    let mut reel: Option<(PathBuf, Reel)> = None;
    let mut device: Option<Device> = None;
    loop {
        // Asleep while there is silence; else in time for the next part.
        let wish = if fader.silent() {
            device = None;
            match from.recv() { Ok(w) => Some(w), Err(_) => return }
        } else {
            match from.recv_timeout(Duration::from_millis(if device.is_some() { 25 } else { 3000 })) { Ok(w) => Some(w), Err(RecvTimeoutError::Timeout) => None, Err(_) => return }
        };
        if let Some(w) = wish {
            fader.to = w.gain;
            if let Some(game) = w.game && w.gain > 0.0 && reel.as_ref().is_none_or(|r| r.0 != game) {
                let first = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_secs() as usize);
                reel = Reel::open(&game, first).map(|r| (game, r));
            }
        }
        let Some((_, r)) = &mut reel else { fader = Fader { now: 0.0, to: 0.0 }; continue };
        if device.is_none() { device = Device::open(); }
        // Without loudspeakers it tries again later.
        let Some(d) = &mut device else { continue };
        while let Some(free) = d.free() {
            let Some(mut b) = r.next() else { reel = None; break };
            fader.over(&mut b);
            if !d.give(free, &b) { device = None; break; }
        }
    }
}

use windows_sys::Win32::Media::Audio::{CALLBACK_NULL, HWAVEOUT, WAVE_FORMAT_PCM, WAVE_MAPPER, WAVEFORMATEX, WAVEHDR, WHDR_DONE, waveOutClose, waveOutOpen, waveOutPrepareHeader, waveOutReset, waveOutUnprepareHeader, waveOutWrite};
const HEADER: u32 = size_of::<WAVEHDR>() as u32;
/// The loudspeakers. Windows writes into the headers and reads the samples until
/// `waveOutReset`, so both stay where they are, each reached only by its pointer.
struct Device { out: HWAVEOUT, parts: Vec<(*mut WAVEHDR, *mut [u8; PART], bool)> }
impl Device {
    fn open() -> Option<Self> {
        let form = WAVEFORMATEX { wFormatTag: WAVE_FORMAT_PCM as u16, nChannels: 2, nSamplesPerSec: RATE, nAvgBytesPerSec: RATE * FRAME as u32, nBlockAlign: FRAME as u16, wBitsPerSample: 16, cbSize: 0 };
        let mut out: HWAVEOUT = std::ptr::null_mut();
        // SAFETY: both live during the call.
        if unsafe { waveOutOpen(&mut out, WAVE_MAPPER, &form, 0, 0, CALLBACK_NULL) } != 0 { return None; }
        let mut d = Self { out, parts: Vec::new() };
        for _ in 0..PARTS {
            let samples = Box::into_raw(Box::new([0u8; PART]));
            // SAFETY: all zero is a valid header.
            let header = Box::into_raw(Box::new(WAVEHDR { lpData: samples.cast(), dwBufferLength: PART as u32, ..unsafe { std::mem::zeroed() } }));
            d.parts.push((header, samples, false));
            // SAFETY: the header stays until `drop`.
            if unsafe { waveOutPrepareHeader(d.out, header, HEADER) } != 0 { return None; }
        }
        Some(d)
    }
    fn free(&self) -> Option<usize> {
        // SAFETY: the headers live as long as `self`; Windows may change the flags meanwhile.
        self.parts.iter().position(|p| !p.2 || unsafe { (&raw const (*p.0).dwFlags).read_volatile() } & WHDR_DONE != 0)
    }
    fn give(&mut self, n: usize, samples: &[u8]) -> bool {
        let p = &mut self.parts[n];
        p.2 = true;
        // SAFETY: this part is not with Windows now (`free`), and `samples` has its size.
        unsafe {
            std::ptr::copy_nonoverlapping(samples.as_ptr(), p.1.cast(), samples.len().min(PART));
            waveOutWrite(self.out, p.0, HEADER) == 0
        }
    }
}
impl Drop for Device {
    fn drop(&mut self) {
        // SAFETY: after the reset Windows has given everything back.
        unsafe {
            waveOutReset(self.out);
            for p in &self.parts {
                waveOutUnprepareHeader(self.out, p.0, HEADER);
                drop(Box::from_raw(p.0));
                drop(Box::from_raw(p.1));
            }
            waveOutClose(self.out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file as the game's, with these sounds: language, form, seconds.
    fn pack(name: &str, sounds: &[(u32, u16, u32)]) -> PathBuf {
        let d = crate::tests::folder(name);
        std::fs::create_dir_all(d.join("Audio")).unwrap();
        let (mut rows, mut data) = (Vec::new(), Vec::new());
        let head = 24 + 4 + 4 + 4 + 24 * sounds.len();
        for (n, &(language, form, seconds)) in sounds.iter().enumerate() {
            let size = seconds * RATE * 4;
            let mut s = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
            s.extend(16u32.to_le_bytes());
            for w in [form, 2] { s.extend(w.to_le_bytes()); }
            for w in [RATE, RATE * 4] { s.extend(w.to_le_bytes()); }
            for w in [4u16, 16] { s.extend(w.to_le_bytes()); }
            s.extend(b"LIST\x03\0\0\0abc\0data");
            s.extend(size.to_le_bytes());
            s.resize(s.len() + size as usize, n as u8 + 1);
            for v in [n as u32, 1, s.len() as u32, 0, (head + data.len()) as u32, language] { rows.extend(v.to_le_bytes()); }
            data.extend(s);
        }
        let mut all = b"AKPK".to_vec();
        for v in [head as u32 - 8, 1, 4, 4, 4 + rows.len() as u32, 0, 0, sounds.len() as u32] { all.extend(v.to_le_bytes()); }
        all.extend(rows);
        all.extend(data);
        std::fs::write(d.join("Audio/sound.pck"), all).unwrap();
        d
    }

    #[test]
    fn only_long_plain_music_and_no_speech() {
        let d = pack("music", &[(0, 0xfffe, 80), (4, 1, 90), (0, 0xffff, 100), (0, 1, 20), (0, 1, 80), (0, 1, 76)]);
        let mut r = Reel::open(&d, 0).unwrap();
        // The second one of 80 seconds counts as the same.
        assert_eq!(r.pieces.iter().map(|p| p.size / (RATE as u64 * 4)).collect::<Vec<_>>(), [80, 76]);
        assert!(r.next().unwrap().iter().all(|b| *b == 1));
        for _ in 1..800 { r.next().unwrap(); }
        assert!(r.next().unwrap().iter().all(|b| *b == 6), "the next piece follows");
        for _ in 1..760 { r.next().unwrap(); }
        assert_eq!((r.now, r.at), (0, 0), "and then the first again");
    }

    #[test]
    fn other_files_are_silence() {
        let d = crate::tests::folder("no-music");
        std::fs::create_dir_all(d.join("Audio")).unwrap();
        assert!(Reel::open(&d, 0).is_none());
        let wild: Vec<u8> = b"AKPK".iter().copied().chain(std::iter::repeat_n(0xff, 5000)).collect();
        let mut small = b"AKPK".to_vec();
        for v in [40u32, 1, u32::MAX, u32::MAX, 9] { small.extend(v.to_le_bytes()); }
        small.resize(4000, 0xff);
        for b in [&b""[..], b"AKPK", &wild, &small] {
            std::fs::write(d.join("Audio/sound.pck"), b).unwrap();
            assert!(Reel::open(&d, 0).is_none());
        }
    }

    #[test]
    fn it_fades() {
        let mut f = Fader { now: 0.0, to: gain(100.0) };
        let mut b: Vec<u8> = std::iter::repeat_n(10000i16.to_le_bytes(), RATE as usize * 4).flatten().collect();
        f.over(&mut b);
        let v: Vec<i16> = b.chunks(2).map(|s| i16::from_le_bytes([s[0], s[1]])).collect();
        assert!(v[0] < 10 && v.is_sorted() && *v.last().unwrap() >= 9990);
        f.to = 0.0;
        f.over(&mut b);
        assert!(f.silent());
    }

    /// Silence for two seconds on the real loudspeakers: every part comes back, in time.
    #[test]
    #[ignore]
    fn the_loudspeakers() {
        let mut d = Device::open().unwrap();
        let begun = std::time::Instant::now();
        let mut given = 0;
        while given < 20 && begun.elapsed().as_secs() < 10 {
            match d.free() { Some(n) => { assert!(d.give(n, &[0; PART])); given += 1; } None => std::thread::sleep(Duration::from_millis(10)) }
        }
        let time = begun.elapsed().as_secs_f32();
        println!("{given} parts in {time} s");
        assert!(given == 20 && (1.2..3.0).contains(&time));
    }

    /// The player's own file, if the tests are told where: `CONQUEST_GAME`.
    #[test]
    #[ignore]
    fn the_real_file() {
        let game = PathBuf::from(std::env::var_os("CONQUEST_GAME").unwrap());
        let begun = std::time::Instant::now();
        let r = Reel::open(&game, 0).unwrap();
        println!("{} pieces in {:?}: {:?} seconds", r.pieces.len(), begun.elapsed(), r.pieces.iter().map(|p| p.size / (RATE as u64 * 4)).collect::<Vec<_>>());
        assert!(r.pieces.len() > 10);
    }
}
