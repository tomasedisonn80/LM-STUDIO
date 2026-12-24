// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's delay of sixteen bands (Lemon Multiband Delay), each with its own time, level and place, drawn as
//! curves in eight banks that a knob morphs between.
//!
//! The controls and what they do follow Image-Line's public manual page of Multiband Delay. How FL Studio stores them is
//! not public: the saved state here is Lemon Studio's own.

use super::blood_overdrive::{Svf, SvfAt};
use super::knob::*;
use super::masks::Masks;
use super::parts::*;
use super::planar::{Glide, Planar};

pub const BANDS: usize = 16;
pub const BANKS: usize = 8;
/// The curves of a bank.
pub const DELAY: usize = 0;
pub const LEVEL: usize = 1;
pub const PAN: usize = 2;
pub const KINDS: usize = 3;
/// A curve's top.
pub const FULL: i16 = 1000;

pub const FILTER: usize = 0;
pub const SCALE: usize = 1;
pub const TENTH: usize = 2;
pub const HARMONIC: usize = 3;
pub const WEIGHT: usize = 4;
pub const FEEDBACK: usize = 5;
pub const SMOOTH: usize = 6;
pub const KEEP_PITCH: usize = 7;
pub const MORPH: usize = 8;
pub const WET: usize = 9;
pub const DRY: usize = 10;
pub const OUTPUT: usize = 11;
pub const HIGH_PASS: usize = 12;
pub const SHOW: usize = 13;
pub const TOOL: usize = 14;
pub const BANK: usize = 15;
pub const PARAMS: usize = 16;

pub const VERSION: i32 = 1;
/// The frames the linear-phase split looks at together.
const SIZE: usize = 2048;

pub const KNOBS: [Knob; PARAMS] = [
    choice("filter", "Filter type", "FILTER", &["Gentle", "Steep", "Linear phase"], 1),
    knob("scale", "Scale", "SCALE", (-1000, 1000), 1000, PERCENT),
    switch("tenth", "A tenth of the times", "X 0.1", 0),
    switch("harmonic", "Harmonic scale", "HARMONIC", 0),
    switch("weight", "Harmonic weighting", "WEIGHT", 0),
    percent("feedback", "Feedback", "FEEDBACK", 0),
    knob("smooth", "Smoothing time", "SMOOTH", (0, 1000), 100, Unit::Linear(1.0, 0, " ms")),
    switch("keep-pitch", "Keep pitch", "KEEP PITCH", 0),
    knob("morph", "Morph", "MORPH", (0, 1000), 0, Unit::Curve(|x| 1.0 + 7.0 * x, "")),
    percent("wet", "Wet", "WET", 1000),
    percent("dry", "Dry", "DRY", 0),
    choice("output", "Wet processing", "PROCESS", &["Off", "Comp", "Sat", "Clip"], 0),
    knob("hp", "High pass", "HP", (0, 1000), 0, Unit::Log(10.0, 2000.0, "Hz")),
    choice("show", "Curve shown", "CURVE", &["Delay", "Volume", "Pan"], 0),
    choice("tool", "Drawing tool", "TOOL", &["Pencil", "Line", "Curve"], 2),
    choice("bank", "Bank shown", "BANK", &["1", "2", "3", "4", "5", "6", "7", "8"], 0),
];

/// What the state holds after the settings: each bank's curves, and each band's switch (0 off, 1 on, 2 locked).
#[derive(Clone, Debug, PartialEq)]
pub struct Curves {
    pub banks: [[[i16; BANDS]; KINDS]; BANKS],
    pub on: [u8; BANDS],
}

/// Where a curve starts: no delay, full level, the middle.
pub const fn rest(kind: usize) -> i16 {
    [0, FULL, FULL / 2][kind]
}

impl Default for Curves {
    fn default() -> Curves {
        Curves { banks: [std::array::from_fn(|k| [rest(k); BANDS]); BANKS], on: [1; BANDS] }
    }
}

const AT: usize = 4 * (1 + PARAMS);

impl Curves {
    pub fn of(raw: &[u8]) -> Curves {
        let mut c = Curves::default();
        let Some(b) = raw.get(AT..AT + 2 * BANKS * KINDS * BANDS + BANDS) else { return c };
        let (curves, on) = b.split_at(2 * BANKS * KINDS * BANDS);
        for (v, b) in c.banks.iter_mut().flatten().flatten().zip(curves.chunks_exact(2)) {
            *v = i16::from_le_bytes([b[0], b[1]]).clamp(0, FULL);
        }
        c.on.copy_from_slice(on);
        c
    }

    pub fn written(&self, raw: &[u8]) -> Vec<u8> {
        let mut b = raw[..AT.min(raw.len())].to_vec();
        b.resize(AT, 0);
        b.extend(self.banks.iter().flatten().flatten().flat_map(|v| v.to_le_bytes()));
        b.extend(self.on);
        b
    }

    /// A curve at a morph from 1 to 8, over 0 to 1.
    pub fn shape(&self, kind: usize, morph: f32) -> [f32; BANDS] {
        let x = (morph - 1.0).clamp(0.0, (BANKS - 1) as f32);
        let (a, t) = (x as usize, x.fract());
        let b = (a + 1).min(BANKS - 1);
        std::array::from_fn(|k| {
            let (a, b) = (f32::from(self.banks[a][kind][k]), f32::from(self.banks[b][kind][k]));
            (a + (b - a) * t) / f32::from(FULL)
        })
    }
}

pub fn default_state() -> Vec<u8> {
    let mut b = VERSION.to_le_bytes().to_vec();
    b.extend(KNOBS.iter().flat_map(|k| k.start.to_le_bytes()));
    Curves::default().written(&b)
}

/// The split between band `k` and the next, in Hz: the bands share 20 Hz to 20 kHz evenly by ear.
pub fn edge(k: usize) -> f32 {
    20.0 * 1000f32.powf((k + 1) as f32 / BANDS as f32)
}

/// One split: a low and a high that together have a flat level.
#[derive(Clone, Copy, Default)]
struct Split {
    low: [Svf; 2],
    high: [Svf; 2],
}

impl Split {
    #[inline]
    fn next(&mut self, x: f32, c: &SvfAt, steep: bool) -> (f32, f32) {
        let (low, band) = self.low[0].next(x, c);
        if !steep {
            // Two second-order halves: the high one turned over.
            return (low, -(x - low - band));
        }
        let (a, b) = self.high[0].next(x, c);
        let high = x - a - b;
        let (a, b) = self.high[1].next(high, c);
        (self.low[1].next(low, c).0, high - a - b)
    }

    /// What the two halves add up to, for the bands that do not go through this split.
    #[inline]
    fn whole(f: &mut Svf, x: f32, c: &SvfAt, steep: bool) -> f32 {
        let (low, band) = f.next(x, c);
        if steep { x - 2.0 * band } else { 2.0 * low + band - x }
    }
}

/// How many splits bands go around in a tree of [`BANDS`].
const AROUND: usize = 34;

/// One side's splits, as a tree: a half goes on through the phase of every split of the other half, so that the bands
/// add up to a flat level.
#[derive(Clone, Copy)]
struct Tree {
    splits: [Split; BANDS - 1],
    around: [Svf; AROUND],
}

impl Default for Tree {
    fn default() -> Tree {
        Tree { splits: Default::default(), around: [Svf::default(); AROUND] }
    }
}

impl Tree {
    /// `x` into the bands `from..to`; `n` counts the phases used.
    fn next(&mut self, x: f32, at: &[SvfAt; BANDS - 1], steep: bool, (from, to): (usize, usize), n: &mut usize, out: &mut [f32; BANDS]) {
        if to - from == 1 {
            out[from] = x;
            return;
        }
        let mid = (from + to) / 2;
        let (mut low, mut high) = self.splits[mid - 1].next(x, &at[mid - 1], steep);
        for k in mid..to - 1 {
            low = Split::whole(&mut self.around[*n], low, &at[k], steep);
            *n += 1;
        }
        for k in from..mid - 1 {
            high = Split::whole(&mut self.around[*n], high, &at[k], steep);
            *n += 1;
        }
        self.next(low, at, steep, (from, mid), n, out);
        self.next(high, at, steep, (mid, to), n, out);
    }
}

#[derive(Clone)]
struct Band {
    lines: [Line; 2],
    length: f32,
    old: f32,
    fade: f32,
    gains: [Glide; 2],
}

pub struct MultibandDelay {
    rate: f32,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    curves: Curves,
    trees: [Tree; 2],
    at: [SvfAt; BANDS - 1],
    masks: Option<Box<Masks>>,
    bands: Vec<Band>,
    /// Each band's delay in frames, and what comes back of it.
    lengths: [f32; BANDS],
    feedback: [f32; BANDS],
    hp: [Svf; 2],
    hp_at: SvfAt,
    level: Pole,
    dry_lines: [Line; 2],
    wet: Glide,
    dry: Glide,
}

/// A band's delay in seconds for its curve's height `c`.
pub fn seconds(v: &[f32; PARAMS], c: f32) -> f32 {
    let scale = v[SCALE] / 100.0;
    if v[HARMONIC] > 0.5 {
        // A loop as long as a period of the note up to two octaves from middle C.
        let note = (c * 2.0 - 1.0) * 24.0 * scale;
        return 1.0 / (261.63 * 2f32.powf(note / 12.0));
    }
    let c = if scale < 0.0 { 1.0 - c } else { c };
    c * scale.abs() * if v[TENTH] > 0.5 { 0.1 } else { 1.0 }
}

impl MultibandDelay {
    pub fn new(rate: u32, v: &[i32], raw: &[u8]) -> MultibandDelay {
        let r = rate as f32;
        let g = Glide::new(rate, 0.0);
        let band = Band { lines: std::array::from_fn(|_| Line::new((1.05 * r) as usize)), length: -1.0, old: 0.0, fade: 0.0, gains: [g; 2] };
        let mut m = MultibandDelay {
            rate: r,
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            curves: Curves::of(raw),
            trees: Default::default(),
            at: [SvfAt::default(); BANDS - 1],
            masks: None,
            bands: vec![band; BANDS],
            lengths: [0.0; BANDS],
            feedback: [0.0; BANDS],
            hp: Default::default(),
            hp_at: SvfAt::default(),
            level: Pole::default(),
            dry_lines: std::array::from_fn(|_| Line::new(SIZE + 2)),
            wet: g,
            dry: g,
        };
        m.derive();
        [&mut m.wet, &mut m.dry].into_iter().for_each(Glide::end);
        m.bands.iter_mut().flat_map(|b| &mut b.gains).for_each(Glide::end);
        m
    }

    fn linear(&self) -> bool {
        self.v[FILTER] > 1.5
    }

    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        let v = self.v;
        let k = if v[FILTER] > 0.5 { std::f32::consts::SQRT_2 } else { 2.0 };
        self.at = std::array::from_fn(|b| SvfAt::new(edge(b), k, self.rate));
        if self.linear() && self.masks.is_none() {
            let mut m = Box::new(Masks::new(BANDS, SIZE));
            // A crossover a tenth of a band wide at either side.
            let below = |k: usize, hz: f32| ((edge(k) / hz.max(1.0)).log2() / 0.125 + 0.5).clamp(0.0, 1.0);
            m.shape(self.rate, |b, hz| {
                let upper = if b == BANDS - 1 { 1.0 } else { below(b, hz) };
                upper - if b == 0 { 0.0 } else { below(b - 1, hz) }
            });
            self.masks = Some(m);
        }
        let [delays, levels, pans] = [DELAY, LEVEL, PAN].map(|k| self.curves.shape(k, v[MORPH]));
        for b in 0..BANDS {
            self.lengths[b] = (seconds(&v, delays[b]) * self.rate).clamp(1.0, 1.04 * self.rate);
            let fall = if v[WEIGHT] > 0.5 { 1.0 / (1.0 + 3.0 * b as f32 / BANDS as f32) } else { 1.0 };
            self.feedback[b] = (v[FEEDBACK] / 100.0 * 0.995).powf(fall);
            // The top is the left.
            let pan = 1.0 - 2.0 * pans[b];
            let level = levels[b];
            self.bands[b].gains[0].set(level * (1.0 - pan).min(1.0));
            self.bands[b].gains[1].set(level * (1.0 + pan).min(1.0));
        }
        self.hp_at = SvfAt::new(v[HIGH_PASS], std::f32::consts::SQRT_2, self.rate);
        self.wet.set(v[WET] / 100.0);
        self.dry.set(v[DRY] / 100.0);
    }
}

impl Planar for MultibandDelay {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_state(&mut self, raw: &[u8]) {
        let curves = Curves::of(raw);
        if curves != self.curves {
            self.curves = curves;
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        let raw = self.curves.written(&[]);
        *self = MultibandDelay::new(rate, &self.ints, &raw);
    }
    fn reset(&mut self) {
        self.set_sample_rate(self.rate as u32);
    }
    fn latency(&self) -> usize {
        if self.linear() { SIZE } else { 0 }
    }
    fn hold(&self) -> f32 {
        let turns = |f: f32| 1.0 + if f > 0.001 { 6.9 / -f.min(0.995).ln() } else { 0.0 };
        1.0 + (0..BANDS).map(|b| self.lengths[b] / self.rate * turns(self.feedback[b])).fold(0.0, f32::max)
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let v = self.v;
        let steep = v[FILTER] > 0.5;
        let slide = settle(v[SMOOTH].max(1.0) / 3000.0, self.rate);
        let window = 0.05 * self.rate;
        let late = self.latency();
        let (up, down) = (settle(0.005, self.rate), settle(0.12, self.rate));
        let mut parts = [[0.0f32; 2]; BANDS];
        for (l, r) in left.iter_mut().zip(right) {
            let input = [*l, *r];
            match &mut self.masks {
                Some(m) if late > 0 => m.next(input, &mut parts),
                _ => {
                    for side in 0..2 {
                        let mut out = [0.0; BANDS];
                        self.trees[side].next(input[side], &self.at, steep, (0, BANDS), &mut 0, &mut out);
                        parts.iter_mut().zip(out).for_each(|(p, x)| p[side] = x);
                    }
                }
            }
            let (mut out, mut past) = ([0.0; 2], [0.0; 2]);
            for (b, band) in self.bands.iter_mut().enumerate() {
                if self.curves.on[b] == 0 {
                    // Off: the band goes by untouched.
                    (past[0], past[1]) = (past[0] + parts[b][0], past[1] + parts[b][1]);
                    continue;
                }
                let to = self.lengths[b];
                if band.length < 0.0 {
                    (band.length, band.old) = (to, to);
                }
                if v[KEEP_PITCH] > 0.5 {
                    if band.fade <= 0.0 && (band.length - to).abs() > 0.5 {
                        (band.old, band.length, band.fade) = (band.length, to, 1.0);
                    }
                    band.fade = (band.fade - 1.0 / window).max(0.0);
                } else {
                    band.length += (to - band.length) * slide;
                    band.fade = 0.0;
                }
                for side in 0..2 {
                    let line = &mut band.lines[side];
                    let mut y = line.read(band.length - 1.0);
                    if band.fade > 0.0 {
                        y += (line.read(band.old - 1.0) - y) * band.fade;
                    }
                    line.write((parts[b][side] + y * self.feedback[b]).clamp(-8.0, 8.0) + 1e-20);
                    out[side] += y * band.gains[side].next();
                }
            }
            if v[HIGH_PASS] > 10.01 {
                for (y, f) in out.iter_mut().zip(&mut self.hp) {
                    let (low, band) = f.next(*y, &self.hp_at);
                    *y -= low + band;
                }
            }
            match v[OUTPUT] as i32 {
                1 => {
                    // 4:1 over -18 dB.
                    let peak = self.level.follow(out[0].abs().max(out[1].abs()), up, down);
                    let g = (peak / 0.126).max(1.0).powf(-0.75);
                    out = out.map(|y| y * g);
                }
                2 => out = out.map(f32::tanh),
                3 => out = out.map(|y| y.clamp(-1.0, 1.0)),
                _ => {}
            }
            let (wet, dry) = (self.wet.next(), self.dry.next());
            for (side, x) in [l, r].into_iter().enumerate() {
                self.dry_lines[side].write(input[side]);
                *x = self.dry_lines[side].back(late) * dry + (out[side] + past[side]) * wet;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(set: &[(usize, i32)], change: impl Fn(&mut Curves)) -> MultibandDelay {
        let mut v = starts(&KNOBS);
        set.iter().for_each(|&(k, x)| v[k] = x);
        let mut c = Curves::default();
        change(&mut c);
        MultibandDelay::new(RATE, &v, &c.written(&default_state()))
    }

    #[test]
    fn undelayed_bands_keep_the_level_of_a_tone() {
        for filter in 0..3 {
            for hz in [60.0, 440.0, 3000.0, 9000.0] {
                let g = db(steady(&mut with(&[(FILTER, filter)], |_| ()), hz, 0.5) / 0.5);
                assert!(g.abs() < 1.5, "{filter} {hz}: {g}");
            }
        }
    }

    #[test]
    fn one_band_is_delayed_and_the_rest_is_not() {
        // The band of 1.2 kHz, 20 * 1000^(9/16) = 974 Hz to 1500 Hz, and two at either side.
        let late = |c: &mut Curves| c.banks[0][DELAY][7..=11].fill(500);
        for filter in [1, 2] {
            let mut p = with(&[(FILTER, filter)], late);
            let wait = p.latency();
            let first = |p: &mut MultibandDelay, hz: f64| {
                let x = sine(hz, 0.5, 48000);
                let (l, _) = run(p, &x, &x);
                l.iter().position(|x| x.abs() > 0.35).unwrap()
            };
            let near = |at: usize, frame: usize| at + 300 > frame && at < frame + 1500;
            assert!(near(first(&mut p, 1200.0), wait + 24000), "{filter}");
            p.reset();
            assert!(near(first(&mut p, 200.0), wait), "{filter}");
        }
    }

    #[test]
    fn morphing_goes_from_the_first_bank_to_the_last() {
        let c = |c: &mut Curves| c.banks[7][LEVEL] = [0; BANDS];
        let at = |m| steady(&mut with(&[(MORPH, m)], c), 440.0, 0.5);
        assert!(at(0) > 0.4 && at(1000) < 1e-3);
        let mut mid = Curves::default();
        mid.banks[1][LEVEL] = [0; BANDS];
        assert_eq!(mid.shape(LEVEL, 1.5), [0.5; BANDS]);
        assert_eq!(Curves::of(&mid.written(&default_state())), mid);
    }

    #[test]
    fn scale_mirrors_and_harmonics_ring() {
        let mut v = values(&KNOBS, &starts(&KNOBS));
        assert_eq!(seconds(&v, 0.25), 0.25);
        v[SCALE] = -50.0;
        assert_eq!(seconds(&v, 0.25), 0.375);
        (v[HARMONIC], v[SCALE]) = (1.0, 100.0);
        assert!((1.0 / seconds(&v, 0.75) - 523.26).abs() < 0.1);
        let mut x = vec![0.0; 48000];
        x[..10].fill(1.0);
        let rings = |w| {
            let mut p = with(&[(HARMONIC, 1), (FEEDBACK, 950), (WEIGHT, w)], |c| c.banks[0][DELAY] = [500; BANDS]);
            run(&mut p, &x, &x).0[24000..].iter().map(|x| x.abs()).fold(0.0, f32::max)
        };
        assert!(rings(1) > 5.0 * rings(0), "{} {}", rings(1), rings(0));
    }

    #[test]
    fn an_off_band_passes_and_the_top_is_left() {
        let mut p = with(&[], |c| {
            c.on = [0; BANDS];
            c.banks[0][LEVEL] = [0; BANDS];
        });
        assert!(steady(&mut p, 440.0, 0.5) > 0.4);
        let x = sine(440.0, 0.5, 9600);
        let (l, r) = run(&mut with(&[], |c| c.banks[0][PAN] = [FULL; BANDS]), &x, &x);
        assert!(level(&l, 440.0) > 0.4 && level(&r, 440.0) < 1e-3);
    }
}
