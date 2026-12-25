// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! The deep synthesizers: instruments with an engine of their own (additive, FM, string and drum head models, a bass
//! line machine). Beside their voices they share the pieces here: a ladder filter, LFOs, tempo divisions, arpeggios
//! and effects.
//!
//! They stand in for FL Studio's Kepler, PoiZone, Sawer, Transistor Bass, Toxic Biohazard, Sakura, Drumaxx, Morphine and
//! Harmor. The controls and signal paths follow the public manual pages. The curves behind the knobs are Lemon Studio's
//! own unless a module says otherwise. See `docs/plugins/deep-synths.md`.

pub mod acid;
#[cfg(test)]
pub(crate) mod check;
pub(crate) mod drawn;
pub mod drumhead;
pub mod duo;
pub mod matrix;
pub mod morph;
mod partials;
pub mod prism;
pub mod saw;
pub mod six;
pub(crate) mod waves;
pub mod strings;

use std::f32::consts::{PI, TAU};

use crate::def::{Def, Unit};
use crate::parts::{smooth, triangle, Adsr, Line, Noise, Phase, Pole, Room};
use crate::voices::{Ctx, STEP};

/// Names the settings of a table by their place in it.
macro_rules! table {
    ($($name:ident = $def:expr),* $(,)?) => {
        #[allow(non_camel_case_types, clippy::upper_case_acronyms, dead_code)]
        enum Place { $($name,)* COUNT }
        $(#[allow(dead_code)] const $name: usize = Place::$name as usize;)*
        const DEFS: [crate::def::Def; Place::COUNT as usize] = [$($def),*];
    };
}
pub(crate) use table;

/// A whole number of semitones or voices, shown as it is.
pub(crate) const fn count(
    id: &'static str,
    name: &'static str,
    cap: &'static str,
    range: (i32, i32),
    start: i32,
) -> Def {
    Def { id, name, cap, unit: Unit::Count, range, start }
}

/// Cents.
pub(crate) const fn cents(
    id: &'static str,
    name: &'static str,
    cap: &'static str,
    range: (i32, i32),
    start: i32,
) -> Def {
    Def { id, name, cap, unit: Unit::Cents(1), range, start }
}

pub(crate) const fn times(
    id: &'static str,
    name: &'static str,
    cap: &'static str,
    law: fn(i32) -> f64,
    start: i32,
) -> Def {
    Def { id, name, cap, unit: Unit::Time(law), range: (0, 1000), start }
}

pub(crate) const fn rate(id: &'static str, name: &'static str, cap: &'static str, start: i32) -> Def {
    Def { id, name, cap, unit: Unit::Hertz(lfo_hz), range: (0, 1000), start }
}

/// An LFO's speed: 0.05 to 30 Hz, even in octaves.
pub(crate) fn lfo_hz(v: i32) -> f64 {
    0.05 * 600f64.powf(f64::from(v) / 1000.0)
}

/// An echo's time: 1 ms to 1 s.
pub(crate) fn echo_time(v: i32) -> f64 {
    0.001 * 1000f64.powf(f64::from(v) / 1000.0)
}

/// A reverb's decay: 0.2 to 12 s.
pub(crate) fn room_time(v: i32) -> f64 {
    0.2 * 60f64.powf(f64::from(v) / 1000.0)
}

/// Lengths for clocks, and how many beats each lasts.
pub(crate) const DIVISIONS: [&str; 10] = ["1/32", "1/24", "1/16", "1/12", "1/8", "3/16", "1/4", "3/8", "1/2", "4/4"];
pub(crate) const DIVISION_BEATS: [f32; 10] = [0.125, 1.0 / 6.0, 0.25, 1.0 / 3.0, 0.5, 0.75, 1.0, 1.5, 2.0, 4.0];

/// The same with a first place that leaves the speed to its knob.
pub(crate) const SYNCS: [&str; 12] =
    ["Free", "1/16", "2/16", "3/16", "4/16", "6/16", "8/16", "12/16", "16/16", "24/16", "32/16", "64/16"];
const SYNC_BEATS: [f32; 12] = [1.0, 0.25, 0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 16.0];

/// The speed of an LFO in Hz: the knob's, or a cycle of the chosen length.
pub(crate) fn speed(knob: i32, sync: i32, tempo: f32) -> f32 {
    match sync {
        0 => lfo_hz(knob) as f32,
        k => tempo / 60.0 / SYNC_BEATS[(k as usize).min(11)],
    }
}

pub(crate) const LFO_SHAPES: [&str; 5] = ["Triangle", "Saw", "Square", "Sine", "Random"];

/// An LFO with a new random level every cycle.
#[derive(Clone, Copy)]
pub(crate) struct Sway {
    pub phase: Phase,
    held: f32,
    noise: Noise,
}

impl Sway {
    pub fn new(seed: u32, phase: f32) -> Sway {
        let mut noise = Noise::new(seed);
        Sway { phase: Phase(phase), held: noise.next(), noise }
    }
    /// Its level, -1..1, before it goes `dt` cycles on.
    pub fn step(&mut self, shape: i32, dt: f32) -> f32 {
        let t = self.phase.step(dt);
        let level = match shape {
            0 => triangle(t),
            1 => 1.0 - 2.0 * t,
            2 => {
                if t < 0.5 {
                    1.0
                } else {
                    -1.0
                }
            }
            3 => (TAU * t).sin(),
            _ => self.held,
        };
        if t + dt >= 1.0 {
            self.held = self.noise.next();
        }
        level
    }
}

/// The place of unison voice `k` of `n`, -1..1 (0 when it is alone).
pub(crate) fn spread(k: usize, n: usize) -> f32 {
    if n < 2 { 0.0 } else { 2.0 * k as f32 / (n - 1) as f32 - 1.0 }
}

/// Left and right gains for a place, -1..1, equal in power; 1 each in the middle.
pub(crate) fn sides(pan: f32) -> (f32, f32) {
    let a = (pan.clamp(-1.0, 1.0) + 1.0) * PI / 4.0;
    (a.cos() * std::f32::consts::SQRT_2, a.sin() * std::f32::consts::SQRT_2)
}

/// Four one-pole filters in a loop, solved without a delay in it, that saturate where the loop closes. It rings by
/// itself from a resonance of about 0.95 on, in tune with its frequency.
#[derive(Clone, Copy, Default)]
pub(crate) struct Ladder {
    s: [f32; 4],
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Pass {
    Low24,
    Low12,
    Band,
    High,
}

#[derive(Clone, Copy)]
pub(crate) struct Rung {
    g: f32,
    k: f32,
    d: f32,
    makeup: f32,
}

impl Rung {
    pub fn new(hz: f32, res: f32, rate: f32) -> Rung {
        let t = (PI * hz.clamp(12.0, rate * 0.45) / rate).tan();
        let g = t / (1.0 + t);
        let k = 4.2 * res.clamp(0.0, 1.0);
        Rung { g, k, d: 1.0 / (1.0 + k * g.powi(4)), makeup: 1.0 + 0.45 * k }
    }
}

impl Ladder {
    pub fn step(&mut self, x: f32, r: &Rung, pass: Pass) -> f32 {
        let g = r.g;
        let one = 1.0 - g;
        let past = one * (((self.s[0] * g + self.s[1]) * g + self.s[2]) * g + self.s[3]);
        // A whisper of offset lets a silent input start to ring.
        let u = ((x * r.makeup + 1e-6 - r.k * past) * r.d).tanh();
        let mut y = [u; 5];
        for (k, s) in self.s.iter_mut().enumerate() {
            let v = (y[k] - *s) * g;
            y[k + 1] = v + *s;
            *s = y[k + 1] + v;
        }
        match pass {
            Pass::Low24 => y[4],
            Pass::Low12 => y[2],
            Pass::Band => 2.0 * (y[1] - 2.0 * y[2] + y[3]) + (y[2] - y[3]),
            Pass::High => u - 4.0 * y[1] + 6.0 * y[2] - 4.0 * y[3] + y[4],
        }
    }
}

/// How an arpeggio runs over the held notes.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Run {
    Up,
    Down,
    /// Up and down again, the ends once.
    Both,
    Random,
}

/// The key and velocity of step `index` of an arpeggio over `held` (in any order).
pub(crate) fn arpeggio(held: &[(u8, f32)], run: Run, octaves: usize, index: u32, noise: &mut Noise) -> (u8, f32) {
    let mut keys = [(0u8, 0.0f32); 32];
    let n = held.len().min(32);
    if n == 0 {
        return (60, 0.0);
    }
    keys[..n].copy_from_slice(&held[..n]);
    keys[..n].sort_unstable_by_key(|k| k.0);
    let all = n * octaves.max(1);
    let i = index as usize;
    let at = match run {
        Run::Up => i % all,
        Run::Down => all - 1 - i % all,
        Run::Both => {
            let turn = (2 * all).saturating_sub(2).max(1);
            let k = i % turn;
            if k < all { k } else { turn - k }
        }
        Run::Random => noise.bits() as usize % all,
    };
    let (key, velocity) = keys[at % n];
    ((usize::from(key) + 12 * (at / n)).min(127) as u8, velocity)
}

/// Two echoes with times of their own, moving a little, thinned and darkened each time round.
pub(crate) struct Echoes {
    lines: [Line; 2],
    high: [Pole; 2],
    low: [Pole; 2],
    time: [f32; 2],
    sway: Phase,
    rate: f32,
}

/// What [`Echoes`] play with; times in seconds, frequencies in Hz, the rest 0..1.
pub(crate) struct Echoing {
    pub time: [f32; 2],
    pub feedback: f32,
    pub depth: f32,
    pub low_cut: f32,
    pub high_cut: f32,
    pub mix: f32,
    /// Each side feeds the other.
    pub cross: bool,
}

impl Echoes {
    pub const LONGEST: f32 = 4.0;

    pub fn new(rate: f32) -> Echoes {
        Echoes {
            lines: std::array::from_fn(|_| Line::new((rate * (Self::LONGEST + 0.05)) as usize)),
            high: Default::default(),
            low: Default::default(),
            time: [0.0; 2],
            sway: Phase(0.0),
            rate,
        }
    }
    pub fn clear(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        (self.high, self.low) = Default::default();
    }
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], e: &Echoing) {
        let want = e.time.map(|t| (t.clamp(0.001, Self::LONGEST) * self.rate).max(1.0));
        for (t, w) in self.time.iter_mut().zip(want) {
            if *t == 0.0 {
                *t = w;
            }
        }
        let (hc, lc, slow) = (smooth(e.high_cut, self.rate), smooth(e.low_cut, self.rate), smooth(3.0, self.rate));
        let deep = e.depth * 0.006 * self.rate;
        let feedback = e.feedback.min(0.97);
        for (a, b) in l.iter_mut().zip(r) {
            let s = (TAU * self.sway.step(0.35 / self.rate)).sin();
            let mut wet = [0.0; 2];
            let mut back = [0.0; 2];
            for c in 0..2 {
                self.time[c] += (want[c] - self.time[c]) * slow;
                let away = deep * (1.0 + if c == 0 { s } else { -s });
                wet[c] = self.lines[c].read(self.time[c] + away);
                let dark = self.high[c].step(wet[c], hc);
                back[c] = (dark - self.low[c].step(dark, lc)) * feedback;
            }
            let (x, y) = if e.cross { (back[1], back[0]) } else { (back[0], back[1]) };
            self.lines[0].write(*a + x);
            self.lines[1].write(*b + y);
            *a += wet[0] * e.mix;
            *b += wet[1] * e.mix;
        }
    }
}

/// A [`Room`] behind a high cut, its sound beside the dry one.
pub(crate) struct Hall {
    room: Room,
    tone: [Pole; 2],
    rate: f32,
}

impl Hall {
    pub fn new(rate: f32) -> Hall {
        Hall { room: Room::new(rate), tone: Default::default(), rate }
    }
    pub fn clear(&mut self) {
        self.room.clear();
        self.tone = Default::default();
    }
    /// `damp_hz` is where the highs start to die faster than the rest.
    #[allow(clippy::too_many_arguments)]
    pub fn run(
        &mut self,
        l: &mut [f32],
        r: &mut [f32],
        decay: f32,
        size: f32,
        high_cut: f32,
        damp_hz: f32,
        dry: f32,
        wet: f32,
    ) {
        let n = l.len();
        let cut = smooth(high_cut, self.rate);
        let (mut x, mut y) = ([0.0f32; STEP], [0.0f32; STEP]);
        for i in 0..n {
            x[i] = self.tone[0].step(l[i], cut);
            y[i] = self.tone[1].step(r[i], cut);
        }
        let own = (x, y);
        self.room.run(&mut x[..n], &mut y[..n], decay, size, damp_hz, 1.0);
        for i in 0..n {
            l[i] = l[i] * dry + (x[i] - own.0[i]) * wet;
            r[i] = r[i] * dry + (y[i] - own.1[i]) * wet;
        }
    }
}

/// Eight bands an octave apart and more, cut or raised (a graphic equalizer).
#[derive(Default)]
pub(crate) struct Graphic {
    gains: [f32; 8],
    coefs: [[f32; 5]; 8],
    z: [[[f32; 2]; 8]; 2],
}

pub(crate) const EQ_HZ: [f32; 8] = [60.0, 150.0, 350.0, 800.0, 1800.0, 4000.0, 8000.0, 14000.0];

impl Graphic {
    pub fn clear(&mut self) {
        self.z = Default::default();
    }
    /// `db` per band.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], db: [f32; 8], rate: f32) {
        for k in 0..8 {
            if db[k] != self.gains[k] || self.coefs[k][0] == 0.0 {
                let a = 10f32.powf(db[k] / 40.0);
                let w = TAU * (EQ_HZ[k] / rate).min(0.45);
                let alpha = w.sin() / (2.0 * 1.1);
                let (cos, d) = (w.cos(), 1.0 / (1.0 + alpha / a));
                self.coefs[k] = [
                    (1.0 + alpha * a) * d,
                    -2.0 * cos * d,
                    (1.0 - alpha * a) * d,
                    -2.0 * cos * d,
                    (1.0 - alpha / a) * d,
                ];
                self.gains[k] = db[k];
            }
        }
        for (side, x) in [l, r].into_iter().enumerate() {
            for (k, c) in self.coefs.iter().enumerate().filter(|(k, _)| db[*k] != 0.0) {
                let z = &mut self.z[side][k];
                for s in x.iter_mut() {
                    let y = c[0] * *s + z[0];
                    z[0] = c[1] * *s - c[3] * y + z[1];
                    z[1] = c[2] * *s - c[4] * y;
                    *s = y;
                }
            }
        }
    }
}

/// Coarser steps in level and time.
#[derive(Default, Clone, Copy)]
pub(crate) struct Crush {
    held: [f32; 2],
    due: f32,
}

impl Crush {
    /// `bits` 2..16, `hz` the rate it samples at.
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], bits: f32, hz: f32, mix: f32, rate: f32) {
        let steps = 2f32.powf(bits - 1.0);
        for (a, b) in l.iter_mut().zip(r) {
            self.due += hz / rate;
            if self.due >= 1.0 {
                self.due = self.due.fract();
                self.held = [(*a * steps).round() / steps, (*b * steps).round() / steps];
            }
            *a += (self.held[0] - *a) * mix;
            *b += (self.held[1] - *b) * mix;
        }
    }
}

/// A short moving delay fed back on itself.
pub(crate) struct Flanger {
    lines: [Line; 2],
    phase: Phase,
    rate: f32,
}

impl Flanger {
    pub fn new(rate: f32) -> Flanger {
        Flanger { lines: std::array::from_fn(|_| Line::new((rate * 0.03) as usize)), phase: Phase(0.0), rate }
    }
    pub fn clear(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
    }
    /// `feedback` and `mix` are inverted below 0.
    #[allow(clippy::too_many_arguments)]
    pub fn run(&mut self, l: &mut [f32], r: &mut [f32], ms: f32, depth: f32, hz: f32, feedback: f32, mix: f32) {
        for (a, b) in l.iter_mut().zip(r) {
            let t = self.phase.step(hz / self.rate);
            for (c, x) in [a, b].into_iter().enumerate() {
                let s = (TAU * (t + 0.25 * c as f32)).sin();
                let wet = self.lines[c].read(ms * 0.001 * self.rate * (1.0 + depth * 0.95 * s));
                self.lines[c].write(*x + wet * feedback);
                *x += wet * mix;
            }
        }
    }
}

/// An oscillator whose edges are smoothed wherever they fall, for hard sync: PolyBLEP with one sample of delay.
#[derive(Clone, Copy, Default)]
pub(crate) struct Edged {
    pub phase: f32,
    master: f32,
    last: f32,
    before: f32,
    after: f32,
}

impl Edged {
    pub fn at(phase: f32) -> Edged {
        Edged { phase, ..Default::default() }
    }
    /// A step of `height`, `t` of a sample ago.
    fn jump(&mut self, t: f32, height: f32) {
        self.before += height * t * t * 0.5;
        self.after -= height * (1.0 - t) * (1.0 - t) * 0.5;
    }
    fn level(&self, width: Option<f32>) -> f32 {
        match width {
            None => 2.0 * self.phase - 1.0,
            Some(w) => {
                if self.phase < w {
                    1.0
                } else {
                    -1.0
                }
            }
        }
    }
    /// Goes on for `s` of a sample that has `rest` more to go.
    fn on(&mut self, mut s: f32, rest: f32, dt: f32, width: Option<f32>) {
        loop {
            let edge = width.filter(|&w| self.phase < w).unwrap_or(1.0);
            let way = (edge - self.phase) / dt;
            if way > s {
                self.phase += dt * s;
                return;
            }
            s -= way;
            let was = if width.is_some() { self.level(width) } else { 1.0 };
            self.phase = if edge == 1.0 { 0.0 } else { edge };
            let height = self.level(width) - was;
            self.jump(s + rest, height);
        }
    }
    /// A saw, or a pulse high for `width` of its cycle; `sync` is the step of the wave it starts again with.
    pub fn step(&mut self, dt: f32, width: Option<f32>, sync: Option<f32>) -> f32 {
        let dt = dt.clamp(1e-7, 0.49);
        (self.before, self.after) = (0.0, 0.0);
        match sync {
            Some(m) if self.master + m >= 1.0 => {
                let t = ((self.master + m - 1.0) / m).clamp(0.0, 1.0);
                self.on(1.0 - t, t, dt, width);
                let was = self.level(width);
                self.phase = 0.0;
                let height = self.level(width) - was;
                self.jump(t, height);
                self.on(t, 0.0, dt, width);
                self.master = (self.master + m).fract();
            }
            _ => {
                self.on(1.0, 0.0, dt, width);
                self.master = (self.master + sync.unwrap_or(0.0)).fract();
            }
        }
        let out = self.last + self.before;
        self.last = self.level(width) + self.after;
        out
    }
}

/// The envelope whose attack, decay, sustain and release are the settings from `at` on.
pub(crate) fn adsr(c: &Ctx, at: usize) -> Adsr {
    Adsr { attack: c.secs(at), hold: 0.0, decay: c.secs(at + 1), sustain: c.n(at + 2), release: c.secs(at + 3) }
}

/// An audio file as one channel, and its rate.
pub(crate) fn audio(path: &std::path::Path) -> Option<(Vec<f32>, f32)> {
    let s = os_engine::sample::load_shared(path).ok()?;
    let (l, r) = s.to_stereo_f32();
    Some((l.iter().zip(&r).map(|(a, b)| 0.5 * (a + b)).collect(), s.rate as f32))
}

/// The step of an arpeggio's clock, seconds.
pub(crate) fn division(k: i32, tempo: f32) -> f32 {
    DIVISION_BEATS[(k.max(0) as usize).min(9)] * 60.0 / tempo
}

/// What the words of a state with no public layout say of its sound: the kind of patch its name speaks of.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Patch {
    Bass,
    Pad,
    Pluck,
    Lead,
    Keys,
    Unknown,
}

pub(crate) fn patch_of(words: &[String]) -> Patch {
    const KINDS: [(Patch, &[&str]); 5] = [
        (Patch::Bass, &["bass", "sub ", "808", "acid"]),
        (Patch::Pad, &["pad", "string", "choir", "atmos", "ambient", "sweep"]),
        (Patch::Pluck, &["pluck", "harp", "guitar", "bell", "marimba", "stab"]),
        (Patch::Lead, &["lead", "solo", "saw"]),
        (Patch::Keys, &["piano", "organ", "keys", "clav"]),
    ];
    words
        .iter()
        .map(|w| w.to_ascii_lowercase())
        .find_map(|w| KINDS.iter().find(|(_, names)| names.iter().any(|n| w.contains(n))).map(|k| k.0))
        .unwrap_or(Patch::Unknown)
}

/// Sets a volume envelope (attack, decay, sustain and release from `at` on) that suits a kind of patch.
pub(crate) fn suit(kind: Patch, v: &mut [i32], at: usize) {
    let times = match kind {
        Patch::Bass => [0, 400, 700, 150],
        Patch::Pad => [420, 500, 900, 560],
        Patch::Pluck => [0, 400, 0, 330],
        Patch::Lead => [80, 400, 850, 250],
        Patch::Keys => [40, 550, 400, 280],
        Patch::Unknown => return,
    };
    v[at..at + 4].copy_from_slice(&times);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_starts_in_tune_and_ends() {
        check::starts_well::<six::Six>();
        check::starts_well::<duo::Duo>();
        check::starts_well::<saw::Saw>();
        check::starts_well::<acid::Acid>();
        check::starts_well::<matrix::Matrix>();
        check::starts_well::<strings::Strings>();
        check::starts_well::<morph::Morph>();
        check::starts_well::<prism::Prism>();
    }

    #[test]
    fn arpeggios_run_over_the_held_notes_and_octaves() {
        let held = [(64, 0.5), (60, 1.0)];
        let mut noise = Noise::new(1);
        let mut run = |r, octaves| (0..6).map(|i| arpeggio(&held, r, octaves, i, &mut noise).0).collect::<Vec<_>>();
        assert_eq!(run(Run::Up, 2), [60, 64, 72, 76, 60, 64]);
        assert_eq!(run(Run::Down, 1), [64, 60, 64, 60, 64, 60]);
        assert_eq!(run(Run::Both, 2), [60, 64, 72, 76, 72, 64]);
        assert!(run(Run::Random, 1).iter().all(|k| [60, 64].contains(k)));
        assert_eq!(arpeggio(&[(60, 1.0)], Run::Both, 1, 5, &mut noise).0, 60);
    }

    #[test]
    fn synced_waves_repeat_with_their_master_and_alias_little() {
        // 48 cycles of the master in the window; the slave runs 2.3 times as fast.
        let n = 48000;
        for width in [None, Some(0.3)] {
            let mut o = Edged::default();
            let x: Vec<f32> = (0..n).map(|_| o.step(2300.7 / 48000.0, width, Some(1000.0 / 48000.0))).collect();
            let level = |hz: f32| {
                let (mut a, mut b) = (0.0f64, 0.0f64);
                for (i, s) in x.iter().enumerate() {
                    let p = std::f64::consts::TAU * f64::from(hz) * i as f64 / 48000.0;
                    a += f64::from(*s) * p.cos();
                    b += f64::from(*s) * p.sin();
                }
                (a.hypot(b) / f64::from(n)) as f32
            };
            assert!(level(2000.0) > 0.05);
            assert!(level(2500.0) < 1e-3 && level(700.0) < 1e-3);
            assert!(x.iter().all(|s| s.abs() < 1.6));
        }
    }

    #[test]
    fn the_ladder_passes_lows_cuts_highs_and_rings_in_tune() {
        let rate = 48000.0;
        let level = |hz: f32, pass| {
            let (mut f, r) = (Ladder::default(), Rung::new(1000.0, 0.0, rate));
            let mut sum = 0.0;
            for i in 0..9600 {
                let y = f.step((TAU * hz * i as f32 / rate).sin() * 0.05, &r, pass);
                if i >= 4800 {
                    sum += y * y;
                }
            }
            (sum / 4800.0).sqrt() / (0.05 / 2f32.sqrt())
        };
        assert!((level(50.0, Pass::Low24) - 1.0).abs() < 0.03);
        // Four poles: 24 dB an octave.
        let fall = 20.0 * (level(4000.0, Pass::Low24) / level(8000.0, Pass::Low24)).log10();
        assert!((22.0..28.0).contains(&fall), "{fall}");
        assert!(level(50.0, Pass::High) < 0.01 && level(50.0, Pass::Band) < 0.2);
        let (mut f, r) = (Ladder::default(), Rung::new(1000.0, 1.0, rate));
        let mut last = 0.0;
        let mut turns = 0;
        for i in 0..96000 {
            let y = f.step(0.0, &r, Pass::Low24);
            turns += usize::from(i >= 48000 && last <= 0.0 && y > 0.0);
            last = y;
        }
        assert!((980..1020).contains(&turns), "{turns}");
    }
}
