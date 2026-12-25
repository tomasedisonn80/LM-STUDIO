// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Drum Synth: 120 computed drums, one to a key from C0 to B9. Each has a swept tone or a band of noise, a second band of
//! noise, ring modulation, repeated triggers, a tone filter and a click.
//!
//! It stands in for FL's DrumSynth Live and follows its manual page. Its samples, its morphing between drums and its
//! sends to effect tracks are not here. The saved state of the original has no public layout: a
//! project's channel plays this instrument's own kit, and the file's bytes are kept. All laws behind the knobs are
//! Lemon Studio's own.

use crate::def::{def, hertz, line, made, mid, names, pct, sec, switch, tab, time, Def, Page, Sec, Unit};
use crate::drum_kit::{Drum, KIT};
use crate::instrument;
use crate::parts::{drive, semitones, sine, smooth, Noise, Phase, Pole, Svf, Tuned};
use crate::voices::{Ctx, Mode, Note, Sound, MOST};

pub const PADS: usize = 120;

/// The drum of a key, by the order of the settings: C3 to D#4 come first, as they were the only ones once and saved
/// settings keep their place. Keys over B9 have none.
const fn pad(key: usize) -> Option<usize> {
    match key {
        0..36 => Some(key + 16),
        36..52 => Some(key - 36),
        52..PADS => Some(key),
        _ => None,
    }
}

pub const HZ: usize = 0;
pub const SWEEP: usize = 1;
pub const SWEEP_TIME: usize = 2;
pub const BAND: usize = 3;
pub const HARM: usize = 4;
pub const DECAY: usize = 5;
pub const LEVEL: usize = 6;
pub const NOISE: usize = 7;
const INVERT: usize = 8;
pub const HZ_2: usize = 9;
pub const BAND_2: usize = 10;
pub const ATTACK_2: usize = 11;
pub const DECAY_2: usize = 12;
pub const SHAPE_2: usize = 13;
pub const LEVEL_2: usize = 14;
pub const RING: usize = 15;
pub const GROUP: usize = 16;
pub const COUNT: usize = 17;
pub const RATE: usize = 18;
pub const TRIG_DECAY: usize = 19;
pub const TONE: usize = 20;
pub const CLICK: usize = 21;
pub const RELEASE: usize = 22;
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

fn defs() -> Vec<Def> {
    let mut out = Vec::with_capacity(PADS * EACH);
    for (n, Drum { name, set, .. }) in KIT.iter().enumerate() {
        for (k, d) in DRUM.iter().enumerate() {
            let start = set.iter().find(|s| s.0 == k).map_or(d.start, |s| s.1);
            out.push(def(made(format!("{}_{}", n + 1, d.id)), made(format!("{name} {}", d.name)), d.cap, d.unit, d.range, start));
        }
    }
    out
}

const CARDS: usize = 6;

macro_rules! octaves {
    ($($o:literal)*) => {
        [$(
            concat!("C", $o), concat!("C#", $o), concat!("D", $o), concat!("D#", $o), concat!("E", $o), concat!("F", $o),
            concat!("F#", $o), concat!("G", $o), concat!("G#", $o), concat!("A", $o), concat!("A#", $o), concat!("B", $o),
        )*]
    };
}

const KEYS: [&str; PADS] = octaves!(0 1 2 3 4 5 6 7 8 9);

/// A page for each key, up the keyboard.
static SECS: [Sec; PADS * CARDS] = {
    let mut out = [const { sec("", 1, 0) }; PADS * CARDS];
    let mut key = 0;
    while key < PADS {
        let at = key * CARDS;
        let Some(n) = pad(key) else { panic!() };
        out[at] = tab(KEYS[key], KIT[n].heading, 1, 9).at(n * EACH);
        out[at + 1] = line("OSC 2", 1, 7);
        out[at + 2] = line("TRIGGER", 1, 4);
        out[at + 3] = sec("SHAPE", 1, 3);
        out[at + 4] = line("VELOCITY", 1, 3);
        out[at + 5] = sec("OUT", 1, 2);
        key += 1;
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
        let found = pad(usize::from(n.key));
        let pad = found.unwrap_or(0);
        let mut v: [i32; EACH] = std::array::from_fn(|k| c.v[pad * EACH + k]);
        if found.is_none() {
            // Silent, and in nobody's way.
            (v[LEVEL], v[LEVEL_2], v[ATTACK_2], v[COUNT], v[GROUP]) = (0, 0, 0, 1, 1);
        }
        if found.is_some() {
            self.drums[pad] = self.drums[pad].wrapping_add(1);
        }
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

instrument!(Drums, Kit, PAGE, defs(), "lemon-drum-synth", b"LemonStudioDrumS", [Drum, Synthesizer], &["DrumSynth Live", "Fruity DrumSynth Live"],
    // It had 16 drums, now its first 16.
    const WAS: Option<usize> = Some(16 * EACH););

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voices::Voices;
    use crate::Instrument;

    /// Every key from C0 to B9 has a patch of its own that sounds at a sensible level and ends; keys above are silent.
    #[test]
    fn every_key_has_its_own_drum() {
        let v: Vec<i32> = Drums::defs().iter().map(|d| d.start).collect();
        let patches: std::collections::HashSet<&[i32]> = v.chunks(EACH).collect();
        assert_eq!(patches.len(), PADS);
        let names: std::collections::HashSet<_> = KIT.iter().map(|d| d.name).collect();
        assert_eq!(names.len(), PADS);
        let mut wrong = Vec::new();
        for key in 0..128u8 {
            let mut p = Voices::<Drums>::new(48000.0);
            let (mut l, mut r) = (vec![0.0f32; 48000 * 8], vec![0.0f32; 48000 * 8]);
            p.note_on(key, 0.78, None, &v);
            p.render(&mut l, &mut r, &v);
            let peak = l.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let name = pad(usize::from(key)).map(|n| KIT[n].name);
            if !name.map_or(peak == 0.0, |_| (0.1..1.3).contains(&peak)) {
                wrong.push(format!("{key} {name:?}: peak {peak:.3}"));
            }
            if p.has_voices() {
                wrong.push(format!("{key} {name:?} goes on"));
            }
        }
        assert!(wrong.is_empty(), "{wrong:#?}");
    }

    /// The first settings are those of C3, as in projects saved when the instrument had sixteen drums.
    #[test]
    fn the_first_drums_keep_their_place() {
        assert_eq!((pad(36), pad(51), pad(0), pad(52), pad(119), pad(120)), (Some(0), Some(15), Some(16), Some(52), Some(119), None));
        assert_eq!((Drums::defs()[0].id, Drums::defs()[15 * EACH].name), ("1_hz", "Ride frequency"));
        let all: std::collections::BTreeSet<_> = (0..PADS).filter_map(pad).collect();
        assert_eq!(all.len(), PADS);
    }
}
