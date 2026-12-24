// Copyright (C) 2026 OpenAI
// SPDX-License-Identifier: GPL-3.0-or-later
// This file is part of Lemon Studio: https://github.com/ItsAlphaNeon/Lemon-Studio

//! Lemon Studio's three-band compressor (Lemon Multiband Compressor), configured from a Fruity Multiband Compressor
//! saved state.
//!
//! From the public manual: three bands with their own cutoffs, 24 dB per octave Butterworth or linear-phase filters,
//! thresholds down to -60 dB, ratios to infinity, gains from silence to 17 dB, an optional limiter at 0 dB, a band's
//! three states. The gain knob's law between its ends is Lemon Studio's choice.

use super::compressor::{reduction, step, Ceiling, Peaks};
use super::convolve::{Convolver, Fading, Kernel};
use super::planar::{at, Glide, Planar};
use std::f64::consts::{FRAC_1_SQRT_2, PI, TAU};
use std::sync::Arc;

/// The settings in the state's order, after its version.
pub const PARAMS: usize = 28;
pub const GAIN: usize = 0;
pub const LIMITER: usize = 1;
pub const FILTER: usize = 2;
pub const HIGH: usize = 3;
pub const MID: usize = 11;
pub const LOW: usize = 20;
/// A band's settings from its first: the state, the cutoff, then these. The middle band has a second cutoff before
/// them, the upper one.
pub const STATE: usize = 0;
pub const CUTOFF: usize = 1;
pub const MID_UPPER: usize = MID + 2;
pub const B_GAIN: usize = 0;
pub const B_THRESHOLD: usize = 1;
pub const B_RATIO: usize = 2;
pub const B_ATTACK: usize = 3;
pub const B_RELEASE: usize = 4;
pub const B_KNEE: usize = 5;
/// The bands low, middle, high: their first setting, and the first of their compressor.
pub const BANDS: [(usize, usize); 3] = [(LOW, LOW + 2), (MID, MID + 3), (HIGH, HIGH + 2)];
/// The version the state starts with, and the two ints after the settings (one unknown, the display's speed).
pub const VERSION: i32 = 1;

pub const FULL: i32 = 65536;
pub const UNITY: i32 = 32768;
pub const STATES: [&str; 3] = ["Active", "Muted", "Bypass"];
pub const FILTERS: [&str; 2] = ["IIR", "FIR"];

pub const fn range(k: usize) -> (i32, i32) {
    match k {
        LIMITER | FILTER => (0, 1),
        HIGH | MID | LOW => (0, 2),
        4 | 12 | 13 | 21 => (20, 20000),
        8 | 17 | 25 => (1, 1000),
        9 | 18 | 26 => (100, 10000),
        _ => (0, FULL),
    }
}

/// Every band at 0 dB with a ratio of 1:1, crossing at 200 Hz and 3 kHz.
pub const DEFAULTS: [i32; PARAMS] = [
    UNITY, 1, 0,
    0, 3000, UNITY, FULL, 0, 100, 2000, UNITY,
    0, 200, 3000, UNITY, FULL, 0, 100, 2000, UNITY,
    0, 200, UNITY, FULL, 0, 100, 2000, UNITY,
];

/// The gain knobs: silence at 0, 0 dB in the middle, 17 dB at the end.
pub fn gain(v: i32) -> f32 {
    if v == UNITY {
        return 1.0;
    }
    7.0795 * (v as f32 / FULL as f32).powf(2.8237)
}

pub fn threshold_db(v: i32) -> f32 {
    v as f32 / FULL as f32 * 60.0 - 60.0
}

/// The knee's width in dB: none at 100 %.
pub fn knee_db(v: i32) -> f32 {
    24.0 * (1.0 - v as f32 / FULL as f32)
}

/// A second-order section, direct form II transposed.
#[derive(Clone, Copy, Default)]
struct Section {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Low,
    High,
    /// What a low-pass and a high-pass of the fourth order add up to.
    All,
}

impl Section {
    fn aim(&mut self, kind: Kind, hz: f64, rate: f64) {
        let w = TAU * (hz / rate).min(0.49);
        let (s, c) = w.sin_cos();
        let alpha = s * FRAC_1_SQRT_2;
        let a0 = 1.0 + alpha;
        self.a = [-2.0 * c / a0, (1.0 - alpha) / a0];
        self.b = match kind {
            Kind::Low => [(1.0 - c) / 2.0 / a0, (1.0 - c) / a0, (1.0 - c) / 2.0 / a0],
            Kind::High => [(1.0 + c) / 2.0 / a0, -(1.0 + c) / a0, (1.0 + c) / 2.0 / a0],
            Kind::All => [self.a[1], self.a[0], 1.0],
        };
    }
    #[inline]
    fn next(&mut self, c: usize, x: f64) -> f64 {
        let z = &mut self.z[c];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1] + 1e-25;
        z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// The filters of the three bands. A band's are the splits of a chain, so that bands that meet add up to the input
/// (with its phase turned).
struct Split {
    low: [Section; 3],
    mid: [Section; 4],
    high: [Section; 4],
}

impl Split {
    fn new(v: &[i32; PARAMS], rate: f64) -> Split {
        let hz = |k| f64::from(at(v, k, range(k)));
        let (low, lower, upper, high) = (hz(LOW + CUTOFF), hz(MID + CUTOFF), hz(MID_UPPER), hz(HIGH + CUTOFF));
        let mut s = Split { low: Default::default(), mid: Default::default(), high: Default::default() };
        s.low[0].aim(Kind::Low, low, rate);
        s.low[1] = s.low[0];
        s.low[2].aim(Kind::All, high, rate);
        s.mid[0].aim(Kind::High, lower, rate);
        s.mid[1] = s.mid[0];
        s.mid[2].aim(Kind::Low, upper, rate);
        s.mid[3] = s.mid[2];
        s.high[0].aim(Kind::High, high, rate);
        s.high[1] = s.high[0];
        s.high[2].aim(Kind::High, lower.min(high), rate);
        s.high[3] = s.high[2];
        s
    }
    /// The new coefficients on the old states.
    fn keep(&mut self, old: &Split) {
        let news = self.low.iter_mut().chain(&mut self.mid).chain(&mut self.high);
        for (n, o) in news.zip(old.low.iter().chain(&old.mid).chain(&old.high)) {
            n.z = o.z;
        }
    }
    #[inline]
    fn next(&mut self, c: usize, x: f32) -> [f32; 3] {
        let run = |s: &mut [Section]| s.iter_mut().fold(f64::from(x), |x, s| s.next(c, x)) as f32;
        [run(&mut self.low), run(&mut self.mid), run(&mut self.high)]
    }
}

/// The linear-phase filters' length and delay.
const TAPS: usize = 4095;
const DELAY: usize = TAPS / 2;

/// The part of the spectrum from `lo` to `hi` (a share of the rate each) as a windowed sinc.
fn linear(lo: f64, hi: f64) -> Vec<f32> {
    (0..TAPS).map(|i| {
        let n = i as f64 - DELAY as f64;
        let low = |f: f64| if n == 0.0 { 2.0 * f } else { (TAU * f * n).sin() / (PI * n) };
        let w = TAU * (i as f64 + 0.5) / TAPS as f64;
        let window = 0.42 - 0.5 * w.cos() + 0.08 * (2.0 * w).cos();
        // From nothing up, or down from everything: exact at the ends.
        let h = if hi >= 0.5 { f64::from(u8::from(n == 0.0)) } else { low(hi) } - if lo <= 0.0 { 0.0 } else { low(lo) };
        (h * window) as f32
    }).collect()
}

struct BandState {
    peaks: Peaks,
    gr: f32,
    gain: Glide,
    on: Glide,
}

pub struct Multiband {
    rate: u32,
    v: [i32; PARAMS],
    split: Split,
    fir: Option<[Fading; 3]>,
    bands: [BandState; 3],
    /// Threshold, slope, knee, attack, release.
    comp: [[f32; 5]; 3],
    gain: Glide,
    ceiling: Ceiling,
    parts: [[Vec<f32>; 2]; 3],
}

impl Multiband {
    pub fn new(rate: u32, v: &[i32]) -> Multiband {
        let v: [i32; PARAMS] = std::array::from_fn(|k| v[k]);
        let g = Glide::new(rate, 1.0);
        let mut m = Multiband {
            rate,
            split: Split::new(&v, f64::from(rate)),
            v,
            fir: None,
            bands: std::array::from_fn(|_| BandState { peaks: Peaks::default(), gr: 0.0, gain: g, on: g }),
            comp: Default::default(),
            gain: g,
            ceiling: Ceiling::new(),
            parts: Default::default(),
        };
        m.derive(true);
        m.reset();
        m
    }

    fn derive(&mut self, cutoffs: bool) {
        let v: [i32; PARAMS] = std::array::from_fn(|k| at(&self.v, k, range(k)));
        let rate = self.rate as f32;
        for (b, (first, comp)) in BANDS.into_iter().enumerate() {
            let c = |k: usize| v[comp + k];
            self.comp[b] = [
                threshold_db(c(B_THRESHOLD)),
                if v[first + STATE] == 0 { c(B_RATIO) as f32 / FULL as f32 } else { 0.0 },
                knee_db(c(B_KNEE)),
                step(c(B_ATTACK) as f32 / 10_000.0, rate),
                step(c(B_RELEASE) as f32 / 10_000.0, rate),
            ];
            self.bands[b].gain.set(gain(c(B_GAIN)));
            self.bands[b].on.set(if v[first + STATE] == 1 { 0.0 } else { 1.0 });
        }
        self.gain.set(gain(v[GAIN]));
        if cutoffs {
            let mut split = Split::new(&v, f64::from(self.rate));
            split.keep(&self.split);
            self.split = split;
        }
        if v[FILTER] == 0 {
            self.fir = None;
        } else if cutoffs || self.fir.is_none() {
            let hz = |k: usize| f64::from(v[k]) / f64::from(self.rate);
            let edges = [(0.0, hz(LOW + CUTOFF)), (hz(MID + CUTOFF), hz(MID_UPPER)), (hz(HIGH + CUTOFF), 0.5)];
            let rate = self.rate;
            let fir = self.fir.get_or_insert_with(|| std::array::from_fn(|_| Fading::new(rate)));
            for (f, (lo, hi)) in fir.iter_mut().zip(edges) {
                // Cutoffs the wrong way round leave nothing between them.
                let h = linear(lo, hi.max(lo));
                f.put(Convolver::new(Arc::new(Kernel::new(&h, &h))));
            }
        }
    }
}

impl Planar for Multiband {
    fn set(&mut self, v: &[i32]) {
        if v[..PARAMS] != self.v {
            let cut = [LOW + CUTOFF, MID + CUTOFF, MID_UPPER, HIGH + CUTOFF].iter().any(|&k| v[k] != self.v[k]);
            self.v.copy_from_slice(&v[..PARAMS]);
            self.derive(cut);
        }
    }
    fn set_sample_rate(&mut self, rate: u32) {
        if rate != self.rate {
            *self = Multiband::new(rate, &self.v);
        }
        self.reset();
    }
    fn reset(&mut self) {
        self.split = Split::new(&self.v, f64::from(self.rate));
        for f in self.fir.iter_mut().flatten() {
            f.reset();
        }
        for b in &mut self.bands {
            (b.peaks, b.gr) = (Peaks::default(), 0.0);
            b.gain.end();
            b.on.end();
        }
        self.gain.end();
        self.ceiling = Ceiling::new();
    }
    fn latency(&self) -> usize {
        if self.fir.is_some() { DELAY } else { 0 }
    }
    fn hold(&self) -> f32 {
        2.0
    }
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for p in self.parts.iter_mut().flatten() {
            p.clear();
        }
        if let Some(fir) = &mut self.fir {
            for (f, [l, r]) in fir.iter_mut().zip(&mut self.parts) {
                l.extend_from_slice(left);
                r.extend_from_slice(right);
                f.process(l, r);
            }
        } else {
            for (c, x) in [&*left, &*right].into_iter().enumerate() {
                for &x in x {
                    for (p, y) in self.parts.iter_mut().zip(self.split.next(c, x)) {
                        p[c].push(y);
                    }
                }
            }
        }
        let rate = self.rate as f32;
        let (hold, fall) = ((0.01 * rate) as u32, (-1.0 / (0.005 * rate)).exp());
        for (i, (l, r)) in left.iter_mut().zip(&mut *right).enumerate() {
            (*l, *r) = (0.0, 0.0);
            for ((b, [pl, pr]), [threshold, slope, knee, attack, release]) in self.bands.iter_mut().zip(&self.parts).zip(self.comp) {
                let (x, y) = (pl[i], pr[i]);
                let level = b.peaks.next(x.abs().max(y.abs()), hold, fall);
                let target = if level > 1e-6 && slope > 0.0 { reduction(20.0 * level.log10() - threshold, slope, knee, false) } else { 0.0 };
                b.gr += (target - b.gr) * if target > b.gr { attack } else { release };
                let g = b.gain.next() * b.on.next() * if b.gr == 0.0 { 1.0 } else { 10f32.powf(-b.gr / 20.0) };
                *l += x * g;
                *r += y * g;
            }
            let g = self.gain.next();
            (*l, *r) = (*l * g, *r * g);
        }
        if self.v[LIMITER] != 0 {
            let release = step(0.05, rate);
            for (l, r) in left.iter_mut().zip(right) {
                self.ceiling.next(l, r, release);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::planar::testing::*;
    use super::*;

    fn with(change: &[(usize, i32)]) -> [i32; PARAMS] {
        let mut v = DEFAULTS;
        for &(k, x) in change {
            v[k] = x;
        }
        v
    }

    #[test]
    fn bands_that_meet_add_up_to_the_input_with_both_filters() {
        for filter in [0, 1] {
            for hz in [50.0, 200.0, 800.0, 3000.0, 10000.0] {
                let mut m = Multiband::new(RATE, &with(&[(FILTER, filter)]));
                let got = db(steady(&mut m, hz, 0.1)) + 20.0;
                assert!(got.abs() < 0.05, "filter {filter} at {hz}: {got} dB");
            }
        }
        // The linear-phase filters only delay.
        let mut m = Multiband::new(RATE, &with(&[(FILTER, 1), (LIMITER, 0)]));
        assert_eq!(m.latency(), DELAY);
        let mut x = vec![0.0; 9000];
        x[100] = 0.5;
        let (l, _) = run(&mut m, &x, &x);
        for (i, v) in l.iter().enumerate() {
            assert!((v - if i == 100 + DELAY { 0.5 } else { 0.0 }).abs() < 1e-3, "{i}: {v}");
        }
    }

    #[test]
    fn a_band_is_muted_or_compressed_alone_and_a_gap_between_bands_is_silent() {
        let at = |v: &[i32; PARAMS], hz| db(steady(&mut Multiband::new(RATE, v), hz, 0.5)) - db(0.5);
        let muted = with(&[(MID + STATE, 1)]);
        assert!(at(&muted, 800.0) < -20.0 && at(&muted, 40.0).abs() < 0.3);
        // -30 dB threshold, infinite ratio, hard knee: 24 dB off a tone at -6 dB.
        let (_, c) = BANDS[0];
        let low = [(c + B_THRESHOLD, FULL / 2), (c + B_RATIO, FULL), (c + B_KNEE, FULL)];
        let v = with(&low);
        // The middle band adds a little of its own at 60 Hz.
        assert!((at(&v, 60.0) + 24.0).abs() < 1.5, "{}", at(&v, 60.0));
        assert!(at(&v, 8000.0).abs() < 0.1);
        let mut bypass = v;
        bypass[LOW + STATE] = 2;
        assert!(at(&bypass, 60.0).abs() < 0.1);
        let gap = with(&[(MID + CUTOFF, 1500), (LOW + CUTOFF, 100)]);
        assert!(at(&gap, 400.0) < -20.0);
    }

    #[test]
    fn the_gain_ends_where_the_manual_says_and_the_limiter_holds_zero_db() {
        assert_eq!((gain(0), gain(UNITY)), (0.0, 1.0));
        assert!((db(f64::from(gain(FULL))) - 17.0).abs() < 0.01 && (gain(UNITY + 1) - 1.0).abs() < 1e-3);
        let x = sine(700.0, 0.9, 24000);
        let peak = |limiter| {
            let mut m = Multiband::new(RATE, &with(&[(GAIN, FULL), (LIMITER, limiter)]));
            run(&mut m, &x, &x).0.iter().fold(0.0f32, |a, v| a.max(v.abs()))
        };
        assert!(peak(0) > 5.0 && peak(1) <= 1.0);
    }
}
