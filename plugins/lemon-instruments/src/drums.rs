// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Drum Synth: sixteen computed drums, one to a key. Each has a swept tone or a band of noise, a second band of
//! noise, ring modulation, repeated triggers, a tone filter and a click.
//!
//! It stands in for FL's DrumSynth Live and follows its manual page. The original has a drum on every key; here the
//! sixteen repeat up and down the keyboard, so every note of a project sounds. Its samples, its morphing between
//! drums and its sends to effect tracks are not here. The saved state of the original has no public layout: a
//! project's channel plays this instrument's own kit, and the file's bytes are kept. All laws behind the knobs are
//! Lemon Studio's own.

use crate::def::{def, hertz, line, made, mid, names, pct, sec, switch, tab, time, Def, Page, Sec, Unit};
use crate::instrument;
use crate::parts::{drive, semitones, sine, smooth, Noise, Phase, Pole, Svf, Tuned};
use crate::voices::{Ctx, Mode, Note, Sound, MOST};

const PADS: usize = 16;
/// The key of the first drum.
const FIRST: i32 = 36;

const HZ: usize = 0;
const SWEEP: usize = 1;
const SWEEP_TIME: usize = 2;
const BAND: usize = 3;
const HARM: usize = 4;
const DECAY: usize = 5;
const LEVEL: usize = 6;
const NOISE: usize = 7;
const INVERT: usize = 8;
const HZ_2: usize = 9;
const BAND_2: usize = 10;
const ATTACK_2: usize = 11;
const DECAY_2: usize = 12;
const SHAPE_2: usize = 13;
const LEVEL_2: usize = 14;
const RING: usize = 15;
const GROUP: usize = 16;
const COUNT: usize = 17;
const RATE: usize = 18;
const TRIG_DECAY: usize = 19;
const TONE: usize = 20;
const CLICK: usize = 21;
const RELEASE: usize = 22;
const TO_LEVEL: usize = 23;
const TO_PITCH: usize = 24;
const TO_DECAY: usize = 25;
const PAN: usize = 26;
const VOLUME: usize = 27;
/// The settings of a drum.
const EACH: usize = 28;

/// 1 to 100 ms between triggers.
fn trigger_time(v: i32) -> f64 {
    0.001 * 100f64.powf(f64::from(v) / 1000.0)
}

const DRUM: [Def; EACH] = [
    hertz("hz", "frequency", "FREQ", 160),
    mid("sweep", "sweep", "SWEEP", 0),
    time("sweep_time", "sweep time", "TIME", 200),
    pct("band", "bandwidth", "BAND", 0),
    mid("harmonics", "harmonics", "HARM", 0),
    time("decay", "decay", "DEC", 400),
    pct("level", "level", "MIX", 0),
    switch("noise", "noise", "NOISE", false),
    switch("invert", "inverted phase", "INVERT", false),
    hertz("hz_2", "second frequency", "FREQ", 700),
    pct("band_2", "second bandwidth", "BAND", 700),
    time("attack_2", "second attack", "ATT", 0),
    time("decay_2", "second decay", "DEC", 300),
    pct("shape_2", "second envelope shape", "SHAPE", 0),
    pct("level_2", "second level", "MIX", 0),
    switch("ring", "ring modulation", "RING", false),
    names("group", "voices", &["Mono", "Poly", "Group 1", "Group 2", "Group 3", "Group 4"], 1),
    def("count", "triggers", "COUNT", Unit::Count, (1, 8), 1),
    def("rate", "trigger spacing", "RATE", Unit::Time(trigger_time), (0, 1000), 520),
    time("trigger_decay", "trigger decay", "DEC", 120),
    mid("tone", "tone filter", "TONE", 0),
    pct("click", "click", "CLICK", 0),
    time("release", "release", "REL", 1000),
    mid("to_level", "velocity to level", "LEVEL", 700),
    mid("to_pitch", "velocity to pitch", "PITCH", 0),
    mid("to_decay", "velocity to decay", "DECAY", 0),
    mid("pan", "pan", "PAN", 0),
    pct("volume", "volume", "VOL", 700),
];

/// A drum of the starting kit: its tab's name, its full name and what differs from the table.
type Drum = (&'static str, &'static str, &'static [(usize, i32)]);

const KIT: [Drum; PADS] = [
    ("KICK", "Kick", &[(HZ, 125), (SWEEP, 520), (SWEEP_TIME, 160), (DECAY, 400), (LEVEL, 900), (CLICK, 250), (HARM, -120), (GROUP, 0)]),
    ("RIM", "Rim", &[(HZ, 480), (DECAY, 170), (LEVEL, 700), (HARM, 400), (HZ_2, 650), (BAND_2, 300), (DECAY_2, 130), (LEVEL_2, 500), (CLICK, 500)]),
    ("SNARE", "Snare", &[(HZ, 330), (SWEEP, 200), (SWEEP_TIME, 120), (DECAY, 250), (LEVEL, 550), (HZ_2, 780), (BAND_2, 850), (DECAY_2, 290), (LEVEL_2, 700)]),
    ("CLAP", "Clap", &[(HZ_2, 590), (BAND_2, 450), (DECAY_2, 300), (LEVEL_2, 900), (COUNT, 4), (RATE, 500), (TRIG_DECAY, 100)]),
    ("SNARE 2", "Tight snare", &[(HZ, 370), (SWEEP, 300), (SWEEP_TIME, 100), (DECAY, 200), (LEVEL, 600), (HARM, 250), (HZ_2, 850), (BAND_2, 900), (DECAY_2, 230), (LEVEL_2, 650)]),
    ("TOM 1", "Low tom", &[(HZ, 210), (SWEEP, 180), (SWEEP_TIME, 250), (DECAY, 430), (LEVEL, 800), (CLICK, 100), (HZ_2, 550), (DECAY_2, 170), (LEVEL_2, 120)]),
    ("HAT", "Closed hat", &[(HZ_2, 940), (BAND_2, 550), (DECAY_2, 180), (LEVEL_2, 600), (TONE, 550), (GROUP, 2)]),
    ("TOM 2", "Mid tom", &[(HZ, 260), (SWEEP, 180), (SWEEP_TIME, 230), (DECAY, 410), (LEVEL, 800), (CLICK, 100), (HZ_2, 580), (DECAY_2, 170), (LEVEL_2, 120)]),
    ("PEDAL", "Pedal hat", &[(HZ_2, 900), (BAND_2, 500), (DECAY_2, 210), (LEVEL_2, 450), (TONE, 500), (GROUP, 2)]),
    ("TOM 3", "High tom", &[(HZ, 310), (SWEEP, 180), (SWEEP_TIME, 210), (DECAY, 390), (LEVEL, 800), (CLICK, 100), (HZ_2, 610), (DECAY_2, 170), (LEVEL_2, 120)]),
    ("OPEN", "Open hat", &[(HZ_2, 940), (BAND_2, 550), (DECAY_2, 400), (LEVEL_2, 550), (TONE, 550), (GROUP, 2)]),
    ("CONGA", "Conga", &[(HZ, 340), (SWEEP, 60), (SWEEP_TIME, 120), (DECAY, 310), (LEVEL, 800), (HARM, -150), (CLICK, 150)]),
    ("BELL", "Cowbell", &[(HZ, 480), (HARM, -700), (DECAY, 330), (LEVEL, 550), (HZ_2, 550), (BAND_2, 0), (DECAY_2, 330), (LEVEL_2, 450), (TONE, 200)]),
    ("CRASH", "Crash", &[(NOISE, 1), (HZ, 760), (BAND, 600), (DECAY, 480), (LEVEL, 300), (HZ_2, 920), (BAND_2, 700), (DECAY_2, 620), (LEVEL_2, 500), (TONE, 450)]),
    ("ZAP", "Zap", &[(HZ, 300), (SWEEP, 1000), (SWEEP_TIME, 230), (DECAY, 330), (LEVEL, 600)]),
    ("RIDE", "Ride", &[(HZ, 830), (HARM, 500), (DECAY, 480), (LEVEL, 150), (HZ_2, 930), (BAND_2, 450), (DECAY_2, 500), (LEVEL_2, 400), (RING, 0), (TONE, 550)]),
];

fn defs() -> Vec<Def> {
    let mut out = Vec::with_capacity(PADS * EACH);
    for (n, (_, name, set)) in KIT.iter().enumerate() {
        for (k, d) in DRUM.iter().enumerate() {
            let start = set.iter().find(|s| s.0 == k).map_or(d.start, |s| s.1);
            out.push(def(made(format!("{}_{}", n + 1, d.id)), made(format!("{name} {}", d.name)), d.cap, d.unit, d.range, start));
        }
    }
    out
}

const CARDS: usize = 6;

static SECS: [Sec; PADS * CARDS] = {
    let mut out = [const { sec("", 1, 0) }; PADS * CARDS];
    let mut n = 0;
    while n < PADS {
        let at = n * CARDS;
        out[at] = tab(KIT[n].0, "OSC 1", 1, 9);
        out[at + 1] = line("OSC 2", 1, 7);
        out[at + 2] = line("TRIGGER", 1, 4);
        out[at + 3] = sec("SHAPE", 1, 3);
        out[at + 4] = line("VELOCITY", 1, 3);
        out[at + 5] = sec("OUT", 1, 2);
        n += 1;
    }
    out
};

static PAGE: Page = Page {
    name: "Lemon Drum Synth",
    word: "DRUM SYNTH",
    about: "Lemon Studio's synthesized drum kit",
    secs: &SECS,
    picture: None,
    text: None,
};

pub struct Kit {
    noise: Noise,
    /// How many notes each drum and each group has had: an older voice of a mono drum or a group is cut.
    drums: [u32; PADS],
    groups: [u32; 4],
}

pub struct Hit {
    /// The settings when it was struck.
    v: [i32; EACH],
    pad: usize,
    turn: (u32, u32),
    noise: Noise,
    phase: Phase,
    svf: [Svf; 2],
    ring: Phase,
    tone: [Pole; 2],
    velocity: f32,
    t: f32,
    released: Option<f32>,
    cut: f32,
}

/// Noise around a frequency: a sine at no width, all of it at full width.
struct Band {
    tuned: Tuned,
    gain: f32,
    wide: f32,
    step: f32,
}

impl Band {
    fn new(hz: f32, width: f32, rate: f32) -> Band {
        let res = 1.0 - width.powf(0.6);
        // Narrower noise is quieter; its level is made up.
        Band { tuned: Tuned::new(hz, res, rate), gain: 0.35 + 2.4 * res, wide: width.powi(4), step: hz / rate }
    }
    fn run(&self, svf: &mut Svf, phase: &mut Phase, noise: &mut Noise, sharp: f32) -> f32 {
        let x = noise.next();
        let y = svf.step(x, &self.tuned).1 * self.gain * (2.0 * (1.0 - 0.985 * sharp)).sqrt();
        let pure = (1.0 - (1.0 - sharp) * 12.0).max(0.0);
        let y = y + (x * 0.7 - y) * self.wide;
        y + (sine(phase.step(self.step)) - y) * pure
    }
}

impl Hit {
    fn n(&self, k: usize) -> f32 {
        self.v[k] as f32 / 1000.0
    }
    fn secs(&self, k: usize) -> f32 {
        crate::def::seconds(self.v[k]) as f32
    }
}

impl Sound for Kit {
    type Voice = Hit;
    type Bank = ();

    fn new(_rate: f32) -> Kit {
        Kit { noise: Noise::new(5), drums: [0; PADS], groups: [0; 4] }
    }

    fn mode(&self, _c: &Ctx) -> Mode {
        Mode::Poly(MOST)
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Hit {
        let pad = (i32::from(n.key) - FIRST).rem_euclid(PADS as i32) as usize;
        let v: [i32; EACH] = std::array::from_fn(|k| c.v[pad * EACH + k]);
        self.drums[pad] = self.drums[pad].wrapping_add(1);
        if v[GROUP] >= 2 {
            let g = &mut self.groups[v[GROUP] as usize - 2];
            *g = g.wrapping_add(1);
        }
        let click = v[CLICK] as f32 / 1000.0;
        // The right end starts anywhere in the cycle.
        let from = if v[CLICK] >= 1000 { self.noise.unit() } else { 0.25 * click };
        Hit {
            v,
            pad,
            turn: (self.drums[pad], if v[GROUP] >= 2 { self.groups[v[GROUP] as usize - 2] } else { 0 }),
            noise: Noise::new(self.noise.bits()),
            phase: Phase(from),
            svf: Default::default(),
            ring: Phase(from),
            tone: Default::default(),
            velocity: n.velocity,
            t: 0.0,
            released: None,
            cut: 1.0,
        }
    }

    fn release(&mut self, h: &mut Hit, _n: &Note) {
        h.released = Some(h.t);
    }

    fn render(&mut self, h: &mut Hit, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let dt = 1.0 / c.rate;
        let cut = match h.v[GROUP] {
            0 => h.turn.0 != self.drums[h.pad],
            1 => false,
            g => h.turn.1 != self.groups[g as usize - 2],
        };
        let hard = 2.0 * h.velocity - 1.0;
        // The host's tuning and slides move the drum.
        let bend = semitones(n.pitch - f32::from(n.key) + 12.0 * h.n(TO_PITCH) * hard);
        let hz = |v: i32| crate::def::cutoff(v) as f32 * bend;
        let longer = 4f32.powf(h.n(TO_DECAY) * hard);
        let fall = |secs: f32| 6.9 / (secs * longer).max(2e-3);
        let (one, two) = (h.n(BAND), h.n(BAND_2));
        let sharp = |w: f32| 1.0 - w.powf(0.6);
        let bands = (Band::new(hz(h.v[HZ]), one, c.rate), Band::new(hz(h.v[HZ_2]), two, c.rate));
        let (rate, count) = (trigger_time(h.v[RATE]) as f32, h.v[COUNT]);
        let last = (count - 1) as f32 * rate;
        let (d1, d2, dt_) = (fall(h.secs(DECAY)), fall(h.secs(DECAY_2)), 6.9 / h.secs(TRIG_DECAY).max(2e-3));
        let attack = h.secs(ATTACK_2);
        let tone = h.n(TONE);
        let pole = smooth(if tone < 0.0 { 20000.0 * 200f32.powf(tone) } else { 20.0 * 500f32.powf(tone) }, c.rate);
        let gain = h.n(VOLUME) * (1.0 + h.n(TO_LEVEL) * (h.velocity - 1.0)).clamp(0.0, 1.0) * 1.1;
        let pan = h.n(PAN);
        let release = (h.v[RELEASE] < 1000).then(|| 6.9 / h.secs(RELEASE).max(4e-3));
        let sign = if h.v[INVERT] != 0 { -1.0 } else { 1.0 };
        let harm = h.n(HARM);
        let mut loud = 0.0f32;
        for (a, b) in l.iter_mut().zip(r) {
            // The time since the trigger that sounds.
            let now = if h.t < last { h.t % rate } else { h.t - last };
            let again = if h.t < last { (-now * dt_).exp() } else { 1.0 };
            let e1 = (-now * d1).exp() * again;
            let line = (1.0 - now * d2 / 6.9).max(0.0);
            let e2 = (-now * d2).exp();
            let rise = if attack > 5e-4 { (now / attack).min(1.0) } else { 1.0 };
            let e2 = (e2 + (line - e2) * h.n(SHAPE_2)) * again * rise;
            let mut x = if h.v[NOISE] != 0 {
                bands.0.run(&mut h.svf[0], &mut h.phase, &mut h.noise, sharp(one))
            } else {
                let sweep = h.n(SWEEP) * 5.0 * (-now * 5.0 / h.secs(SWEEP_TIME).max(1e-3)).exp();
                sine(h.phase.step((bands.0.step * 2f32.powf(sweep)).min(0.45)))
            };
            if harm < 0.0 {
                // Odd harmonics from an even squeeze of both halves, even ones from an uneven one.
                x = drive(x, -harm) * (1.0 - 0.4 * -harm);
            } else if harm > 0.0 {
                x = x * (1.0 - harm) + harm * (2.0 * x.abs() - 1.0 + 0.3 * x);
            }
            let y = bands.1.run(&mut h.svf[1], &mut h.ring, &mut h.noise, sharp(two));
            let y = if h.v[RING] != 0 { y * x * 1.6 } else { y };
            // Loud levels clip.
            let x = (x * e1 * sign * h.n(LEVEL) * 1.4).clamp(-1.0, 1.0) + (y * e2 * h.n(LEVEL_2) * 1.4).clamp(-1.0, 1.0);
            let x = if tone < 0.0 {
                let x = h.tone[0].step(x, pole);
                h.tone[1].step(x, pole)
            } else if tone > 0.0 {
                let x = x - h.tone[0].step(x, pole);
                x - h.tone[1].step(x, pole)
            } else {
                x
            };
            let let_go = match (h.released, release) {
                (Some(at), Some(k)) => (-(h.t - at) * k).exp(),
                _ => 1.0,
            };
            if cut {
                h.cut *= 0.99;
            }
            // A fast start, without a jump.
            let start = (h.t * 4000.0).min(1.0);
            let g = gain * let_go * h.cut * start;
            *a += x * g * (1.0 - pan).min(1.0);
            *b += x * g * (1.0 + pan).min(1.0);
            loud = loud.max(e1 * h.n(LEVEL)).max(if rise < 1.0 { 1.0 } else { e2 * h.n(LEVEL_2) }) * let_go * h.cut;
            h.t += dt;
        }
        h.t < last || loud > 1e-4
    }
}

instrument!(Drums, Kit, PAGE, defs(), "lemon-drum-synth", b"LemonStudioDrumS", [Drum, Synthesizer], &["DrumSynth Live", "Fruity DrumSynth Live"]);
