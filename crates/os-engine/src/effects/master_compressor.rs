// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's mastering compressor (Lemon Master Compressor): eleven kinds of compression, three places to listen, stereo or
//! mid and side, automatic threshold and gain.
//!
//! The controls, the 6 dB knee, the limits and what each kind is like follow Image-Line's public manual page of
//! Pressure. The curves and times behind them are Lemon Studio's own.

use super::knob::{choice, gain, knob, percent, switch, Knob, Unit, DB, PERCENT};
use super::oversample::Oversampler;
use super::parts::*;
use super::planar::{Glide, Planar};

pub const DETECTOR: usize = 0;
pub const ALGORITHM: usize = 1;
pub const HP: usize = 2;
pub const LP: usize = 3;
pub const ATTACK: usize = 4;
pub const RELEASE: usize = 5;
pub const RELEASE_MODE: usize = 6;
pub const THRESHOLD: usize = 7;
pub const AUTO_THRESHOLD: usize = 8;
pub const THRESHOLD_TRIM: usize = 9;
pub const RATIO: usize = 10;
pub const CHANNELS: usize = 11;
pub const LINK: usize = 12;
pub const MS_BALANCE: usize = 13;
pub const MIX: usize = 14;
pub const GAIN: usize = 15;
pub const AUTO_GAIN: usize = 16;
pub const GAIN_TRIM: usize = 17;
pub const DC: usize = 18;
pub const DELTA: usize = 19;
pub const OVERSAMPLING: usize = 20;
pub const ENABLED: usize = 21;
pub const PARAMS: usize = 22;

pub const ALGORITHMS: [&str; 11] =
    ["Neutral", "OTA", "Transistor", "Diode", "State Saturation", "Asymmetric", "Bumpy", "Catch Up", "Hyper-Ratio", "Crest", "Upward"];
const OTA: usize = 1;
const TRANSISTOR: usize = 2;
const DIODE: usize = 3;
const STATE: usize = 4;
const ASYMMETRIC: usize = 5;
const BUMPY: usize = 6;
const CATCH_UP: usize = 7;
const HYPER: usize = 8;
const CREST: usize = 9;
const UPWARD: usize = 10;
const TRIMS: [&str; 3] = ["-6 dB", "0 dB", "+6 dB"];

pub const KNOBS: [Knob; PARAMS] = [
    choice("detector", "Detector", "DETECTOR", &["Feedforward", "Feedback", "Sidechain"], 0),
    choice("algorithm", "Algorithm", "ALGORITHM", &ALGORITHMS, 0),
    knob("sidechain-hp", "Sidechain high-pass", "HP", (0, 1000), 0, Unit::Curve(high_pass, "Hz")),
    knob("sidechain-lp", "Sidechain low-pass", "LP", (0, 1000), 1000, Unit::Log(20.0, 20000.0, "Hz")),
    percent("attack", "Attack", "ATTACK", 400),
    percent("release", "Release", "RELEASE", 400),
    choice("release-mode", "Release mode", "RECOVERY", &["Piecewise", "Continuous"], 1),
    knob("threshold", "Threshold", "THRES", (-600, 0), -180, DB),
    switch("auto-threshold", "Auto threshold", "AUTO", 0),
    choice("threshold-trim", "Auto threshold trim", "TRIM", &TRIMS, 1),
    knob("ratio", "Ratio", "RATIO", (0, 1000), 300, Unit::Log(1.0, 20.0, ": 1")),
    choice("channels", "Channels", "CHANNELS", &["Stereo", "Mid-side"], 0),
    percent("link", "Link", "LINK", 1000),
    knob("ms-balance", "Mid-side balance", "M-S", (-1000, 1000), 0, PERCENT),
    percent("mix", "Dry/wet", "DRY/WET", 1000),
    knob("gain", "Gain", "GAIN", (-240, 240), 0, DB),
    switch("auto-gain", "Auto gain", "AUTO", 0),
    choice("gain-trim", "Auto gain trim", "TRIM", &TRIMS, 1),
    switch("dc", "DC filter", "DC", 0),
    switch("delta", "Delta", "DELTA", 0),
    switch("oversampling", "Oversampling", "OVERSAMPLE", 0),
    switch("enabled", "Enabled", "ENABLED", 1),
];

/// The settings in their units.
pub fn values(v: &[i32]) -> [f32; PARAMS] {
    super::knob::values(&KNOBS, v)
}

fn high_pass(x: f64) -> f64 {
    if x == 0.0 { 0.0 } else { 20.0 * 1000f64.powf(x) }
}

/// The reduction in dB (negative: a boost) for a level so far over the threshold, before any timing.
pub fn reduction(algorithm: usize, over: f32, ratio: f32) -> f32 {
    let slope = 1.0 - 1.0 / ratio;
    if algorithm == UPWARD {
        return -(knee(-over) * slope).min(12.0);
    }
    let o = knee(over);
    match algorithm {
        TRANSISTOR => o * slope * (0.85 + 0.3 * (o / 12.0).tanh()),
        DIODE => (o * slope * (1.0 + o / 30.0)).min(o * 1.2),
        STATE => 30.0 * (o * slope * 1.25 / 30.0).tanh(),
        BUMPY => o * slope - 3.0 * (-(over / 6.0) * (over / 6.0)).exp(),
        HYPER => o * (0.35 + 0.65 * slope) * (1.0 + o / 18.0).min(2.0),
        _ => o * slope,
    }
}

/// How far over the threshold counts, with the 6 dB knee.
fn knee(over: f32) -> f32 {
    if over <= -3.0 {
        0.0
    } else if over < 3.0 {
        (over + 3.0) * (over + 3.0) / 12.0
    } else {
        over
    }
}

/// One detector and its gain.
#[derive(Clone, Copy, Default)]
struct Side {
    /// The level in dB as the compressor tracks it, above silence.
    level: f32,
    /// The reduction, and how lively the sound has just been.
    gr: f32,
    lively: f32,
    square: f32,
    peak: f32,
}

/// The least level that is tracked.
const FLOOR: f32 = -90.0;

pub struct MasterCompressor {
    rate: f32,
    ints: [i32; PARAMS],
    v: [f32; PARAMS],
    sides: [Side; 2],
    last: [f32; 2],
    filters: [[Pole; 2]; 2],
    dc: [Pole; 2],
    over: [Oversampler; 4],
    gains: [f32; 2],
    /// Running mean squares: the detector's, the input's and the compressed signal's.
    mean: [f32; 3],
    mix: Glide,
    gain: Glide,
    meters: [f32; 8],
}

impl MasterCompressor {
    pub fn new(rate: u32, v: &[i32]) -> MasterCompressor {
        let mut p = MasterCompressor {
            rate: rate as f32,
            ints: std::array::from_fn(|k| v[k]),
            v: [0.0; PARAMS],
            sides: Default::default(),
            last: [0.0; 2],
            filters: Default::default(),
            dc: Default::default(),
            over: Default::default(),
            gains: [1.0; 2],
            mean: [0.0; 3],
            mix: Glide::new(rate, 1.0),
            gain: Glide::new(rate, 1.0),
            meters: [0.0; 8],
        };
        p.derive();
        p.reset();
        p
    }

    fn derive(&mut self) {
        self.v = values(&self.ints);
        self.mix.set(self.v[MIX] / 100.0);
    }

    /// The threshold in force.
    fn threshold(&self) -> f32 {
        if self.v[AUTO_THRESHOLD] < 0.5 {
            return self.v[THRESHOLD];
        }
        (10.0 * self.mean[0].max(1e-9).log10() + 6.0 * (self.v[THRESHOLD_TRIM] - 1.0)).clamp(-60.0, 0.0)
    }

    fn auto_gain(&self) -> f32 {
        if self.v[AUTO_GAIN] < 0.5 {
            return self.v[GAIN];
        }
        (10.0 * ((self.mean[1] + 1e-9) / (self.mean[2] + 1e-9)).log10() + 6.0 * (self.v[GAIN_TRIM] - 1.0)).clamp(-24.0, 24.0)
    }

    /// The reduction of a side for its detector's sample.
    #[inline]
    fn follow(&mut self, k: usize, x: f32, threshold: f32) -> f32 {
        let (v, rate) = (&self.v, self.rate);
        let algorithm = v[ALGORITHM] as usize;
        let s = &mut self.sides[k];
        let x = if algorithm == ASYMMETRIC && x < 0.0 { 0.5 * x } else { x };
        // Peaks held as long as a low note's wave, so that the level does not follow the wave itself.
        s.peak = x.abs().max(s.peak * (1.0 - 1.0 / (0.012 * rate)));
        s.square += (x * x - s.square) * settle(0.1, rate);
        let level = decibels(s.peak).max(FLOOR);
        let rise = level - s.level;
        // From 0.05 ms to 60 ms; faster for a sudden rise.
        let attack = 0.00005 * 1200f32.powf(v[ATTACK] / 100.0);
        // From 15 ms to 2.5 s.
        let release = 0.015 * 170f32.powf(v[RELEASE] / 100.0);
        let up = if algorithm == UPWARD { release } else { attack };
        let down = if algorithm == UPWARD { attack } else { release };
        if rise > 0.0 {
            let quicker = 1.0 + (rise - 3.0).max(0.0) / 6.0;
            let quicker = if algorithm == OTA { 0.6 * quicker.min(1.5) } else { quicker };
            s.level += rise * settle(up / quicker, rate);
            s.lively = s.lively.max((rise / 12.0).min(1.0));
        } else {
            s.lively *= 1.0 - 1.0 / (0.15 * rate);
            let depth = s.gr.abs();
            let time = match algorithm {
                // The same time from any depth: the deeper, the more dB a second.
                CATCH_UP => down / (1.0 + depth / 4.0),
                CREST => {
                    let crest = s.peak * s.peak / (s.square + 1e-9);
                    down * 4.0 / crest.clamp(1.0, 40.0)
                }
                STATE => 0.5 * down,
                _ if v[RELEASE_MODE] < 0.5 => if depth > 6.0 { 0.4 * down } else { down },
                _ => down / (1.0 + depth / 8.0),
            };
            s.level += rise * settle(time / (1.0 + 2.0 * s.lively), rate);
        }
        s.gr = reduction(algorithm, s.level - threshold, v[RATIO]);
        s.gr
    }

    #[inline]
    fn frame(&mut self, l: &mut f32, r: &mut f32, key: Option<[f32; 2]>) {
        let rate = self.rate;
        let (listen, algorithm, ms) = (self.v[DETECTOR] as usize, self.v[ALGORITHM] as usize, self.v[CHANNELS] > 0.5);
        let mut x = [*l, *r];
        if self.v[DC] > 0.5 {
            let k = pole(1.0, rate);
            x = std::array::from_fn(|c| self.dc[c].high(x[c], k));
        }
        let to = |x: [f32; 2]| if ms { [0.5 * (x[0] + x[1]), 0.5 * (x[0] - x[1])] } else { x };
        let from = |x: [f32; 2]| if ms { [x[0] + x[1], x[0] - x[1]] } else { x };
        let mut heard = match listen {
            0 => x,
            1 => self.last,
            _ => {
                let key = key.unwrap_or_default();
                let (low, high) = (pole(self.v[LP], rate), pole(self.v[HP], rate));
                std::array::from_fn(|c| {
                    let y = if self.v[LP] >= 19999.0 { key[c] } else { self.filters[c][0].low(key[c], low) };
                    if self.v[HP] == 0.0 { y } else { self.filters[c][1].high(y, high) }
                })
            }
        };
        let slow = settle(1.5, rate);
        self.mean[0] += (0.5 * (heard[0] * heard[0] + heard[1] * heard[1]) - self.mean[0]) * slow;
        heard = to(heard);
        if !ms {
            let link = self.v[LINK] / 100.0;
            let top = heard[0].abs().max(heard[1].abs());
            heard = std::array::from_fn(|c| heard[c] + (top.copysign(heard[c]) - heard[c]) * link);
        }
        let threshold = self.threshold();
        let balance = self.v[MS_BALANCE] / 100.0;
        let mut gr = [self.follow(0, heard[0], threshold), self.follow(1, heard[1], threshold)];
        if ms {
            gr = [gr[0] * (1.0 - balance.max(0.0)), gr[1] * (1.0 + balance.min(0.0))];
        }
        let g = gr.map(|g| gain(-g));
        let split = to(x);
        let doubled = self.v[OVERSAMPLING] > 0.5 || (OTA..=STATE).contains(&algorithm);
        let (wet, dry) = if doubled {
            let wet = std::array::from_fn(|c| {
                let (from, mut n) = (self.gains[c], 0.0);
                self.over[c].next(split[c], 1, &mut |x| {
                    n += 0.5;
                    x * (from + (g[c] - from) * n)
                })
            });
            (from(wet), std::array::from_fn(|c| self.over[2 + c].next(x[c], 1, &mut |x| x)))
        } else {
            (from([split[0] * g[0], split[1] * g[1]]), x)
        };
        self.gains = g;
        self.last = wet;
        self.mean[1] += (0.5 * (dry[0] * dry[0] + dry[1] * dry[1]) - self.mean[1]) * slow;
        self.mean[2] += (0.5 * (wet[0] * wet[0] + wet[1] * wet[1]) - self.mean[2]) * slow;
        self.gain.set(gain(self.auto_gain()));
        let (up, mix) = (self.gain.next(), self.mix.next());
        let on = self.v[ENABLED] > 0.5;
        let delta = self.v[DELTA] > 0.5;
        let out: [f32; 2] = std::array::from_fn(|c| {
            if !on {
                return dry[c];
            }
            let y = dry[c] + (wet[c] * up - dry[c]) * mix;
            if delta { dry[c] - y } else { y }
        });
        let m = &mut self.meters;
        let fall = 1.0 - 1.0 / (0.3 * rate);
        m[0] = gr[0].max(gr[1]);
        m[1] = (m[1] * fall).max(dry[0].abs().max(dry[1].abs()));
        m[2] = (m[2] * fall).max(out[0].abs());
        m[3] = (m[3] * fall).max(out[1].abs());
        m[4] = (m[4] * fall).max(wet[0].abs().max(wet[1].abs()));
        (*l, *r) = (out[0], out[1]);
    }
}

impl Planar for MasterCompressor {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.ints {
            self.ints.copy_from_slice(&v[..PARAMS]);
            self.derive();
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        *self = MasterCompressor::new(rate, &self.ints);
    }
    fn reset(&mut self) {
        self.sides = [Side { level: FLOOR, ..Side::default() }; 2];
        (self.last, self.filters, self.dc, self.over, self.gains) = ([0.0; 2], Default::default(), Default::default(), Default::default(), [1.0; 2]);
        // The automatic threshold starts from -18 dB (manual).
        self.mean = [10f32.powf(-1.8); 3];
        self.mix.end();
        self.gain.set(gain(self.auto_gain()));
        self.gain.end();
    }
    fn hold(&self) -> f32 {
        5.0
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            self.frame(l, r, None);
        }
    }
    fn process_key(&mut self, left: &mut [f32], right: &mut [f32], key_l: &[f32], key_r: &[f32]) {
        for ((l, r), (a, b)) in left.iter_mut().zip(right).zip(key_l.iter().zip(key_r)) {
            self.frame(l, r, Some([*a, *b]));
        }
    }
    /// Reduction, input, outputs, threshold, automatic gain and the change of the crest factor.
    fn show(&self, values: &mut [f32]) {
        let crest = |peak: f32, mean: f32| 20.0 * peak.max(1e-6).log10() - 10.0 * mean.max(1e-9).log10();
        let change = if self.meters[1] > 1e-4 { crest(self.meters[4], self.mean[2]) - crest(self.meters[1], self.mean[1]) } else { 0.0 };
        values[..4].copy_from_slice(&self.meters[..4]);
        values[4..7].copy_from_slice(&[self.threshold(), self.auto_gain(), change]);
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::super::knob::starts;
    use super::*;

    fn with(set: &[(usize, i32)]) -> MasterCompressor {
        let mut v = starts(&KNOBS);
        set.iter().for_each(|&(k, x)| v[k] = x);
        MasterCompressor::new(RATE, &v)
    }

    #[test]
    fn neutral_holds_a_tone_to_the_ratio_past_the_knee() {
        assert_eq!(reduction(0, -3.0, 4.0), 0.0);
        assert!((reduction(0, 12.0, 4.0) - 9.0).abs() < 1e-5);
        let ratio = KNOBS[RATIO].parse("4").unwrap();
        let out = |amp: f32| db(steady(&mut with(&[(THRESHOLD, -300), (RATIO, ratio)]), 1000.0, gain(amp)));
        assert!((out(-10.0) - out(-14.0) - 1.0).abs() < 0.15, "{} {}", out(-10.0), out(-14.0));
        assert!((out(-40.0) + 40.0).abs() < 0.05);
    }

    #[test]
    fn every_kind_does_what_it_says() {
        assert!(reduction(UPWARD, -40.0, 20.0) == -12.0 && reduction(UPWARD, 6.0, 20.0) == 0.0);
        assert!(reduction(BUMPY, 0.0, 1.0) < -2.0);
        assert!(reduction(HYPER, 12.0, 1.0) > 4.0);
        for a in 0..ALGORITHMS.len() as i32 {
            for d in 0..2 {
                let mut p = with(&[(ALGORITHM, a), (DETECTOR, d), (THRESHOLD, -300), (RATIO, 1000), (ATTACK, 0)]);
                let y = steady(&mut p, 200.0, 0.9);
                assert!(y.is_finite() && y < 1.3 && (a == UPWARD as i32 || y < 0.8), "{a} {d} {y}");
            }
        }
    }

    #[test]
    fn automatic_gain_brings_the_level_back_and_dry_is_dry() {
        let hot = [(THRESHOLD, -250), (RATIO, 700), (AUTO_GAIN, 1)];
        let x = sine(500.0, 0.5, 480_000);
        let (l, _) = run(&mut with(&hot), &x, &x);
        assert!((db(level(&l[400_000..], 500.0)) - db(0.5)).abs() < 0.5);
        let (l, _) = run(&mut with(&[(THRESHOLD, -400), (MIX, 0)]), &x[..4800], &x[..4800]);
        assert_eq!(l, x[..4800]);
    }

    #[test]
    fn mid_side_balance_leaves_the_side_alone() {
        let mut p = with(&[(THRESHOLD, -400), (RATIO, 1000), (CHANNELS, 1), (MS_BALANCE, -1000)]);
        let (a, b) = (sine(500.0, 0.4, 48000), sine(900.0, 0.2, 48000));
        let (l, r): (Vec<f32>, Vec<f32>) = a.iter().zip(&b).map(|(m, s)| (m + s, m - s)).unzip();
        let (l, r) = run(&mut p, &l, &r);
        let side: Vec<f32> = l.iter().zip(&r).map(|(l, r)| 0.5 * (l - r)).collect();
        let mid: Vec<f32> = l.iter().zip(&r).map(|(l, r)| 0.5 * (l + r)).collect();
        assert!((level(&side[24000..], 900.0) - 0.2).abs() < 0.002);
        assert!(level(&mid[24000..], 500.0) < 0.1);
    }

    #[test]
    fn the_sidechain_hears_only_its_input() {
        let mut p = with(&[(DETECTOR, 2), (THRESHOLD, -400), (RATIO, 1000), (ATTACK, 0)]);
        let x = sine(500.0, 0.5, 9600);
        let (l, _) = run(&mut p, &x, &x);
        assert!((level(&l[4800..], 500.0) - 0.5).abs() < 0.01);
        let (mut l, mut r) = (x.clone(), x.clone());
        p.process_key(&mut l, &mut r, &x, &x);
        assert!(level(&l[4800..], 500.0) < 0.1);
    }
}
