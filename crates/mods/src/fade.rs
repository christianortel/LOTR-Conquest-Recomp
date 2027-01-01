//! The black fade at the start of a cut scene's shot.
//!
//! The original ends it with the first frame in which it does not get lighter. Above
//! 60 frames per second that is at once, as a step is then less than one percent, so
//! `Conquest.txt` lets it go on. But it then also goes on where the shot's own clock
//! stands still, and the picture would stay black for as long as that lasts.

use crate::online::call;
use conquest_cpu::*;
use conquest_runtime::log;
use core::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::{Duration, Instant};

unsafe extern "Rust" {
    fn o_00812ece(c: &mut Cpu);
    fn f_00730926(c: &mut Cpu);
}

/// How long the fade may stay the same. One of two seconds changes every 20 ms.
const WAIT: Duration = Duration::from_millis(500);

/// The most that one frame counts for: the PC may have been busy for a moment.
const FRAME: Duration = Duration::from_millis(50);

/// What a fade shows, for how long it is the same, and when that was seen last.
struct Still(u32, Duration, Instant);
impl Still {
    fn new(fade: u32, now: Instant) -> Still { Still(fade, Duration::ZERO, now) }
    fn too_long(&mut self, fade: u32, now: Instant) -> bool {
        let same = if fade == 0 || fade != self.0 { Duration::ZERO } else { self.1 + (now - self.2).min(FRAME) };
        *self = Still(fade, same, now);
        same >= WAIT
    }
}

/// Moves the camera of a shot (ecx) for one frame: (camera).
#[unsafe(no_mangle)]
unsafe fn f_00812ece(c: &mut Cpu) {
    static STILL: Mutex<Option<Still>> = Mutex::new(None);
    let (shot, camera) = (c.ecx, r32(c.esp + 4));
    o_00812ece(c);
    let mut still = STILL.lock().unwrap();
    let Some((state, movie)) = playing(shot, camera) else { *still = None; return };
    let (fade, now) = (r32(movie + 0x94), Instant::now());
    if fade == 0 || !still.get_or_insert(Still::new(fade, now)).too_long(fade, now) { return; }
    *still = None;
    w32(state + 0x18, !0); // the fade is over, as the original notes it
    call(c, f_00730926, |c| (c.eax, c.edx) = (0, movie), &[]);
    static NOTED: AtomicBool = AtomicBool::new(false);
    if !NOTED.swap(true, Relaxed) {
        log(format!("a cut scene's fade stood still at {fade} and is ended: {} s left, step {} s", rf32(state + 8), rf32(0xcd_8934)));
    }
}

/// The shot's state for this player's camera and the HUD's movie, while the shot itself
/// runs (1) and not the change to it (0) or from it (2).
unsafe fn playing(shot: u32, camera: u32) -> Option<(u32, u32)> {
    let player = r32(r32(camera + 0x124) + 0x70);
    let list = r32(shot + 0x17c);
    let state = (0..r32(shot + 0x180)).map(|n| r32(list + n * 4)).find(|&s| r32(s + 4) == player)?;
    let view = r32(camera + 0x178);
    if r32(state + 0xc) != 1 || view == 0 || r32(view + 0x1c88) == 0 { return None; }
    Some((state, r32(r32(view + 0x84) + 0x10))).filter(|x| x.1 != 0)
}

/// Part of `CONQUEST_CHECK=1`.
pub fn check() {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    // When a fade of two seconds is ended, at 1000 frames per second, if it stops at `last`.
    let ended = |last: u32| {
        let mut still = Still::new(100, start);
        (0..9000).find(|&ms| still.too_long(100 - ((ms / 20) as u32).min(100 - last), at(ms)))
    };
    let mut wrong = [(0, None), (98, Some(540)), (100, Some(500)), (1, Some(2480))].into_iter().filter(|&(last, want)| ended(last) != want).count();
    // The PC is busy for three seconds in the middle of it; then it goes on.
    let mut still = Still::new(50, start);
    wrong += [0, 10, 3010, 3020, 3030].into_iter().any(|ms| still.too_long(50, at(ms))) as usize;
    log(format!("fades that stand still: 5 cases, {wrong} differ"));
}
