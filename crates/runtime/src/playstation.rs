//! Pictures of a PlayStation controller's buttons, drawn here: the game's files have none. They
//! have the sizes and the places of the Xbox ones (see `buttons`), so that either can stand for
//! the other.

type V = (f32, f32);
/// Distance from a line.
fn line(p: V, a: V, b: V) -> f32 {
    let (d, e) = ((b.0 - a.0, b.1 - a.1), (p.0 - a.0, p.1 - a.1));
    let t = ((e.0 * d.0 + e.1 * d.1) / (d.0 * d.0 + d.1 * d.1)).clamp(0., 1.);
    (e.0 - d.0 * t).hypot(e.1 - d.1 * t)
}
fn lines(p: V, all: &[V]) -> f32 { all.windows(2).map(|w| line(p, w[0], w[1])).fold(f32::MAX, f32::min) }
/// Distance from the edge of a box with round corners, negative inside.
fn plate(p: V, middle: V, half: V, round: f32) -> f32 {
    let d = ((p.0 - middle.0).abs() - half.0 + round, (p.1 - middle.1).abs() - half.1 + round);
    d.0.max(0.).hypot(d.1.max(0.)) + d.0.max(d.1).min(0.) - round
}
/// Distance from the lines of letters, which are 1 high; the first begins at 0.
fn letters(p: V, text: &str) -> f32 {
    text.chars().enumerate().map(|(i, c)| {
        let p = (p.0 - i as f32 * 0.86, p.1);
        match c {
            'L' => lines(p, &[(0., 0.), (0., 1.), (0.5, 1.)]),
            'R' => lines(p, &[(0., 1.), (0., 0.), (0.32, 0.), (0.5, 0.1), (0.54, 0.27), (0.5, 0.44), (0.32, 0.54), (0., 0.54)]).min(line(p, (0.3, 0.54), (0.56, 1.))),
            '1' => lines(p, &[(0.05, 0.2), (0.3, 0.), (0.3, 1.)]),
            '2' => lines(p, &[(0., 0.24), (0.08, 0.06), (0.27, 0.), (0.47, 0.07), (0.53, 0.27), (0.42, 0.5), (0., 1.), (0.55, 1.)]),
            '3' => lines(p, &[(0., 0.13), (0.14, 0.01), (0.32, 0.), (0.48, 0.1), (0.5, 0.28), (0.4, 0.43), (0.2, 0.47), (0.42, 0.53), (0.54, 0.72), (0.46, 0.92), (0.28, 1.), (0.1, 0.98), (0., 0.86)]),
            _ => f32::MAX,
        }
    }).fold(f32::MAX, f32::min)
}

type Colour = [f32; 4];
const WHITE: Colour = [1., 1., 1., 1.];
const BLACK: Colour = [0.05, 0.05, 0.06, 1.];
fn over(under: Colour, c: [f32; 3], alpha: f32) -> Colour {
    let a = alpha + under[3] * (1. - alpha);
    if a <= 0. { return [0.; 4]; }
    let mix = |i: usize| (c[i] * alpha + under[i] * under[3] * (1. - alpha)) / a;
    [mix(0), mix(1), mix(2), a]
}
fn paint(under: Colour, c: Colour, distance: f32) -> Colour { if distance <= 0. { over(under, [c[0], c[1], c[2]], c[3]) } else { under } }
fn grey(v: f32) -> Colour { [v, v, v, 1.] }

/// A dark round button: face buttons and sticks.
fn disc(p: V, middle: V) -> Colour {
    let d = (p.0 - middle.0).hypot(p.1 - middle.1);
    let down = (p.1 - middle.1) / 14.;
    let c = paint([0.; 4], grey(0.62 - 0.25 * down), d - 14.6);
    let c = paint(c, grey(0.21 - 0.09 * down), d - 13.2);
    // Light from above.
    paint(c, [1., 1., 1., 0.10], ((p.0 - middle.0) / 10.5).hypot((p.1 - middle.1 + 6.5) / 6.) - 1.)
}
/// A light plate that stands a little above its edge.
fn key(p: V, middle: V, half: V, round: f32) -> Colour {
    let c = paint([0.; 4], [0., 0., 0., 0.35], plate(p, (middle.0, middle.1 + 1.), (half.0 + 1., half.1 + 1.), round + 1.));
    let c = paint(c, grey(0.52), plate(p, middle, half, round));
    let down = (p.1 - middle.1) / half.1;
    paint(c, grey(0.9 - 0.1 * down), plate(p, (middle.0, middle.1 - 1.2), (half.0 - 0.8, half.1 - 1.8), round - 0.8))
}
fn write(under: Colour, c: Colour, p: V, middle: V, high: f32, text: &str) -> Colour {
    let wide = (text.len() as f32 - 1.) * 0.86 + 0.52;
    let at = ((p.0 - middle.0) / high + wide / 2., (p.1 - middle.1) / high + 0.5);
    paint(under, c, letters(at, text) * high - 1.15)
}
fn arrow(under: Colour, p: V) -> Colour {
    let (x, y) = ((p.0 - 32.).abs(), p.1);
    let inside = (2.0..13.0).contains(&y) && x < 4.5 || (12.0..20.5).contains(&y) && x < 20.5 - y;
    paint(under, WHITE, if inside { 0. } else { 1. })
}
fn at(button: &str, p: V) -> Colour {
    const M: V = (15.5, 15.);
    const LOW: V = (32., 32.);
    let sign = |c: [f32; 3], d: f32| paint(disc(p, M), [c[0], c[1], c[2], 1.], d - 1.25);
    let q = (p.0 - M.0, p.1 - M.1);
    match button {
        "A" => sign([0.56, 0.71, 0.95], line(q, (-5.4, -5.4), (5.4, 5.4)).min(line(q, (-5.4, 5.4), (5.4, -5.4)))),
        "B" => sign([0.96, 0.42, 0.40], (q.0.hypot(q.1) - 6.6).abs()),
        "X" => sign([0.93, 0.56, 0.80], plate(q, (0., 0.), (5.9, 5.9), 0.1).abs()),
        "Y" => sign([0.36, 0.84, 0.70], lines(q, &[(0., -7.4), (6.9, 4.4), (-6.9, 4.4), (0., -7.4)])),
        "LB" | "RB" => write(key(p, (32., 16.), (21., 9.5), 6.), BLACK, p, (32., 14.6), 10., if button == "LB" { "L1" } else { "R1" }),
        "LT" | "RT" => write(key(p, (32., 15.5), (13.5, 12.5), 6.), BLACK, p, (32., 14.3), 11., if button == "LT" { "L2" } else { "R2" }),
        "LS" | "RS" => write(disc(p, M), WHITE, p, M, 11., &button[..1]),
        "LSD" | "RSD" => arrow(write(disc(p, LOW), WHITE, p, (32., 35.), 10., if button == "LSD" { "L3" } else { "R3" }), p),
        // "Options": three lines.
        _ => {
            let c = key(p, (32., 35.), (15., 11.5), 7.);
            paint(c, BLACK, [29f32, 33.5, 38.].iter().map(|&y| line(p, (26., y), (38., y))).fold(f32::MAX, f32::min) - 1.1)
        }
    }
}
/// A button's picture: red, green, blue, and how much it covers.
pub fn picture(button: &str, w: usize, h: usize) -> Vec<[u8; 4]> {
    const FINE: usize = 4;
    (0..w * h).map(|i| {
        let (mut sum, mut cover) = ([0f32; 3], 0f32);
        for n in 0..FINE * FINE {
            let part = |v: usize, n: usize| v as f32 + (n as f32 + 0.5) / FINE as f32;
            let c = at(button, (part(i % w, n % FINE), part(i / w, n / FINE)));
            for k in 0..3 { sum[k] += c[k] * c[3]; }
            cover += c[3];
        }
        let byte = |v: f32| (v * 255. + 0.5) as u8;
        // Around the button: dark, for what is between two points when it is drawn larger.
        let [r, g, b] = sum.map(|s| if cover > 0. { byte(s / cover) } else { 0 });
        [r, g, b, byte(cover / (FINE * FINE) as f32)]
    }).collect()
}
