//! Flash movies with nothing but one coloured tile each, at a place of its
//! own on an 8 x 5 board, so that a picture shows which movies are on screen.
//! A screen of the game counts as visible once its movie has said so.

use std::path::Path;

const MOVIES: [&str; 40] = ["audio", "border", "briefing", "controllerconfig", "controllerconfigpc", "credits", "dialogbox", "ealogin",
    "filler", "findgame", "flashui", "flashui_MP", "fonts_en", "ingamemenu", "languageselect", "leaderboard",
    "legal", "levelselect", "levelselectinstant", "loadscreen", "menubase", "modeselectinstant", "mouse", "multibase",
    "multiplayerlobby", "overlay", "pclobby", "playerstats", "profileselect", "profileviewer", "searchfilters", "serverlistings",
    "serversetup", "sessionoptions", "splashstart", "strongholdlobby", "strongholdpowersummary", "strongholdsetup", "systemdialog", "video2"];
/// Size of the stage in twentieths of a pixel: 1280 x 720.
const STAGE: (i32, i32) = (25600, 14400);

pub fn write(folder: &Path) -> std::io::Result<()> {
    let flash = folder.join("flash");
    std::fs::create_dir_all(&flash)?;
    for (i, name) in MOVIES.iter().enumerate() {
        let (w, h) = (STAGE.0 / 8, STAGE.1 / 5);
        let (x, y) = (i as i32 % 8 * w, i as i32 / 8 * h);
        // Red and green count the tiles, blue tells them from everything else.
        let colour = [40 + i as u8 % 8 * 30, 40 + i as u8 / 8 * 50, 160];
        std::fs::write(flash.join(format!("{name}.gfx")), movie((x + 200, y + 200, w - 400, h - 400), colour, name.starts_with("flashui")))?;
    }
    for name in ["scrollingtext2.tga.dds", "system_mouse.tga.dds", "loadscreen_default.dds"] { std::fs::write(flash.join(name), picture(32))?; }
    Ok(())
}

#[derive(Default)]
struct Bits { bytes: Vec<u8>, used: u32 }
impl Bits {
    fn put(&mut self, v: i32, n: u32) {
        for i in (0..n).rev() {
            if self.used % 8 == 0 { self.bytes.push(0); }
            *self.bytes.last_mut().unwrap() |= (v >> i & 1) as u8 * (0x80 >> (self.used % 8));
            self.used += 1;
        }
    }
    fn rect(&mut self, x0: i32, x1: i32, y0: i32, y1: i32) {
        self.put(16, 5);
        for v in [x0, x1, y0, y1] { self.put(v, 16); }
    }
}
fn tag(out: &mut Vec<u8>, code: u16, data: &[u8]) {
    out.extend((code << 6 | 63).to_le_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
}

/// The commands "I am shown" and "I am hidden", known by their hash (0074916a).
const SHOWN: u32 = 0xacc0_0683;
const HIDDEN: u32 = 0x554a_2fb4;
/// "This text was typed."
const TYPED: u32 = 0x1dfe_6691;

/// Script: `fscommand(...)`.
fn command(hash: u32, text: &str) -> Vec<u8> {
    action(0x83, format!("FSCommand:{}\0{text}\0", crate::level::forge(hash)).as_bytes())
}
fn action(code: u8, data: &[u8]) -> Vec<u8> {
    [&[code][..], &(data.len() as u16).to_le_bytes(), data].concat()
}
/// Script: the functions the game calls to show and hide a screen. The answer
/// must not come at once: the movie gets its number only after its first frame.
fn script() -> Vec<u8> {
    let (shown, hidden) = (command(SHOWN, ""), command(HIDDEN, ""));
    let function = |name: &str, on_true: &[u8], on_false: &[u8]| {
        let skip = action(0x99, &(on_true.len() as i16).to_le_bytes());
        let body = [
            action(0x96, b"\0v\0"), vec![0x1c], // push the name, get its value
            action(0x9d, &((on_false.len() + skip.len()) as i16).to_le_bytes()), // if (v) skip the next command
            on_false.to_vec(), skip, on_true.to_vec(),
        ].concat();
        let head = [name.as_bytes(), b"\0\x01\0v\0", &(body.len() as u16).to_le_bytes()].concat();
        [action(0x9b, &head), body].concat()
    };
    let typed = command(TYPED, "Tester");
    let head = [b"exGetEnteredData\0\0\0".as_slice(), &(typed.len() as u16).to_le_bytes()].concat();
    [function("exPartialFade", &shown, &hidden), function("exFade", &shown, &hidden), action(0x9b, &head), typed, vec![0]].concat()
}

/// Script: `function exScreenFade(v) { f._alpha = v }` and `f._alpha = 0`. The
/// game's HUD covers the whole screen that way, by 0 to 100 percent.
fn screen_fade() -> Vec<u8> {
    let set = |value: &[u8]| [&action(0x96, b"\0f\0\x07\x06\0\0\0")[..], value, &[0x23]].concat(); // property 6 of f
    let body = set(&[&action(0x96, b"\0v\0")[..], &[0x1c]].concat());
    let head = [b"exScreenFade\0\x01\0v\0".as_slice(), &(body.len() as u16).to_le_bytes()].concat();
    [action(0x9b, &head), body, set(&action(0x96, &[7, 0, 0, 0, 0]))].concat()
}

/// A rectangle of one colour, as a character of the movie.
fn rectangle(id: u8, (x, y, w, h): (i32, i32, i32, i32), colour: [u8; 3]) -> Vec<u8> {
    let mut bounds = Bits::default();
    bounds.rect(x, x + w, y, y + h);
    let mut shape = vec![id, 0];
    shape.extend(bounds.bytes);
    shape.extend([1, 0]); // one fill style, plain colour
    shape.extend(colour);
    shape.push(0); // no line styles
    let mut lines = Bits::default();
    lines.put(1, 4); // bits per fill style
    lines.put(0, 4); // bits per line style
    lines.put(0b0_0_0_1_0_1, 6); // style change: right-hand fill, move
    lines.put(16, 5);
    lines.put(x, 16);
    lines.put(y, 16);
    lines.put(1, 1);
    for (vertical, length) in [(0, w), (1, h), (0, -w), (1, -h)] {
        lines.put(0b11, 2);
        lines.put(14, 4); // 16 bits per number
        lines.put(0, 1);
        lines.put(vertical, 1);
        lines.put(length, 16);
    }
    lines.put(0, 6);
    shape.extend(lines.bytes);
    shape
}

fn movie(place: (i32, i32, i32, i32), colour: [u8; 3], fades: bool) -> Vec<u8> {
    let mut stage = Bits::default();
    stage.rect(0, STAGE.0, 0, STAGE.1);
    let mut body = stage.bytes;
    body.extend([0, 30, 1, 0]); // 30 frames per second, one frame

    tag(&mut body, 2, &rectangle(1, place, colour));
    tag(&mut body, 26, &[6, 1, 0, 1, 0, 0]); // place character 1 at depth 1
    let mut script = script();
    if fades {
        // Black over everything, as clip "f" (character 3) at depth 2.
        tag(&mut body, 2, &rectangle(2, (0, 0, STAGE.0, STAGE.1), [0; 3]));
        let mut clip = vec![3, 0, 1, 0];
        tag(&mut clip, 26, &[6, 1, 0, 2, 0, 0]);
        tag(&mut clip, 1, &[]);
        tag(&mut clip, 0, &[]);
        tag(&mut body, 39, &clip);
        tag(&mut body, 26, &[0x26, 2, 0, 3, 0, 0, b'f', 0]);
        script.splice(..0, screen_fade());
    }
    tag(&mut body, 12, &script);
    tag(&mut body, 1, &[]);
    tag(&mut body, 0, &[]);

    let mut file = b"FWS\x08".to_vec();
    file.extend((body.len() as u32 + 8).to_le_bytes());
    file.extend(body);
    file
}

/// A white square with 32 bits per pixel.
fn picture(size: u32) -> Vec<u8> {
    let mut head = [0u32; 32];
    head[0] = u32::from_le_bytes(*b"DDS ");
    (head[1], head[2], head[3], head[4], head[5]) = (124, 0x100f, size, size, size * 4);
    (head[19], head[20], head[22]) = (32, 0x41, 32);
    (head[23], head[24], head[25], head[26]) = (0xff_0000, 0xff00, 0xff, 0xff00_0000);
    head[27] = 0x1000;
    let mut file: Vec<u8> = head.into_iter().flat_map(u32::to_le_bytes).collect();
    file.resize(file.len() + (size * size * 4) as usize, 0xff);
    file
}
