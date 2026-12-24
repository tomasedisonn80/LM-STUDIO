// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Keys: a grand piano, a brighter piano, an electric piano and a drawbar organ.
//!
//! It plays the channels of FL Keys, whose settings and their order in the saved state are public (DawVert, the
//! manual). The original plays samples; these sounds are computed: struck strings as decaying partials, the electric
//! piano's tine as a sine bent by another, the organ as nine drawbars. How far each setting reaches is Lemon Studio's
//! choice where the manual gives no number.

use crate::def::{def, line, names, sec, Def, Page, Unit};
use crate::instrument;
use crate::parts::{drive, key_hz, semitones, smooth, Noise, Phase, Pole};
use crate::state::{int, put_int};
use crate::voices::{Ctx, Mode, Note, Sound, STEP};

const SOUNDS: [&str; 4] = ["Grand piano", "Bright piano", "Electric piano", "Organ"];
/// The names the file has for them.
const FILE_SOUNDS: [&str; 4] = ["Grand Piano", "mda Piano", "Rhodes (mda ePiano)", "Roto Organ"];

const SOUND: usize = 0;
const DECAY: usize = 1;
const RELEASE: usize = 2;
const HARD: usize = 3;
const HARD_VEL: usize = 4;
const MUFFLE: usize = 5;
const MUFFLE_VEL: usize = 6;
const SENS: usize = 7;
const STEREO: usize = 8;
const TUNE: usize = 9;
const DETUNE: usize = 10;
const STRETCH: usize = 11;
const TREBLE: usize = 12;
const PAN: usize = 13;
const LFO: usize = 14;
const OVERDRIVE: usize = 15;

/// 0.05 to 12 Hz.
fn lfo_hz(v: i32) -> f64 {
    0.05 * 240f64.powf(f64::from(v) / 70000.0)
}

const DEFS: [Def; 16] = [
    names("sound", "Sound", &SOUNDS, 0),
    def("decay", "Decay", "DECAY", Unit::Signed(1000), (-1000, 1000), 0),
    def("release", "Release", "RELEASE", Unit::Signed(1000), (-1000, 1000), 0),
    def("hardness", "Hardness", "HARD", Unit::Signed(1000), (-1000, 1000), 0),
    def("hardness_velocity", "Velocity to hardness", "VEL HARD", Unit::Signed(1000), (-1000, 1000), 0),
    def("muffle", "Muffle", "MUFFLE", Unit::Percent(1000), (0, 1000), 0),
    def("muffle_velocity", "Velocity to muffle", "VEL MUF", Unit::Percent(2000), (0, 2000), 1000),
    def("sensitivity", "Velocity sensitivity", "SENS", Unit::Signed(1000), (-1000, 1000), 0),
    def("stereo", "Stereo", "STEREO", Unit::Percent(2000), (0, 2000), 1000),
    def("tune", "Tune", "TUNE", Unit::Signed(500), (-500, 500), 0),
    def("detune", "Detune", "DETUNE", Unit::Percent(500), (0, 500), 0),
    def("stretch", "Stretch", "STRETCH", Unit::Signed(500), (-500, 500), 0),
    def("treble", "Treble", "TREBLE", Unit::Signed(1000), (-1000, 1000), 0),
    def("pan", "Auto pan and tremolo", "PAN/TREM", Unit::Signed(1000), (-1000, 1000), 0),
    def("lfo", "Auto pan and tremolo speed", "SPEED", Unit::Hertz(lfo_hz), (0, 70000), 45000),
    def("overdrive", "Overdrive", "DRIVE", Unit::Percent(1000), (0, 1000), 0),
];

const PAGE: Page = Page {
    name: "Lemon Keys",
    word: "KEYS",
    about: "Lemon Studio's pianos and organ",
    secs: &[line("SOUND", 1, 1), sec("LENGTH", 1, 2), sec("VELOCITY", 1, 5), line("TUNING AND WIDTH", 1, 4), sec("TONE", 1, 4)],
    picture: None,
    text: None,
};

const PARTIALS: usize = 32;
/// The organ's drawbars, as multiples of the key.
const BARS: [(f32, f32); 9] = [(0.5, 0.7), (1.5, 0.5), (1.0, 1.0), (2.0, 0.6), (3.0, 0.35), (4.0, 0.3), (5.0, 0.12), (6.0, 0.12), (8.0, 0.2)];

pub struct Hammered {
    noise: Noise,
    lfo: Phase,
    tone: [Pole; 2],
}

pub struct Key {
    sound: i32,
    /// Sine and cosine of each partial.
    osc: [(f32, f32); PARTIALS],
    level: [f32; PARTIALS],
    /// How much each keeps in a second, as a rate.
    fall: [f32; PARTIALS],
    /// The partials' multiples of the key.
    ratio: [f32; PARTIALS],
    count: usize,
    /// Cents off, picked at random at the start.
    off: f32,
    gain: f32,
    side: f32,
    muffle: f32,
    poles: [Pole; 2],
    /// A second tine for the electric piano: phases of the carrier and the bell.
    tine: (Phase, Phase, f32),
    gate: f32,
    t: f32,
    knock: Pole,
}

impl Sound for Hammered {
    type Voice = Key;
    type Bank = ();

    fn new(_rate: f32) -> Hammered {
        Hammered { noise: Noise::new(31), lfo: Phase(0.0), tone: Default::default() }
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(32)
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Key {
        let v = |k: usize| c.v[k] as f32 / 1000.0;
        let key = f32::from(n.key);
        let hz = key_hz(key);
        let vel = n.velocity;
        // In the middle the level follows the velocity's square root's square: 0 at the left end.
        let sens = 1.0 + v(SENS);
        // Hardness in keys: the strings sound as those of a lower or higher key would.
        let hard = v(HARD) + v(HARD_VEL) * (vel - 0.75);
        let mut k = Key {
            sound: c.v[SOUND],
            osc: [(0.0, 1.0); PARTIALS],
            level: [0.0; PARTIALS],
            fall: [0.0; PARTIALS],
            ratio: [0.0; PARTIALS],
            count: PARTIALS,
            off: self.noise.next() * c.v[DETUNE] as f32 / 500.0 * 50.0,
            gain: vel.max(0.01).powf(1.3 * sens),
            side: ((key - 60.0) / 60.0).clamp(-1.0, 1.0) * (c.v[STEREO] as f32 / 1000.0).min(2.0) * 0.5,
            muffle: 1.0,
            poles: Default::default(),
            tine: Default::default(),
            gate: 1.0,
            t: 0.0,
            knock: Pole::default(),
        };
        // Muffle closes a low pass, less for a harder note as its velocity knob goes up.
        let muffle = v(MUFFLE) * (1.0 - (v(MUFFLE_VEL) - 1.0) * (vel - 0.5)).clamp(0.0, 2.0);
        k.muffle = smooth(20000.0 * 2f32.powf(-6.0 * muffle.clamp(0.0, 1.0)), c.rate);
        // The decay knob: a quarter to four times the length; at its left end the note does not decay.
        let stretch = if c.v[DECAY] <= -1000 { 0.0 } else { 4f32.powf(-v(DECAY)) };
        match k.sound {
            0 | 1 => {
                let bright = k.sound as f32;
                let stiff = 0.00022 * 2f32.powf((key - 48.0) / 14.0).max(0.4);
                // A hammer's softness rolls the partials off: by the key, the velocity and the hardness.
                let roll = 2600.0 * 2f32.powf(1.6 * (vel - 0.7) + 1.2 * hard + 0.8 * bright) + 1.6 * hz;
                let mut power = 0.0;
                for i in 0..PARTIALS {
                    let m = (i + 1) as f32;
                    let ratio = m * (1.0 + stiff * m * m).sqrt();
                    k.ratio[i] = ratio;
                    let f = hz * ratio;
                    let strike = (std::f32::consts::PI * m * 0.119).sin().abs();
                    k.level[i] = strike * (-f / roll).exp() / m.powf(0.55);
                    power += k.level[i] * k.level[i];
                    // Low strings ring for many seconds, high partials for a fraction of one.
                    k.fall[i] = (0.22 + hz / 700.0 + 0.00065 * f + 0.00000005 * f * f) * stretch * (1.0 - 0.15 * bright);
                    let phase = self.noise.unit();
                    k.osc[i] = (std::f32::consts::TAU * phase).sin_cos();
                }
                let norm = 0.36 / power.sqrt().max(1e-3);
                k.level.iter_mut().for_each(|l| *l *= norm);
            }
            2 => {
                k.count = 0;
                k.tine.2 = 1.1 * 2f32.powf(1.8 * (vel - 0.7) + hard) * (1.0 - (key - 60.0) / 90.0).clamp(0.2, 1.4);
                k.fall[0] = (0.35 + hz / 900.0) * stretch;
            }
            _ => {
                k.count = BARS.len();
                for (i, (ratio, level)) in BARS.into_iter().enumerate() {
                    k.ratio[i] = ratio;
                    k.level[i] = level * 0.13 * if ratio > 2.0 { 2f32.powf(hard) } else { 1.0 };
                    // An organ sounds on unless the decay is turned up from the left.
                    k.fall[i] = if c.v[DECAY] > -1000 { 0.0 } else { stretch };
                }
            }
        }
        k
    }

    fn render(&mut self, k: &mut Key, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let len = l.len();
        let dt = len as f32 / c.rate;
        // Stretch starts at C#5 and grows with the square of the distance, as in the open source mda Piano by the same
        // author; the piano's highest key gets the knob's cents.
        let above = ((n.pitch - 60.0) / 48.0).max(0.0).powi(2);
        let cents = c.v[TUNE] as f32 / 5.0 + k.off + c.v[STRETCH] as f32 / 10.0 * above;
        let hz = n.hz() * semitones(cents / 100.0);
        let mut out = [0.0f32; STEP];
        let mut alive = 0.0f32;
        if k.sound == 2 {
            // The tine: a sine bent by one at its own pitch, and a short bell fourteen times as high.
            let step = hz / c.rate;
            let ring = (-k.fall[0] * k.t).exp();
            let (bend, bell) = (k.tine.2 * (-k.t * (1.2 + hz / 500.0)).exp() * 0.32, 0.055 * k.tine.2 * (-k.t * 9.0).exp());
            let bell = if step * 14.0 < 0.45 { bell } else { 0.0 };
            for o in &mut out[..len] {
                let (a, b) = (k.tine.0.step(step), k.tine.1.step(step * 14.0));
                *o = 0.42 * ring * crate::parts::sine(a + bend * crate::parts::sine(a) + bell * crate::parts::sine(b));
            }
            alive = ring;
        } else {
            for i in 0..k.count {
                let step = hz * k.ratio[i] / c.rate;
                if step >= 0.46 {
                    continue;
                }
                let (s, q) = (std::f32::consts::TAU * step).sin_cos();
                let (mut x, mut y) = k.osc[i];
                let from = k.level[i];
                k.level[i] *= (-dt * k.fall[i]).exp();
                // Two strings slightly apart: the first part of the note falls faster, then it sings on.
                let slope = (k.level[i] - from) / len as f32;
                for (j, o) in out[..len].iter_mut().enumerate() {
                    *o += x * (from + slope * j as f32);
                    (x, y) = (x * q + y * s, y * q - x * s);
                }
                k.osc[i] = (x, y);
                alive = alive.max(k.level[i]);
            }
        }
        let click = smooth(1100.0, c.rate);
        let knock = match k.sound {
            0 | 1 => 0.10,
            2 => 0.03,
            _ => 0.02,
        };
        let release = if k.sound == 3 { 0.03 } else { 0.18 * 8f32.powf(c.v[RELEASE] as f32 / 1000.0) };
        // The highest strings have no dampers.
        let damped = !n.on && (k.sound != 0 && k.sound != 1 || n.key < 90);
        let (gl, gr) = ((1.0 - k.side).min(1.0), (1.0 + k.side).min(1.0));
        let fade = (-6.0 / (release * c.rate)).exp();
        for i in 0..len {
            let thud = k.knock.step(self.noise.next() * (-k.t * 90.0).exp() * knock, click);
            let attack = (k.t * if k.sound == 3 { 250.0 } else { 900.0 }).min(1.0);
            let x = k.poles[0].step((out[i] * attack + thud) * k.gain, k.muffle);
            let x = k.poles[1].step(x, k.muffle) * k.gate;
            if damped {
                k.gate *= fade;
            }
            k.t += 1.0 / c.rate;
            l[i] += x * gl;
            r[i] += x * gr;
        }
        k.gate > 1e-3 && alive > 2e-4
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let v = |k: usize| c.v[k] as f32 / 1000.0;
        let edge = smooth(2500.0, c.rate);
        // Twelve dB either way.
        let treble = 4f32.powf(v(TREBLE)) - 1.0;
        let t = self.lfo.step(lfo_hz(c.v[LFO]) as f32 * l.len() as f32 / c.rate);
        let wave = crate::parts::sine(t);
        let depth = v(PAN).abs();
        let (gl, gr) = if c.v[PAN] < 0 {
            // To the left of the middle the sound moves from side to side, to the right it swells.
            (1.0 - depth * (0.5 + 0.5 * wave), 1.0 - depth * (0.5 - 0.5 * wave))
        } else {
            let g = 1.0 - depth * (0.5 + 0.5 * wave);
            (g, g)
        };
        for (x, pole, g) in [(l, 0, gl), (r, 1, gr)] {
            for s in x {
                let low = self.tone[pole].step(*s, edge);
                *s = drive(*s + (*s - low) * treble, v(OVERDRIVE)) * g;
            }
        }
    }

    fn reset(&mut self) {
        self.tone = Default::default();
    }
}

/// Where the ints start: after the version and the sound's name (a byte's length and the text).
fn ints(own: &[u8]) -> usize {
    5 + usize::from(own.get(4).copied().unwrap_or(0))
}

instrument!(Keys, Hammered, PAGE, DEFS, "lemon-keys", b"LemonStudioKeysI", [Synthesizer], &["FL Keys"],
    const LAYOUT_KNOWN: bool = true;,
    fn read(own: &[u8], v: &mut [i32]) {
        let at = ints(own);
        let name = String::from_utf8_lossy(own.get(5..at).unwrap_or_default()).to_ascii_lowercase();
        v[SOUND] = if name.contains("rhodes") || name.contains("epiano") || name.contains("wurl") || name.contains("electric") {
            2
        } else if name.contains("organ") {
            3
        } else if name.contains("mda") {
            1
        } else {
            0
        };
        for (k, v) in v.iter_mut().enumerate().skip(1) {
            *v = int(own, at + 4 * (k - 1)).unwrap_or(*v);
        }
    },
    fn fl_blank() -> Vec<u8> {
        let name = FILE_SOUNDS[0].as_bytes();
        let mut b = vec![0; 4];
        b.push(name.len() as u8);
        b.extend(name);
        b.extend([0; 60]);
        b
    },
    fn write(own: &mut Vec<u8>, k: usize, v: i32) {
        if k == SOUND {
            let name = FILE_SOUNDS[v.clamp(0, 3) as usize].as_bytes();
            let end = ints(own).min(own.len());
            if own.len() >= 5 {
                own.splice(4..end, std::iter::once(name.len() as u8).chain(name.iter().copied()));
            }
        } else {
            let at = ints(own);
            put_int(own, at + 4 * (k - 1), v);
        }
    }
);
