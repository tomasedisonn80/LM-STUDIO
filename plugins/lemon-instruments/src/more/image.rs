// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Image Synth: a line runs over a picture from left to right, every row a sine and every pixel its loudness, red
//! on the left and green on the right.
//!
//! It plays the channels of FL's BeepMap, whose manual page its controls follow. The project file holds the picture
//! itself in a layout that is not public: a file's bytes are kept, and the picture has to be chosen again. PNG, JPEG
//! and BMP files open.

use std::sync::Arc;

use crate::def::{def, line, names, sec, switch, Def, Line, Page, Unit, FILE};
use crate::instrument;
use crate::parts::{semitones, sine, Noise};
use crate::state;
use crate::voices::{Ctx, Mode, Note, Sound};

const FREQ: usize = 0;
const LENGTH: usize = 1;
const SCALE: usize = 2;
const BLUE: usize = 3;
const GRAINY: usize = 4;
const LOOP: usize = 5;
const WIDEN: usize = 6;
const HEIGHT: usize = 7;
const VOLUME: usize = 8;
const SIZE: usize = 9;

/// A pixel lasts 1 ms to 1 s.
fn length(v: i32) -> f64 {
    0.001 * 1000f64.powf(f64::from(v) / 1000.0)
}

/// The lowest row, Hz.
const LOWEST: f32 = 55.0;

/// The highest row: 1 to 8 octaves above the lowest.
fn highest(v: i32) -> f64 {
    f64::from(LOWEST) * 2f64.powf(1.0 + 7.0 * f64::from(v) / 1000.0)
}

const DEFS: [Def; SIZE] = [
    def("frequency", "Frequency range", "FREQ", Unit::Hertz(highest), (0, 1000), 700),
    def("length", "Length of a pixel", "LENGTH", Unit::Time(length), (0, 1000), 560),
    names("scale", "Scale", &["Hertz", "Pitch"], 1),
    switch("use_blue", "Use blue", "BLUE", false),
    switch("grainy", "Grainy", "GRAINY", false),
    switch("loop", "Loop", "LOOP", true),
    crate::def::mid("widen", "Widen", "WIDEN", 0),
    def("height", "Most rows", "HEIGHT", Unit::Count, (8, MOST as i32), 96),
    crate::def::pct("volume", "Volume", "VOLUME", 700),
];

const PAGE: Page = Page {
    name: "Lemon Image Synth",
    word: "IMAGE",
    about: "Lemon Studio's synthesizer that plays a picture",
    secs: &[line("PICTURE", 1, 6), sec("OUT", 1, 3)],
    picture: None,
    text: Some(Line { id: FILE, heading: "PICTURE FILE", show, edit: |b, t| state::with_text(b, SIZE, t) }),
};

fn show(b: &[u8]) -> (String, String) {
    let text = state::text(b, SIZE).trim();
    let status = if text.is_empty() {
        "Its own picture plays. Click to choose a PNG, JPEG or BMP file, or drop one here"
    } else if std::path::Path::new(text).is_file() {
        "Click to choose another picture, or drop one here"
    } else {
        "This file is not there"
    };
    (text.into(), status.into())
}

/// Rows at most, and columns.
const MOST: usize = 256;
const WIDEST: usize = 16384;

/// A picture, `0xRRGGBB` from the top left.
pub struct Image {
    w: usize,
    h: usize,
    px: Vec<u32>,
}

impl Image {
    fn read(path: &str) -> Option<Image> {
        let bytes = std::fs::read(path.trim()).ok()?;
        let (w, h, px) = match &bytes[..] {
            [0x89, b'P', b'N', b'G', ..] => os_ui::Canvas::decode_png(&bytes)?,
            [0xff, 0xd8, ..] => jpeg(&bytes)?,
            [b'B', b'M', ..] => bmp(&bytes)?,
            _ => return None,
        };
        (w > 0 && h > 0 && w <= WIDEST).then_some(Image { w, h, px })
    }

    /// The picture a new instance has: arcs that cross, some of them drifting over to the other side.
    fn own() -> Image {
        let (w, h) = (96usize, 96usize);
        let mut px = vec![0u32; w * h];
        for (n, (from, to, bow)) in
            [(10.0f32, 10.0, 0.0f32), (22.0, 22.0, 0.0), (29.0, 34.0, 6.0), (46.0, 34.0, -5.0), (58.0, 70.0, 8.0), (82.0, 53.0, 4.0)]
                .into_iter()
                .enumerate()
        {
            for x in 0..w {
                let t = x as f32 / w as f32;
                let row = from + (to - from) * t + bow * sine(t * 0.5);
                let level = (0.5 - 0.5 * sine((t * (1 + n % 3) as f32 + n as f32 * 0.21).fract() * 1.0 + 0.25)) * (1.0 - n as f32 * 0.1);
                let side = 0.5 + 0.5 * sine((t + n as f32 * 0.37).fract());
                let y = h - 1 - (row.round() as usize).min(h - 1);
                px[y * w + x] = ((level * side * 255.0) as u32) << 16 | ((level * (1.0 - side) * 255.0) as u32) << 8 | (40 * n as u32);
            }
        }
        Image { w, h, px }
    }
}

fn jpeg(b: &[u8]) -> Option<(usize, usize, Vec<u32>)> {
    let mut d = jpeg_decoder::Decoder::new(b);
    d.read_info().ok()?;
    let info = d.info()?;
    let (w, h) = (usize::from(info.width), usize::from(info.height));
    if w * h > 40_000_000 {
        return None;
    }
    let data = d.decode().ok()?;
    let rgb = |r: u8, g: u8, b: u8| u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
    let px = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => data.chunks_exact(3).map(|p| rgb(p[0], p[1], p[2])).collect(),
        jpeg_decoder::PixelFormat::L8 => data.iter().map(|&p| rgb(p, p, p)).collect(),
        _ => return None,
    };
    Some((w, h, px))
}

/// An uncompressed Windows bitmap of 8 (with a palette), 24 or 32 bits.
fn bmp(b: &[u8]) -> Option<(usize, usize, Vec<u32>)> {
    let int = |at| state::int(b, at);
    let half = |at: usize| b.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]));
    let (data, head) = (int(10)? as usize, int(14)? as usize);
    let (w, tall) = (int(18)?, int(22)?);
    let (bits, packed) = (usize::from(half(28)?), int(30)?);
    if w <= 0 || tall == 0 || w as usize > WIDEST || tall.unsigned_abs() > 65535 || !(packed == 0 || packed == 3 && bits == 32) {
        return None;
    }
    let (w, h) = (w as usize, tall.unsigned_abs() as usize);
    let row = (w * bits).div_ceil(32) * 4;
    let rgb = |at: usize| b.get(at..at + 3).map(|p| u32::from(p[2]) << 16 | u32::from(p[1]) << 8 | u32::from(p[0]));
    // Checked before anything as large as the header says is made.
    if b.len() < data.checked_add(row.checked_mul(h)?)? {
        return None;
    }
    let mut px = Vec::with_capacity(w * h);
    for y in 0..h {
        // From the bottom up, unless the height is negative.
        let at = data + row * if tall > 0 { h - 1 - y } else { y };
        for x in 0..w {
            px.push(match bits {
                8 => rgb(14 + head + 4 * usize::from(b[at + x]))?,
                24 | 32 => rgb(at + x * bits / 8)?,
                _ => return None,
            });
        }
    }
    Some((w, h, px))
}

pub struct Player {
    image: Option<Arc<Image>>,
    own: Arc<Image>,
    noise: Noise,
}

pub struct Voice {
    /// Each row's phase (0..1), its levels now and its grain's length and place in cycles.
    phase: Box<[f32; MOST]>,
    level: Box<[[f32; 2]; MOST]>,
    grain: Box<[(f32, f32); MOST]>,
    /// Columns gone by.
    at: f64,
    gate: f32,
}

impl Sound for Player {
    type Voice = Voice;
    type Bank = Image;

    fn new(_rate: f32) -> Player {
        Player { image: None, own: Arc::new(Image::own()), noise: Noise::new(31) }
    }
    fn load(text: &str) -> Option<Image> {
        Image::read(text)
    }
    fn take(&mut self, bank: Option<Arc<Image>>) -> Option<Arc<Image>> {
        std::mem::replace(&mut self.image, bank)
    }
    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(12)
    }

    fn start(&mut self, _n: &Note, _c: &Ctx) -> Voice {
        let mut phase = Box::new([0.0; MOST]);
        // Rows that start together would click.
        phase.iter_mut().for_each(|p| *p = self.noise.unit());
        let mut grain = Box::new([(0.0, 0.0); MOST]);
        grain.iter_mut().for_each(|g| *g = (0.5 + self.noise.unit(), self.noise.unit()));
        Voice { phase, level: Box::new([[0.0; 2]; MOST]), grain, at: 0.0, gate: 0.0 }
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let image = self.image.as_ref().unwrap_or(&self.own);
        let rows = image.h.min(c.v[HEIGHT] as usize);
        let len = l.len();
        let pixel = length(c.v[LENGTH]) * f64::from(c.rate);
        let over = v.at >= image.w as f64;
        if over && c.on(LOOP) {
            v.at %= image.w as f64;
        }
        let silent = v.at >= image.w as f64;
        let x = (v.at as usize).min(image.w - 1);
        let bend = semitones(n.pitch - 60.0);
        let top = highest(c.v[FREQ]) as f32;
        let octaves = (top / LOWEST).log2();
        let apart = 1.0 / (rows.max(2) - 1) as f32;
        // Long pixels fade into each other in a few ms, short ones as fast as they come.
        let slew = 1.0 / (0.006 * c.rate).min(pixel as f32).max(len as f32) * len as f32;
        let gain = 0.3 * n.velocity * c.n(VOLUME);
        let side = c.n(WIDEN);
        let before = v.gate;
        v.gate = if n.on && !silent { (v.gate + len as f32 / (0.004 * c.rate)).min(1.0) } else { (v.gate - len as f32 / (0.02 * c.rate)).max(0.0) };
        let grainy = c.on(GRAINY);
        let every = len as f32 / (pixel as f32).max(0.008 * c.rate);
        let (mut a, mut b) = ([0.0f32; crate::voices::STEP], [0.0f32; crate::voices::STEP]);
        for k in 0..rows {
            let y = image.h - 1 - k * image.h / rows;
            let p = image.px[y * image.w + x];
            let part = |shift: u32| (p >> shift & 255) as f32 / 255.0;
            let mut t = k as f32 * apart;
            if c.on(BLUE) {
                // Up to four rows higher.
                t += 4.0 * part(0) * apart;
            }
            let hz = if c.v[SCALE] == 0 { LOWEST + (top - LOWEST) * t } else { LOWEST * 2f32.powf(octaves * t) } * bend;
            let mut want = if silent || hz > c.rate * 0.45 { [0.0; 2] } else { [part(16), part(8)] };
            // The middle a pair of colours shares moves apart, or together below 0.
            let (m, s) = (0.5 * (want[0] + want[1]), 0.5 * (want[0] - want[1]));
            let s = s * (1.0 + side) + if side > 0.0 { 0.5 * m * side * if k % 2 == 0 { 1.0 } else { -1.0 } } else { 0.0 };
            want = [(m + s).max(0.0), (m - s).max(0.0)];
            if grainy {
                let g = &mut v.grain[k];
                g.1 += every / g.0;
                if g.1 >= 1.0 {
                    *g = (0.4 + 1.2 * self.noise.unit(), 0.0);
                }
                let e = 0.5 - 0.5 * sine(g.1 + 0.25);
                want = want.map(|w| w * e * e);
            }
            let now = v.level[k];
            let next: [f32; 2] = std::array::from_fn(|s| now[s] + (want[s] - now[s]) * slew.min(1.0));
            v.level[k] = next;
            let step = hz / c.rate;
            if now[0] + now[1] + next[0] + next[1] < 1e-5 {
                v.phase[k] = (v.phase[k] + step * len as f32).fract();
                continue;
            }
            // A sine by turning a point round a circle.
            let (sin, cos) = (std::f32::consts::TAU * v.phase[k]).sin_cos();
            let (ds, dc) = (std::f32::consts::TAU * step).sin_cos();
            let (mut y, mut z) = (sin, cos);
            let d = 1.0 / len as f32;
            for i in 0..len {
                let t = i as f32 * d;
                a[i] += y * (now[0] + (next[0] - now[0]) * t);
                b[i] += y * (now[1] + (next[1] - now[1]) * t);
                (y, z) = (y * dc + z * ds, z * dc - y * ds);
            }
            v.phase[k] = (v.phase[k] + step * len as f32).fract();
        }
        for i in 0..len {
            let g = gain * (before + (v.gate - before) * i as f32 / len as f32);
            l[i] += a[i] * g;
            r[i] += b[i] * g;
        }
        v.at += len as f64 / pixel;
        v.gate > 0.0 || (n.on && !silent)
    }
}

instrument!(ImageSynth, Player, PAGE, self::DEFS, "lemon-image-synth", b"LemonStudioImage", [Synthesizer], &["BeepMap"]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deep::check;

    #[test]
    fn every_setting_counts() {
        check::every_setting_counts::<ImageSynth>(&[("length", 100)], &[], 1.0);
    }

    /// A bitmap 2 wide and 4 high: red at the bottom left, green one row up on the right.
    fn small() -> Vec<u8> {
        let mut b = b"BM".to_vec();
        for x in [86i32, 0, 54, 40, 2, 4] {
            b.extend(x.to_le_bytes());
        }
        b.extend([1, 0, 24, 0]);
        b.extend([0; 24]);
        for (x, y) in [([0, 0, 255], [0, 0, 0]), ([0, 0, 0], [0, 255, 0]), ([0; 3], [0; 3]), ([0; 3], [0; 3])] {
            b.extend(x.iter().chain(&y).chain(&[0, 0]));
        }
        b
    }

    #[test]
    fn red_plays_left_and_green_right_at_their_rows() {
        let path = std::env::temp_dir().join(format!("lemon-image-{}.bmp", std::process::id()));
        std::fs::write(&path, small()).unwrap();
        let set = [("length", 1000), ("loop", 0), ("scale", 1)];
        let h = check::play::<ImageSynth>(&set, path.to_str().unwrap(), &[(60, 0.8, 0.0, 3.0)], 2.5, 0.0);
        std::fs::remove_file(&path).unwrap();
        let high = LOWEST * (highest(700) as f32 / LOWEST).powf(1.0 / 3.0);
        assert!(h.tone(LOWEST, 0.1, 0.9) > 20.0 * h.tone(high, 0.1, 0.9));
        let r = check::Heard { l: h.r.clone(), r: h.l.clone(), rings: h.rings };
        assert!(r.tone(high, 1.1, 1.9) > 20.0 * r.tone(LOWEST, 1.1, 1.9));
        assert!(h.rms(1.1, 1.9) < 1e-3 && r.rms(0.1, 0.9) < 1e-3 && h.rms(2.2, 2.5) < 1e-3);
        for n in 0..small().len() {
            bmp(&small()[..n]);
        }
    }
}
