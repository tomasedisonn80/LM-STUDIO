// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon String: a click or a noise sets two strings going (delay lines with losses at both ends), each heard by a
//! second pickup, and they ring in a body of eight resonances; then delay, chorus and reverb.
//!
//! It plays the channels of FL's Sakura, whose manual page its controls follow. Scales are Lemon Studio's. The saved state's layout is not public: a file's bytes are
//! kept, and only the kind of patch is guessed from its name.

use super::{
    adsr, cents, count, echo_time, patch_of, rate, room_time, sides, speed, table, times, Echoes, Echoing, Hall, Patch,
    Sway, SYNCS,
};
use crate::def::{hertz, line, mid, names, pct, sec, switch, tab, time, Def, Page};
use crate::instrument;
use crate::parts::{drive, key_hz, Adsr, Chorus, Env, Noise, Svf, Tuned};
use crate::voices::{Ctx, Mode, Note, Sound, STEP};

const RATIOS: [&str; 13] = ["1/2", "2/3", "3/4", "1/1", "6/5", "5/4", "4/3", "3/2", "5/3", "2/1", "5/2", "3/1", "4/1"];
const RATIO: [f32; 13] = [0.5, 2.0 / 3.0, 0.75, 1.0, 1.2, 1.25, 4.0 / 3.0, 1.5, 5.0 / 3.0, 2.0, 2.5, 3.0, 4.0];

const SOURCES: [&str; 9] =
    ["---", "Envelope", "LFO", "Mod wheel", "Pitch wheel", "Velocity", "Key", "Aftertouch", "Release"];
const TARGETS: [&str; 16] = [
    "---",
    "LFO amount",
    "Level",
    "Pan",
    "Pitch",
    "Low cut",
    "High cut",
    "High cut attack",
    "High cut decay",
    "String 1 decay",
    "String 2 decay",
    "Both decays",
    "String 1 damping",
    "String 2 damping",
    "Both dampings",
    "Noise rate",
];

const fn from(id: &'static str, name: &'static str, start: i32) -> Def {
    names(id, name, &SOURCES, start)
}
const fn to(id: &'static str, name: &'static str, start: i32) -> Def {
    names(id, name, &TARGETS, start)
}
const fn body(id: &'static str, name: &'static str, start: i32) -> Def {
    hertz(id, name, "FREQ", start)
}

table! {
    X_NOISE = pct("exciter_noise", "Click to noise", "NOISE", 250),
    X_RATE = pct("noise_rate", "Noise rate", "RATE", 700),
    H_CUT = hertz("high_cut", "High cut", "HI CUT", 750),
    H_RES = pct("high_cut_resonance", "High cut resonance", "RESO", 0),
    H_DRIVE = pct("overdrive", "Overdrive", "DRIVE", 0),
    H_ATT = time("exciter_attack", "Exciter attack", "A", 0),
    H_DEC = time("exciter_decay", "Exciter decay", "D", 220),
    H_SUS = pct("exciter_sustain", "Exciter sustain", "S", 0),
    L_CUT = hertz("low_cut", "Low cut", "LO CUT", 100),
    L_RES = pct("low_cut_resonance", "Low cut resonance", "RESO", 0),
    S1_DECAY = times("string1_decay", "String 1 decay", "DECAY", ring, 700),
    S1_FLIP = switch("string1_flip", "String 1 reflects upside down", "-/+", false),
    S1_DAMP = pct("string1_damping", "String 1 damping", "AMOUNT", 350),
    S1_SHARP = pct("string1_sharpness", "String 1 damping sharpness", "SHARP", 300),
    S1_OFFSET = mid("string1_offset", "String 1 far end's damping", "OFFSET", 0),
    S1_LEVEL = mid("string1_pickup", "String 1 second pickup", "PICKUP 2", 400),
    S1_FEED = pct("string1_feedback", "String 1 pickup feedback", "FEEDBACK", 0),
    S2_DECAY = times("string2_decay", "String 2 decay", "DECAY", ring, 700),
    S2_FLIP = switch("string2_flip", "String 2 reflects upside down", "-/+", false),
    S2_DAMP = pct("string2_damping", "String 2 damping", "AMOUNT", 350),
    S2_SHARP = pct("string2_sharpness", "String 2 damping sharpness", "SHARP", 300),
    S2_OFFSET = mid("string2_offset", "String 2 far end's damping", "OFFSET", 0),
    S2_LEVEL = mid("string2_pickup", "String 2 second pickup", "PICKUP 2", 400),
    S2_FEED = pct("string2_feedback", "String 2 pickup feedback", "FEEDBACK", 0),
    S2_RATIO = names("string2_ratio", "String 2 ratio", &RATIOS, 3),
    S2_FINE = cents("string2_fine", "String 2 detune", "FINE", (-50, 50), 3),
    MIX = pct("mix", "String 1 to 2", "MIX", 400),
    SPREAD = mid("spread", "Stereo spread", "SPREAD", 300),
    SATURATION = pct("saturation", "Saturation", "SATUR", 0),
    A_ATT = time("amp_attack", "Attack", "A", 0),
    A_DEC = time("amp_decay", "Decay", "D", 500),
    A_SUS = pct("amp_sustain", "Sustain", "S", 1000),
    A_REL = time("amp_release", "Release", "R", 330),
    B1 = body("body1_freq", "Resonance 1", 240),
    B1_FB = pct("body1_feedback", "Resonance 1 feedback", "FB", 300),
    B2 = body("body2_freq", "Resonance 2", 330),
    B2_FB = pct("body2_feedback", "Resonance 2 feedback", "FB", 350),
    B3 = body("body3_freq", "Resonance 3", 420),
    B3_FB = pct("body3_feedback", "Resonance 3 feedback", "FB", 250),
    B4 = body("body4_freq", "Resonance 4", 480),
    B4_FB = pct("body4_feedback", "Resonance 4 feedback", "FB", 200),
    B5 = body("body5_freq", "Resonance 5", 550),
    B5_FB = pct("body5_feedback", "Resonance 5 feedback", "FB", 0),
    B6 = body("body6_freq", "Resonance 6", 630),
    B6_FB = pct("body6_feedback", "Resonance 6 feedback", "FB", 0),
    B7 = body("body7_freq", "Resonance 7", 700),
    B7_FB = pct("body7_feedback", "Resonance 7 feedback", "FB", 0),
    B8 = body("body8_freq", "Resonance 8", 780),
    B8_FB = pct("body8_feedback", "Resonance 8 feedback", "FB", 0),
    E_ATT = time("env_attack", "Envelope attack", "A", 200),
    E_DEC = time("env_decay", "Envelope decay", "D", 500),
    E_SUS = pct("env_sustain", "Envelope sustain", "S", 500),
    E_REL = time("env_release", "Envelope release", "R", 300),
    LFO = rate("lfo_rate", "LFO rate", "RATE", 700),
    M1_FROM = from("matrix1_source", "Matrix 1 source", 5),
    M1 = mid("matrix1_amount", "Matrix 1 amount", "AMOUNT", 200),
    M1_TO = to("matrix1_dest", "Matrix 1 destination", 6),
    M2_FROM = from("matrix2_source", "Matrix 2 source", 3),
    M2 = mid("matrix2_amount", "Matrix 2 amount", "AMOUNT", 0),
    M2_TO = to("matrix2_dest", "Matrix 2 destination", 4),
    M3_FROM = from("matrix3_source", "Matrix 3 source", 0),
    M3 = mid("matrix3_amount", "Matrix 3 amount", "AMOUNT", 0),
    M3_TO = to("matrix3_dest", "Matrix 3 destination", 0),
    M4_FROM = from("matrix4_source", "Matrix 4 source", 0),
    M4 = mid("matrix4_amount", "Matrix 4 amount", "AMOUNT", 0),
    M4_TO = to("matrix4_dest", "Matrix 4 destination", 0),
    M5_FROM = from("matrix5_source", "Matrix 5 source", 0),
    M5 = mid("matrix5_amount", "Matrix 5 amount", "AMOUNT", 0),
    M5_TO = to("matrix5_dest", "Matrix 5 destination", 0),
    M6_FROM = from("matrix6_source", "Matrix 6 source", 0),
    M6 = mid("matrix6_amount", "Matrix 6 amount", "AMOUNT", 0),
    M6_TO = to("matrix6_dest", "Matrix 6 destination", 0),
    M7_FROM = from("matrix7_source", "Matrix 7 source", 0),
    M7 = mid("matrix7_amount", "Matrix 7 amount", "AMOUNT", 0),
    M7_TO = to("matrix7_dest", "Matrix 7 destination", 0),
    M8_FROM = from("matrix8_source", "Matrix 8 source", 0),
    M8 = mid("matrix8_amount", "Matrix 8 amount", "AMOUNT", 0),
    M8_TO = to("matrix8_dest", "Matrix 8 destination", 0),
    TRANSPOSE = count("transpose", "Transpose", "TRANSP", (-36, 36), 0),
    TUNE = cents("tune", "Tune", "TUNE", (-50, 50), 0),
    POLY = count("polyphony", "Polyphony", "POLY", (1, 24), 12),
    VOLUME = pct("volume", "Volume", "VOLUME", 700),
    D_ON = switch("delay_on", "Delay", "ON", false),
    D_TIME = times("delay_time", "Delay time", "TIME", echo_time, 850),
    D_SYNC = names("delay_sync", "Delay sync", &SYNCS, 0),
    D_FEED = pct("delay_feedback", "Delay feedback", "FDBK", 350),
    D_MIX = pct("delay_mix", "Delay mix", "MIX", 250),
    C_ON = switch("chorus_on", "Chorus", "ON", false),
    C_DEPTH = pct("chorus_depth", "Chorus depth", "DEPTH", 300),
    C_SPEED = rate("chorus_speed", "Chorus speed", "SPEED", 380),
    C_MIX = pct("chorus_mix", "Chorus mix", "MIX", 400),
    R_ON = switch("reverb_on", "Reverb", "ON", true),
    R_DECAY = times("reverb_decay", "Reverb decay", "DECAY", room_time, 450),
    R_COLOR = hertz("reverb_color", "Reverb color", "COLOR", 800),
    R_MIX = pct("reverb_mix", "Reverb mix", "MIX", 150),
}

/// How long a string rings: 0.02 to 40 s.
fn ring(v: i32) -> f64 {
    0.02 * 2000f64.powf(f64::from(v) / 1000.0)
}

const PAGE: Page = Page {
    name: "Lemon String",
    word: "STRING",
    about: "Lemon Studio's modelled strings: plucked, struck and bowed",
    secs: &[
        tab("STRINGS", "TOUCH", 1, 10),
        line("STRING 1", 1, 7),
        line("STRING 2", 1, 9),
        line("BOTH", 1, 3),
        sec("ENVELOPE", 1, 4),
        tab("BODY & FX", "RESONANCES", 2, 16),
        line("DELAY", 1, 5),
        sec("CHORUS", 1, 4),
        line("REVERB", 1, 4),
        tab("MODULATION", "ENVELOPE", 1, 4),
        sec("LFO", 1, 1),
        line("MATRIX 1-4", 1, 12),
        line("MATRIX 5-8", 1, 12),
        sec("MASTER", 1, 4),
    ],
    picture: None,
    text: None,
};

/// The deepest string: 16 Hz at 96 kHz.
const LONGEST: usize = 8192;

/// One string: a loop as long as its period, losing highs at both ends.
pub(crate) struct Wire {
    buf: Box<[f32; LONGEST]>,
    at: usize,
    /// The poles of the near and the far end.
    ends: [[f32; 2]; 2],
    /// The pickup's comb.
    comb: f32,
}

#[derive(Clone, Copy)]
pub(crate) struct Tight {
    /// Samples round the loop, without the filters' own delay and the step they are written with.
    length: f32,
    gain: f32,
    poles: [f32; 2],
    sharp: f32,
    pickup: f32,
    level: f32,
    feed: f32,
}

impl Wire {
    pub(crate) fn new() -> Wire {
        Wire { buf: vec![0.0; LONGEST].into_boxed_slice().try_into().unwrap(), at: 0, ends: [[0.0; 2]; 2], comb: 0.0 }
    }
    pub(crate) fn still(&mut self) {
        self.buf.fill(0.0);
        self.ends = [[0.0; 2]; 2];
        self.comb = 0.0;
    }
    /// Between samples by a cubic, which keeps the highs.
    fn read(&self, back: f32) -> f32 {
        let back = back.clamp(2.0, (LONGEST - 4) as f32);
        let (i, f) = (back as usize, back.fract());
        let p = |k: usize| self.buf[self.at.wrapping_sub(k) & (LONGEST - 1)];
        let (a, b, c, d) = (p(i - 1), p(i), p(i + 1), p(i + 2));
        let (g, h, j) = (f + 1.0, f - 1.0, f - 2.0);
        a * (-f * h * j / 6.0) + b * (g * h * j / 2.0) + c * (-g * f * j / 2.0) + d * (g * f * h / 6.0)
    }
    pub(crate) fn step(&mut self, x: f32, t: &Tight) -> f32 {
        let mut y = self.read(t.length);
        for (end, &c) in self.ends.iter_mut().zip(&t.poles) {
            end[0] += (y - end[0]) * c;
            end[1] += (end[0] - end[1]) * c;
            y = end[0] + (end[1] - end[0]) * t.sharp;
        }
        y = x + y * t.gain;
        self.at = (self.at + 1) & (LONGEST - 1);
        self.buf[self.at] = y;
        // The second pickup stands further along: a comb, fed back on itself.
        let other = self.read(t.pickup) + self.comb * t.feed;
        self.comb = other;
        y - t.level * other
    }
}

/// How a string of `hz` is set: its loop's length makes up for what its end filters delay.
#[allow(clippy::too_many_arguments)]
pub(crate) fn tight(
    hz: f32,
    decay: f32,
    flip: bool,
    damp: f32,
    sharp: f32,
    offset: f32,
    level: f32,
    feed: f32,
    rate: f32,
) -> Tight {
    let hz = hz.clamp(16.0, rate * 0.2);
    // Damping lowers the ends' corner from far above the note to near it, more for high notes' share of it.
    let corner = |d: f32| {
        let f = hz * 2.0 + 18000.0 * (1.0 - d.clamp(0.0, 1.0)).powf(3.0);
        crate::parts::smooth(f.min(rate * 0.45), rate)
    };
    let poles = [corner(damp), corner(damp + offset * 0.5)];
    let w = std::f32::consts::TAU * hz / rate;
    let mut delay = 0.0;
    let mut loss = 1.0;
    for c in poles {
        // One pole, then partly a second: the phase and the size of (1 - s) H + s H².
        let (re, im) = (1.0 - (1.0 - c) * w.cos(), (1.0 - c) * w.sin());
        let d = re * re + im * im;
        let (hr, hi) = (c * re / d, -c * im / d);
        let (r2, i2) = (hr * hr - hi * hi, 2.0 * hr * hi);
        let (r, i) = (hr + (r2 - hr) * sharp, hi + (i2 - hi) * sharp);
        delay += -i.atan2(r) / w;
        loss *= r.hypot(i);
    }
    // Upside down the loop sounds an octave lower with odd partials only: half the length keeps the note.
    let period = rate / hz * if flip { 0.5 } else { 1.0 };
    let turns = decay * rate / period;
    let gain = 10f32.powf(-3.0 / turns.max(0.5)) / loss.max(0.2);
    Tight {
        length: (period - delay - 1.0).max(2.0),
        gain: gain.min(1.0) * if flip { -1.0 } else { 1.0 },
        poles,
        sharp,
        pickup: (period * 0.21).max(2.0),
        level,
        feed: 0.9 * feed,
    }
}

struct Pair {
    wires: [Wire; 2],
    /// When it last sounded.
    seen: u64,
}

pub struct Model {
    pairs: Vec<Pair>,
    noise: Noise,
    echoes: Echoes,
    chorus: Chorus,
    hall: Hall,
    body: [[Svf; 2]; 8],
}

pub struct Voice {
    pair: usize,
    amp: Env,
    env: Env,
    touch: Env,
    lfo: Sway,
    high: Svf,
    low: Svf,
    /// The noise's step, its level now and before.
    due: f32,
    held: [f32; 2],
    click: bool,
    quiet: u32,
}

const PAIRS: usize = 26;

impl Sound for Model {
    type Voice = Voice;
    type Bank = ();

    fn new(rate: f32) -> Model {
        Model {
            pairs: (0..PAIRS).map(|_| Pair { wires: [Wire::new(), Wire::new()], seen: 0 }).collect(),
            noise: Noise::new(51),
            echoes: Echoes::new(rate),
            chorus: Chorus::new(rate),
            hall: Hall::new(rate),
            body: Default::default(),
        }
    }

    fn mode(&self, c: &Ctx) -> Mode {
        Mode::Poly(c.v[POLY] as usize)
    }

    fn start(&mut self, _n: &Note, c: &Ctx) -> Voice {
        // More pairs than voices: the one longest silent is free.
        let pair = (0..PAIRS).min_by_key(|&k| self.pairs[k].seen).unwrap_or(0);
        self.pairs[pair].wires.iter_mut().for_each(Wire::still);
        self.pairs[pair].seen = c.time + 1;
        Voice {
            pair,
            amp: Env::default(),
            env: Env::default(),
            touch: Env::default(),
            lfo: Sway::new(self.noise.bits(), 0.0),
            high: Svf::default(),
            low: Svf::default(),
            due: 0.0,
            held: [0.0; 2],
            click: true,
            quiet: 0,
        }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.amp.release();
        v.env.release();
        v.touch.release();
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let len = l.len();
        let dt = 1.0 / c.rate;
        let (amp, env) = (adsr(c, A_ATT), adsr(c, E_ATT));
        for _ in 0..len {
            v.env.step(&env, dt);
        }
        let lfo = v.lfo.step(3, super::lfo_hz(c.v[LFO]) as f32 * dt * len as f32);
        let sources =
            [0.0, v.env.level(), lfo, c.wheel, c.pitch, n.velocity, (n.pitch - 60.0) / 60.0, n.pressure, n.release];
        let mut add = [0.0f32; TARGETS.len()];
        let routes = || (M1_FROM..TRANSPOSE).step_by(3);
        // Routes to the LFO's own amount first.
        let swell = routes().filter(|&k| c.v[k + 2] == 1).map(|k| sources[c.v[k] as usize] * c.n(k + 1)).sum::<f32>();
        for k in routes() {
            let gain = if c.v[k] == 2 { (1.0 + swell).max(0.0) } else { 1.0 };
            add[c.v[k + 2] as usize] += sources[c.v[k] as usize] * c.n(k + 1) * gain;
        }
        let pitch = n.pitch + c.v[TRANSPOSE] as f32 + c.v[TUNE] as f32 / 100.0 + 2.0 * add[4];
        let hz = key_hz(pitch);
        let set = |at: usize, hz: f32, decay: f32, damp: f32| {
            let d = ring((c.v[at] as f32 + 1000.0 * decay).clamp(0.0, 1000.0) as i32) as f32;
            tight(
                hz,
                d,
                c.on(at + 1),
                (c.n(at + 2) + damp).clamp(0.0, 1.0),
                c.n(at + 3),
                c.n(at + 4),
                c.n(at + 5),
                c.n(at + 6),
                c.rate,
            )
        };
        let one = set(S1_DECAY, hz, add[9] + add[11], add[12] + add[14]);
        let ratio = RATIO[c.v[S2_RATIO] as usize] * crate::parts::semitones(c.v[S2_FINE] as f32 / 100.0);
        let two = set(S2_DECAY, hz * ratio, add[10] + add[11], add[13] + add[14]);

        let speed_up =
            |k: usize, by: f32| crate::def::seconds((c.v[k] as f32 + 1000.0 * by).clamp(0.0, 1000.0) as i32) as f32;
        let touch = Adsr {
            attack: speed_up(H_ATT, add[7]),
            hold: 0.0,
            decay: speed_up(H_DEC, add[8]).max(0.001),
            sustain: c.n(H_SUS),
            release: 0.02,
        };
        let cut = |k: usize, by: f32, scale: f32| c.hz(k) * 2f32.powf(6.0 * by) * scale;
        let low = Tuned::new(cut(L_CUT, add[5], 1.0), 0.29 + 0.7 * c.n(L_RES), c.rate);
        let noise = c.n(X_NOISE);
        let step = (0.004 * 250f32.powf((c.n(X_RATE) + add[15]).clamp(0.0, 1.0))).min(1.0);
        let gain = 0.62 * c.n(VOLUME) * (0.15 + 0.85 * n.velocity) * (1.0 + add[2]).clamp(0.0, 2.0);
        let (mix, wide) = (c.n(MIX), c.n(SPREAD));
        let (balance1, balance2) = ((2.0 - 2.0 * mix).min(1.0), (2.0 * mix).min(1.0));
        let (p1, p2, pan) = (sides(wide), sides(-wide), sides(add[3]));
        let (saturation, overdrive) = (c.n(SATURATION), c.n(H_DRIVE));
        let pair = &mut self.pairs[v.pair];
        pair.seen = c.time + 1;
        let mut loud = 0.0f32;
        let e0 = v.touch.level().max(if v.click { 1.0 } else { 0.0 });
        // The high cut closes with the touch's envelope.
        let high = Tuned::new(cut(H_CUT, add[6], 0.4 + 0.6 * e0), 0.29 + 0.7 * c.n(H_RES), c.rate);
        for i in 0..len {
            let e = v.touch.step(&touch, dt);
            v.due += step;
            if v.due >= 1.0 {
                v.due -= 1.0;
                v.held = [v.held[1], self.noise.next()];
            }
            let hiss = v.held[0] + (v.held[1] - v.held[0]) * v.due;
            let click = if std::mem::take(&mut v.click) { 9.0 } else { 0.0 };
            let x = click * (1.0 - noise) + hiss * e * noise * 0.9;
            let x = v.high.step(x, &high).0;
            let x = drive(x, overdrive);
            let x = v.low.step(x, &low).2;
            let [w1, w2] = &mut pair.wires;
            let (a, b) = (w1.step(x, &one) * balance1, w2.step(x, &two) * balance2);
            let g = v.amp.step(&amp, dt) * gain;
            let y = [a * p1.0 + b * p2.0, a * p1.1 + b * p2.1].map(|y| drive(y * 0.8, saturation) * g);
            loud = loud.max(y[0].abs()).max(y[1].abs());
            l[i] += y[0] * pan.0;
            r[i] += y[1] * pan.1;
        }
        // A string that has rung out ends its voice, unless something still moves it.
        let fed = noise > 0.0 && !v.touch.done() && c.v[H_SUS] > 0 && n.on;
        v.quiet = if loud < 2e-5 && !fed && c.v[A_ATT] == 0 { v.quiet + len as u32 } else { 0 };
        !v.amp.done() && (v.quiet as f32) < 0.25 * c.rate
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let (mut a, mut b) = ([0.0f32; STEP], [0.0f32; STEP]);
        for (k, z) in self.body.iter_mut().enumerate() {
            let fb = c.n(B1_FB + 2 * k);
            if fb <= 0.0 {
                continue;
            }
            let t = Tuned::new(c.hz(B1 + 2 * k), 0.6 + 0.395 * fb, c.rate);
            // As loud at its peak whatever its width, and louder the more it is fed back.
            let g = 1.3 * fb * 2.0 * (1.0 - 0.985 * (0.6 + 0.395 * fb));
            for i in 0..l.len() {
                a[i] += z[0].step(l[i], &t).1 * g * 2.0;
                b[i] += z[1].step(r[i], &t).1 * g * 2.0;
            }
        }
        for i in 0..l.len() {
            l[i] += a[i];
            r[i] += b[i];
        }
        if c.on(C_ON) {
            self.chorus.run(l, r, super::lfo_hz(c.v[C_SPEED]) as f32, c.n(C_DEPTH), c.n(C_MIX));
        }
        if c.on(D_ON) {
            let t = delay(c);
            self.echoes.run(
                l,
                r,
                &Echoing {
                    time: [t, t],
                    feedback: c.n(D_FEED),
                    depth: 0.0,
                    low_cut: 60.0,
                    high_cut: 9000.0,
                    mix: c.n(D_MIX),
                    cross: true,
                },
            );
        }
        if c.on(R_ON) {
            let (color, mix) = (c.hz(R_COLOR), c.n(R_MIX));
            self.hall.run(l, r, room_time(c.v[R_DECAY]) as f32, 1.0, color, color * 0.6, 1.0 - 0.5 * mix, mix);
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        let echoes = if c.on(D_ON) { delay(c) * (2.0 + 6.9 / (1.02 - c.n(D_FEED))).min(60.0) } else { 0.0 };
        0.5 + echoes + if c.on(R_ON) { room_time(c.v[R_DECAY]) as f32 } else { 0.0 }
    }

    fn reset(&mut self) {
        self.echoes.clear();
        self.chorus.clear();
        self.hall.clear();
        self.body = Default::default();
        self.pairs.iter_mut().for_each(|p| p.seen = 0);
    }
}

fn delay(c: &Ctx) -> f32 {
    match c.v[D_SYNC] {
        0 => echo_time(c.v[D_TIME]) as f32,
        k => (1.0 / speed(0, k, c.tempo)).min(Echoes::LONGEST),
    }
}

instrument!(
    Strings,
    Model,
    PAGE,
    self::DEFS,
    "lemon-string",
    b"LemonStudioStrng",
    [Synthesizer],
    &["Sakura", "Sakura_x64"],
    fn guess(words: &[String], v: &mut [i32], _text: &mut String) {
        match patch_of(words) {
            // Bowed: noise for as long as the key is down.
            Patch::Pad | Patch::Lead => {
                (v[X_NOISE], v[H_SUS], v[H_ATT], v[H_CUT], v[A_REL]) = (1000, 600, 300, 600, 420)
            }
            Patch::Bass => (v[H_CUT], v[S1_DAMP], v[S2_DAMP], v[TRANSPOSE]) = (550, 500, 500, 0),
            Patch::Keys => (v[X_NOISE], v[H_CUT], v[S1_DECAY], v[S2_DECAY]) = (100, 650, 800, 800),
            _ => {}
        }
    }
);

#[cfg(test)]
mod tests {
    #[test]
    fn pressure_and_release_speed_are_sources() {
        let at = check::place::<Strings>;
        let mut v: Vec<i32> = DEFS.iter().map(|d| d.start).collect();
        for (id, x) in [("matrix3_source", 7), ("matrix3_amount", -1000), ("matrix3_dest", 2), ("reverb_on", 0)] {
            v[at(id)] = x;
        }
        for (id, x) in [("matrix4_source", 8), ("matrix4_amount", 1000), ("matrix4_dest", 2), ("amp_release", 700)] {
            v[at(id)] = x;
        }
        let play = |pressure: f32, release: f32| {
            let mut voices = crate::voices::Voices::<Strings>::new(44100.0);
            let mut run = |voices: &mut crate::voices::Voices<Strings>| {
                let (mut l, mut r) = (vec![0.0; 8820], vec![0.0; 8820]);
                voices.render(&mut l, &mut r, &v);
                check::Heard { l, r, rings: true }.rms(0.05, 0.2)
            };
            voices.note_on(60, 0.8, None, &v);
            voices.press(60, None, pressure);
            let held = run(&mut voices);
            voices.press(60, None, 0.0);
            voices.note_up(60, None, release, &v);
            [held, run(&mut voices)]
        };
        let (plain, pressed, fast) = (play(0.0, 0.0), play(1.0, 0.0), play(0.0, 1.0));
        assert!(pressed[0] < 0.6 * plain[0] && fast[1] > 1.4 * plain[1], "{plain:?} {pressed:?} {fast:?}");
    }

    use super::super::check;
    use super::*;

    #[test]
    fn every_setting_counts() {
        let on = [
            ("exciter_sustain", 300),
            ("exciter_noise", 500),
            ("body5_feedback", 300),
            ("body6_feedback", 300),
            ("body7_feedback", 300),
            ("body8_feedback", 300),
            ("amp_sustain", 700),
            ("matrix2_amount", 200),
            ("matrix3_source", 2),
            ("matrix3_amount", 300),
            ("matrix3_dest", 4),
            ("matrix4_source", 1),
            ("matrix4_amount", -300),
            ("matrix4_dest", 9),
            ("matrix5_source", 6),
            ("matrix5_amount", 500),
            ("matrix5_dest", 3),
            ("matrix6_source", 3),
            ("matrix6_amount", 500),
            ("matrix6_dest", 1),
            ("matrix7_source", 5),
            ("matrix7_amount", -400),
            ("matrix7_dest", 14),
            ("matrix8_source", 3),
            ("matrix8_amount", -300),
            ("matrix8_dest", 15),
            ("delay_on", 1),
            ("delay_time", 700),
            ("chorus_on", 1),
        ];
        check::every_setting_counts::<Strings>(&on, &["polyphony"], 0.5);
    }

    #[test]
    fn strings_stay_in_tune_whatever_damps_them() {
        for (key, hz) in [(40u8, 82.407f32), (57, 220.0), (76, 659.26)] {
            for damp in [0, 500, 800] {
                for flip in [0, 1] {
                    let set = [
                        ("mix", 0),
                        ("string1_damping", damp),
                        ("string1_flip", flip),
                        ("string1_decay", 900),
                        ("reverb_on", 0),
                    ];
                    let h = check::play::<Strings>(&set, "", &[(key, 0.8, 0.0, 1.5)], 1.5, 0.0);
                    let at = |cents: f32| h.tone(hz * 2f32.powf(cents / 1200.0), 0.1, 1.5);
                    let best = (-40i32..=40).max_by(|a, b| at(*a as f32).total_cmp(&at(*b as f32))).unwrap();
                    assert!(best.abs() <= 8, "key {key} damping {damp} flip {flip}: {best} cents off");
                }
            }
        }
    }

    #[test]
    fn a_held_bow_goes_on_and_a_pluck_dies() {
        let level = |set: &[(&str, i32)]| {
            let h = check::play::<Strings>(set, "", &[(57, 0.8, 0.0, 3.0)], 3.0, 0.0);
            h.rms(2.5, 3.0) / h.rms(0.0, 0.5)
        };
        assert!(
            level(&[("exciter_noise", 1000), ("exciter_sustain", 800), ("string1_decay", 500), ("string2_decay", 500)])
                > 0.3
        );
        assert!(level(&[("string1_decay", 500), ("string2_decay", 500)]) < 0.02);
    }
}
