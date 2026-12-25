// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Harmonics: a subtractive synthesizer that works on the harmonics themselves. Every voice keeps a list of
//! harmonic levels; equalizer, mask, pluck, filter, resonance, phaser and harmonizer change the list, and the wave of
//! one cycle is made from it 190 times a second.
//!
//! It stands in for FL's Harmless and follows its manual page. The first hundred settings have the numbers, names and
//! ranges DawVert lists for Harmless' automatable controls, so automation in a project finds them; the menus after
//! them have no public numbers. The saved state has no public layout: a project's channel plays this instrument's
//! starting sound, and the file's bytes are kept. All laws behind the knobs are Lemon Studio's own.

use std::f32::consts::{PI, TAU};
use std::sync::Arc;

use crate::def::{def, line, names, sec, switch, tab, time, Def, Line, Page, Unit};
use crate::instrument;
use crate::state;
use crate::parts::{drive, sine, triangle, Adsr, Chorus, Echo, Env, Noise, Phase, Room};
use crate::voices::{Ctx, Mode, Note, Sound};

const TIMBRES: [&str; 13] = ["Saw", "Soft saw", "Bright saw", "Square", "Triangle", "Hollow", "Organ", "Bell", "Vowel A", "Vowel O", "Glass", "Reed", "Custom"];
/// The timbre an audio file gives; a saw without one.
const CUSTOM: i32 = 12;
const FILTERS: [&str; 16] = [
    "Low, gentle", "Low", "Low, steep", "Low, sheer", "Band, gentle", "Band", "Band, steep", "Band, sheer",
    "Stop, gentle", "Stop", "Stop, steep", "Stop, sheer", "High, gentle", "High", "High, sheer", "Comb",
];
const PEAKS: [&str; 9] = ["Peak", "Ripple", "Plateau", "Brim", "Wide", "Twin", "Well", "Deep well", "Noise"];
const NOTCHES: [&str; 9] = ["Round", "Triangle", "Narrow", "Deep", "Deeper", "Twins", "Cascade", "Box", "Frequency"];
const SQUEEZES: [&str; 4] = ["Limit", "Warm", "Hot", "Distort"];
const SWAYS: [&str; 14] = [
    "Sine", "Triangle", "Square", "Saw up", "Saw down", "Pulse", "Steps", "Random", "Smooth", "Filter env", "Filter freq", "Voice", "Velocity", "Pitch",
];
const PANS: [&str; 7] = ["-100%", "-67%", "-33%", "0%", "33%", "67%", "100%"];
const CHORUSES: [&str; 10] = ["Slow", "Soft", "Classic", "Wide", "Deep", "Quick", "Shimmer", "Vibrato", "Thick", "Seasick"];
const ROOMS: [&str; 7] = ["Closet", "Room", "Studio", "Hall", "Large hall", "Church", "Endless"];

const PHASE: usize = 0;
const PROTECT: usize = 1;
const SUB: usize = 2;
const EQ: usize = 5;
const MASK: usize = 11;
const MASK_MIX: usize = 23;
const MASK_LFO: usize = 24;
const TREMOLO: usize = 25;
const ATTACK: usize = 26;
const PLUCK: usize = 31;
const VOLUME: usize = 36;
const VOLUME_VEL: usize = 37;
const PITCH: usize = 38;
const DETUNE: usize = 39;
const GRIT: usize = 40;
const VIBRATO: usize = 41;
const PITCH_LFO: usize = 42;
const SLIDE: usize = 43;
const LEGATO: usize = 44;
const SLIDE_TIME: usize = 45;
const SLIDE_VEL: usize = 46;
const F_ADAPT: usize = 47;
const F_ATTACK: usize = 48;
const F_DECAY: usize = 49;
const F_RISE: usize = 50;
const F_FALL: usize = 51;
const F_AMOUNT: usize = 52;
const F_VEL: usize = 53;
const CUTOFF: usize = 54;
const F_SCALE: usize = 55;
const F_WIDTH: usize = 56;
const F_KEY: usize = 57;
const F_LFO: usize = 58;
const RES: usize = 59;
const RES_SCALE: usize = 60;
const RES_OFFSET: usize = 61;
const RES_OSC: usize = 62;
const RES_ADAPT: usize = 63;
const RES_MOTION: usize = 64;
const UNISON: usize = 65;
const PHASER: usize = 71;
const HARMONIZER: usize = 79;
const LFO: usize = 86;
const CHORUS: usize = 90;
const DELAY: usize = 92;
const REVERB: usize = 96;
const SQUEEZE: usize = 98;
const UNISON_VEL: usize = 99;
const TIMBRE: usize = 100;
const F_TYPE: usize = 101;
const RES_TYPE: usize = 102;
const PHASER_TYPE: usize = 103;
const SQUEEZE_TYPE: usize = 104;

/// 20 Hz to 20 kHz.
fn filter_hz(v: i32) -> f64 {
    20.0 * 1000f64.powf(f64::from(v) / 8192.0)
}

const fn part(id: &'static str, name: &'static str, cap: &'static str, full: i32, start: i32) -> Def {
    def(id, name, cap, Unit::Percent(full), (0, full), start)
}

const fn both(id: &'static str, name: &'static str, cap: &'static str, full: i32, start: i32) -> Def {
    def(id, name, cap, Unit::Signed(full), (-full, full), start)
}

const fn cents(id: &'static str, name: &'static str, cap: &'static str) -> Def {
    def(id, name, cap, Unit::Cents(1), (-2400, 2400), 0)
}

const fn list(id: &'static str, name: &'static str, of: &'static [&'static str]) -> Def {
    def(id, name, "", Unit::Listed(of), (0, of.len() as i32 - 1), 0)
}

const DEFS: [Def; 105] = [
    both("phase", "Phase randomness", "PHASE", 1000, 0),
    part("protect", "Low harmonics protection", "LHP", 1024, 512),
    part("sub_1", "Sub harmonic 1", "SUB 1", 2048, 0),
    part("sub_3", "Sub harmonic 3", "SUB 3", 2048, 0),
    part("sub_4", "Sub harmonic 4", "SUB 4", 2048, 0),
    both("eq_1", "Timbre EQ band 1", "1", 1024, 0),
    both("eq_2", "Timbre EQ band 2", "2", 1024, 0),
    both("eq_3", "Timbre EQ band 3", "3", 1024, 0),
    both("eq_4", "Timbre EQ band 4", "4", 1024, 0),
    both("eq_5", "Timbre EQ band 5", "5", 1024, 0),
    both("eq_6", "Timbre EQ band 6", "6", 1024, 0),
    part("mask_1", "Harmonic mask 1", "1", 1000, 1000),
    part("mask_2", "Harmonic mask 2", "2", 1000, 0),
    part("mask_3", "Harmonic mask 3", "3", 1000, 1000),
    part("mask_4", "Harmonic mask 4", "4", 1000, 0),
    part("mask_5", "Harmonic mask 5", "5", 1000, 1000),
    part("mask_6", "Harmonic mask 6", "6", 1000, 0),
    part("mask_7", "Harmonic mask 7", "7", 1000, 1000),
    part("mask_8", "Harmonic mask 8", "8", 1000, 0),
    part("mask_9", "Harmonic mask 9", "9", 1000, 1000),
    part("mask_10", "Harmonic mask 10", "10", 1000, 0),
    part("mask_11", "Harmonic mask 11", "11", 1000, 1000),
    part("mask_12", "Harmonic mask 12", "12", 1000, 0),
    part("mask_mix", "Harmonic mask mix", "MIX", 1000, 0),
    both("mask_lfo", "Harmonic mask mix LFO amount", "LFO", 1000, 0),
    part("tremolo", "Stereo tremolo depth", "TREM", 1000, 0),
    time("attack", "Volume attack", "ATT", 0),
    time("decay", "Volume decay", "DEC", 1000),
    time("release", "Volume release", "REL", 300),
    switch("attack_velocity", "Velocity to attack", "VEL ATT", false),
    switch("release_velocity", "Release velocity to release", "VEL REL", false),
    time("pluck", "Pluck decay", "PLUCK", 1000),
    switch("pluck_velocity", "Velocity to pluck decay", "VEL", false),
    switch("pluck_alternate", "Alternate pluck", "ALT", false),
    switch("pluck_masked", "Pluck uses the harmonic mask", "MASKED", false),
    switch("pluck_release", "Pluck only on release", "RELEASE", false),
    def("volume", "Volume", "VOL", Unit::Percent(1000), (0, 2000), 1000),
    switch("volume_velocity", "Velocity to volume", "VEL VOL", true),
    cents("pitch", "Pitch", "PITCH"),
    cents("detune", "Harmonics' detuning", "DETUNE"),
    both("grit", "Grittiness", "GRIT", 1000, 0),
    part("vibrato", "Vibrato depth", "VIB", 1000, 0),
    both("pitch_lfo", "Pitch LFO amount", "LFO", 1000, 0),
    switch("slide", "Portamento", "PORTA", false),
    switch("legato", "Legato", "LEGATO", false),
    def("slide_time", "Portamento and legato time", "TIME", Unit::Signed(1000), (-1000, 1000), 200),
    switch("slide_velocity", "Velocity to portamento", "VEL", false),
    switch("filter_adaptive", "Adaptive filter envelope", "ALT", true),
    time("filter_attack", "Filter attack", "ATT", 0),
    time("filter_decay", "Filter decay", "DEC", 450),
    both("filter_rise", "Filter attack slope", "SLOPE", 1000, 0),
    both("filter_fall", "Filter decay slope", "SLOPE", 1000, 0),
    both("filter_amount", "Filter envelope amount", "AMT", 1000, 400),
    switch("filter_velocity", "Velocity to filter envelope", "VEL", false),
    def("filter_frequency", "Filter frequency", "FREQ", Unit::Hertz(filter_hz), (0, 8192), 5200),
    names("filter_scale", "Filter scale", &["Octaves", "Hertz"], 0),
    part("filter_width", "Filter width", "WIDTH", 1000, 500),
    def("filter_key", "Key to filter frequency", "KB.T", Unit::Signed(1000), (-2000, 2000), 0),
    both("filter_lfo", "Filter LFO amount", "LFO", 1000, 0),
    part("resonance", "Resonance", "RES", 1000, 150),
    names("resonance_scale", "Resonance scale", &["Octaves", "Hertz"], 0),
    cents("resonance_offset", "Resonance offset", "OFS"),
    part("resonance_tone", "Resonance self-oscillation", "OSC", 2048, 0),
    switch("resonance_adaptive", "Adaptive width", "ADAPT", false),
    switch("resonance_motion", "Self-oscillation follows motion", "MOTION", false),
    def("unison", "Unison order", "ORDER", Unit::Count, (1, 9), 1),
    def("unison_pan", "Unison panning", "PAN", Unit::Named(&PANS), (97, 103), 102),
    part("unison_pitch", "Unison pitch thickness", "PITCH", 256, 60),
    part("unison_phase", "Unison phase", "PHASE", 128, 64),
    part("unison_variation", "Unison variation", "VAR", 128, 0),
    names("unison_type", "Unison type", &["Classic", "Uniform", "Blurred"], 0),
    part("phaser", "Phaser mix", "AMT", 1000, 0),
    names("phaser_scale", "Phaser scale", &["Octaves", "Hertz", "Harmonics"], 0),
    part("phaser_width", "Phaser width", "WIDTH", 10000, 2000),
    both("phaser_width_lfo", "Phaser width LFO amount", "LFO", 1000, 0),
    part("phaser_offset", "Phaser offset", "OFS", 999, 0),
    both("phaser_offset_lfo", "Phaser offset LFO amount", "LFO", 1000, 0),
    both("phaser_speed", "Phaser offset motion", "SPEED", 8000, 800),
    def("phaser_key", "Key to phaser offset", "KB.T", Unit::Signed(1000), (-2000, 2000), 0),
    part("harmonizer", "Harmonizer mix", "AMT", 1000, 0),
    part("harmonizer_width", "Harmonizer width", "WIDTH", 1000, 500),
    both("harmonizer_lfo", "Harmonizer width LFO amount", "LFO", 1000, 0),
    switch("harmonizer_velocity", "Velocity to harmonizer width", "VEL", false),
    part("harmonizer_strength", "Harmonizer strength", "STR", 1024, 512),
    def("harmonizer_type", "Harmonizer type", "", Unit::Named(&["Octaves", "Fifths", "Third harm.", "Up one", "Up five"]), (0, 4), 0),
    names("harmonizer_place", "Harmonizer position", &["Pre-filter", "Pre-phaser", "Pre-pluck", "Final"], 0),
    def("lfo_shape", "LFO shape", "", Unit::Listed(&SWAYS), (0, 13), 0),
    switch("lfo_global", "Global LFO", "GLOBAL", false),
    time("lfo_attack", "LFO attack", "ATT", 0),
    both("lfo_speed", "LFO speed", "SPEED", 8000, 5500),
    names("chorus_type", "Chorus type", &CHORUSES, 2),
    part("chorus", "Chorus mix", "MIX", 1000, 0),
    names("delay_type", "Delay type", &["Stereo", "Inverted", "Ping pong", "Wide"], 2),
    part("delay", "Delay level", "VOL", 1000, 0),
    def("delay_feedback", "Delay feedback", "FB", Unit::Percent(1000), (0, 900), 400),
    def("delay_time", "Delay time", "TIME", Unit::Count, (0, 384), 72),
    names("reverb_type", "Reverb type", &ROOMS, 3),
    part("reverb", "Reverb level", "VOL", 1000, 0),
    part("squeeze", "Compression level", "MIX", 1000, 0),
    switch("unison_velocity", "Velocity to unison pitch", "VEL", false),
    list("timbre", "Timbre", &TIMBRES),
    def("filter_type", "Filter type", "", Unit::Listed(&FILTERS), (0, 15), 1),
    list("resonance_type", "Resonance type", &PEAKS),
    list("phaser_type", "Phaser type", &NOTCHES),
    names("squeeze_type", "Compression type", &SQUEEZES, 0),
];

const PAGE: Page = Page {
    name: "Lemon Harmonics",
    word: "HARMONICS",
    about: "Lemon Studio's additive and subtractive synthesizer",
    secs: &[
        tab("TIMBRE", "TIMBRE", 2, 1).at(100),
        sec("OSCILLATOR", 2, 5).at(0),
        sec("EQUALIZER", 2, 6),
        line("HARMONIC MASK", 1, 14),
        line("VOLUME", 1, 6),
        sec("PLUCK", 1, 5),
        tab("FILTER", "FILTER TYPE", 2, 1).at(101),
        sec("FILTER", 2, 12).at(47),
        line("PEAK", 2, 1).at(102),
        sec("RESONANCE", 2, 6).at(59),
        sec("AMP", 2, 7).at(36),
        sec("SLIDE", 2, 4),
        tab("MOTION", "PHASER TYPE", 2, 1).at(103),
        sec("PHASER", 2, 8).at(71),
        line("LFO SHAPE", 2, 1).at(86),
        sec("LFO", 2, 3),
        sec("HARMONIZER", 2, 7).at(79),
        line("UNISON", 1, 6).at(65),
        sec("VELOCITY", 1, 1).at(99),
        tab("EFFECTS", "CHORUS", 1, 2).at(90),
        sec("DELAY", 1, 4),
        line("REVERB", 1, 2),
        sec("COMPRESSION", 1, 1),
        sec("COMPRESSION TYPE", 1, 1).at(104),
    ],
    picture: None,
    text: Some(Line {
        id: crate::def::FILE,
        heading: "CUSTOM TIMBRE",
        show: |raw| {
            let text = state::text(raw, DEFS.len());
            let status = if text.is_empty() {
                "An audio file whose whole length is one cycle: the timbre Custom plays its harmonics"
            } else if std::path::Path::new(text).is_file() {
                "Played by the timbre Custom"
            } else {
                "There is no such file: the timbre Custom plays a saw"
            };
            (text.into(), status.into())
        },
        edit: |raw, text| {
            let raw = state::with_text(raw, DEFS.len(), text);
            // A file chosen is one to be heard.
            let timbre = if state::text(&raw, DEFS.len()).is_empty() { return raw } else { CUSTOM };
            crate::deep::drawn::with_values(&raw, DEFS.len(), &[(TIMBRE, timbre)]).unwrap_or(raw)
        },
    }),
};

/// The most harmonics of a voice, and the longest cycle made of them.
const MOST: usize = 512;
const CYCLE: usize = 4 * MOST;
/// Stretches of [`crate::voices::STEP`] frames between two cycles.
const EVERY: usize = 8;

/// Sums `x`'s harmonics into a cycle in place (a radix-2 transform); `x.len()` is a power of two and `turn` a full
/// turn in [`CYCLE`] steps.
fn transform(x: &mut [(f32, f32)], turn: &[(f32, f32)]) {
    let n = x.len();
    let shift = usize::BITS - n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> shift;
        if i < j {
            x.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        let stride = turn.len() / (2 * half);
        for block in x.chunks_exact_mut(2 * half) {
            let (a, b) = block.split_at_mut(half);
            for (k, (p, q)) in a.iter_mut().zip(b).enumerate() {
                let (c, s) = turn[k * stride];
                let t = (q.0 * c - q.1 * s, q.0 * s + q.1 * c);
                *q = (p.0 - t.0, p.1 - t.1);
                *p = (p.0 + t.0, p.1 + t.1);
            }
        }
        half *= 2;
    }
}

/// One cycle of a voice.
#[derive(Clone, Copy)]
struct Cycle {
    x: [f32; CYCLE],
    len: usize,
}

impl Cycle {
    fn at(&self, t: f32) -> f32 {
        let p = t * self.len as f32;
        let i = p as usize & (self.len - 1);
        let (a, b) = (self.x[i], self.x[(i + 1) & (self.len - 1)]);
        a + (b - a) * p.fract()
    }
}

pub struct Voice {
    cycles: [Cycle; 2],
    /// Stretches since the newer cycle was made.
    since: usize,
    /// How far each harmonic has turned from its place (inharmonic partials), in turns.
    turned: [f32; MOST],
    start: [f32; MOST],
    phases: [Phase; 9],
    offs: [f32; 9],
    subs: [Phase; 3],
    ring: Phase,
    amp: Env,
    t: f32,
    released: Option<f32>,
    lfo: Phase,
    vibrato: Phase,
    /// Random values: held for the voice, and two that an LFO moves between.
    luck: f32,
    steps: (f32, f32),
    notch: Phase,
    velocity: f32,
    /// The filter's frequency at the last cycle, and how much it moves.
    cut: f32,
    motion: f32,
    noise: Noise,
}

pub struct Synth {
    /// The custom timbre's harmonics.
    own: Option<Arc<[f32; MOST]>>,
    turn: Vec<(f32, f32)>,
    work: Vec<(f32, f32)>,
    noise: Noise,
    lfo: Phase,
    steps: (f32, f32),
    sway: Phase,
    velocity: f32,
    chorus: Chorus,
    echo: Echo,
    room: Room,
    level: f32,
}

fn lfo_hz(v: i32) -> f32 {
    0.05 * 2f32.powf(v.abs() as f32 / 1000.0)
}

/// A curve between two ends: `bend` -1 (fast at first) to 1 (slow at first).
fn curve(x: f32, bend: f32) -> f32 {
    x.clamp(0.0, 1.0).powf(4f32.powf(bend))
}

/// The level of harmonic `h` (from 1) in a timbre, about 1/h.
fn timbre(kind: i32, h: usize) -> f32 {
    let x = h as f32;
    let hump = |at: f32, wide: f32| (-((x / at).log2() / wide).powi(2)).exp();
    match kind {
        0 | CUSTOM => 1.0 / x,
        1 => 1.3 / x.powf(1.4),
        2 => 0.55 / x.powf(0.7),
        3 => if h % 2 == 1 { 1.27 / x } else { 0.0 },
        4 => if h % 2 == 1 { 1.4 / (x * x) } else { 0.0 },
        5 => if h % 2 == 1 { 1.1 / x } else { 0.25 / x },
        6 => [0.8, 0.7, 0.5, 0.5, 0.0, 0.3, 0.0, 0.4, 0.0, 0.0, 0.0, 0.2].get(h - 1).copied().unwrap_or(0.0),
        7 => if matches!(h, 1 | 4 | 7 | 11 | 17 | 23 | 31) { 0.9 / x.sqrt() } else { 0.0 },
        8 => 0.35 / x + 0.7 * hump(6.0, 0.6) + 0.25 * hump(22.0, 0.3),
        9 => 0.5 / x + 0.6 * hump(3.0, 0.6) + 0.12 * hump(20.0, 0.3),
        10 => if h.is_power_of_two() { 0.8 / x.powf(0.4) } else { 0.1 / x },
        _ => (0.4 + 0.8 * hump(5.0, 1.0)) / x.powf(0.6) * 0.7,
    }
}

/// How much of a harmonic `d` past the filter's edge is left (0: at the edge; units of the slope).
fn slope(d: f32) -> f32 {
    if d <= 0.0 { 1.0 } else { (-d * d * 2.0).exp() }
}

impl Voice {
    /// The LFO's value, -1..1.
    fn sway(&self, c: &Ctx, n: &Note, t: f32, steps: (f32, f32)) -> f32 {
        let t = if c.v[LFO + 3] < 0 { (t + 0.5).fract() } else { t };
        let x = match c.v[LFO] {
            0 => sine(t),
            1 => triangle(t),
            2 => if t < 0.5 { 1.0 } else { -1.0 },
            3 => 2.0 * t - 1.0,
            4 => 1.0 - 2.0 * t,
            5 => if t < 0.2 { 1.0 } else { -1.0 },
            6 => (t * 8.0).floor() / 3.5 - 1.0,
            7 => steps.1,
            8 => steps.0 + (steps.1 - steps.0) * (0.5 - 0.5 * (PI * t).cos()),
            9 => 2.0 * self.shape(c) - 1.0,
            10 => c.v[CUTOFF] as f32 / 4096.0 - 1.0,
            11 => self.luck,
            12 => 2.0 * self.velocity - 1.0,
            _ => ((n.pitch - 60.0) / 60.0 + c.v[LFO + 3] as f32 / 8000.0).clamp(-1.0, 1.0),
        };
        x * (self.t / c.secs(LFO + 2).max(1e-3)).min(1.0)
    }

    /// The filter's envelope, 0..1.
    fn shape(&self, c: &Ctx) -> f32 {
        let (rise, fall) = (c.secs(F_ATTACK), c.secs(F_DECAY).max(1e-3));
        if self.t < rise { curve(self.t / rise, c.n(F_RISE)) } else { curve(1.0 - (self.t - rise) / fall, -c.n(F_FALL) + 0.4) }
    }

    /// Makes the next cycle from the harmonics as they are now.
    #[allow(clippy::too_many_arguments)]
    fn build(&mut self, own: Option<&[f32; MOST]>, turn: &[(f32, f32)], work: &mut [(f32, f32)], c: &Ctx, n: &Note, hz: f32, lfo: f32, dt: f32) {
        let count = ((0.45 * c.rate / hz) as usize).clamp(1, MOST);
        let mut a = [0.0f32; MOST];
        let octave = |h: usize| (h as f32).log2();
        let eq = |h: usize| {
            let at = octave(h).min(5.0);
            let (i, f) = (at as usize, at.fract());
            let (x, y) = (c.v[EQ + i], c.v[EQ + (i + 1).min(5)]);
            (x as f32 + (y - x) as f32 * f) / 1024.0
        };
        let mask = |h: usize| c.n(MASK + (h - 1) % 12);
        let guard = |h: usize| (1.0 - (h - 1) as f32 / (4.0 * c.v[PROTECT] as f32 / 1024.0).max(0.01)).max(0.0) * (c.v[PROTECT] as f32 / 1024.0).sqrt();
        // The mask, the LFO opening it either way.
        let mixed = (c.n(MASK_MIX) + c.n(MASK_LFO) * lfo).clamp(-1.0, 1.0);
        // The pluck's decay, faster up the harmonics.
        let plucked = if c.on(PLUCK + 4) { self.released.map_or(0.0, |r| self.t - r) } else { self.t };
        let decay = c.secs(PLUCK) * if c.on(PLUCK + 1) { self.velocity } else { 1.0 };
        let pluck = |h: usize| {
            if c.v[PLUCK] >= 1000 {
                return 1.0;
            }
            let mut k = (h as f32).powf(0.8) - 0.9;
            if c.on(PLUCK + 2) {
                k *= 4f32.powf(-2.0 * eq(h));
            }
            if c.on(PLUCK + 3) {
                k *= 8.0 * (1.0 - mask(h)) + 0.15;
            }
            (-plucked * k / decay.max(1e-3)).exp()
        };
        // The filter's edge.
        let envelope = self.shape(c) * if c.on(F_VEL) { self.velocity } else { 1.0 };
        let base = c.v[CUTOFF] as f32 / 8192.0;
        let amount = c.n(F_AMOUNT);
        let reach = if c.on(F_ADAPT) { if amount > 0.0 { 1.0 - base } else { base } } else { 1.0 };
        let edge = (base + envelope * amount * reach + c.n(F_KEY) * (n.pitch - 60.0) / 120.0 + 0.4 * c.n(F_LFO) * lfo).clamp(0.0, 1.0);
        let cut = 20.0 * 1000f32.powf(edge);
        self.motion += (((cut / self.cut.max(1.0)).log2().abs() * 30.0).min(1.0) - self.motion) * 0.2;
        self.cut = cut;
        let kind = c.v[F_TYPE];
        let step = [1.6, 0.7, 0.25, 0.06][(kind % 4) as usize];
        let step = if kind >= 12 { [1.6, 0.7, 0.06, 0.7][(kind - 12) as usize] } else { step };
        let width = c.n(F_WIDTH);
        // Octaves, or hertz as so many of them around the edge.
        let far = |f: f32, scale: usize| if c.on(scale) { (f - cut) / 700.0 } else { (f / cut).log2() };
        let filter = |f: f32| {
            let d = far(f, F_SCALE);
            let half = 0.1 + 2.0 * width;
            match kind {
                0..4 => slope((d + 0.2 - 0.4 * width) / step),
                4..8 => slope((d.abs() - half) / step),
                8..12 => 1.0 - slope((d.abs() - half) / step),
                12..15 => slope((-d - 0.2 + 0.4 * width) / step),
                _ => if d < 0.0 { 1.0 } else { 0.5 + 0.5 * (TAU * d / (0.2 + width)).cos() },
            }
        };
        let peak_at = cut * 2f32.powf(c.v[RES_OFFSET] as f32 / 1200.0);
        let res = c.n(RES);
        let narrow = if c.on(RES_ADAPT) { (0.6 - 0.5 * edge).max(0.08) } else { 0.22 };
        let roll = |h: usize| {
            let turn = (self.t * (1.0 + c.v[RES_OFFSET] as f32 / 2400.0) * 12.0) as usize;
            Noise::new((h * 7919 + turn * 104729) as u32).unit()
        };
        let peak = |f: f32, h: usize| {
            let d = if c.on(RES_SCALE) { (f - peak_at) / 700.0 } else { (f / peak_at).log2() } / narrow;
            let bell = |d: f32| (-d * d).exp();
            let up = match c.v[RES_TYPE] {
                0 => bell(d),
                1 => bell(d / 3.0) * (0.5 + 0.5 * (d * 4.0).cos()),
                2 => slope((d.abs() - 1.2) * 2.0),
                3 => bell(d) + 0.3 * bell(d / 4.0),
                4 => bell(d / 3.0),
                5 => bell(d - 1.5) + bell(d + 1.5),
                6 | 7 => {
                    let deep = if c.v[RES_TYPE] == 6 { 1.0 } else { 2.0 };
                    let hole = bell(d / deep);
                    return (1.0 + 5.0 * res * (bell(d - 1.8 * deep) + bell(d + 1.8 * deep))) * (1.0 - hole * res.sqrt());
                }
                _ => return if roll(h) < res { 0.05 } else { 1.0 },
            };
            1.0 + 11.0 * res * up
        };
        // The phaser's pattern.
        let sweep = self.notch.0 + c.v[PHASER + 4] as f32 / 1000.0 + c.n(PHASER + 5) * lfo + c.n(PHASER + 7) * (n.pitch - 60.0) / 12.0;
        let wide = (c.v[PHASER + 2] as f32 / 10000.0 + c.n(PHASER + 3) * lfo * 0.5).clamp(0.0, 1.0);
        let pattern = |f: f32, h: usize| {
            let x = match c.v[PHASER + 1] {
                0 => (f / 100.0).log2() / (0.2 + 4.0 * wide),
                1 => f / (100.0 + 6000.0 * wide),
                _ => h as f32 * wide,
            };
            let t = (x - sweep).rem_euclid(1.0);
            let round = 0.5 + 0.5 * (TAU * t).cos();
            match c.v[PHASER_TYPE] {
                1 => (2.0 * t - 1.0).abs(),
                2 => 1.0 - round.powi(6),
                3 => round.powi(3),
                4 => round.powi(8),
                5 => round * (0.5 + 0.5 * (TAU * 2.0 * t).cos()),
                6 => 1.0 - t,
                7 => if t < 0.5 { 1.0 } else { 0.0 },
                _ => round,
            }
        };
        let notched = c.n(PHASER);
        let moved = c.v[PHASER_TYPE] == 8;
        let phase = |f: f32, h: usize| if moved || notched <= 0.0 { 1.0 } else { 1.0 - notched * (1.0 - pattern(f, h)) };
        let harmonize = |a: &mut [f32; MOST]| {
            let mix = c.n(HARMONIZER);
            if mix <= 0.0 {
                return;
            }
            let span = c.n(HARMONIZER + 1) * if c.on(HARMONIZER + 3) { self.velocity } else { 1.0 } + c.n(HARMONIZER + 2) * lfo * 0.5;
            let copies = 1.0 + 5.0 * span.clamp(0.0, 1.0);
            let keep = 0.95 - 0.65 * c.v[HARMONIZER + 4] as f32 / 1024.0;
            let from = *a;
            for k in 1..=copies.ceil() as usize {
                // The last copy comes in with the width.
                let g = mix * keep.powi(k as i32 - 1) * (copies - (k - 1) as f32).min(1.0);
                for h in 1..=count {
                    let to = match c.v[HARMONIZER + 5] {
                        0 => h << k,
                        1 => h * (k + 1) + h * k / 2,
                        2 => h * 3usize.pow(k as u32),
                        3 => h + k,
                        _ => h + 5 * k,
                    };
                    if to > count {
                        break;
                    }
                    a[to - 1] += g * from[h - 1];
                }
            }
        };
        let place = c.v[HARMONIZER + 6];
        for h in 1..=count {
            let open = if mixed >= 0.0 { mask(h) } else { 1.0 - mask(h) };
            let open = (1.0 - mixed.abs() * (1.0 - open)).max(guard(h));
            let level = own.filter(|_| c.v[TIMBRE] == CUSTOM).map_or_else(|| timbre(c.v[TIMBRE], h), |own| own[h - 1]);
            a[h - 1] = level * 10f32.powf(eq(h) * 0.9) * open;
        }
        if place == 0 {
            harmonize(&mut a);
        }
        for h in 1..=count {
            let f = hz * h as f32;
            a[h - 1] *= filter(f) * peak(f, h);
        }
        if place == 1 {
            harmonize(&mut a);
        }
        for h in 1..=count {
            a[h - 1] *= phase(hz * h as f32, h);
        }
        if place == 2 {
            harmonize(&mut a);
        }
        for h in 1..=count {
            a[h - 1] *= pluck(h);
        }
        if place == 3 {
            harmonize(&mut a);
        }
        let len = (4 * count).next_power_of_two().clamp(64, CYCLE);
        let x = &mut work[..len];
        x.fill((0.0, 0.0));
        let stretch = 2f32.powf(c.v[DETUNE] as f32 / 1200.0) - 1.0;
        let grit = c.n(GRIT);
        // A harmonic can drift half a turn between two cycles at most.
        let most = 0.45 / dt;
        for h in 1..=count {
            let k = (h - 1) as f32;
            let mut off = hz * stretch * k * 0.1;
            if grit != 0.0 && (h % 3 == 2) == (grit > 0.0) {
                off += hz * 0.35 * grit.abs() * (0.5 + 0.5 * (k * 2.4).sin());
            }
            if moved && notched > 0.0 {
                off += notched * hz * (pattern(hz * h as f32, h) - 0.5);
            }
            let turned = &mut self.turned[h - 1];
            *turned = (*turned + off.clamp(-most, most) * dt).fract();
            let p = TAU * (*turned + self.start[h - 1]) - 0.5 * PI;
            x[h] = (a[h - 1] * p.cos(), a[h - 1] * p.sin());
        }
        transform(x, turn);
        self.cycles.swap(0, 1);
        let new = &mut self.cycles[1];
        new.len = len;
        for (o, x) in new.x.iter_mut().zip(x) {
            *o = x.0;
        }
        self.since = 0;
    }
}

impl Synth {
    fn hz(c: &Ctx, v: &Voice, n: &Note, lfo: f32) -> f32 {
        let vibrato = c.n(VIBRATO) * sine(v.vibrato.0) * 0.6;
        let pitch = n.pitch + c.v[PITCH] as f32 / 100.0 + vibrato + 12.0 * c.n(PITCH_LFO) * lfo;
        crate::parts::key_hz(pitch.clamp(-12.0, 136.0))
    }

    fn step(phase: &mut Phase, steps: &mut (f32, f32), noise: &mut Noise, by: f32) {
        let before = phase.step(by);
        if phase.0 < before {
            *steps = (steps.1, noise.next());
        }
    }
}

impl Sound for Synth {
    type Voice = Voice;
    type Bank = [f32; MOST];
    const PLAYS_ON: bool = true;

    fn new(rate: f32) -> Synth {
        let turn = (0..CYCLE).map(|k| (TAU * k as f32 / CYCLE as f32).sin_cos()).map(|(s, c)| (c, s)).collect();
        Synth {
            own: None,
            turn,
            work: vec![(0.0, 0.0); CYCLE],
            noise: Noise::new(77),
            lfo: Phase(0.0),
            steps: (0.0, 0.5),
            sway: Phase(0.0),
            velocity: 0.8,
            chorus: Chorus::new(rate),
            echo: Echo::new(rate),
            room: Room::new(rate),
            level: 0.0,
        }
    }

    fn load(text: &str) -> Option<[f32; MOST]> {
        // As loud as the saw.
        crate::deep::waves::file_partials(text).map(|a| a.map(|x| 1.28 * x))
    }

    fn take(&mut self, bank: Option<Arc<[f32; MOST]>>) -> Option<Arc<[f32; MOST]>> {
        std::mem::replace(&mut self.own, bank)
    }

    fn mode(&self, c: &Ctx) -> Mode {
        if c.on(LEGATO) { Mode::Legato } else { Mode::Poly(16) }
    }

    fn glide(&self, c: &Ctx) -> f32 {
        if !c.on(SLIDE) && !c.on(LEGATO) {
            return 0.0;
        }
        crate::def::seconds(c.v[SLIDE_TIME].abs()) as f32 * if c.on(SLIDE_VEL) { 1.5 - self.velocity } else { 1.0 }
    }

    fn start(&mut self, n: &Note, c: &Ctx) -> Voice {
        self.velocity = n.velocity;
        let noise = &mut self.noise;
        let random = (-c.n(PHASE)).max(0.0);
        let free = c.n(PHASE).max(0.0) * noise.unit();
        let spread = c.v[UNISON + 3] as f32 / 128.0;
        let mut v = Voice {
            cycles: [Cycle { x: [0.0; CYCLE], len: 64 }; 2],
            since: 0,
            turned: [0.0; MOST],
            start: std::array::from_fn(|_| random * noise.next() * 0.5),
            phases: std::array::from_fn(|k| Phase((free + if k == 0 { 0.0 } else { spread * noise.unit() }).fract())),
            offs: std::array::from_fn(|_| noise.next()),
            subs: Default::default(),
            ring: Phase(0.0),
            amp: Env::default(),
            t: 0.0,
            released: None,
            lfo: Phase(0.0),
            vibrato: Phase(0.0),
            luck: noise.next(),
            steps: (noise.next(), noise.next()),
            notch: Phase(0.0),
            velocity: n.velocity,
            cut: 1.0,
            motion: 0.0,
            noise: Noise::new(noise.bits()),
        };
        let hz = Self::hz(c, &v, n, 0.0);
        v.build(self.own.as_deref(), &self.turn, &mut self.work, c, n, hz, 0.0, 1e-3);
        v.cycles[0] = v.cycles[1];
        v
    }

    fn follow(&mut self, v: &mut Voice, n: &Note, _c: &Ctx, legato: bool) {
        self.velocity = n.velocity;
        if !legato {
            (v.t, v.released, v.velocity) = (0.0, None, n.velocity);
            v.amp.retrigger();
        }
    }

    fn release(&mut self, v: &mut Voice, _n: &Note) {
        v.amp.release();
        v.released = Some(v.t);
    }

    fn render(&mut self, v: &mut Voice, n: &Note, c: &Ctx, l: &mut [f32], r: &mut [f32]) -> bool {
        let len = l.len();
        let dt = 1.0 / c.rate;
        let span = len as f32 * dt;
        let (at, steps) = if c.on(LFO + 1) { (self.lfo.0, self.steps) } else { (v.lfo.0, v.steps) };
        let lfo = v.sway(c, n, at, steps);
        let speed = lfo_hz(c.v[LFO + 3]);
        Self::step(&mut v.lfo, &mut v.steps, &mut v.noise, speed * span);
        v.vibrato.step(5.6 * span);
        let turning = c.v[PHASER + 6] as f32 / 8000.0;
        v.notch.step(turning * turning.abs() * 4.0 * span);
        let hz = Self::hz(c, v, n, lfo);
        v.since += 1;
        if v.since >= EVERY {
            v.build(self.own.as_deref(), &self.turn, &mut self.work, c, n, hz, lfo, EVERY as f32 * crate::voices::STEP as f32 * dt);
        }
        let order = c.v[UNISON].clamp(1, 9) as usize;
        let thick = c.v[UNISON + 2] as f32 / 256.0 * if c.on(UNISON_VEL) { v.velocity } else { 1.0 };
        let pan = (c.v[UNISON + 1] - 100) as f32 / 3.0;
        let level = 1.0 / (order as f32).sqrt();
        // Every unison voice's step, and its level on either side.
        let voices: [(f32, f32, f32); 9] = std::array::from_fn(|k| {
            if order == 1 {
                return (hz * dt, 1.0, 1.0);
            }
            let x = 2.0 * k as f32 / (order - 1) as f32 - 1.0;
            let place = match c.v[UNISON + 5] {
                0 => x * x.abs(),
                1 => x,
                _ => 0.6 * x + 0.5 * v.offs[k],
            };
            let wander = c.v[UNISON + 4] as f32 / 128.0 * lfo * v.offs[k] * 0.3;
            let side = if k % 2 == 0 { x } else { -x } * pan;
            (hz * crate::parts::semitones(place * thick * 0.7 + wander) * dt, (1.0 - side).min(1.0) * level, (1.0 + side).min(1.0) * level)
        });
        let sub: [f32; 3] = std::array::from_fn(|k| c.v[SUB + k] as f32 / 2048.0 * 0.9);
        let tone = c.v[RES_OSC] as f32 / 2048.0 * 0.6 * if c.on(RES_MOTION) { v.motion } else { 1.0 };
        let tone_step = (v.cut * 2f32.powf(c.v[RES_OFFSET] as f32 / 1200.0)).min(0.45 * c.rate) * dt;
        let shape = Adsr {
            attack: c.secs(ATTACK) * if c.on(ATTACK + 3) { 1.0 - 0.9 * v.velocity } else { 1.0 },
            hold: 0.0,
            decay: c.secs(ATTACK + 1),
            // At the end of its range the decay is none.
            sustain: if c.v[ATTACK + 1] >= 1000 { 1.0 } else { 0.0 },
            // A key let go fast ends its note sooner.
            release: c.secs(ATTACK + 2) * if c.on(ATTACK + 4) { 1.0 - 0.9 * n.release } else { 1.0 },
        };
        let gain = 0.3 * if c.on(VOLUME_VEL) { 0.2 + 0.8 * v.velocity } else { 0.8 };
        let trem = c.n(TREMOLO) * sine((v.t * 5.0).fract());
        for i in 0..len {
            let near = ((v.since * crate::voices::STEP + i) as f32 / (EVERY * crate::voices::STEP) as f32).min(1.0);
            let (mut a, mut b) = (0.0, 0.0);
            for (p, &(step, gl, gr)) in v.phases.iter_mut().zip(&voices).take(order) {
                let t = p.step(step);
                let x = v.cycles[0].at(t);
                let x = x + (v.cycles[1].at(t) - x) * near;
                a += x * gl;
                b += x * gr;
            }
            let mut mid = 0.0;
            for (k, ratio) in [0.5, 1.5, 2.0].into_iter().enumerate() {
                if sub[k] > 0.0 {
                    mid += sub[k] * sine(v.subs[k].step(hz * ratio * dt));
                }
            }
            if tone > 0.0 {
                mid += tone * sine(v.ring.step(tone_step));
            }
            let e = v.amp.step(&shape, dt) * gain;
            l[i] += (a + mid) * e * (1.0 - trem).min(1.0);
            r[i] += (b + mid) * e * (1.0 + trem).min(1.0);
        }
        v.t += span;
        !v.amp.done()
    }

    fn finish(&mut self, c: &Ctx, l: &mut [f32], r: &mut [f32]) {
        let span = l.len() as f32 / c.rate;
        Self::step(&mut self.lfo, &mut self.steps, &mut self.noise, lfo_hz(c.v[LFO + 3]) * span);
        self.sway.step(5.0 * span);
        for x in l.iter_mut().chain(r.iter_mut()) {
            *x *= c.n(VOLUME);
        }
        if c.v[CHORUS + 1] > 0 {
            const KINDS: [(f32, f32); 10] = [(0.15, 0.6), (0.4, 0.3), (0.8, 0.5), (0.5, 0.9), (0.25, 1.2), (2.5, 0.3), (4.0, 0.15), (5.5, 0.4), (1.2, 1.0), (1.0, 1.4)];
            let (hz, depth) = KINDS[c.v[CHORUS].clamp(0, 9) as usize];
            self.chorus.run(l, r, hz, depth, c.n(CHORUS + 1));
        }
        if c.v[DELAY + 1] > 0 {
            let time = Self::delay(c);
            let feedback = c.n(DELAY + 2) * if c.v[DELAY] == 1 { -1.0 } else { 1.0 };
            let mix = c.n(DELAY + 1);
            if c.v[DELAY] == 3 {
                // Echoes from the other side.
                self.echo.run(r, l, time, feedback, 7000.0, mix, true);
            } else {
                self.echo.run(l, r, time, feedback, 7000.0, mix, c.v[DELAY] == 2);
            }
        }
        if c.v[REVERB + 1] > 0 {
            let (decay, size) = Self::ROOM[c.v[REVERB].clamp(0, 6) as usize];
            self.room.run(l, r, decay, size, 6000.0, c.n(REVERB + 1));
        }
        let mix = c.n(SQUEEZE);
        if mix > 0.0 {
            let (over, push, warm) = [(0.9, 1.0, 0.0), (0.35, 1.6, 0.15), (0.2, 2.4, 0.35), (0.3, 2.0, 0.9)][c.v[SQUEEZE_TYPE].clamp(0, 3) as usize];
            let (rise, fall) = (crate::parts::smooth(300.0, c.rate), crate::parts::smooth(2.0, c.rate));
            for (a, b) in l.iter_mut().zip(r) {
                let loud = a.abs().max(b.abs());
                self.level += (loud - self.level) * if loud > self.level { rise } else { fall };
                let g = push * if self.level * push > over { (over / (self.level * push)).powf(0.8) } else { 1.0 };
                for x in [a, b] {
                    let wet = drive(*x * g, warm).clamp(-1.0, 1.0);
                    *x += (wet - *x) * mix;
                }
            }
        }
    }

    fn tail(&self, c: &Ctx) -> f32 {
        let mut t = 0.1f32;
        if c.v[DELAY + 1] > 0 {
            t = t.max(crate::mini::echo_tail(Self::delay(c), c.n(DELAY + 2)));
        }
        if c.v[REVERB + 1] > 0 {
            t = t.max(Self::ROOM[c.v[REVERB].clamp(0, 6) as usize].0 * 1.2);
        }
        t
    }

    fn reset(&mut self) {
        self.chorus.clear();
        self.echo.clear();
        self.room.clear();
        self.level = 0.0;
    }
}

impl Synth {
    /// Each reverb's decay in seconds and its size.
    const ROOM: [(f32, f32); 7] = [(0.3, 0.3), (0.7, 0.5), (1.1, 0.8), (2.2, 1.2), (3.6, 1.5), (5.5, 1.8), (12.0, 2.0)];

    /// Seconds between echoes: 96 steps to a beat.
    fn delay(c: &Ctx) -> f32 {
        (c.v[DELAY + 3].max(1) as f32 / 96.0 * 60.0 / c.tempo).min(Echo::LONGEST)
    }
}

instrument!(Harmonics, Synth, PAGE, DEFS, "lemon-harmonics", b"LemonStudioHarmS", [Synthesizer], &["Harmless"]);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::voices::Voices;

    #[test]
    fn a_cycle_is_the_sum_of_its_harmonics() {
        let s = Synth::new(48000.0);
        let mut x = vec![(0.0, 0.0); 64];
        // A sine at 1 and a cosine at 3.
        (x[1], x[3]) = ((0.0, -1.0), (0.5, 0.0));
        transform(&mut x, &s.turn);
        for (i, v) in x.iter().enumerate() {
            let t = TAU * i as f32 / 64.0;
            assert!((v.0 - t.sin() - 0.5 * (3.0 * t).cos()).abs() < 1e-5, "{i}");
        }
    }

    /// A file with only the second harmonic plays an octave up.
    #[test]
    fn a_file_is_the_custom_timbre() {
        let file = tempfile::Builder::new().suffix(".wav").tempfile().unwrap();
        let x: Vec<f32> = (0..600).flat_map(|i| [0.5 * sine((i as f32 / 300.0).fract()); 2]).collect();
        let mut wav = Vec::new();
        os_engine::wav::write_f32_stereo(&mut wav, 48000, &x).unwrap();
        std::fs::write(file.path(), wav).unwrap();
        let own = Synth::load(file.path().to_str().unwrap()).unwrap();
        assert!(own[1] > 1.2 && own[0] < 0.05 && own[2] < 0.05, "{:?}", &own[..4]);
        let raw = (PAGE.text.as_ref().unwrap().edit)(&state::blank::<Harmonics>(), file.path().to_str().unwrap());
        let mut v = state::Block::read(&raw, DEFS.len()).unwrap().values;
        assert_eq!(v[TIMBRE], CUSTOM);
        // The filter out of the way.
        (v[CUTOFF], v[F_AMOUNT], v[PROTECT]) = (8192, 0, 0);
        let mut p = Voices::<Harmonics>::new(48000.0);
        p.sound.take(Some(Arc::new(own)));
        let (mut l, mut r) = (vec![0.0; 24000], vec![0.0; 24000]);
        p.note_on(57, 1.0, None, &v);
        p.render(&mut l, &mut r, &v);
        let ups = l[4800..].windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count() as f32 / 0.4;
        assert!((ups - 440.0).abs() < 6.0, "{ups}");
    }

    #[test]
    fn a_key_let_go_fast_ends_sooner() {
        let mut v: Vec<i32> = DEFS.iter().map(|d| d.start).collect();
        v[ATTACK + 2] = 500;
        let after = |on: i32, speed: f32| {
            let mut v = v.clone();
            v[ATTACK + 4] = on;
            let mut p = Voices::<Harmonics>::new(48000.0);
            let (mut l, mut r) = (vec![0.0; 9600], vec![0.0; 9600]);
            p.note_on(60, 1.0, None, &v);
            p.render(&mut l, &mut r, &v);
            p.note_up(60, None, speed, &v);
            (l, r) = (vec![0.0; 48000], vec![0.0; 48000]);
            p.render(&mut l, &mut r, &v);
            l.iter().map(|x| x * x).sum::<f32>()
        };
        assert_eq!(after(0, 0.0), after(0, 1.0));
        assert!(after(1, 1.0) < 0.7 * after(1, 0.0), "{} {}", after(1, 1.0), after(1, 0.0));
    }
}
