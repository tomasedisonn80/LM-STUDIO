// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's bass enhancer (Lemon Bass Harmonics): overtones of the lows, so that small speakers seem to play
//! them, with a diffuser, a crossover's two gains and a last low cut.
//!
//! The parts and their controls follow Image-Line's public manual page of Low Lifter; the overtones are Chebyshev
//! polynomials of the levelled lows, which is a textbook way to make each of them at a chosen strength.

use super::blood_overdrive::{Svf, SvfAt};
use super::knob::*;
use super::parts::*;
use super::planar::{Glide, Planar};

pub const PRE_GAIN: usize = 0;
pub const LIMITED: usize = 1;
pub const MULTIBAND: usize = 2;
pub const LOOKAHEAD: usize = 3;
pub const SLOPE: usize = 4;
pub const INVERT: usize = 5;
pub const DEPTH: usize = 6;
pub const DIFFUSION: usize = 7;
pub const LOW_ON: usize = 8;
pub const LOW: usize = 9;
pub const CUTOFF: usize = 10;
pub const HIGH_ON: usize = 11;
pub const HIGH: usize = 12;
pub const LOW_CUT: usize = 13;
pub const MIX: usize = 14;
pub const PARAMS: usize = 15;

pub const KNOBS: [Knob; PARAMS] = [
    knob("pre-gain", "Pre gain", "PRE GAIN", (0, 360), 60, DB),
    switch("limit", "Pre gain limiter", "LIMIT", 1),
    switch("multiband", "Multi-band", "MULTI-BAND", 1),
    switch("lookahead", "Lookahead", "LOOKAHEAD", 0),
    knob("slope", "Harmonics slope", "SLOPE", (-480, 0), -120, DB),
    switch("invert", "Invert polarity", "INVERT", 0),
    percent("depth", "Diffusion depth", "DEPTH", 500),
    percent("diffusion", "Diffusion mix", "MIX", 0),
    switch("low-on", "Low gain on", "LOW", 1),
    knob("low", "Low gain", "LOW GAIN", (-240, 240), 0, DB),
    knob("cutoff", "Crossover cutoff", "CUTOFF", (0, 1000), 460, Unit::Log(30.0, 500.0, "Hz")),
    switch("high-on", "High gain on", "HIGH", 1),
    knob("high", "High gain", "HIGH GAIN", (-240, 240), 0, DB),
    knob("low-cut", "Low cut", "LOW CUT", (0, 1000), 0, Unit::Log(10.0, 300.0, "Hz")),
    percent("mix", "Dry/wet", "DRY/WET", 1000),
];

/// The overtones made, from the second harmonic.
const HARMONICS: usize = 7;
const AHEAD: f32 = 0.002;
const Q: f32 = std::f32::consts::SQRT_2;

/// A fourth-order Linkwitz-Riley split of one channel.
#[derive(Clone, Copy, Default)]
struct Split {
    low: [Svf; 2],
    high: [Svf; 2],
}

impl Split {
    #[inline]
    fn next(&mut self, x: f32, c: &SvfAt) -> (f32, f32) {
        let l = self.low[0].next(x, c).0;
        let l = self.low[1].next(l, c).0;
        let mut h = x;
        for s in &mut self.high {
            let (low, band) = s.next(h, c);
            h -= low + band;
        }
        (l, h)
    }
}

#[derive(Clone, Default)]
struct Channel {
    split: Split,
    bands: [[Svf; 2]; 3],
    levels: [Pole; 3],
    limit: Pole,
    ahead: Line,
    high: Line,
    dry: Line,
    cut: Svf,
    diffuse: [Line; 4],
    dc: Pole,
}

pub struct BassHarmonics {
    rate: f32,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    channels: [Channel; 2],
    cross: SvfAt,
    bands: [SvfAt; 3],
    cut: SvfAt,
    amounts: [f32; HARMONICS],
    mix: Glide,
    low: Glide,
    high: Glide,
}

/// How strong harmonic `n + 2` is for a slope in dB an octave.
pub fn strength(n: usize, slope: f32) -> f32 {
    gain(slope * ((n + 2) as f32).log2())
}

impl BassHarmonics {
    pub fn new(rate: u32, v: &[i32]) -> BassHarmonics {
        let r = rate as f32;
        let mut b = BassHarmonics {
            rate: r,
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            channels: std::array::from_fn(|_| Channel {
                ahead: Line::new((AHEAD * r) as usize + 2),
                high: Line::new((AHEAD * r) as usize + 2),
                dry: Line::new((AHEAD * r) as usize + 2),
                diffuse: std::array::from_fn(|_| Line::new((0.03 * r) as usize)),
                ..Channel::default()
            }),
            cross: SvfAt::default(),
            bands: Default::default(),
            cut: SvfAt::default(),
            amounts: [0.0; HARMONICS],
            mix: Glide::new(rate, 1.0),
            low: Glide::new(rate, 1.0),
            high: Glide::new(rate, 1.0),
        };
        b.derive();
        b.mix.end();
        b.low.end();
        b.high.end();
        b
    }

    fn derive(&mut self) {
        self.v = values(&KNOBS, &self.ints);
        let (v, rate) = (&self.v, self.rate);
        self.cross = SvfAt::new(v[CUTOFF], Q, rate);
        // The sub-bands: an octave each under the cutoff.
        self.bands = std::array::from_fn(|k| SvfAt::new(v[CUTOFF] * [0.25, 0.5, 0.85][k], 1.4, rate));
        self.cut = SvfAt::new(v[LOW_CUT], Q, rate);
        self.amounts = std::array::from_fn(|n| strength(n, v[SLOPE]));
        self.mix.set(v[MIX] / 100.0);
        self.low.set(if v[LOW_ON] > 0.5 { gain(v[LOW]) } else { 1.0 } * if v[INVERT] > 0.5 { -1.0 } else { 1.0 });
        self.high.set(if v[HIGH_ON] > 0.5 { gain(v[HIGH]) } else { 1.0 });
    }

    fn ahead(&self) -> usize {
        if self.v[LOOKAHEAD] > 0.5 { (AHEAD * self.rate) as usize } else { 0 }
    }
}

/// The overtones of a band levelled to about 1, by the polynomials' recurrence.
#[inline]
fn overtones(x: f32, level: f32, amounts: &[f32; HARMONICS]) -> f32 {
    if level < 1e-5 {
        return 0.0;
    }
    let u = (x / level).clamp(-1.0, 1.0);
    let (mut before, mut now, mut sum) = (1.0, u, 0.0);
    for (n, a) in amounts.iter().enumerate() {
        (before, now) = (now, 2.0 * u * now - before);
        // The even ones' constant part goes, whatever the wave.
        sum += a * if n % 4 == 0 { now + 1.0 } else if n % 4 == 2 { now - 1.0 } else { now };
    }
    sum * level
}

impl Planar for BassHarmonics {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = BassHarmonics::new(rate, &self.ints);
    }
    fn reset(&mut self) {
        *self = BassHarmonics::new(self.rate as u32, &self.ints);
    }
    fn latency(&self) -> usize {
        self.ahead()
    }
    fn hold(&self) -> f32 {
        3.0
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        let (ahead, rate) = (self.ahead(), self.rate);
        let v = self.v;
        let pre = gain(v[PRE_GAIN]);
        let (up, down) = (if ahead > 0 { settle(AHEAD / 4.0, rate) } else { 1.0 }, settle(0.08, rate));
        let (rise, fall, still) = (settle(0.002, rate), settle(0.05, rate), pole(12.0, rate));
        for (l, r) in left.iter_mut().zip(right) {
            let (mix, low_gain, high_gain) = (self.mix.next(), self.low.next(), self.high.next());
            for (x, c) in [l, r].into_iter().zip(&mut self.channels) {
                let (low, high) = c.split.next(*x, &self.cross);
                c.dry.write(*x);
                c.high.write(high);
                c.ahead.write(low * pre);
                let mut low = c.ahead.back(0);
                if v[LIMITED] > 0.5 {
                    let peak = c.limit.follow(low.abs().max(1.0), up, down);
                    low = c.ahead.back(ahead) / peak;
                    low = low.clamp(-1.0, 1.0);
                } else {
                    low = c.ahead.back(ahead);
                }
                let mut made = 0.0;
                if v[MULTIBAND] > 0.5 {
                    for k in 0..3 {
                        let b = c.bands[k][0].next(low, &self.bands[k]).1;
                        let level = c.levels[k].follow(b.abs(), rise, fall);
                        made += overtones(b, level, &self.amounts);
                    }
                } else {
                    let level = c.levels[0].follow(low.abs(), rise, fall);
                    made = overtones(low, level, &self.amounts);
                }
                made = c.dc.high(made, still);
                if v[DIFFUSION] > 0.0 {
                    let mut d = made;
                    for (line, ms) in c.diffuse.iter_mut().zip([4.7, 7.9, 11.3, 17.1]) {
                        d = line.all_pass(d, ms / 1000.0 * rate, 0.85 * v[DEPTH] / 100.0);
                    }
                    made += d * v[DIFFUSION] / 100.0;
                }
                let mut y = (low + made) * low_gain + c.high.back(ahead) * high_gain;
                if v[LOW_CUT] > 10.01 {
                    let (l, b) = c.cut.next(y, &self.cut);
                    y -= l + b;
                }
                let dry = c.dry.back(ahead);
                *x = dry + (y - dry) * mix;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(set: &[(usize, i32)]) -> BassHarmonics {
        let mut v = starts(&KNOBS);
        v[MULTIBAND] = 0;
        set.iter().for_each(|&(k, x)| v[k] = x);
        BassHarmonics::new(RATE, &v)
    }

    fn spectrum(p: &mut BassHarmonics, hz: f64) -> [f64; 4] {
        let x = sine(hz, 0.5, 96000);
        let (l, _) = run(p, &x, &x);
        std::array::from_fn(|k| level(&l[48000..], hz * (k + 1) as f64))
    }

    #[test]
    fn a_low_tone_gains_overtones_that_fall_with_the_slope() {
        let flat = spectrum(&mut with(&[(SLOPE, -60)]), 50.0);
        let steep = spectrum(&mut with(&[(SLOPE, -240)]), 50.0);
        assert!(flat[1] > 0.1 && flat[2] > 0.05, "{flat:?}");
        assert!(steep[1] < flat[1] / 5.0 && steep[2] < steep[1], "{steep:?}");
        // The same strength at any level: it follows the sound.
        let many = spectrum(&mut with(&[(SLOPE, -60), (MULTIBAND, 1)]), 50.0);
        assert!(many[1] > 0.05, "{many:?}");
    }

    #[test]
    fn a_high_tone_is_left_alone_and_dry_is_dry() {
        assert!(spectrum(&mut with(&[]), 3000.0)[1] < 0.001);
        assert!((spectrum(&mut with(&[]), 3000.0)[0] - 0.5).abs() < 0.01);
        let x = sine(50.0, 0.5, 4800);
        assert_eq!(run(&mut with(&[(MIX, 0)]), &x, &x).0, x);
        assert_eq!(with(&[(LOOKAHEAD, 1)]).latency(), 96);
    }

    #[test]
    fn the_low_cut_takes_the_fundamental_and_leaves_the_overtones() {
        let cut = KNOBS[LOW_CUT].parse("200 Hz").unwrap();
        let s = spectrum(&mut with(&[(SLOPE, -60), (LOW_CUT, cut)]), 50.0);
        assert!(s[0] < 0.1 && s[3] > s[0], "{s:?}");
    }
}
